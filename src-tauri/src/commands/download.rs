use std::collections::HashMap;

use crate::commands::errcode;
use std::fs;
use std::future::Future;
use std::io;
#[cfg(test)]
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use sha2::{Digest, Sha512};
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

/// initiale download-URL: https + github.com + pfad-pinning auf das GE-repo.
/// ohne das pinning wäre jede github.com-url ein download-ziel (cache-poisoning
/// → beliebiger payload → extraktion → code-execution). redirect-ziele prüft
/// `validate_redirect_url`, ein github.com-redirect wäre ein offener umweg.
pub(super) fn validate_download_url(url: &str) -> Result<(), errcode::AppError> {
    if url.contains('%') {
        return Err(errcode::AppError::new(errcode::INVALID_URL));
    }
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        errcode::AppError::with_detail(errcode::INVALID_URL, format!("invalid download URL: {e}"))
    })?;
    validate_secure_url(&parsed)?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(errcode::AppError::new(errcode::INVALID_URL));
    }
    let host = parsed.host_str().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::INVALID_URL, "download URL has no host")
    })?;
    if !host.eq_ignore_ascii_case("github.com") {
        return Err(errcode::AppError::with_detail(
            errcode::HOST_DISALLOWED,
            host,
        ));
    }

    // pfad-pinning: GE hostet seine assets selbst; ein anderer github-pfad ist
    // für protium nie legitim (browser_download_url ist immer diese form)
    const GE_PREFIX: [&str; 4] = [
        "GloriousEggroll",
        "proton-ge-custom",
        "releases",
        "download",
    ];
    let comps: Vec<&str> = parsed.path().split('/').collect();
    if comps.len() != DOWNLOAD_URL_PATH_SEGMENTS
        || !comps[DOWNLOAD_URL_LEADING_SEGMENT].is_empty()
        || comps[DOWNLOAD_URL_ASSET_INDEX].is_empty()
    {
        return Err(errcode::AppError::new(errcode::INVALID_URL));
    }
    let mut comps = comps.into_iter().skip(1);
    for expected in GE_PREFIX {
        match comps.next() {
            Some(c) if c == expected => {}
            _ => {
                return Err(errcode::AppError::with_detail(
                    errcode::INVALID_URL,
                    "download URL outside GloriousEggroll/proton-ge-custom/releases/download",
                ))
            }
        }
    }
    if comps.next().is_none() || comps.next().is_none() || comps.next().is_some() {
        return Err(errcode::AppError::new(errcode::INVALID_URL));
    }
    Ok(())
}

/// redirect-ziele: nur HTTPS auf den zwei asset-CDN-hosts (redirect-pfade sind
/// nicht steuerbar). github.com als redirect-ziel ausgeschlossen, sonst wäre
/// das pfad-pinning über einen redirect umgehbar.
pub(super) fn validate_redirect_url(url: &str) -> Result<(), errcode::AppError> {
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        errcode::AppError::with_detail(errcode::INVALID_URL, format!("invalid redirect URL: {e}"))
    })?;
    validate_secure_url(&parsed)?;
    let host = parsed.host_str().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::INVALID_URL, "redirect URL has no host")
    })?;
    let host = host.to_ascii_lowercase();
    if host == "objects.githubusercontent.com" || host == "release-assets.githubusercontent.com" {
        Ok(())
    } else {
        Err(errcode::AppError::with_detail(
            errcode::HOST_DISALLOWED,
            host,
        ))
    }
}

/// Gemeinsame URL-Grundprüfung von Download- und external-Pfad: https und keine
/// Credentials im userinfo. Liegt im Download-Modul, weil hier die strengste
/// URL-Policy (Pfad-Pinning, Redirect-Allowlist) verankert ist; der
/// Port-443-Zwang gilt nur für den Download-Pfad (`validate_secure_url`) und
/// wird bewusst nicht auf external übertragen, dort wäre er eine
/// Verhaltensänderung.
pub(super) fn validate_https_credentials(parsed: &reqwest::Url) -> Result<(), errcode::AppError> {
    if parsed.scheme() != "https" {
        return Err(errcode::AppError::new(errcode::UNALLOWED_SCHEME));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(errcode::AppError::new(errcode::CREDENTIALS_DISALLOWED));
    }
    Ok(())
}

fn validate_secure_url(parsed: &reqwest::Url) -> Result<(), errcode::AppError> {
    validate_https_credentials(parsed)?;
    if parsed.port_or_known_default() != Some(443) {
        return Err(errcode::AppError::new(errcode::INVALID_URL));
    }
    Ok(())
}

/// je download-id ein frisches Signal. cancel_download setzt das flag und weckt
/// wartende Futures, damit SHA-Abrufe nicht bis zum Netzwerk-Timeout laufen.
#[derive(Debug)]
pub struct CancelSignal {
    flag: AtomicBool,
    notify: Notify,
}

impl CancelSignal {
    pub(super) fn new() -> Self {
        Self {
            flag: AtomicBool::new(false),
            notify: Notify::new(),
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.flag.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn cancel(&self) {
        self.flag.store(true, std::sync::atomic::Ordering::Relaxed);
        // Ein Permit bleibt erhalten, falls Cancel zwischen Flag-Prüfung und
        // Registrierung des wartenden SHA-Futures eintrifft.
        self.notify.notify_one();
    }

    pub(super) async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        self.notify.notified().await;
    }
}

#[derive(Default)]
pub struct CancelRegistry(pub Mutex<HashMap<String, Arc<CancelSignal>>>);

type RegistryMap = HashMap<String, Arc<CancelSignal>>;

impl CancelRegistry {
    /// poison heilen statt aufgeben: ein panik eines anderen threads darf die
    /// registry nicht bis zum neustart unbenutzbar machen. `into_inner` allein
    /// liesse den flag stehen, deshalb `clear_poison`; unter dem lock laufen nur
    /// map-operationen (`insert`/`remove`) und das `notify_one` an ein bereits
    /// registriertes signal, aber kein nutzercode. ein vom panik mitten im
    /// map-schritt abgebrochener zustand ist trotzdem unzuverlässig, deshalb
    /// verwirft `lock_healing` den inhalt direkt beim heilen, unabhängig davon,
    /// ob zuerst `register_download`, `cancel_registered_download` oder
    /// `clear_registered_download` einläuft. der zweite wert nennt den poison,
    /// damit der aufrufer ihn melden kann.
    fn lock_healing(&self) -> (std::sync::MutexGuard<'_, RegistryMap>, bool) {
        match self.0.lock() {
            Ok(map) => (map, false),
            Err(poisoned) => {
                let mut map = poisoned.into_inner();
                map.clear();
                self.0.clear_poison();
                (map, true)
            }
        }
    }
}

/// maximale download-grösse (GE-tarballs ~1 GB, 8 GiB ist reichlich luft).
pub const MAX_DOWNLOAD_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// pfadsegmentanzahl der release-asset-urls (owner/repo/releases/download/tag/asset).
/// Die Zerlegung von `path().split('/')` hat vorne ein leeres Segment:
/// `[0]` leer, `[1]` owner, `[2]` repo, `[3]` releases, `[4]` download,
/// `[5]` tag, `[6]` asset (r-11: die Indexe waren magische Literale).
const DOWNLOAD_URL_PATH_SEGMENTS: usize = 7;
const DOWNLOAD_URL_LEADING_SEGMENT: usize = 0;
const DOWNLOAD_URL_ASSET_INDEX: usize = DOWNLOAD_URL_PATH_SEGMENTS - 1;
const MAX_DOWNLOAD_ID_BYTES: usize = 128;

pub(super) fn validate_download_id(download_id: &str) -> Result<(), errcode::AppError> {
    if download_id.is_empty()
        || download_id.len() > MAX_DOWNLOAD_ID_BYTES
        || !download_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(errcode::AppError::new(errcode::INVALID_ID));
    }
    Ok(())
}

pub(super) fn register_download(
    registry: &CancelRegistry,
    download_id: &str,
) -> Result<Arc<CancelSignal>, errcode::AppError> {
    validate_download_id(download_id)?;
    let (mut map, _) = registry.lock_healing();
    if !map.is_empty() {
        return Err(errcode::AppError::new(errcode::DOWNLOAD_ACTIVE));
    }
    let cancel_flag = Arc::new(CancelSignal::new());
    map.insert(download_id.to_owned(), Arc::clone(&cancel_flag));
    Ok(cancel_flag)
}

/// einheitlicher client-bau: redirect-policy über callback, download_stream
/// injiziert seine testbare closure, fetch_sha512 die produktiv-allowlist.
/// redirect-ziel-prüfung liegt in validate_redirect_url (nur CDN-hosts,
/// github.com als redirect-ziel ausgeschlossen).
fn build_client(
    redirect_ok: impl Fn(&str) -> bool + Send + Sync + 'static,
) -> Result<reqwest::Client, errcode::AppError> {
    const MAX_REDIRECTS: usize = 5;

    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        if redirect_ok(attempt.url().as_str()) {
            attempt.follow()
        } else {
            attempt.error("redirect target not allowed")
        }
    });
    reqwest::Client::builder()
        .redirect(policy)
        .connect_timeout(std::time::Duration::from_secs(30))
        // expliziter user-agent verhindert ablehnungen am github-/fastly-cdn
        // bei anfragen ohne client-kennung
        .user_agent(concat!("protium/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| errcode::AppError::with_detail(errcode::UNAVAILABLE, e))
}

#[cfg(test)]
thread_local! {
    static NETWORK_ORIGIN_PROBE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct NetworkOriginProbeGuard;

#[cfg(test)]
impl Drop for NetworkOriginProbeGuard {
    fn drop(&mut self) {
        NETWORK_ORIGIN_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_network_origin_probe(origin: &str) -> NetworkOriginProbeGuard {
    NETWORK_ORIGIN_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(origin.to_string());
    });
    NetworkOriginProbeGuard
}

fn transport_url(url: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(test)]
    {
        let origin = NETWORK_ORIGIN_PROBE.with(|slot| slot.borrow().clone());
        if let (Some(origin), Ok(parsed)) = (origin, reqwest::Url::parse(url)) {
            let mut rewritten = format!("{origin}{}", parsed.path());
            if let Some(query) = parsed.query() {
                rewritten.push('?');
                rewritten.push_str(query);
            }
            return std::borrow::Cow::Owned(rewritten);
        }
    }
    std::borrow::Cow::Borrowed(url)
}

/// download-kern ohne tauri-typen (cargo-testbar). crash-fest: jeder fehlerausgang
/// (cancel, netzabbruch, schreibfehler) schließt den anonymen Descriptor vor return.
/// `max_bytes` steuert das grössenlimit (produktion: MAX_DOWNLOAD_BYTES, tests: kleiner).
#[cfg(test)]
pub(super) async fn download_stream(
    url: &str,
    dest: &str,
    redirect_ok: impl Fn(&str) -> bool + Send + Sync + 'static,
    cancel: &CancelSignal,
    on_progress: impl FnMut(u64, Option<u64>),
    max_bytes: u64,
) -> Result<DownloadedFile, errcode::AppError> {
    let parent = Path::new(dest).parent().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNAVAILABLE, "download path has no parent")
    })?;
    fs::create_dir_all(parent)
        .map_err(|e| errcode::AppError::with_detail(errcode::code_for_io(&e), e))?;
    let directory = fs::File::open(parent)
        .map_err(|e| errcode::AppError::with_detail(errcode::code_for_io(&e), e))?;
    let identity = file_identity(&directory)
        .map_err(|e| errcode::AppError::with_detail(errcode::code_for_io(&e), e))?;
    download_stream_in_directory(
        url,
        redirect_ok,
        cancel,
        on_progress,
        DownloadStorage {
            max_bytes,
            directory: DownloadDirectoryBinding {
                file: &directory,
                identity,
            },
        },
    )
    .await
}

pub(super) async fn download_stream_in_directory(
    url: &str,
    redirect_ok: impl Fn(&str) -> bool + Send + Sync + 'static,
    cancel: &CancelSignal,
    mut on_progress: impl FnMut(u64, Option<u64>),
    storage: DownloadStorage<'_>,
) -> Result<DownloadedFile, errcode::AppError> {
    let client = build_client(redirect_ok)?;
    let request_url = transport_url(url);
    // stall-erkennung: sowohl der initiale header-abruf (S-06) als auch jede
    // stream-chunk-poll dürfen max. 120 s hängen, und cancel greift sofort.
    const STALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
    let resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(errcode::AppError::new(errcode::CANCELLED)),
        result = tokio::time::timeout(STALL_TIMEOUT, client.get(request_url.as_ref()).send()) => {
            result
                .map_err(|_| errcode::AppError::with_detail(errcode::INCOMPLETE, "download stalled"))?
                .map_err(|e| errcode::AppError::with_detail(errcode::UNAVAILABLE, e.without_url()))?
        }
    };
    if !resp.status().is_success() {
        return Err(errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            resp.status(),
        ));
    }

    // content-length-prüfung (server kann lügen, also zählt der streaming-loop
    // zusätzlich die tatsächlich geschriebenen bytes mit)
    if let Some(len) = resp.content_length() {
        if len > storage.max_bytes {
            return Err(errcode::AppError::new(errcode::SIZE_LIMIT));
        }
    }

    let std_file = open_anonymous_download_file(storage.directory)
        .map_err(|e| errcode::AppError::with_detail(errcode::code_for_write_io(&e), e))?;
    let mut file = tokio::fs::File::from_std(std_file);
    let mut hasher = Sha512::new();
    let content_length = resp.content_length();
    let mut downloaded: u64 = 0;
    let mut stream = resp.bytes_stream();

    loop {
        // cancel weckt den body-read auch bei blockiertem stream aktiv auf
        // (select auf das notify-signal statt nur synchroner flag-check)
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(errcode::AppError::new(errcode::CANCELLED)),
            result = tokio::time::timeout(STALL_TIMEOUT, stream.next()) => {
                result.map_err(|_| errcode::AppError::with_detail(errcode::INCOMPLETE, "download stalled"))?
            }
        };
        match chunk {
            None => break,
            Some(chunk) => {
                let chunk = chunk.map_err(|e| {
                    errcode::AppError::with_detail(errcode::UNAVAILABLE, e.without_url())
                })?;

                downloaded += chunk.len() as u64;
                if downloaded > storage.max_bytes {
                    return Err(errcode::AppError::new(errcode::SIZE_LIMIT));
                }

                hasher.update(&chunk);
                file.write_all(&chunk).await.map_err(|e| {
                    errcode::AppError::with_detail(errcode::code_for_write_io(&e), e)
                })?;
                on_progress(downloaded, content_length);
            }
        }
    }
    file.flush()
        .await
        .map_err(|e| errcode::AppError::with_detail(errcode::code_for_write_io(&e), e))?;
    let hash = crate::commands::fd::hex_lower(&hasher.finalize());
    Ok(DownloadedFile {
        hash,
        file: file.into_std().await,
    })
}

#[derive(Debug)]
pub(super) struct DownloadedFile {
    pub(super) hash: String,
    pub(super) file: fs::File,
}

#[derive(Clone, Copy)]
pub(super) struct DownloadDirectoryBinding<'a> {
    pub(super) file: &'a fs::File,
    pub(super) identity: (u64, u64),
}

pub(super) struct DownloadStorage<'a> {
    pub(super) max_bytes: u64,
    pub(super) directory: DownloadDirectoryBinding<'a>,
}

#[cfg(test)]
type DownloadOpenProbe = Box<dyn FnMut()>;

#[cfg(test)]
thread_local! {
    static DOWNLOAD_OPEN_PROBE: std::cell::RefCell<Option<DownloadOpenProbe>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct DownloadOpenProbeGuard;

#[cfg(test)]
impl Drop for DownloadOpenProbeGuard {
    fn drop(&mut self) {
        DOWNLOAD_OPEN_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_download_open_probe(probe: impl FnMut() + 'static) -> DownloadOpenProbeGuard {
    DOWNLOAD_OPEN_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(probe));
    });
    DownloadOpenProbeGuard
}

fn open_anonymous_download_file(
    bound_directory: DownloadDirectoryBinding<'_>,
) -> io::Result<fs::File> {
    let directory = bound_directory.file;
    if !directory.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bound download directory is not real",
        ));
    }
    if bound_directory.identity != file_identity(directory)? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bound download directory identity changed",
        ));
    }
    #[cfg(test)]
    DOWNLOAD_OPEN_PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe();
        }
    });
    crate::commands::fd::open_anonymous_at(directory)
}
pub(super) fn file_identity(file: &fs::File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

pub(super) fn metadata_identity(metadata: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (metadata.dev(), metadata.ino())
}

/// räumt den eintrag nach einem install-lauf ab. auch ein poison-zustand wird
/// dabei geheilt, sonst bliebe der lauf als belegung bis zum neustart stehen.
pub(super) fn clear_registered_download(registry: &CancelRegistry, download_id: &str) {
    let (mut map, _) = registry.lock_healing();
    map.remove(download_id);
}

/// abbruch ohne tauri-typen (`cargo test`-bar). eine unbekannte ID ist ein
/// fehler und kein stiller erfolg: die oberfläche soll veraltete downloads
/// sehen statt einen abbruch zu glauben, der keinen laufenden download traf.
pub(super) fn cancel_registered_download(
    registry: &CancelRegistry,
    download_id: &str,
) -> Result<(), errcode::AppError> {
    let (map, poisoned) = registry.lock_healing();
    if poisoned {
        return Err(errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            "download registry poisoned",
        ));
    }
    let Some(flag) = map.get(download_id) else {
        return Err(errcode::AppError::new(errcode::NOT_FOUND));
    };
    flag.cancel();
    Ok(())
}

/// markiert einen download zum abbruch; setzt das flag im aktuell registrierten Arc.
#[tauri::command]
pub fn cancel_download(
    state: tauri::State<'_, CancelRegistry>,
    download_id: String,
) -> Result<(), errcode::AppError> {
    cancel_registered_download(&state, &download_id)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Sha512FetchError {
    Http(u16),
    Cancelled,
    Failed(String),
}

pub(super) async fn select_with_cancel<F, T>(
    future: F,
    cancel: Arc<CancelSignal>,
) -> Result<T, Sha512FetchError>
where
    F: Future<Output = Result<T, Sha512FetchError>>,
{
    tokio::select! {
        result = future => result,
        _ = cancel.cancelled() => Err(Sha512FetchError::Cancelled),
    }
}

impl std::fmt::Display for Sha512FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Http(status) => write!(f, "HTTP {status}"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

pub(super) async fn fetch_sha512_text(
    url: &str,
    cancel: Arc<CancelSignal>,
) -> Result<String, Sha512FetchError> {
    validate_download_url(url).map_err(|error| Sha512FetchError::Failed(error.to_string()))?;

    let fut = async {
        let client = build_client(|u| validate_redirect_url(u).is_ok())
            .map_err(|error| Sha512FetchError::Failed(error.to_string()))?;
        let request_url = transport_url(url);
        let mut resp = client
            .get(request_url.as_ref())
            .send()
            .await
            .map_err(|error| {
                errcode::AppError::with_detail(errcode::UNAVAILABLE, error.without_url())
            });
        if resp.is_err() {
            tokio::time::sleep(SHA512_RETRY_DELAY).await;
            resp = client
                .get(request_url.as_ref())
                .send()
                .await
                .map_err(|error| {
                    errcode::AppError::with_detail(errcode::UNAVAILABLE, error.without_url())
                });
        }
        let resp = resp.map_err(|error| Sha512FetchError::Failed(error.to_string()))?;
        if !resp.status().is_success() {
            return Err(Sha512FetchError::Http(resp.status().as_u16()));
        }
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_HASH_BYTES as u64)
        {
            return Err(Sha512FetchError::Failed(
                "hash asset exceeds size limit".into(),
            ));
        }
        let body = collect_limited_body(
            resp.bytes_stream()
                .map(|chunk| chunk.map_err(reqwest::Error::without_url)),
            MAX_HASH_BYTES,
        )
        .await
        .map_err(|error| Sha512FetchError::Failed(error.to_string()))?;
        String::from_utf8(body)
            .map_err(|error| Sha512FetchError::Failed(format!("hash asset is not UTF-8: {error}")))
    };
    select_with_cancel(
        async {
            tokio::time::timeout(std::time::Duration::from_secs(60), fut)
                .await
                .map_err(|_| Sha512FetchError::Failed("hash fetch timed out".into()))?
        },
        cancel,
    )
    .await
}

pub(super) const MAX_HASH_BYTES: usize = 64 * 1024;

/// Ein einzelner Wiederholungsversuch nach einem Transportfehler beim
/// Prüfsummen-Abruf (r-11: die Wartezeit war ein magisches Literal).
const SHA512_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(2);

async fn collect_limited_body<S, B, E>(
    stream: S,
    max_bytes: usize,
) -> Result<Vec<u8>, errcode::AppError>
where
    S: futures_util::Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
    E: std::fmt::Display,
{
    futures_util::pin_mut!(stream);
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
        let chunk = chunk.as_ref();
        let next_len = body.len().checked_add(chunk.len()).ok_or_else(|| {
            errcode::AppError::with_detail(errcode::SIZE_LIMIT, "hash asset exceeds size limit")
        })?;
        if next_len > max_bytes {
            return Err(errcode::AppError::new(errcode::SIZE_LIMIT));
        }
        body.extend_from_slice(chunk);
    }
    Ok(body)
}

#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
