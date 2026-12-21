use std::fs;
use std::future::Future;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde::Serialize;
use sha2::{Digest, Sha512};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::download::{
    clear_registered_download, fetch_sha512_text, validate_download_id, validate_download_url,
    validate_redirect_url, CancelRegistry, CancelSignal, DownloadDirectoryBinding, DownloadStorage,
    Sha512FetchError, MAX_DOWNLOAD_BYTES,
};
use crate::commands::errcode;
#[cfg(test)]
use crate::commands::extract::extract_blocking_with_tag;
use crate::commands::extract::{extract_blocking_with_tag_with_hook, ExtractLimits, ExtractTarget};
use crate::commands::ge_confirm::{
    confirm_unverified_installation, parse_dialog_locale, show_native_unverified_confirmation,
    DialogLocale, UnverifiedConfirmationRequest,
};
use crate::commands::limits::{MAX_ENTRIES, MAX_UNPACK_BYTES};
use crate::commands::path::{exists_without_following, is_descendant_of, sanitize_path};
use crate::commands::steam_layout;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallGeResult {
    Verified,
    Unverified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetArch {
    X86_64,
    Aarch64,
}

impl TargetArch {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }
}

pub(super) fn normalize_target_arch(raw: &str) -> Result<TargetArch, errcode::AppError> {
    match raw {
        "x86_64" => Ok(TargetArch::X86_64),
        "aarch64" => Ok(TargetArch::Aarch64),
        _ => Err(errcode::AppError::with_detail(
            errcode::UNSUPPORTED_ARCH,
            raw,
        )),
    }
}

fn compile_target_arch() -> Result<TargetArch, errcode::AppError> {
    normalize_target_arch(std::env::consts::ARCH)
}

#[derive(Debug)]
pub(super) struct GeReleaseIdentity {
    pub(super) install_name: String,
    pub(super) checksum_asset_name: String,
}

/// Aufgelöste Zielorte einer GE-Installation (r-10): kanonischer Steam-Root,
/// Tool-Verzeichnis darunter und validierte Release-Identität.
struct GeInstallTargets {
    root_canon: PathBuf,
    tools_dir: PathBuf,
    identity: GeReleaseIdentity,
}

/// Ausführungskontext der Extraktion (r-18): die Produktion bindet immer die
/// autorisierte Umgebung, nur der Testlauf läuft ohne sie und prüft dann bloß
/// den statischen Scope. Als eigener Typ, damit der leere Zweig gar nicht erst
/// als erreichbarer Produktionsarm existiert.
pub(super) enum ExtractEnvironment {
    Authorized(crate::commands::scope::EnvironmentState),
    #[cfg(test)]
    StaticScopeOnly,
}

fn release_version(tag: &str) -> Option<(u64, u64)> {
    let rest = tag.strip_prefix("GE-Proton")?;
    let (major, minor) = rest.split_once('-')?;
    if !crate::commands::scope::is_ascii_digits(major)
        || !crate::commands::scope::is_ascii_digits(minor)
    {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Die Legacy-Schwelle der GE-Releases: bis einschliesslich 11-3 hiess das
/// x86_64-Asset `GE-Proton<major>-<minor>.tar.gz` ohne Architektur-Suffix.
/// Dieselbe Regel prüft `compat_auth::is_managed_ge_name` für installierte
/// Tool-Namen; beide Stellen müssen dieselbe Grenze sehen.
pub(crate) fn is_legacy_ge_version(major: u64, minor: u64) -> bool {
    major < 11 || (major == 11 && minor <= 3)
}

fn is_legacy_release(tag: &str) -> bool {
    match release_version(tag) {
        Some((major, minor)) => is_legacy_ge_version(major, minor),
        None => false,
    }
}

fn exact_release_url(
    url: &str,
    release_tag: &str,
    asset_name: &str,
) -> Result<(), errcode::AppError> {
    validate_download_url(url)?;
    let parsed = reqwest::Url::parse(url).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::INVALID_URL,
            format!("invalid release URL: {error}"),
        )
    })?;
    let expected_path =
        format!("/GloriousEggroll/proton-ge-custom/releases/download/{release_tag}/{asset_name}");
    if parsed.path() != expected_path {
        return Err(errcode::AppError::new(errcode::INVALID_URL));
    }
    Ok(())
}

pub(super) fn validate_release_identity(
    target_arch: TargetArch,
    release_tag: &str,
    download_url: &str,
) -> Result<GeReleaseIdentity, errcode::AppError> {
    if release_version(release_tag).is_none() {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_ID,
            "release tag",
        ));
    }
    let parsed = reqwest::Url::parse(download_url).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::INVALID_URL,
            format!("invalid download URL: {error}"),
        )
    })?;
    let asset_name = parsed
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .ok_or_else(|| {
            errcode::AppError::with_detail(errcode::INVALID_URL, "download URL has no asset name")
        })?;
    let current_name = format!("{release_tag}-{}.tar.gz", target_arch.as_str());
    let legacy_name = format!("{release_tag}.tar.gz");
    let allowed = asset_name == current_name
        || (target_arch == TargetArch::X86_64
            && is_legacy_release(release_tag)
            && asset_name == legacy_name);
    if !allowed {
        return Err(errcode::AppError::with_detail(
            errcode::UNSUPPORTED_ARCH,
            format!(
                "asset {asset_name} is not authorized for target architecture {}",
                target_arch.as_str()
            ),
        ));
    }
    exact_release_url(download_url, release_tag, asset_name)?;
    let install_name = asset_name
        .strip_suffix(".tar.gz")
        .ok_or_else(|| {
            errcode::AppError::with_detail(
                errcode::INVALID_ID,
                "download asset must end in .tar.gz",
            )
        })?
        .to_string();
    let identity = GeReleaseIdentity {
        install_name,
        checksum_asset_name: asset_name.to_string(),
    };
    Ok(identity)
}

fn checksum_url(release_tag: &str, identity: &GeReleaseIdentity) -> String {
    format!(
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/{release_tag}/{}.sha512sum",
        identity.install_name
    )
}

fn is_missing_checksum_asset(error: &Sha512FetchError) -> bool {
    matches!(error, Sha512FetchError::Http(404))
}

fn cancel_before_extract(cancel: &CancelSignal) -> Result<(), errcode::AppError> {
    if cancel.is_cancelled() {
        return Err(errcode::AppError::new(errcode::CANCELLED));
    }
    Ok(())
}

/// r-13: die cancel-prüfung lebt nur in `cancel_before_extract`; diese Hülle
/// nennt nur den zeitpunkt (vor der extraktion) und reicht das ergebnis durch.
fn extract_after_cancel_check<T>(
    cancel: &CancelSignal,
    operation: impl FnOnce() -> Result<T, errcode::AppError>,
) -> Result<T, errcode::AppError> {
    cancel_before_extract(cancel)?;
    operation()
}

#[derive(Serialize, Clone)]
pub struct DownloadProgress {
    pub id: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Länge eines SHA512-Hex-Digests in Zeichen (r-11: 128 war ein Literal).
const SHA512_HEX_LEN: usize = 128;

pub(super) fn parse_sha512_hash(
    text: &str,
    expected_asset: &str,
) -> Result<String, errcode::AppError> {
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let hash = fields.next();
        let asset = fields
            .next()
            .map(|value| value.strip_prefix('*').unwrap_or(value));
        if fields.next().is_some() || asset != Some(expected_asset) {
            continue;
        }
        let Some(hash) = hash else {
            continue;
        };
        if hash.len() == SHA512_HEX_LEN && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(errcode::AppError::with_detail(
        errcode::CHECKSUM_FAILED,
        format!("no valid sha512 checksum line for asset {expected_asset}"),
    ))
}

/// Lesepuffer des Diskhash: 64 KiB hält die Syscall-Zahl klein, ohne den
/// Blocking-Task-Speicher zu sprengen (r-11: die Größe war ein Literal).
const HASH_READ_BUF_BYTES: usize = 64 * 1024;

/// Verifiziert, dass die Datei auf Disk tatsächlich den erwarteten SHA512 erzeugt
/// (Schutz vor Hash-Swap / TOCTOU).
pub(super) fn verify_file_hash_on_disk(
    file: &mut fs::File,
    expected_hash: &str,
    cancel: &CancelSignal,
) -> Result<(), errcode::AppError> {
    file.seek(SeekFrom::Start(0)).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("seek downloaded file: {error}"),
        )
    })?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; HASH_READ_BUF_BYTES];
    loop {
        if cancel.is_cancelled() {
            return Err(errcode::AppError::new(errcode::CANCELLED));
        }
        let n = file.read(&mut buf).map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("read downloaded file: {error}"),
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = crate::commands::fd::hex_lower(&hasher.finalize());
    file.seek(SeekFrom::Start(0)).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("rewind downloaded file: {error}"),
        )
    })?;
    if actual != expected_hash {
        return Err(errcode::AppError::with_detail(
            errcode::CHECKSUM_FAILED,
            format!(
                "hash swap detected: disk hash ({actual}) does not match expected ({expected_hash})"
            ),
        ));
    }
    Ok(())
}

/// Ausführungskontext einer GE-Installation (P15/FR-1): die früheren
/// Einzelparameter in derselben Reihenfolge, gebündelt in einem Struct.
pub(super) struct InstallJob<'a> {
    pub(super) steam_root: &'a str,
    pub(super) target_arch: TargetArch,
    pub(super) release_tag: &'a str,
    pub(super) download_url: &'a str,
    pub(super) download_id: &'a str,
    pub(super) cache_dir: &'a Path,
    pub(super) cancel_flag: Arc<CancelSignal>,
    pub(super) dialog_locale: DialogLocale,
    pub(super) scope_ok: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
    pub(super) environment: ExtractEnvironment,
}

/// Die Senken eines Laufs (P15/FR-1): Fortschritt, Phase und Rückfrage bleiben
/// generische Closures, keine `Box<dyn>`-Umstellung.
pub(super) struct InstallSinks<P, H, C> {
    pub(super) on_progress: P,
    pub(super) on_phase: H,
    pub(super) confirm_unverified: C,
}

static ACTIVE_GE_INSTALLS: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct ActiveInstallGuard;

impl ActiveInstallGuard {
    fn enter() -> Self {
        ACTIVE_GE_INSTALLS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for ActiveInstallGuard {
    fn drop(&mut self) {
        ACTIVE_GE_INSTALLS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) fn has_active_ge_install() -> bool {
    ACTIVE_GE_INSTALLS.load(Ordering::Acquire) > 0
}

#[cfg(test)]
pub(crate) fn enter_active_ge_install_for_test() -> ActiveInstallGuard {
    ActiveInstallGuard::enter()
}

pub(super) async fn install_ge_proton_inner<P, H, C, ConfirmFut>(
    job: InstallJob<'_>,
    sinks: InstallSinks<P, H, C>,
) -> Result<InstallGeResult, errcode::AppError>
where
    P: FnMut(u64, Option<u64>),
    H: FnMut(&str, bool),
    C: FnMut(UnverifiedConfirmationRequest) -> ConfirmFut,
    ConfirmFut: Future<Output = Result<bool, errcode::AppError>>,
{
    let _active_install = ActiveInstallGuard::enter();
    let InstallJob {
        steam_root,
        target_arch,
        release_tag,
        download_url,
        download_id,
        cache_dir,
        cancel_flag,
        dialog_locale,
        scope_ok,
        environment,
    } = job;
    let InstallSinks {
        mut on_progress,
        mut on_phase,
        confirm_unverified,
    } = sinks;
    let GeInstallTargets {
        root_canon,
        tools_dir,
        identity,
    } = resolve_install_targets(
        steam_root,
        target_arch,
        release_tag,
        download_url,
        download_id,
        &scope_ok,
    )
    .await?;
    // R-01: mkdir/canonicalize/stat des download-ordners sind blockierende
    // io wie die Nachbarschritte derselben Phase.
    let (expected_checksum, (downloaded_file, stream_hash)) = prepare_checksum_then_download(
        release_tag,
        &identity,
        &cancel_flag,
        dialog_locale,
        |url, cancel| async move { fetch_sha512_text(&url, cancel).await },
        confirm_unverified,
        || download_archive(download_url, &cancel_flag, cache_dir, &mut on_progress),
    )
    .await?;

    cancel_before_extract(&cancel_flag)?;

    on_phase("verifying", false);

    let (result_status, downloaded_file) = verify_downloaded_artifact(
        downloaded_file,
        stream_hash,
        expected_checksum,
        &cancel_flag,
    )
    .await?;

    cancel_before_extract(&cancel_flag)?;

    on_phase("extracting", result_status == InstallGeResult::Verified);

    let cancel_for_extract = Arc::clone(&cancel_flag);
    let extract_res = extract_install_artifact(
        environment,
        scope_ok,
        root_canon,
        tools_dir,
        identity.install_name,
        downloaded_file,
        cancel_for_extract,
    )
    .await;

    // P15/FR-2: äußerer Fehler (Scope, Autorisierung, Cancel) und innerer
    // Fehler (Extraktion) tragen beide bereits ihren kanonischen AppError-Code.
    let (extract_result, _downloaded_file) = extract_res?;
    extract_result?;
    Ok(result_status)
}

async fn resolve_install_targets(
    steam_root: &str,
    target_arch: TargetArch,
    release_tag: &str,
    download_url: &str,
    download_id: &str,
    scope_ok: &Arc<dyn Fn(&Path) -> bool + Send + Sync>,
) -> Result<GeInstallTargets, errcode::AppError> {
    // scope_ok kann den Environment-Mutex nehmen. Das gehört in den
    // blocking-pool, nicht auf den Tokio-Worker.
    let steam_root_owned = steam_root.to_string();
    let release_tag_owned = release_tag.to_string();
    let download_url_owned = download_url.to_string();
    let download_id_owned = download_id.to_string();
    let scope_for_resolve = Arc::clone(scope_ok);
    crate::commands::spawn_blocking_io(move || {
        resolve_ge_install_targets(
            &steam_root_owned,
            target_arch,
            &release_tag_owned,
            &download_url_owned,
            &download_id_owned,
            scope_for_resolve.as_ref(),
        )
    })
    .await
}

async fn download_archive<P>(
    download_url: &str,
    cancel_flag: &Arc<CancelSignal>,
    cache_dir: &Path,
    on_progress: &mut P,
) -> Result<(fs::File, String), errcode::AppError>
where
    P: FnMut(u64, Option<u64>),
{
    let cache_dir_owned = cache_dir.to_path_buf();
    let (downloads_directory, expected_downloads_identity) =
        crate::commands::spawn_blocking_io(move || open_downloads_directory(&cache_dir_owned))
            .await?;
    let cancel_flag_clone = Arc::clone(cancel_flag);

    let stream_hash = crate::commands::download::download_stream_in_directory(
        download_url,
        |u| validate_redirect_url(u).is_ok(),
        &cancel_flag_clone,
        on_progress,
        DownloadStorage {
            max_bytes: MAX_DOWNLOAD_BYTES,
            directory: DownloadDirectoryBinding {
                file: &downloads_directory,
                identity: expected_downloads_identity,
            },
        },
    )
    .await?;

    Ok((stream_hash.file, stream_hash.hash))
}

async fn extract_install_artifact(
    environment: ExtractEnvironment,
    scope_ok: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
    root_canon: PathBuf,
    tools_dir: PathBuf,
    install_name: String,
    mut downloaded_file: fs::File,
    cancel_for_extract: Arc<CancelSignal>,
) -> Result<(Result<(), errcode::AppError>, fs::File), errcode::AppError> {
    match environment {
        ExtractEnvironment::Authorized(environment) => {
            crate::commands::spawn_blocking_io(move || {
                let result = extract_in_authorized_environment(AuthorizedExtract {
                    environment: &environment,
                    scope_ok: scope_ok.as_ref(),
                    root_canon: &root_canon,
                    tools_dir: &tools_dir,
                    install_name: &install_name,
                    downloaded_file: &mut downloaded_file,
                    cancel: &cancel_for_extract,
                })?;
                Ok((result, downloaded_file))
            })
            .await
        }
        // Nur der Testpfad erreicht diesen Arm; der Zweig prüft bewusst nur den
        // statischen Scope. Er existiert im Produktionsbuild nicht (r-18).
        #[cfg(test)]
        ExtractEnvironment::StaticScopeOnly => {
            if !scope_ok(&tools_dir) || !scope_ok(&root_canon) {
                return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
            }
            crate::commands::spawn_blocking_io(move || {
                extract_after_cancel_check(&cancel_for_extract, || {
                    let result = extract_blocking_with_tag(
                        &mut downloaded_file,
                        &tools_dir.to_string_lossy(),
                        Some(&install_name),
                        MAX_UNPACK_BYTES,
                        &|p| p == tools_dir || p == root_canon,
                        &cancel_for_extract,
                    );
                    Ok((result, downloaded_file))
                })
            })
            .await
        }
    }
}

struct AuthorizedExtract<'a> {
    environment: &'a crate::commands::scope::EnvironmentState,
    scope_ok: &'a dyn Fn(&Path) -> bool,
    root_canon: &'a Path,
    tools_dir: &'a Path,
    install_name: &'a str,
    downloaded_file: &'a mut fs::File,
    cancel: &'a CancelSignal,
}

/// Autorisierter Extraktionsarm (r-18). Root und Tool-Ordner werden vor der
/// Extraktion und erneut beim finalen Rename gegen den aktuellen Snapshot
/// geprüft. Der Environment-Mutex gilt nur für Prüfung und Rename, nicht für
/// die Extraktion dazwischen. Der äußere Fehler stammt aus Scope,
/// Autorisierung oder Cancel, der innere aus der Extraktion.
fn extract_in_authorized_environment(
    request: AuthorizedExtract<'_>,
) -> Result<Result<(), errcode::AppError>, errcode::AppError> {
    let AuthorizedExtract {
        environment,
        scope_ok,
        root_canon,
        tools_dir,
        install_name,
        downloaded_file,
        cancel,
    } = request;
    if !scope_ok(root_canon) || !scope_ok(tools_dir) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }
    environment.with_authorized_ge_install(root_canon, tools_dir, || Ok(()))?;
    extract_after_cancel_check(cancel, || {
        let tools_dir_str = tools_dir.to_string_lossy();
        Ok(extract_blocking_with_tag_with_hook(
            downloaded_file,
            ExtractTarget {
                dest_dir: &tools_dir_str,
                expected_tag: Some(install_name),
            },
            ExtractLimits {
                max_unpack_bytes: MAX_UNPACK_BYTES,
                max_entries: MAX_ENTRIES,
            },
            &|p| p == tools_dir || p == root_canon,
            cancel,
            &mut |rename| environment.with_authorized_ge_install(root_canon, tools_dir, rename),
        ))
    })
}

// Die Phasen von `install_ge_proton_inner`: je ein zusammenhängender Block aus
// demselben Code mit denselben Rückgaben und derselben Fehlerreihenfolge (r-10).

fn leftover_name(
    entry: std::io::Result<fs::DirEntry>,
) -> Result<Option<String>, errcode::AppError> {
    let entry = entry.map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("read compatibilitytools.d entry: {error}"),
        )
    })?;
    let name = entry.file_name().to_string_lossy().into_owned();
    Ok(name
        .starts_with(steam_layout::EXTRACT_PREFIX)
        .then_some(name))
}

/// Phase „Ziele": validiert Release-Identität und Scope, prüft Crash-Reste und
/// den Zielkonflikt und legt Root und Tool-Verzeichnis fest.
fn resolve_ge_install_targets(
    steam_root: &str,
    target_arch: TargetArch,
    release_tag: &str,
    download_url: &str,
    download_id: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
) -> Result<GeInstallTargets, errcode::AppError> {
    sanitize_path(steam_root, "steam root")?;
    let identity = validate_release_identity(target_arch, release_tag, download_url)?;
    validate_download_id(download_id)?;

    let root_canon = fs::canonicalize(steam_root).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("steam root canonicalize: {error}"),
        )
    })?;
    let tools_dir = steam_layout::compatibilitytools(&root_canon);
    if !scope_ok(&tools_dir) || !scope_ok(&root_canon) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }

    // crash-reste früherer extraktionen (SIGKILL/Stromausfall zwischen temp
    // und rename): sichtbar melden statt automatisch löschen. eigentum und
    // zustand sind ohne denselben strengebeweis wie bei delete nicht belegt.
    // FR-5: nur ein belegtes NotFound heisst "keine reste"; eintragsfehler
    // werden kodiert statt geschluckt.
    match fs::read_dir(&tools_dir) {
        Ok(entries) => {
            let mut leftovers: Vec<String> = Vec::new();
            for entry in entries {
                if let Some(name) = leftover_name(entry)? {
                    leftovers.push(name);
                }
            }
            if !leftovers.is_empty() {
                leftovers.sort();
                return Err(errcode::AppError::with_detail(
                    errcode::INCOMPLETE,
                    format!(
                        "incomplete extraction leftovers found: {}; remove them manually",
                        leftovers.join(", ")
                    ),
                ));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("read compatibilitytools.d: {error}"),
            ))
        }
    }

    let final_target = tools_dir.join(&identity.install_name);
    if exists_without_following(&final_target)? {
        return Err(errcode::AppError::with_detail(
            errcode::TOOL_EXISTS,
            "target directory",
        ));
    }

    Ok(GeInstallTargets {
        root_canon,
        tools_dir,
        identity,
    })
}

/// Phase „Download-Verzeichnis": bindet `<cache>/downloads` an die festgehaltene
/// Identität, damit der anonyme Download-Descriptor nicht in einen
/// ausgetauschten Ordner schreibt.
fn open_downloads_directory(cache_dir: &Path) -> Result<(fs::File, (u64, u64)), errcode::AppError> {
    // R5: ein per Discovery verengter Cache darf nicht offen neu entstehen,
    // wenn er geloescht wurde; Anlegen und Bestandsverengung laufen deshalb
    // ueber dieselbe private Anlage wie die uebrigen App-Verzeichnisse.
    crate::commands::scope::ensure_private_dir(cache_dir).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_write_io(&error),
            format!("create app cache dir: {error}"),
        )
    })?;
    let cache_canon = fs::canonicalize(cache_dir).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("app cache canonicalize: {error}"),
        )
    })?;
    let downloads_dir = cache_canon.join("downloads");
    crate::commands::scope::ensure_private_dir(&downloads_dir).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_write_io(&error),
            format!("create downloads dir: {error}"),
        )
    })?;
    let downloads_dir = fs::canonicalize(&downloads_dir).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("downloads dir canonicalize: {error}"),
        )
    })?;
    if !is_descendant_of(&downloads_dir, &cache_canon) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }
    let downloads_metadata = fs::symlink_metadata(&downloads_dir).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("stat canonical downloads dir: {error}"),
        )
    })?;
    if downloads_metadata.file_type().is_symlink() || !downloads_metadata.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let expected_identity = crate::commands::download::metadata_identity(&downloads_metadata);
    let directory = {
        // r-13: dieselbe no-follow-open-kette wie fd::open_absolute_dir statt
        // eines dritten handgeschriebenen libc::open.
        let fd = crate::commands::fd::open_absolute_dir(&downloads_dir).map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("open downloads directory: {error}"),
            )
        })?;
        fs::File::from(fd)
    };
    Ok((directory, expected_identity))
}

/// Ergebnis der vorgezogenen Prüfsummen-Auflösung vor dem Download.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ExpectedChecksum {
    Expected(String),
    UnverifiedConfirmed,
}

/// Löst die erwartete SHA512-Prüfsumme (oder eine bestätigte unverified-Freigabe)
/// noch vor dem Archiv-Download auf.
async fn resolve_expected_checksum_with_fetcher<Fetch, FetchFut, Confirm, ConfirmFut>(
    release_tag: &str,
    identity: &GeReleaseIdentity,
    cancel_flag: &Arc<CancelSignal>,
    dialog_locale: DialogLocale,
    mut fetch_sha512: Fetch,
    confirm_unverified: Confirm,
) -> Result<ExpectedChecksum, errcode::AppError>
where
    Fetch: FnMut(String, Arc<CancelSignal>) -> FetchFut,
    FetchFut: Future<Output = Result<String, Sha512FetchError>>,
    Confirm: FnMut(UnverifiedConfirmationRequest) -> ConfirmFut,
    ConfirmFut: Future<Output = Result<bool, errcode::AppError>>,
{
    // Die Checksum-URL wird aus der backendvalidierten Release-Identität abgeleitet.
    let checksum_url = checksum_url(release_tag, identity);
    match fetch_sha512(checksum_url.clone(), Arc::clone(cancel_flag)).await {
        Ok(hash_text) => {
            let expected_hash = parse_sha512_hash(&hash_text, &identity.checksum_asset_name)?;
            if cancel_flag.is_cancelled() {
                return Err(errcode::AppError::new(errcode::CANCELLED));
            }
            Ok(ExpectedChecksum::Expected(expected_hash))
        }
        Err(error) if is_missing_checksum_asset(&error) => {
            let confirmed = confirm_unverified_installation(
                release_tag,
                &identity.install_name,
                &checksum_url,
                dialog_locale,
                confirm_unverified,
            )
            .await
            .map_err(|error| {
                errcode::AppError::with_detail(
                    errcode::UNAVAILABLE,
                    format!("unverified installation confirmation failed: {error}"),
                )
            })?;
            if cancel_flag.is_cancelled() {
                return Err(errcode::AppError::new(errcode::CANCELLED));
            }
            if !confirmed {
                return Err(errcode::AppError::new(errcode::UNVERIFIED_REJECTED));
            }
            Ok(ExpectedChecksum::UnverifiedConfirmed)
        }
        Err(Sha512FetchError::Cancelled) => Err(errcode::AppError::new(errcode::CANCELLED)),
        Err(error) => Err(errcode::AppError::with_detail(
            errcode::CHECKSUM_FAILED,
            error,
        )),
    }
}

async fn prepare_checksum_then_download<
    Fetch,
    FetchFut,
    Confirm,
    ConfirmFut,
    Download,
    DownloadFut,
    T,
>(
    release_tag: &str,
    identity: &GeReleaseIdentity,
    cancel_flag: &Arc<CancelSignal>,
    dialog_locale: DialogLocale,
    fetch_sha512: Fetch,
    confirm_unverified: Confirm,
    run_download: Download,
) -> Result<(ExpectedChecksum, T), errcode::AppError>
where
    Fetch: FnMut(String, Arc<CancelSignal>) -> FetchFut,
    FetchFut: Future<Output = Result<String, Sha512FetchError>>,
    Confirm: FnMut(UnverifiedConfirmationRequest) -> ConfirmFut,
    ConfirmFut: Future<Output = Result<bool, errcode::AppError>>,
    Download: FnOnce() -> DownloadFut,
    DownloadFut: Future<Output = Result<T, errcode::AppError>>,
{
    let expected = resolve_expected_checksum_with_fetcher(
        release_tag,
        identity,
        cancel_flag,
        dialog_locale,
        fetch_sha512,
        confirm_unverified,
    )
    .await?;
    let downloaded = run_download().await?;
    Ok((expected, downloaded))
}

/// Phase „Verify": vergleicht die vorab ermittelte Prüfsumme mit dem
/// Stream-Hash und liest die Datei zur Kontrolle vollständig von Disk
/// (Hash-Swap/TOCTOU). Gibt den Status und den an den Anfang zurückgesetzten
/// Handle zurück.
async fn verify_downloaded_artifact(
    mut downloaded_file: fs::File,
    stream_hash: String,
    expected: ExpectedChecksum,
    cancel_flag: &Arc<CancelSignal>,
) -> Result<(InstallGeResult, fs::File), errcode::AppError> {
    let result_status = match expected {
        ExpectedChecksum::Expected(expected_hash) => {
            if cancel_flag.is_cancelled() {
                return Err(errcode::AppError::new(errcode::CANCELLED));
            }
            if stream_hash.to_ascii_lowercase() != expected_hash {
                return Err(errcode::AppError::with_detail(
                    errcode::CHECKSUM_FAILED,
                    format!(
                        "SHA512 hash mismatch: stream ({stream_hash}) != expected ({expected_hash})"
                    ),
                ));
            }

            // Der Voll-Read der 1-2-GB-Datei läuft blocking: spawn_blocking,
            // sonst stallen cancel und phasen-events bis der hash fertig ist.
            let cancel_for_verify = Arc::clone(cancel_flag);
            let verify = move || {
                let result = verify_file_hash_on_disk(
                    &mut downloaded_file,
                    &expected_hash,
                    &cancel_for_verify,
                );
                Ok((result, downloaded_file))
            };
            downloaded_file = match crate::commands::spawn_blocking_io(verify).await {
                Ok((result, file)) => {
                    result?;
                    file
                }
                Err(error) => return Err(error),
            };
            InstallGeResult::Verified
        }
        ExpectedChecksum::UnverifiedConfirmed => InstallGeResult::Unverified,
    };
    Ok((result_status, downloaded_file))
}

#[tauri::command]
pub fn ge_target_arch() -> Result<String, errcode::AppError> {
    Ok(compile_target_arch()?.as_str().to_string())
}

#[derive(Serialize, Clone)]
struct InstallPhasePayload {
    id: String,
    phase: String,
    verified: bool,
}

/// Progress-Events erst nach diesem Byte-Fortschritt: ein Emit pro Chunk
/// würde die IPC fluten (r-11: die Schwelle war ein Literal).
const PROGRESS_EMIT_STEP_BYTES: u64 = 1_000_000;

struct RegisteredDownload<'a> {
    registry: &'a CancelRegistry,
    id: String,
}

impl<'a> RegisteredDownload<'a> {
    fn register(
        registry: &'a CancelRegistry,
        id: &str,
    ) -> Result<(Arc<CancelSignal>, Self), errcode::AppError> {
        let cancel = crate::commands::download::register_download(registry, id)?;
        Ok((
            cancel,
            Self {
                registry,
                id: id.to_owned(),
            },
        ))
    }
}

impl Drop for RegisteredDownload<'_> {
    fn drop(&mut self) {
        // Auch bei Unwind/Cancel abräumen, damit DOWNLOAD_ACTIVE nicht hängen bleibt.
        clear_registered_download(self.registry, &self.id);
    }
}

async fn authorize_with_registered_cancel<'a, F, T>(
    registry: &'a CancelRegistry,
    download_id: &str,
    authorize: F,
) -> Result<(Arc<CancelSignal>, RegisteredDownload<'a>, T), errcode::AppError>
where
    F: std::future::Future<Output = Result<T, errcode::AppError>>,
{
    let (cancel_flag, download_guard) = RegisteredDownload::register(registry, download_id)?;
    let authorized = authorize.await?;
    if cancel_flag.is_cancelled() {
        return Err(errcode::AppError::new(errcode::CANCELLED));
    }
    Ok((cancel_flag, download_guard, authorized))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn install_ge_proton(
    app: AppHandle,
    state: tauri::State<'_, CancelRegistry>,
    environment: tauri::State<'_, crate::commands::scope::EnvironmentState>,
    steam_root: String,
    release_tag: String,
    download_url: String,
    download_id: String,
    locale: String,
) -> Result<InstallGeResult, errcode::AppError> {
    let dialog_locale = parse_dialog_locale(&locale)?;
    let target_arch = compile_target_arch()?;
    let environment_for_auth = environment.inner().clone();
    let steam_root_for_auth = steam_root.clone();
    let (cancel_flag, _download_guard, (authorized_root, authorized_tools)) =
        authorize_with_registered_cancel(&state, &download_id, async move {
            crate::commands::spawn_blocking_io(move || {
                environment_for_auth.authorize_ge_install_paths(&steam_root_for_auth)
            })
            .await
        })
        .await?;
    let environment_for_scope = environment.inner().clone();
    let scope_ok: Arc<dyn Fn(&Path) -> bool + Send + Sync> = Arc::new(move |path| {
        environment_for_scope.is_current_ge_install_path(path, &authorized_root, &authorized_tools)
    });
    let cache_dir = app.path().app_cache_dir().map_err(|error| {
        errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            format!("cannot resolve app cache dir: {error}"),
        )
    })?;

    let cancel_flag_clone = Arc::clone(&cancel_flag);
    let app_handle = app.clone();
    let app_handle_phase = app.clone();
    let app_handle_confirmation = app.clone();
    let dl_id = download_id.clone();
    let dl_id_phase = download_id.clone();
    let mut last_emit: u64 = 0;

    install_ge_proton_inner(
        InstallJob {
            steam_root: &steam_root,
            target_arch,
            release_tag: &release_tag,
            download_url: &download_url,
            download_id: &download_id,
            cache_dir: &cache_dir,
            cancel_flag: cancel_flag_clone,
            dialog_locale,
            scope_ok,
            environment: ExtractEnvironment::Authorized(environment.inner().clone()),
        },
        InstallSinks {
            on_progress: move |downloaded: u64, total: Option<u64>| {
                let done = total.map(|t| downloaded >= t).unwrap_or(false);
                if downloaded - last_emit >= PROGRESS_EMIT_STEP_BYTES || done {
                    last_emit = downloaded;
                    let _ = app_handle.emit(
                        "download-progress",
                        DownloadProgress {
                            id: dl_id.clone(),
                            downloaded,
                            total,
                        },
                    );
                }
            },
            on_phase: move |phase: &str, verified: bool| {
                let _ = app_handle_phase.emit(
                    "install-phase",
                    InstallPhasePayload {
                        id: dl_id_phase.clone(),
                        phase: phase.to_string(),
                        verified,
                    },
                );
            },
            confirm_unverified: move |request: UnverifiedConfirmationRequest| {
                show_native_unverified_confirmation(app_handle_confirmation.clone(), request)
            },
        },
    )
    .await
}

#[cfg(test)]
#[path = "ge_install_tests.rs"]
mod tests;
