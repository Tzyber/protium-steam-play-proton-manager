// Interne Delete-Operationen und Replay-Schutz (Paket 19 / S-06b / S-06c).
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::commands::delete_claim::{claim_delete_target, ClaimRestoreGuard};
#[cfg(target_os = "linux")]
use crate::commands::delete_claim::{
    remove_claimed_tree_linux, restore_or_write_uncertain, verify_claimed_tree_no_crossdev,
    ClaimedDeleteTarget,
};
use crate::commands::delete_inspect::inspect_deletion_target;
use crate::commands::delete_inspect::{DeleteConsequence, DeleteTargetType, DeletionInspection};
use crate::commands::errcode;
#[cfg(target_os = "linux")]
use crate::commands::fd::{component_name, DirEntryKind, FdIdentity};
use crate::commands::scope::{EnvironmentSnapshot, EnvironmentState};
use crate::commands::steam_layout::TRASH_DIR_NAME;

pub const DELETE_TOKEN_TTL_SECS: u64 = 300;

/// 3.2: der uhrfehler wird geführt, nicht verschluckt. Mit 0 als "jetzt" wäre
/// jedes frisch ausgegebene Token sofort abgelaufen.
fn now_ms() -> Result<u64, errcode::AppError> {
    crate::commands::path::unix_millis()
}

/// renameat2-flag: kein überschreiben des ziels (RENAME_NOREPLACE).
const RENAME_NOREPLACE_FLAG: u32 = 1;
pub const MAX_PENDING_DELETES: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareDeleteRequest {
    pub target_type: DeleteTargetType,
    pub path: String,
    pub steam_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDeleteInfo {
    pub token: String,
    pub expires_at: u64,
    pub target_type: DeleteTargetType,
    pub target_path: String,
    pub consequences: Vec<DeleteConsequence>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResult {
    /// Pfad der abgeschlossenen Mutation. Ein Fehlschlag ist ein `Err` des
    /// Commands, kein `false`-Flag: das Feld `success` war konstant `true`.
    pub deleted_path: String,
}

#[derive(Debug)]
pub struct PendingDelete {
    pub created_at: u64,
    pub expires_at: u64,
    pub target_type: DeleteTargetType,
    pub target_path: String,
    pub canonical_path: PathBuf,
    pub steam_root: PathBuf,
    pub dev: u64,
    pub ino: u64,
    // Der offene Descriptor hält das ursprünglich autorisierte Verzeichnis
    // auch bei Linux-Inode-Recycling eindeutig gebunden.
    pub target_handle: Option<fs::File>,
    // Der Parent-Descriptor bindet den Directory-Entry für die Mutation.
    pub parent_handle: Option<fs::File>,
    pub target_name: Option<OsString>,
    pub consequences: Vec<DeleteConsequence>,
}

#[derive(Default, Clone)]
pub struct PendingDeleteRegistry(pub Arc<Mutex<HashMap<String, PendingDelete>>>);

pub(super) fn generate_os_random_128() -> Result<String, errcode::AppError> {
    let mut bytes = [0u8; 16];
    // 3.2: ohne CSPRNG gibt es kein eindeutiges, nicht ratbares Token; der
    // ausfall ist ein nicht verfügbarer dienst, kein rohtext.
    getrandom::fill(&mut bytes).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            format!("cannot read OS CSPRNG: {error}"),
        )
    })?;
    Ok(crate::commands::fd::hex_lower(&bytes))
}

#[cfg(target_os = "linux")]
fn open_delete_target_handle(path: &Path) -> Result<fs::File, errcode::AppError> {
    // r-13: dieselbe no-follow-open-kette wie fd::open_absolute_dir statt eines
    // zweiten handgeschriebenen libc::open. Der fehlerfall bleibt unreadable.
    let fd = crate::commands::fd::open_absolute_dir(path)
        .map_err(|error| errcode::AppError::with_detail(errcode::UNREADABLE, error))?;
    let handle = fs::File::from(fd);
    if !handle
        .metadata()
        .map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("cannot stat bound delete target: {error}"),
            )
        })?
        .is_dir()
    {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    Ok(handle)
}
/// Öffnet oder erzeugt `<library>/steamapps/.protium-trash` entlang gebundener
/// Deskriptoren (N3): die Library wird identitätsgeprüft geöffnet, `steamapps`
/// und der Papierkorb folgen relativ dazu mit `O_NOFOLLOW`. Damit gibt es kein
/// Fenster, in dem ein ausgetauschter Parent den Papierkorb außerhalb der
/// autorisierten Library anlegen könnte; `hook` ist der Testhaken in genau
/// diesem Bindefenster.
#[cfg(target_os = "linux")]
fn open_trash_dir<F>(library: &Path, hook: &mut F) -> Result<fs::File, errcode::AppError>
where
    F: FnMut() + ?Sized,
{
    use std::os::fd::AsRawFd;

    let library_fd = crate::commands::fd::open_bound_root_fd(library, hook)?;
    let steamapps_fd =
        crate::commands::fd::open_steamapps_fd(library_fd.as_raw_fd()).map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("cannot open steamapps: {error}"),
            )
        })?;
    let trash_fd = crate::commands::fd::open_or_create_dir_at(
        steamapps_fd.as_raw_fd(),
        OsStr::new(TRASH_DIR_NAME),
    )
    .map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_write_io(&error),
            format!("cannot create trash dir: {error}"),
        )
    })?;
    Ok(fs::File::from(trash_fd))
}
/// Die drei Prüffenster des gebundenen Papierkorb-Opens für das Listing; der
/// Testhaken mutiert genau zwischen Klassifikation, Open und Pfadprüfung.
// WARUM das gemeinsame Präfix: die Namen bezeichnen die drei Zeitpunkte nach
// Klassifikation, Open und Pfadprüfung; die Spec führt sie so.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum TrashListingStage {
    AfterClassify,
    AfterTrashOpen,
    AfterCheck,
}

/// Gebundener Papierkorb für das Listing. `file` hält den Deskriptor offen,
/// damit `/proc/self/fd/<fd>` (`read_path`) bis nach dem Lesen und der
/// Nachprüfung auf genau dieses Verzeichnis zeigt; `reference_dir` ist der
/// geprüfte Wire-Pfad, den die Oberfläche anzeigt.
#[derive(Debug)]
pub(super) struct TrashListingHandle {
    file: Option<fs::File>,
    read_path: Option<PathBuf>,
    reference_dir: PathBuf,
}

impl TrashListingHandle {
    /// Lesepfad: `/proc/self/fd/<fd>`, nicht das `readlink`-Ergebnis. Ein Pfad
    /// wäre nach der Prüfung erneut umbiegbar.
    pub(super) fn entries_path(&self) -> Option<&Path> {
        self.read_path.as_deref()
    }

    pub(super) fn wire_dir(&self) -> &Path {
        &self.reference_dir
    }

    pub(super) fn present(&self) -> bool {
        self.file.is_some() && self.read_path.is_some()
    }

    /// Nachprüfung nach dem Lesen: der Deskriptor muss noch auf den
    /// Referenzpfad zeigen, sonst nennt `dir` einen anderen Ort als die
    /// gelesenen Einträge.
    #[cfg(target_os = "linux")]
    pub(super) fn recheck_after_read(&self) -> Result<(), errcode::AppError> {
        let Some(file) = self.file.as_ref() else {
            return Ok(());
        };
        // WARUM blankes unreadable: ein Pfad- oder Identitätswechsel nach dem
        // Lesen ist ein Bindungsfehler des Deskriptors, kein Policy-Verstoß am
        // Inhalt.
        let observed = crate::commands::fd::read_fd_path(file)
            .map_err(|_| errcode::AppError::new(errcode::UNREADABLE))?;
        if observed != self.reference_dir {
            return Err(errcode::AppError::new(errcode::UNREADABLE));
        }
        Ok(())
    }
}

/// Belegte Abwesenheit bleibt ein blankes `not-found`; jeder andere io-Fehler
/// trägt Code und Detail (n-01).
#[cfg(target_os = "linux")]
fn listing_io_error(error: std::io::Error) -> errcode::AppError {
    if error.kind() == std::io::ErrorKind::NotFound {
        errcode::AppError::new(errcode::NOT_FOUND)
    } else {
        errcode::AppError::with_detail(errcode::code_for_io(&error), error)
    }
}

/// Öffnet den Papierkorb für das Listing entlang derselben gebundenen Kette wie
/// der Löschpfad, legt ihn aber nicht an: ein fehlender Papierkorb ist
/// `present:false`, kein Fehler.
pub(super) fn open_trash_dir_for_listing(
    library: &Path,
) -> Result<TrashListingHandle, errcode::AppError> {
    open_trash_dir_for_listing_with_hook(library, &mut |_| {})
}

#[cfg(target_os = "linux")]
pub(super) fn open_trash_dir_for_listing_with_hook(
    library: &Path,
    hook: &mut dyn FnMut(TrashListingStage),
) -> Result<TrashListingHandle, errcode::AppError> {
    use std::os::fd::AsRawFd;

    let metadata = fs::symlink_metadata(library).map_err(listing_io_error)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let reference_dir = fs::canonicalize(library)
        .map_err(|error| errcode::AppError::with_detail(errcode::code_for_io(&error), error))?
        .join("steamapps")
        .join(TRASH_DIR_NAME);

    let library_fd = crate::commands::fd::open_bound_root_fd(library, &mut || {})?;
    let steamapps_fd = crate::commands::fd::open_steamapps_fd(library_fd.as_raw_fd()).map_err(
        |error| match error.raw_os_error() {
            // Nur der Listing-Pfad unterscheidet hier: der Löschpfad legt an
            // und meldet beides als io-Fehler.
            Some(libc::ENOTDIR) => errcode::AppError::new(errcode::NOT_A_DIRECTORY),
            Some(libc::ENOENT) => errcode::AppError::new(errcode::NOT_FOUND),
            _ => errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("cannot open steamapps: {error}"),
            ),
        },
    )?;
    let trash = match crate::commands::fd::entry_snapshot_at(
        steamapps_fd.as_raw_fd(),
        OsStr::new(TRASH_DIR_NAME),
    ) {
        Ok(trash) => trash,
        // Das Listing legt den Papierkorb nicht an.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(TrashListingHandle {
                file: None,
                read_path: None,
                reference_dir,
            })
        }
        Err(error) => {
            return Err(errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                error,
            ))
        }
    };
    match trash.kind {
        DirEntryKind::Symlink => return Err(errcode::AppError::new(errcode::SYMLINK_REJECTED)),
        DirEntryKind::Other => return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY)),
        DirEntryKind::Directory => {}
    }
    hook(TrashListingStage::AfterClassify);

    let trash_fd =
        crate::commands::fd::open_dir_at(steamapps_fd.as_raw_fd(), OsStr::new(TRASH_DIR_NAME))
            .map_err(|error| match error.raw_os_error() {
                Some(libc::ENOTDIR) => errcode::AppError::new(errcode::NOT_A_DIRECTORY),
                _ => errcode::AppError::with_detail(
                    errcode::code_for_io(&error),
                    format!("cannot open trash dir: {error}"),
                ),
            })?;
    // Ab hier ist der Deskriptor offen: jeder weitere Fehler ist ein
    // Bindungsfehler und wird auf blankes `unreadable` normalisiert. WARUM: ein
    // Pfad- oder Identitätswechsel ist kein Policy-Verstoß am Inhalt.
    let opened = crate::commands::fd::fd_identity(trash_fd.as_raw_fd())
        .map_err(|_| errcode::AppError::new(errcode::UNREADABLE))?;
    if opened != trash.identity {
        return Err(errcode::AppError::new(errcode::UNREADABLE));
    }
    hook(TrashListingStage::AfterTrashOpen);
    let observed = crate::commands::fd::read_fd_path(&trash_fd)
        .map_err(|_| errcode::AppError::new(errcode::UNREADABLE))?;
    if observed != reference_dir {
        return Err(errcode::AppError::new(errcode::UNREADABLE));
    }
    hook(TrashListingStage::AfterCheck);

    let read_path = Path::new("/proc/self/fd").join(trash_fd.as_raw_fd().to_string());
    Ok(TrashListingHandle {
        file: Some(fs::File::from(trash_fd)),
        read_path: Some(read_path),
        reference_dir,
    })
}
#[cfg(target_os = "linux")]
pub(super) fn delete_handle_identity(handle: &fs::File) -> Result<FdIdentity, errcode::AppError> {
    let metadata = handle.metadata().map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("cannot stat bound delete target: {error}"),
        )
    })?;
    if !metadata.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    Ok(FdIdentity::of(&metadata))
}

#[cfg(target_os = "linux")]
pub(super) fn open_delete_child_handle(
    parent: &fs::File,
    name: &OsStr,
) -> Result<fs::File, errcode::AppError> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    // ein NUL ist in einem POSIX-namen unmöglich; der name kann dann keinen ort
    // bezeichnen. blocked-location statt invalid-value, weil letzteres einen
    // syntaktisch falschen eingabewert meint, nicht einen defekten bindungsnamen.
    let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| {
        errcode::AppError::with_detail(errcode::BLOCKED_LOCATION, "delete target name contains NUL")
    })?;
    let raw = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if raw < 0 {
        return Err(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            std::io::Error::last_os_error(),
        ));
    }
    let handle = fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
    let _ = delete_handle_identity(&handle)?;
    Ok(handle)
}

#[cfg(test)]
thread_local! {
    static RENAME_PROBE: std::cell::RefCell<Option<i32>> = const { std::cell::RefCell::new(None) };
    static TRASH_DEV_PROBE: std::cell::RefCell<Option<TrashDevProbeValues>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct RenameProbeGuard;

#[cfg(test)]
impl Drop for RenameProbeGuard {
    fn drop(&mut self) {
        RENAME_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_rename_probe(errno: i32) -> RenameProbeGuard {
    RENAME_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(errno);
    });
    RenameProbeGuard
}

/// Testhaken mit getrennten `st_dev`-Werten für Papierkorb und `steamapps`:
/// nur so kann ein Pin belegen, gegen welche Wurzel der Vorabcheck vergleicht.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct TrashDevProbeValues {
    pub trash: u64,
    pub steamapps: u64,
}

#[cfg(test)]
pub(super) struct TrashDevProbeGuard;

#[cfg(test)]
impl Drop for TrashDevProbeGuard {
    fn drop(&mut self) {
        TRASH_DEV_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_trash_dev_probe(values: TrashDevProbeValues) -> TrashDevProbeGuard {
    TRASH_DEV_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(values);
    });
    TrashDevProbeGuard
}

/// Produktion vergleicht den gemessenen `st_dev`; einen zweiten Parameter gibt
/// es nur im Test, damit der Produktionspfad keine ungenutzte Wurzel trägt.
#[cfg(all(not(test), target_os = "linux"))]
fn probed_dev(actual: u64) -> u64 {
    actual
}

/// Welche Wurzel den Vergleichs-`st_dev` des Papierkorbs liefert; nur der Pin
/// braucht die Unterscheidung, weil er den Probe-Wert je Wurzel setzt.
#[cfg(all(test, target_os = "linux"))]
#[derive(Clone, Copy)]
enum TrashDevRoot {
    Trash,
    Steamapps,
}

#[cfg(all(test, target_os = "linux"))]
fn probed_dev(actual: u64, root: TrashDevRoot) -> u64 {
    match TRASH_DEV_PROBE.with(|slot| *slot.borrow()) {
        Some(probe) => match root {
            TrashDevRoot::Trash => probe.trash,
            TrashDevRoot::Steamapps => probe.steamapps,
        },
        None => actual,
    }
}

/// `st_dev` von `steamapps`: die Ersatzwurzel des Papierkorbs, solange dort
/// kein Verzeichnis liegt.
#[cfg(target_os = "linux")]
fn steamapps_dev(steamapps_fd: std::os::fd::RawFd) -> Result<u64, errcode::AppError> {
    let identity = crate::commands::fd::fd_identity(steamapps_fd).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("cannot stat steamapps: {error}"),
        )
    })?;
    Ok(identity.dev)
}

/// Liest die Device-ID des Papierkorb-Ziels ohne Anlegen von `.protium-trash`:
/// existiert `.protium-trash` bereits, zählt sein `st_dev`, sonst das von `steamapps`.
#[cfg(target_os = "linux")]
fn trash_destination_dev(library: &Path) -> Result<u64, errcode::AppError> {
    use std::os::fd::AsRawFd;

    let library_fd = crate::commands::fd::open_bound_root_fd(library, &mut || {})?;
    let steamapps_fd =
        crate::commands::fd::open_steamapps_fd(library_fd.as_raw_fd()).map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("cannot open steamapps: {error}"),
            )
        })?;
    // Nur der Testhaken unterscheidet die Wurzeln; verglichen wird sonst immer
    // gegen `steamapps`, weil dort der Papierkorb ohne eigenes Verzeichnis liegt.
    #[cfg(test)]
    let mut root = TrashDevRoot::Steamapps;
    let dev = match crate::commands::fd::entry_snapshot_at(
        steamapps_fd.as_raw_fd(),
        OsStr::new(TRASH_DIR_NAME),
    ) {
        Ok(trash) => match trash.kind {
            DirEntryKind::Directory => {
                #[cfg(test)]
                {
                    root = TrashDevRoot::Trash;
                }
                trash.identity.dev
            }
            DirEntryKind::Symlink => return Err(errcode::AppError::new(errcode::SYMLINK_REJECTED)),
            // Blockierende Nicht-Verzeichnisse an `.protium-trash` fängt später der
            // execute-Pfad (ClaimRestoreGuard) ab; für den st_dev-Vergleich zählt dann `steamapps`.
            DirEntryKind::Other => steamapps_dev(steamapps_fd.as_raw_fd())?,
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            steamapps_dev(steamapps_fd.as_raw_fd())?
        }
        Err(error) => {
            return Err(errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("cannot stat trash dir: {error}"),
            ));
        }
    };
    #[cfg(test)]
    let dev = probed_dev(dev, root);
    #[cfg(not(test))]
    let dev = probed_dev(dev);
    Ok(dev)
}

#[cfg(target_os = "linux")]
pub(super) fn renameat2_no_replace(
    source_dir: &fs::File,
    source_name: &OsStr,
    target_dir: &fs::File,
    target_name: &OsStr,
) -> Result<(), std::io::Error> {
    use std::os::fd::AsRawFd;

    let source_name = component_name(source_name)?;
    let target_name = component_name(target_name)?;
    #[cfg(test)]
    if let Some(errno) = RENAME_PROBE.with(|slot| *slot.borrow()) {
        return Err(std::io::Error::from_raw_os_error(errno));
    }
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            source_dir.as_raw_fd(),
            source_name.as_ptr(),
            target_dir.as_raw_fd(),
            target_name.as_ptr(),
            RENAME_NOREPLACE_FLAG,
        )
    };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
/// Der gebundene Parent-Deskriptor einer vorbereiteten Löschung; fehlt er,
/// ist der `PendingDelete`-Zustand defekt. Eine Form für alle sechs
/// Mutationsstellen statt vier kodierter und zwei roher Kopien desselben
/// Textes (sonst erscheint derselbe Defekt in der Oberfläche einmal als
/// „unbekannt" und einmal als „unlesbar").
pub(super) fn bound_parent(pending: &PendingDelete) -> Result<&fs::File, errcode::AppError> {
    pending.parent_handle.as_ref().ok_or_else(|| {
        errcode::AppError::with_detail(
            errcode::UNREADABLE,
            "pending delete has no bound parent directory",
        )
    })
}

/// Bindet den angeforderten Steam-Root an den aktuellen Snapshot (F1): ein
/// autorisierter Nachbarpfad (etwa eine externe Library) darf nicht als Root
/// für die Lösch-Inspektion dienen, sonst liest die Inspektion `userdata`
/// unter einem fremden Verzeichnis und hält echte Einträge für verwaist.
fn ensure_current_steam_root(
    steam_root: &str,
    snapshot: &EnvironmentSnapshot,
) -> Result<(), errcode::AppError> {
    // FR-3: dieselbe Bindung wie im Write-Gate; nur der io-Code bleibt hier die
    // io-Regel. Nur ein belegtes NotFound heißt "root weg", ENOTDIR oder
    // EACCES sind lesefehler des angeforderten pfads.
    crate::commands::write_gate::bind_steam_root(steam_root, &snapshot.steam_root, |error| {
        errcode::AppError::with_detail(errcode::code_for_io(&error), format!("steam root: {error}"))
    })?;
    Ok(())
}

pub(super) fn prepare_delete_inner(
    registry: &PendingDeleteRegistry,
    request: &PrepareDeleteRequest,
    snapshot: &EnvironmentSnapshot,
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
) -> Result<PendingDeleteInfo, errcode::AppError> {
    // FR-4: für `trash` wird der Check gar nicht aufgerufen, damit ein nicht
    // prüfbarer Steam-Status den Papierkorb nicht blockiert (Audit 5.5).
    if request.target_type != DeleteTargetType::Trash && is_steam_running_fn()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }
    ensure_current_steam_root(&request.steam_root, snapshot)?;

    let scope_ok = |path: &Path| snapshot.authorizes(path);
    let inspection = inspect_deletion_target(
        &request.steam_root,
        request.target_type,
        &request.path,
        &scope_ok,
    )?;
    prepare_delete_with_inspection(registry, request, inspection)
}

fn prepare_delete_with_inspection(
    registry: &PendingDeleteRegistry,
    request: &PrepareDeleteRequest,
    inspection: DeletionInspection,
) -> Result<PendingDeleteInfo, errcode::AppError> {
    let canonical_path = PathBuf::from(&inspection.canonical_path);
    let target_name = canonical_path
        .file_name()
        .ok_or_else(|| {
            errcode::AppError::with_detail(
                errcode::UNREADABLE,
                "delete target has no directory name",
            )
        })?
        .to_os_string();
    let parent_path = canonical_path.parent().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNREADABLE, "delete target has no parent directory")
    })?;
    let parent_handle = open_delete_target_handle(parent_path)?;
    let target_handle = open_delete_child_handle(&parent_handle, &target_name)?;
    #[cfg(target_os = "linux")]
    if delete_handle_identity(&target_handle)?
        != (FdIdentity {
            dev: inspection.dev,
            ino: inspection.ino,
        })
    {
        return Err(errcode::AppError::new(errcode::TARGET_CHANGED));
    }

    // Vor Claim und Tree-Walk: liegt compatdata/<id> auf einem eigenen Mount
    // oder Subvolume (EXDEV), muss der Nutzer das vor Bestätigung erfahren.
    #[cfg(target_os = "linux")]
    {
        let trash_bound = matches!(
            request.target_type,
            DeleteTargetType::GamePrefix | DeleteTargetType::Orphan
        ) && inspection
            .consequences
            .iter()
            .any(|c| c.action == crate::commands::delete_inspect::DeleteAction::Trash);
        if trash_bound {
            let lib_str = crate::commands::scope::library_of(&inspection.canonical_path)?;
            let dest_dev = trash_destination_dev(Path::new(lib_str))?;
            // WARUM rohes st_dev und bewusst fail-closed: auf btrfs haben
            // subvolumes eigene st_dev, obwohl ein rename zwischen ihnen
            // gelingen kann. Ein prefix auf einem eigenen subvolume wird damit
            // als cross-device abgelehnt — die sichere Richtung, weil die
            // Ablehnung vor der Bestätigung liegt und nicht nach der Mutation.
            if inspection.dev != dest_dev {
                return Err(errcode::AppError::with_detail(
                    errcode::CROSS_DEVICE,
                    "this prefix lives on a different filesystem than the library's trash",
                ));
            }
        }
    }

    let token = generate_os_random_128()?;

    let now_ms = now_ms()?;
    let expires_at = now_ms + DELETE_TOKEN_TTL_SECS * 1000;

    let pending = PendingDelete {
        created_at: now_ms,
        expires_at,
        target_type: request.target_type,
        target_path: request.path.clone(),
        canonical_path,
        steam_root: PathBuf::from(&request.steam_root),
        dev: inspection.dev,
        ino: inspection.ino,
        target_handle: Some(target_handle),
        parent_handle: Some(parent_handle),
        target_name: Some(target_name),
        consequences: inspection.consequences.clone(),
    };

    let mut map = registry.0.lock().map_err(|error| {
        errcode::AppError::with_detail(errcode::UNAVAILABLE, format!("mutex lock error: {error}"))
    })?;

    map.retain(|_, v| v.expires_at > now_ms);

    if map.len() >= MAX_PENDING_DELETES {
        let oldest_token = map
            .iter()
            .min_by(|(token_a, a), (token_b, b)| {
                a.created_at
                    .cmp(&b.created_at)
                    .then_with(|| token_a.cmp(token_b))
            })
            .map(|(token, _)| token.clone())
            .ok_or_else(|| {
                errcode::AppError::with_detail(
                    errcode::UNAVAILABLE,
                    "pending deletion registry is unexpectedly empty",
                )
            })?;
        map.remove(&oldest_token);
    }

    map.insert(token.clone(), pending);

    Ok(PendingDeleteInfo {
        token,
        expires_at,
        target_type: request.target_type,
        target_path: request.path.clone(),
        consequences: inspection.consequences,
    })
}

#[cfg(all(test, target_os = "linux"))]
fn prepare_delete_inner_with_hook<F>(
    registry: &PendingDeleteRegistry,
    request: &PrepareDeleteRequest,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
    hook: &mut F,
) -> Result<PendingDeleteInfo, errcode::AppError>
where
    F: FnMut(crate::commands::delete_inspect::DeleteReadStage, Option<&mut std::fs::File>),
{
    // FR-4: gleiche lazy Papierkorb-Ausnahme wie in `prepare_delete_inner`.
    if request.target_type != DeleteTargetType::Trash && is_steam_running_fn()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }

    let inspection = crate::commands::delete_inspect::inspect_deletion_target_with_test_hook(
        &request.steam_root,
        request.target_type,
        &request.path,
        scope_ok,
        hook,
    )?;
    prepare_delete_with_inspection(registry, request, inspection)
}

#[cfg(target_os = "linux")]
pub(crate) fn execute_delete_pipeline(
    registry: &PendingDeleteRegistry,
    token: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
) -> Result<DeleteResult, errcode::AppError> {
    execute_delete_pipeline_inner(
        registry,
        token,
        scope_ok,
        is_steam_running_fn,
        || {},
        || {},
        &mut |claimed, parent| remove_claimed_tree_linux(claimed, parent),
    )
}
#[cfg(target_os = "linux")]
fn execute_delete_pipeline_inner(
    registry: &PendingDeleteRegistry,
    token: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
    before_claim_fn: impl FnOnce(),
    after_claim_fn: impl FnOnce(),
    remove_tree_fn: &mut dyn FnMut(&ClaimedDeleteTarget, &fs::File) -> std::io::Result<()>,
) -> Result<DeleteResult, errcode::AppError> {
    let pending = {
        let mut map = registry.0.lock().map_err(|error| {
            errcode::AppError::with_detail(
                errcode::UNAVAILABLE,
                format!("mutex lock error: {error}"),
            )
        })?;
        // 5.8: ein unbekanntes oder verdrängtes Token ist eine Blockade, kein
        // syntaktisch falsches ID-format (invalid-id bleibt dort).
        map.remove(token)
            .ok_or_else(|| errcode::AppError::new(errcode::TOKEN_UNKNOWN))?
    };

    let now_ms = now_ms()?;
    if now_ms > pending.expires_at {
        return Err(errcode::AppError::new(errcode::TOKEN_EXPIRED));
    }

    // FR-4: `trash` bleibt von beiden Checks ausgenommen; ein nicht prüfbarer
    // Steam-Status darf den Papierkorb nicht blockieren.
    if pending.target_type != DeleteTargetType::Trash && is_steam_running_fn()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }

    // Die beiden Invarianten hängen nur am pending, nicht am Claim: sie VOR
    // dem Claim ziehen, damit zwischen claim_delete_target und der
    // Guard-Armierung kein fallibler Schritt den Claim stranden lassen kann.
    let claim_parent = bound_parent(&pending)?;
    let original_name = pending.target_name.as_deref().ok_or_else(|| {
        errcode::AppError::with_detail(
            errcode::UNREADABLE,
            "pending delete has no bound target name",
        )
    })?;

    // Letzte Zustandsprüfung unmittelbar vor dem Claim: zwischen Token-Ausgabe
    // und hier kann sich alles geändert haben. Die Inspection (VDF-Parsing)
    // kann dauern; in diesem Fenster darf sich weder Steam noch das Ziel
    // ändern, deshalb liegt der Steam-Check zwischen zwei Inspektionen
    // (steam_start_zwischen_den_checks_...,
    // live_aenderung_zwischen_checks_...).
    inspect_pending_target(&pending, scope_ok)?;
    if pending.target_type != DeleteTargetType::Trash && is_steam_running_fn()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }
    inspect_pending_target(&pending, scope_ok)?;
    before_claim_fn();
    let claimed = claim_delete_target(&pending)?;
    let mut restore = ClaimRestoreGuard {
        parent: claim_parent,
        claim_name: &claimed.name,
        original_name,
        armed: true,
    };
    // Der Claim-Name ist im Verzeichnis sichtbar. Zwischen Claim und Mutation
    // wird er deshalb ein zweites Mal geöffnet und gegen den gehaltenen Handle
    // geprüft: ein gleichnamiger Ersatz darf nicht gelöscht werden.
    after_claim_fn();
    #[cfg(target_os = "linux")]
    {
        let current = open_delete_child_handle(claim_parent, &claimed.name)
            .map_err(|error| restore_or_write_uncertain(&mut restore, error))?;
        let current_identity = delete_handle_identity(&current)
            .map_err(|error| restore_or_write_uncertain(&mut restore, error))?;
        let claimed_identity = delete_handle_identity(&claimed.handle)
            .map_err(|error| restore_or_write_uncertain(&mut restore, error))?;
        if current_identity != claimed_identity {
            return Err(if restore.restore() {
                errcode::AppError::with_detail(
                    errcode::TARGET_CHANGED,
                    "claim handle mismatch; claim restored to its original name",
                )
            } else {
                errcode::AppError::with_detail(
                    errcode::WRITE_UNCERTAIN,
                    "claim handle mismatch; claim restore failed or not durable",
                )
            });
        }
    }
    let deleted_path = pending.target_path.clone();

    apply_delete_mutation(&pending, &claimed, now_ms, &mut restore, remove_tree_fn)?;

    // Ab hier ist die Mutation abgeschlossen; der Claim-Name ist weg.
    restore.disarm();

    Ok(DeleteResult { deleted_path })
}

fn inspect_pending_target(
    pending: &PendingDelete,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
) -> Result<(), errcode::AppError> {
    let target_handle = pending.target_handle.as_ref().ok_or_else(|| {
        errcode::AppError::with_detail(
            errcode::UNREADABLE,
            "pending delete has no bound target identity",
        )
    })?;
    // ein nicht-UTF8-root kann die VDF-/pfad-inspektion nicht ausdrücken; das
    // ist ein bindungszustand, den nur ein neues prepare heilt.
    let steam_root = pending.steam_root.to_str().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNREADABLE, "steam root is not valid UTF-8")
    })?;
    let inspection = crate::commands::delete_inspect::inspect_deletion_target(
        steam_root,
        pending.target_type,
        &pending.target_path,
        scope_ok,
    )?;
    let canonical = pending.canonical_path.to_string_lossy();
    #[cfg(target_os = "linux")]
    if delete_handle_identity(target_handle)?
        != (FdIdentity {
            dev: inspection.dev,
            ino: inspection.ino,
        })
    {
        return Err(errcode::AppError::with_detail(
            errcode::TARGET_CHANGED,
            "bound handle mismatch",
        ));
    }
    if inspection.dev != pending.dev || inspection.ino != pending.ino {
        return Err(errcode::AppError::with_detail(
            errcode::TARGET_CHANGED,
            "dev/ino mismatch",
        ));
    }
    if inspection.target_type != pending.target_type
        || inspection.target_path != pending.target_path
        || inspection.canonical_path != canonical
        || inspection.consequences != pending.consequences
    {
        return Err(errcode::AppError::new(errcode::TARGET_CHANGED));
    }
    Ok(())
}

/// r-08: den gebundenen parent eines entfernten ziels durabel machen. ein
/// sync-fehler nach der bereits ausgeführten mutation meldet
/// `write-may-have-applied` statt "nichts passiert"; das label unterscheidet
/// den aufrufenden lösch-zweig im log.
#[cfg(target_os = "linux")]
fn sync_deleted_parent(parent: &fs::File, label: &str) -> Result<(), errcode::AppError> {
    use std::os::fd::AsRawFd;
    crate::commands::fd::sync_dir_fd(parent.as_raw_fd()).map_err(|error| {
        errcode::AppError::with_detail(errcode::WRITE_UNCERTAIN, format!("{label}: {error}"))
    })
}

/// Kapselt das fd-gebundene Löschen der drei Löschzweige (Audit 5.1, S-05).
/// Vor der ersten Mutation prüft `precheck_fn` auf identisches Dateisystem
/// (`st_dev`); schlägt das fehl, rollt `ClaimRestoreGuard` zurück. Ein Fehlschlag
/// nach begonnener Mutation, auch `NotFound`, ist keine unlesbare Abwesenheit:
/// das Kind kann mitten im Abbau verschwunden sein oder eine zweite Instanz hat
/// den Claim zurückbenannt. Der Claim bleibt deshalb liegen (Rest, typweit
/// sichtbar), zurückgemeldet wird `write-may-have-applied` mit dem
/// ursprünglichen Fehler.
#[cfg(target_os = "linux")]
fn remove_claimed_dir(
    claimed: &ClaimedDeleteTarget,
    parent: &fs::File,
    restore: &mut ClaimRestoreGuard<'_>,
    label: &str,
    precheck_fn: &mut dyn FnMut(&fs::File) -> Result<(), errcode::AppError>,
    remove_tree_fn: &mut dyn FnMut(&ClaimedDeleteTarget, &fs::File) -> std::io::Result<()>,
) -> Result<(), errcode::AppError> {
    precheck_fn(&claimed.handle).map_err(|error| restore_or_write_uncertain(restore, error))?;
    let sync_label = format!("{label} remove parent sync");
    match remove_tree_fn(claimed, parent) {
        Ok(()) => {
            restore.disarm();
            // r-08: nach dem löschen den parent synchronisieren, sonst kann das
            // verzeichnis nach absturz driftig sichtbar bleiben; ein sync-fehler
            // meldet die möglich angewandte mutation statt "nichts passiert".
            sync_deleted_parent(parent, &sync_label)
        }
        Err(error) => {
            restore.disarm();
            let _ = sync_deleted_parent(parent, &sync_label);
            Err(errcode::AppError::with_detail(
                errcode::WRITE_UNCERTAIN,
                format!("claim may be gone or partial: {label}: {error}"),
            ))
        }
    }
}

/// Führt die eigentliche Mutation des geclaimten Ziels aus (r-10). Genau die
/// drei Zieltypen der Pipeline, derselbe Papierkorb-Move samt
/// Verzeichnis-fsync und dieselben Fehler wie zuvor; nur zusammenhängend
/// verschoben.
///
/// Rückweg-Vertrag (Audit 5.1): jeder Fehlschlag VOR dem destruktiven Aufruf
/// benennt das Ziel über `restore` auf seinen Originalnamen zurück; scheitert
/// der Rückweg, wird der Fehler zur Unsicherheitsaussage. Nach begonnener
/// Mutation gibt es keinen Rückweg mehr: der Claim bleibt liegen, damit der
/// Rest sichtbar bleibt und ein zweiter Lauf ihn nicht als intaktes Ziel
/// behandelt. Ein `NotFound` beim Remove ist in diesem Sinn kein Erfolg.
#[cfg(target_os = "linux")]
fn apply_delete_mutation(
    pending: &PendingDelete,
    claimed: &ClaimedDeleteTarget,
    now_ms: u64,
    restore: &mut ClaimRestoreGuard<'_>,
    remove_tree_fn: &mut dyn FnMut(&ClaimedDeleteTarget, &fs::File) -> std::io::Result<()>,
) -> Result<(), errcode::AppError> {
    apply_delete_mutation_with_precheck(
        pending,
        claimed,
        now_ms,
        restore,
        &mut verify_claimed_tree_no_crossdev,
        remove_tree_fn,
    )
}

/// Reversibler Papierkorb-Move für geclaimte `compatdata`-Verzeichnisse (geteilter
/// Helfer für `Orphan("compatdata")` und `GamePrefix` gemäß Auflage E-2).
#[cfg(target_os = "linux")]
fn move_claimed_compatdata_to_trash(
    pending: &PendingDelete,
    claimed: &ClaimedDeleteTarget,
    canon_str: &str,
    app_id_str: &str,
    now_ms: u64,
    restore: &mut ClaimRestoreGuard<'_>,
    precheck_fn: &mut dyn FnMut(&fs::File) -> Result<(), errcode::AppError>,
) -> Result<(), errcode::AppError> {
    if let Err(error) = precheck_fn(&claimed.handle) {
        let mapped = if error.has_code(errcode::SIZE_LIMIT) {
            errcode::AppError {
                code: errcode::TOO_LARGE_FOR_TRASH,
                detail: error.detail,
            }
        } else {
            error
        };
        return Err(restore_or_write_uncertain(restore, mapped));
    }
    let lib_str = crate::commands::scope::library_of(canon_str)
        .map_err(|error| restore_or_write_uncertain(restore, error))?;
    let trash_parent = open_trash_dir(Path::new(lib_str), &mut || {})
        .map_err(|error| restore_or_write_uncertain(restore, error))?;
    let trash_name = format!("compatdata_{app_id_str}_{now_ms}");
    let source_parent =
        bound_parent(pending).map_err(|error| restore_or_write_uncertain(restore, error))?;
    renameat2_no_replace(
        source_parent,
        &claimed.name,
        &trash_parent,
        OsStr::new(&trash_name),
    )
    .map_err(|error| {
        restore_or_write_uncertain(
            restore,
            errcode::AppError::with_detail(
                errcode::code_for_rename_io(&error),
                format!("cannot move to trash: {error}"),
            ),
        )
    })?;
    // Nach dem erfolgreichen Verschieben existiert der Claim-Name nicht mehr;
    // ein Rückweg könnte nur noch einen fremden Papierkorb-Eintrag treffen.
    restore.disarm();
    // r-08: ohne verzeichnis-fsync kann der papierkorb-eintrag nach absturz
    // driftig sichtbar sein; erst das ziel, dann die quelle. ein sync-fehler
    // meldet die möglich angewandte mutation statt "nichts passiert".
    use std::os::fd::AsRawFd;
    crate::commands::fd::sync_dir_fd(trash_parent.as_raw_fd()).map_err(|e| {
        errcode::AppError::with_detail(
            errcode::WRITE_UNCERTAIN,
            format!("trash move target sync: {e}"),
        )
    })?;
    crate::commands::fd::sync_dir_fd(source_parent.as_raw_fd()).map_err(|e| {
        errcode::AppError::with_detail(
            errcode::WRITE_UNCERTAIN,
            format!("trash move source sync: {e}"),
        )
    })?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn apply_delete_mutation_with_precheck(
    pending: &PendingDelete,
    claimed: &ClaimedDeleteTarget,
    now_ms: u64,
    restore: &mut ClaimRestoreGuard<'_>,
    precheck_fn: &mut dyn FnMut(&fs::File) -> Result<(), errcode::AppError>,
    remove_tree_fn: &mut dyn FnMut(&ClaimedDeleteTarget, &fs::File) -> std::io::Result<()>,
) -> Result<(), errcode::AppError> {
    match pending.target_type {
        DeleteTargetType::Orphan => {
            let canon_str = pending.canonical_path.to_string_lossy();
            let suffix = crate::commands::scope::suffix_after_steamapps(&canon_str)
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            let suffix_pair = suffix
                .split_once('/')
                .ok_or_else(|| {
                    errcode::AppError::with_detail(
                        errcode::INVALID_VALUE,
                        "invalid suffix structure",
                    )
                })
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            let (typ, app_id_str) = crate::commands::scope::parse_compat_id(suffix_pair)
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            match typ {
                "shadercache" => {
                    let parent = bound_parent(pending)
                        .map_err(|error| restore_or_write_uncertain(restore, error))?;
                    remove_claimed_dir(
                        claimed,
                        parent,
                        restore,
                        "shadercache",
                        precheck_fn,
                        remove_tree_fn,
                    )?;
                }
                "compatdata" => {
                    move_claimed_compatdata_to_trash(
                        pending,
                        claimed,
                        &canon_str,
                        app_id_str,
                        now_ms,
                        restore,
                        precheck_fn,
                    )?;
                }
                _ => {
                    return Err(restore_or_write_uncertain(
                        restore,
                        errcode::AppError::new(errcode::UNSUPPORTED_TARGET),
                    ));
                }
            }
        }
        // Auflage E-2 (F6): GamePrefix läuft zwingend reversibel über denselben
        // Trash-Move-Helfer und erreicht niemals `remove_claimed_dir`.
        DeleteTargetType::GamePrefix => {
            let canon_str = pending.canonical_path.to_string_lossy();
            let suffix = crate::commands::scope::suffix_after_steamapps(&canon_str)
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            let suffix_pair = suffix
                .split_once('/')
                .ok_or_else(|| {
                    errcode::AppError::with_detail(
                        errcode::INVALID_VALUE,
                        "invalid suffix structure",
                    )
                })
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            let (typ, app_id_str) = crate::commands::scope::parse_compat_id(suffix_pair)
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            if typ != "compatdata" {
                return Err(restore_or_write_uncertain(
                    restore,
                    errcode::AppError::new(errcode::UNSUPPORTED_TARGET),
                ));
            }
            move_claimed_compatdata_to_trash(
                pending,
                claimed,
                &canon_str,
                app_id_str,
                now_ms,
                restore,
                precheck_fn,
            )?;
        }
        DeleteTargetType::Trash
        | DeleteTargetType::CompatTool
        | DeleteTargetType::ExtractLeftover => {
            let label = match pending.target_type {
                DeleteTargetType::Trash => "trash item",
                DeleteTargetType::CompatTool => "compat tool",
                DeleteTargetType::ExtractLeftover => "extract leftover",
                DeleteTargetType::Orphan | DeleteTargetType::GamePrefix => unreachable!(),
            };
            let parent = bound_parent(pending)
                .map_err(|error| restore_or_write_uncertain(restore, error))?;
            remove_claimed_dir(claimed, parent, restore, label, precheck_fn, remove_tree_fn)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn prepare_delete(
    state: tauri::State<'_, PendingDeleteRegistry>,
    env: tauri::State<'_, EnvironmentState>,
    request: PrepareDeleteRequest,
) -> Result<PendingDeleteInfo, errcode::AppError> {
    // autorisierung über den backend-snapshot (steam-root + libraries +
    // system-compat-dirs), nicht über den plugin-fs-scope: der autorisiert
    // nur $APPCACHE und würde den steam-root nie erreichen.
    // current() nimmt den Environment-Mutex im blocking-pool, nicht auf dem
    // Tokio-Worker.
    let registry = (*state).clone();
    let env = env.inner().clone();
    crate::commands::spawn_blocking_io(move || {
        let snapshot = env.current()?;
        prepare_delete_inner(&registry, &request, &snapshot, || {
            crate::commands::steam_process::is_steam_running_sync()
        })
    })
    .await
}

/// S-10: Gibt ein vorbereitetes Token samt offenen Deskriptoren vor Ablauf der
/// TTL frei, sobald der Bestätigungsdialog abgebrochen oder verworfen wird.
pub(super) fn cancel_delete_inner(
    registry: &PendingDeleteRegistry,
    token: &str,
) -> Result<(), errcode::AppError> {
    let mut map = registry.0.lock().map_err(|error| {
        errcode::AppError::with_detail(errcode::UNAVAILABLE, format!("mutex lock error: {error}"))
    })?;
    let _ = map.remove(token);
    if let Ok(now) = now_ms() {
        map.retain(|_, v| v.expires_at > now);
    }
    Ok(())
}

#[tauri::command]
pub fn cancel_delete(
    state: tauri::State<'_, PendingDeleteRegistry>,
    token: String,
) -> Result<(), errcode::AppError> {
    cancel_delete_inner(&state, &token)
}

#[tauri::command]
pub async fn execute_delete(
    state: tauri::State<'_, PendingDeleteRegistry>,
    env: tauri::State<'_, EnvironmentState>,
    token: String,
) -> Result<DeleteResult, errcode::AppError> {
    let registry = (*state).clone();
    let env = env.inner().clone();
    crate::commands::spawn_blocking_io(move || {
        let snapshot = env.current()?;
        execute_delete_pipeline(&registry, &token, &|p| snapshot.authorizes(p), || {
            crate::commands::steam_process::is_steam_running_sync()
        })
    })
    .await
}

#[cfg(test)]
#[path = "delete_ops_tests.rs"]
mod tests;
