// Delete-Inspektion (Prepare/Execute-Liveprüfung): Zielkontext, Ablehnungen und
// Löschfolgen. Die fd-gebundenen Reader der Nutzungsabfragen liegen in
// delete_usage.rs, die no-follow-Helfer in fd.rs. Gehärtete Delete-Semantik
// bleibt unverändert.

use std::fs;
use std::path::{Path, PathBuf};

use std::os::fd::OwnedFd;

use crate::commands::compat_auth::is_managed_ge_name;
use crate::commands::compat_auth::read_compat_tool_internal_name;
use crate::commands::delete_usage::{
    find_apps_using_compat_tool_linux_with_hook, is_app_installed_in_libraries_linux_with_hook,
    read_all_shortcut_app_ids_linux_with_hook,
};
use crate::commands::errcode;
use crate::commands::fd::open_bound_root_fd;
use crate::commands::libraryfolders::read_library_folders_with_failures;
use crate::commands::path::{is_safe_path, sanitize_path};
use crate::commands::scope::LibraryUnavailableReason;
use crate::commands::steam_layout;

/// Alle 21 geschützten Steam-Paket-AppIDs (Valve-Protons, Runtimes,
/// Steamworks Common Redistributables), gespiegelt an `src/core/blocklist.ts`
/// in `tests/security/mirrored-constants.test.ts` (Auflage E-1).
pub(crate) const PROTECTED_STEAM_APP_IDS: &[u32] = &[
    228980, 1070560, 1161040, 1245040, 1391110, 1420170, 1493710, 1580130, 1628350, 1826330,
    1887720, 2180100, 2230260, 2348590, 2805730, 3086180, 3658110, 4183110, 4628710, 4628740,
    4690330,
];

/// Zielart einer Löschung. Der Wire-Name (`orphan`, `trash`, `compatTool`)
/// kommt aus dem serde-Rename; ein unbekannter Wert scheitert deshalb schon an
/// der Tauri-Deserialisierung (FR-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteTargetType {
    Orphan,
    Trash,
    CompatTool,
    ExtractLeftover,
    GamePrefix,
}

/// Löschfolge eines Ziels (FR-2). Der Wire-Name kommt aus dem serde-Rename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeleteAction {
    Trash,
    PermanentDelete,
}

/// Strukturierte Löschfolge (Erzeugungs-Heimat: delete_inspect).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteConsequence {
    pub path: String,
    pub action: DeleteAction,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affected_app_ids: Option<Vec<u32>>,
    /// INV-6: das tool ist steams globale standard-zuordnung (mapping `"0"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affects_global_default: Option<bool>,
    /// FR-8: die liste der betroffenen apps ist belegbar unvollständig, weil
    /// die tool-vdf nicht lesbar war. Immer serialisiert (auch `false`), damit
    /// die oberfläche „keine" nicht mit „unbekannt" verwechselt; `default`
    /// hält ältere payloads deserialisierbar.
    #[serde(default)]
    pub impact_unknown: bool,
}

/// Art eines Papierkorb- bzw. Orphan-Eintrags. Der Name ist der erste
/// Feldteil von `<kind>_<appId>_<timestamp>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrashEntryKind {
    Compatdata,
    Shadercache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ParsedTrashEntry<'a> {
    pub kind: TrashEntryKind,
    pub app_id: u32,
    pub app_id_str: &'a str,
    pub timestamp: u64,
}

/// Typisiertes Löschziel, das die Inspektion einmalig aus dem Pfad gewinnt und
/// die Pipeline ohne erneutes Parsen nutzt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeleteTargetSpec {
    Orphan { kind: TrashEntryKind, app_id: u32 },
    Trash,
    CompatTool,
    ExtractLeftover,
    GamePrefix { app_id: u32 },
}

impl DeleteTargetSpec {
    pub(crate) fn target_type(&self) -> DeleteTargetType {
        match self {
            Self::Orphan { .. } => DeleteTargetType::Orphan,
            Self::Trash => DeleteTargetType::Trash,
            Self::CompatTool => DeleteTargetType::CompatTool,
            Self::ExtractLeftover => DeleteTargetType::ExtractLeftover,
            Self::GamePrefix { .. } => DeleteTargetType::GamePrefix,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeletionInspection {
    pub target_path: String,
    pub canonical_path: String,
    pub target_type: DeleteTargetType,
    #[serde(skip_serializing)]
    pub(super) target: DeleteTargetSpec,
    pub dev: u64,
    pub ino: u64,
    pub consequences: Vec<DeleteConsequence>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeleteReadStage {
    ManifestBeforeOpen,
    ManifestAfterOpen,
    ManifestBeforeRead,
    ShortcutsBeforeOpen,
    ShortcutsAfterOpen,
    ShortcutsBeforeRead,
    ConfigBeforeOpen,
    ConfigAfterOpen,
    ConfigBeforeRead,
}

fn invalid_trash_entry(detail: impl std::fmt::Display) -> errcode::AppError {
    errcode::AppError::with_detail(errcode::INVALID_VALUE, detail)
}

/// Einzige Regel für `<kind>_<appId>_<timestamp>`: kanonische AppID und
/// kanonischer positiver Zeitstempel, alle Formfehler tragen `invalid-value`.
pub(super) fn parse_trash_entry_name(
    entry_name: &str,
) -> Result<ParsedTrashEntry<'_>, errcode::AppError> {
    if entry_name.is_empty()
        || entry_name == "."
        || entry_name == ".."
        || entry_name
            .bytes()
            .any(|byte| byte == b'/' || byte == b'\\' || byte.is_ascii_control())
    {
        return Err(invalid_trash_entry("invalid trash entry name"));
    }

    let mut fields = entry_name.split('_');
    let typ = fields
        .next()
        .ok_or_else(|| invalid_trash_entry("invalid trash entry format"))?;
    let app_id_str = fields
        .next()
        .ok_or_else(|| invalid_trash_entry("invalid trash entry format"))?;
    let timestamp_str = fields
        .next()
        .ok_or_else(|| invalid_trash_entry("invalid trash entry format"))?;
    if fields.next().is_some() {
        return Err(invalid_trash_entry("invalid trash entry format"));
    }

    let kind = match typ {
        "compatdata" => TrashEntryKind::Compatdata,
        "shadercache" => TrashEntryKind::Shadercache,
        _ => {
            return Err(invalid_trash_entry(format!(
                "unsupported trash entry prefix: {typ}"
            )))
        }
    };

    let app_id = crate::commands::scope::parse_app_id(app_id_str)
        .map_err(|_| invalid_trash_entry(format!("invalid appId in trash entry: {app_id_str}")))?;
    if app_id.to_string() != app_id_str {
        return Err(invalid_trash_entry(format!(
            "non-canonical appId in trash entry: {app_id_str}"
        )));
    }

    if !crate::commands::scope::is_ascii_digits(timestamp_str) {
        return Err(invalid_trash_entry(format!(
            "trash target has non-numeric timestamp: {timestamp_str}"
        )));
    }
    let timestamp = timestamp_str.parse::<u64>().map_err(|_| {
        invalid_trash_entry(format!(
            "trash target timestamp out of range: {timestamp_str}"
        ))
    })?;
    if timestamp == 0 || timestamp.to_string() != timestamp_str {
        return Err(invalid_trash_entry(format!(
            "invalid timestamp in trash entry: {timestamp_str}"
        )));
    }

    Ok(ParsedTrashEntry {
        kind,
        app_id,
        app_id_str,
        timestamp,
    })
}

pub(super) fn validate_trash_target(
    canon_str: &str,
    meta: &fs::Metadata,
) -> Result<(), errcode::AppError> {
    // A-04: die live-ablehnungen dieser funktion tragen ihren kanonischen code;
    // als rohtext erschienen sie in der oberfläche als "unbekannt".
    if meta.file_type().is_symlink() {
        return Err(errcode::AppError::new(errcode::SYMLINK_REJECTED));
    }
    if !meta.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }

    let suffix = crate::commands::scope::suffix_after_steamapps(canon_str)?;
    let name = suffix
        .strip_prefix(".protium-trash/")
        .ok_or_else(|| errcode::AppError::new(errcode::NOT_AN_ORPHAN))?;
    // Ein direkter Kindname ist Pfadgrenze, kein Namensformat: verschachtelte
    // oder leere Einträge bleiben `not-an-orphan`, bevor der Dateiname geparst wird.
    if name.is_empty() || name.contains('/') {
        return Err(errcode::AppError::new(errcode::NOT_AN_ORPHAN));
    }
    let parsed = parse_trash_entry_name(name)?;
    debug_assert!(parsed.timestamp > 0);
    Ok(())
}

/// Inspiziert ein Löschziel anhand der aktuellen Steam-Zustände (Manifeste, Shortcuts, Configs).
/// Fail-Closed: Wenn das Ziel kein Orphan ist (Spiel/Shortcut vorhanden) oder Sicherheitsregeln
/// verletzt sind, bricht die Inspektion mit einem Fehler ab.
pub(super) fn inspect_deletion_target(
    steam_root_str: &str,
    target_type: DeleteTargetType,
    target_path_str: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
) -> Result<DeletionInspection, errcode::AppError> {
    let mut no_hook = |_: DeleteReadStage, _: Option<&mut std::fs::File>| {};
    inspect_deletion_target_with_hook(
        steam_root_str,
        target_type,
        target_path_str,
        scope_ok,
        &mut no_hook,
    )
}

pub(super) fn inspect_deletion_target_with_hook<F>(
    steam_root_str: &str,
    target_type: DeleteTargetType,
    target_path_str: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
    hook: &mut F,
) -> Result<DeletionInspection, errcode::AppError>
where
    F: FnMut(DeleteReadStage, Option<&mut std::fs::File>),
{
    inspect_deletion_target_linux_with_hook(
        steam_root_str,
        target_type,
        target_path_str,
        scope_ok,
        hook,
    )
}

/// Gemeinsamer Zielkontext der drei Löscharten (r-10): Eingabe- und kanonischer
/// Pfad, das eine `symlink_metadata` und die daraus gelesene Identität.
struct DeleteTargetContext<'a> {
    target_path: &'a str,
    canonical: &'a Path,
    canon_str: &'a str,
    meta: &'a fs::Metadata,
    dev: u64,
    ino: u64,
}

impl DeleteTargetContext<'_> {
    /// Die `DeletionInspection` aller Arme hat dieselbe Form; nur Zieltyp,
    /// Aktion, Beschreibung und betroffene AppIDs unterscheiden sich.
    fn inspection(
        &self,
        target: DeleteTargetSpec,
        action: DeleteAction,
        description: String,
        affected_app_ids: Option<Vec<u32>>,
    ) -> DeletionInspection {
        DeletionInspection {
            target_path: self.target_path.to_string(),
            canonical_path: self.canon_str.to_string(),
            target_type: target.target_type(),
            target,
            dev: self.dev,
            ino: self.ino,
            consequences: vec![DeleteConsequence {
                path: self.canon_str.to_string(),
                action,
                description,
                affected_app_ids,
                affects_global_default: None,
                impact_unknown: false,
            }],
        }
    }
}

pub(super) fn read_verified_libraries(
    steam_root: &Path,
) -> Result<Vec<PathBuf>, errcode::AppError> {
    let (libraries, unavailable) = read_library_folders_with_failures(steam_root)?;
    // fail-closed: ein scope- oder lesefehler einer gelisteten library
    // könnte ein installiertes spiel oder ein ziel außerhalb der erwarteten
    // library-grenze verbergen (INV-2). nur belegte abwesenheit (`path-missing`)
    // wird still übersprungen.
    if let Some(entry) = unavailable
        .iter()
        .find(|entry| entry.reason != LibraryUnavailableReason::PathMissing)
    {
        return Err(errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            format!("library {} ({})", entry.path, entry.reason.as_str()),
        ));
    }
    Ok(libraries)
}

/// Löschziel „orphan" (compatdata/shadercache), r-10: fail-closed gegen
/// installierte Spiele, Shortcuts und gesperrte Libraries, danach die
/// Papierkorb- bzw. Dauerlöschfolge. Code und Fehlerreihenfolge unverändert.
fn parse_canonical_app_id(app_id_str: &str) -> Result<u32, errcode::AppError> {
    let app_id = crate::commands::scope::parse_app_id(app_id_str)?;
    if app_id.to_string() != app_id_str {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            format!("non-canonical appId: {app_id_str}"),
        ));
    }
    Ok(app_id)
}

fn inspect_orphan_target<F>(
    context: &DeleteTargetContext<'_>,
    steam_root: &Path,
    steam_root_fd: &OwnedFd,
    hook: &mut F,
) -> Result<DeletionInspection, errcode::AppError>
where
    F: FnMut(DeleteReadStage, Option<&mut std::fs::File>),
{
    if !context.meta.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let suffix = crate::commands::scope::suffix_after_steamapps(context.canon_str)?;
    let (typ, app_id_str) =
        crate::commands::scope::parse_compat_id(suffix.split_once('/').ok_or_else(|| {
            errcode::AppError::with_detail(errcode::INVALID_VALUE, "invalid suffix structure")
        })?)?;
    let app_id = parse_canonical_app_id(app_id_str)?;
    let kind = match typ {
        "compatdata" => TrashEntryKind::Compatdata,
        "shadercache" => TrashEntryKind::Shadercache,
        _ => {
            return Err(errcode::AppError::with_detail(
                errcode::UNSUPPORTED_TARGET,
                typ,
            ))
        }
    };

    let libraries = read_verified_libraries(steam_root)?;

    let lib_str = crate::commands::scope::library_of(context.canon_str)?;
    let lib_path = PathBuf::from(lib_str);
    if !libraries.iter().any(|l| l == &lib_path) {
        return Err(errcode::AppError::with_detail(
            errcode::LIBRARY_NOT_LISTED,
            lib_str,
        ));
    }

    if let Some(game_name) =
        is_app_installed_in_libraries_linux_with_hook(&libraries, app_id, hook)?
    {
        let display = if game_name.is_empty() {
            app_id.to_string()
        } else {
            game_name
        };
        return Err(errcode::AppError::with_detail(
            errcode::NOT_AN_ORPHAN,
            format!("game \"{display}\" ({app_id}) is currently installed"),
        ));
    }

    let shortcut_ids = read_all_shortcut_app_ids_linux_with_hook(steam_root_fd, hook)?;
    if shortcut_ids.contains(&app_id) {
        return Err(errcode::AppError::with_detail(
            errcode::NOT_AN_ORPHAN,
            format!("app {app_id} exists as a non-steam shortcut"),
        ));
    }

    let (action, desc) = match kind {
        TrashEntryKind::Compatdata => (
            DeleteAction::Trash,
            format!("move app {app_id} prefix to trash"),
        ),
        TrashEntryKind::Shadercache => (
            DeleteAction::PermanentDelete,
            format!("permanently delete app {app_id} shader cache"),
        ),
    };

    Ok(context.inspection(
        DeleteTargetSpec::Orphan { kind, app_id },
        action,
        desc,
        Some(vec![app_id]),
    ))
}

/// Löschziel „trash" (r-10, S-07): Namensprüfung des Papierkorb-Eintrags,
/// Abgleich gegen aktuell gelistete Libraries und dauerhafte Löschung.
fn inspect_trash_target(
    context: &DeleteTargetContext<'_>,
    steam_root: &Path,
) -> Result<DeletionInspection, errcode::AppError> {
    validate_trash_target(context.canon_str, context.meta)?;
    let libraries = read_verified_libraries(steam_root)?;
    let lib_str = crate::commands::scope::library_of(context.canon_str)?;
    if !libraries
        .iter()
        .any(|lib| context.canonical.parent() == Some(&steam_layout::trash_dir(lib)))
    {
        return Err(errcode::AppError::with_detail(
            errcode::LIBRARY_NOT_LISTED,
            lib_str,
        ));
    }
    let description = format!(
        "permanently delete trash entry {}",
        context
            .canonical
            .file_name()
            // FR-6: `validate_trash_target` garantiert einen nicht-leeren
            // Basename des Papierkorb-Eintrags, der zweig ist unerreichbar
            // (Audit 3.23 nicht reproduzierbar, keine Codeänderung).
            .unwrap_or_default()
            .to_string_lossy()
    );
    Ok(context.inspection(
        DeleteTargetSpec::Trash,
        DeleteAction::PermanentDelete,
        description,
        None,
    ))
}

/// Löschziel „compatTool" (r-10): nur verwaltete GE-Namen direkt in
/// `compatibilitytools.d`; die betroffenen AppIDs kommen aus `config.vdf`.
fn inspect_compat_tool_target<F>(
    context: &DeleteTargetContext<'_>,
    steam_root: &Path,
    steam_root_fd: &OwnedFd,
    hook: &mut F,
) -> Result<DeletionInspection, errcode::AppError>
where
    F: FnMut(DeleteReadStage, Option<&mut std::fs::File>),
{
    if !context.meta.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let tool_name = context
        .canonical
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            errcode::AppError::with_detail(errcode::INVALID_VALUE, "invalid tool folder name")
        })?;

    if !is_managed_ge_name(tool_name) {
        return Err(errcode::AppError::with_detail(
            errcode::NOT_A_MANAGED_TOOL,
            format!("got: {tool_name}"),
        ));
    }

    let expected_parent = steam_layout::compatibilitytools(steam_root);
    if context.canonical.parent() != Some(&expected_parent) {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            "compat tool must be directly inside compatibilitytools.d",
        ));
    }

    // config.vdf trägt den internen namen aus der tool-vdf; er kann vom
    // ordnernamen abweichen. eine fehlende vdf ist belegte abwesenheit: nur
    // der ordnername zählt. ein lesefehler ist keine abwesenheit (FR-8): der
    // ordnername zählt weiter, die app-liste wird aber als unbekannt
    // gemeldet, statt als leer zu gelten.
    let (internal_name, impact_unknown) =
        match read_compat_tool_internal_name(steam_root_fd, tool_name) {
            Ok(name) => (name, false),
            Err(_) => (None, true),
        };
    let mut names = vec![tool_name];
    names.extend(internal_name.as_deref());
    let (affected_apps, global_default) =
        find_apps_using_compat_tool_linux_with_hook(steam_root_fd, &names, hook)?;
    let affected_app_ids = if affected_apps.is_empty() {
        None
    } else {
        Some(affected_apps)
    };
    let mut inspection = context.inspection(
        DeleteTargetSpec::CompatTool,
        DeleteAction::PermanentDelete,
        format!("permanently delete GE-Proton tool {tool_name}"),
        affected_app_ids,
    );
    inspection.consequences[0].impact_unknown = impact_unknown;
    if global_default {
        inspection.consequences[0].affects_global_default = Some(true);
    }
    Ok(inspection)
}

fn parse_extract_leftover_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(steam_layout::EXTRACT_PREFIX)?;
    let (pid_str, suffix) = rest.split_once('-')?;
    if pid_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid = pid_str.parse::<u32>().ok().filter(|&p| p > 0)?;
    if suffix.is_empty()
        || !suffix
            .split('-')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return None;
    }
    Some(pid)
}

fn inspect_extract_leftover_target(
    context: &DeleteTargetContext<'_>,
    steam_root: &Path,
) -> Result<DeletionInspection, errcode::AppError> {
    if !context.meta.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let expected_parent = steam_layout::compatibilitytools(steam_root);
    if context.canonical.parent() != Some(&expected_parent) {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            "extract leftover must be directly inside compatibilitytools.d",
        ));
    }
    let name = context
        .canonical
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            errcode::AppError::with_detail(errcode::BLOCKED, "invalid leftover folder name")
        })?;
    let Some(pid) = parse_extract_leftover_pid(name) else {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED,
            format!("not an incomplete extraction leftover: {name}"),
        ));
    };
    if pid == std::process::id() && crate::commands::ge_install::has_active_ge_install() {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED,
            "extraction currently active in this process",
        ));
    }
    Ok(context.inspection(
        DeleteTargetSpec::ExtractLeftover,
        DeleteAction::PermanentDelete,
        format!("permanently delete incomplete extraction leftover {name}"),
        None,
    ))
}

/// Löschziel „gamePrefix" (F6 Prefix-Reset, Auflage E-3): eigener Inspektionspfad
/// unabhängig von der Orphan-Prüfung. Erlaubt ausschließlich reguläre
/// `compatdata/<appId>`-Ordner installierter Spiele (nicht in
/// `PROTECTED_STEAM_APP_IDS`), belegt via gebundenem `appmanifest_<appId>.acf`
/// in derselben gelisteten Library.
fn inspect_game_prefix_target(
    context: &DeleteTargetContext<'_>,
    steam_root: &Path,
) -> Result<DeletionInspection, errcode::AppError> {
    use std::os::fd::AsRawFd;

    if !context.meta.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let suffix = crate::commands::scope::suffix_after_steamapps(context.canon_str)?;
    let (typ, app_id_str) = suffix.split_once('/').ok_or_else(|| {
        errcode::AppError::with_detail(errcode::INVALID_VALUE, "invalid suffix structure")
    })?;
    if typ != "compatdata" {
        return Err(errcode::AppError::new(errcode::UNSUPPORTED_TARGET));
    }
    if app_id_str.contains('/') {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            "subpaths inside compatdata are not allowed",
        ));
    }
    let app_id = parse_canonical_app_id(app_id_str)?;
    if PROTECTED_STEAM_APP_IDS.contains(&app_id) {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED,
            format!("app {app_id} is a protected Steam package"),
        ));
    }

    let libraries = read_verified_libraries(steam_root)?;
    let lib_str = crate::commands::scope::library_of(context.canon_str)?;
    let lib_path = PathBuf::from(lib_str);
    if !libraries.iter().any(|l| l == &lib_path) {
        return Err(errcode::AppError::with_detail(
            errcode::LIBRARY_NOT_LISTED,
            lib_str,
        ));
    }

    let library_fd = open_bound_root_fd(&lib_path, &mut || {})?;
    let steamapps_fd = crate::commands::fd::open_steamapps_fd(library_fd.as_raw_fd()).map_err(
        |error| match error.raw_os_error() {
            Some(libc::ELOOP) => errcode::AppError::new(errcode::SYMLINK_REJECTED),
            Some(libc::ENOTDIR) => errcode::AppError::new(errcode::NOT_A_DIRECTORY),
            _ => errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("cannot open steamapps: {error}"),
            ),
        },
    )?;
    let installed = crate::commands::manifest::is_app_installed_in_steamapps_fd(
        steamapps_fd.as_raw_fd(),
        app_id,
        &mut |_| {},
    )
    .map_err(|error| {
        error
            .into_error()
            .remap_size_limit(format!("manifest appmanifest_{app_id}.acf"))
    })?;
    if !installed {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED,
            format!("app {app_id} is not installed in library"),
        ));
    }

    Ok(context.inspection(
        DeleteTargetSpec::GamePrefix { app_id },
        DeleteAction::Trash,
        format!("reset app {app_id} prefix (move to trash)"),
        Some(vec![app_id]),
    ))
}

fn inspect_deletion_target_linux_with_hook<F>(
    steam_root_str: &str,
    target_type: DeleteTargetType,
    target_path_str: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
    hook: &mut F,
) -> Result<DeletionInspection, errcode::AppError>
where
    F: FnMut(DeleteReadStage, Option<&mut std::fs::File>),
{
    sanitize_path(steam_root_str, "steam root")?;
    sanitize_path(target_path_str, "deletion target")?;

    let steam_root_input = Path::new(steam_root_str);
    if !scope_ok(steam_root_input) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }
    let steam_root = fs::canonicalize(steam_root_input).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("cannot canonicalize Steam root: {error}"),
        )
    })?;
    if !scope_ok(&steam_root) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }
    let steam_root_fd = open_bound_root_fd(&steam_root, &mut || {})?;

    let canonical = crate::commands::path::canonicalize_no_symlink(target_path_str)?;
    let canon_str = canonical.to_string_lossy();
    if !is_safe_path(&canon_str) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }

    // das target selbst muss im scope liegen, nicht nur der root: sonst wäre
    // eine library ausserhalb der erlaubten roots loeschbar (lexikalischer
    // suffix-anchor reicht nicht). die scope_ok-closure ist backend-seitig
    // gegen den environment-snapshot gebunden (kein webview-fs-grant).
    if !scope_ok(&canonical) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }

    let meta = fs::symlink_metadata(&canonical).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("cannot stat deletion target: {error}"),
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(errcode::AppError::new(errcode::SYMLINK_REJECTED));
    }

    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };

    let context = DeleteTargetContext {
        target_path: target_path_str,
        canonical: &canonical,
        canon_str: &canon_str,
        meta: &meta,
        dev,
        ino,
    };

    // Die Zieltypen teilen sich den Kopf (Scope, Identität, Zielart) und
    // unterscheiden sich in Prüfliste und Löschfolge; je ein eigener Arm (r-10).
    match target_type {
        DeleteTargetType::Orphan => {
            inspect_orphan_target(&context, &steam_root, &steam_root_fd, hook)
        }
        DeleteTargetType::Trash => inspect_trash_target(&context, &steam_root),
        DeleteTargetType::CompatTool => {
            inspect_compat_tool_target(&context, &steam_root, &steam_root_fd, hook)
        }
        DeleteTargetType::ExtractLeftover => inspect_extract_leftover_target(&context, &steam_root),
        DeleteTargetType::GamePrefix => inspect_game_prefix_target(&context, &steam_root),
    }
}

#[cfg(test)]
#[path = "delete_inspect_tests.rs"]
mod tests;
