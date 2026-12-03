// Write-Gate für Steam-Config-Dateien (INV-1): Pfadprüfung, Lock, gedeckelter
// Read, Backup und descriptorgebundener atomarer Write. Die Aufrufer in
// steam.rs liefern nur ihren Patch.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use crate::commands::errcode;
use crate::commands::fd;
#[cfg(target_os = "linux")]
use crate::commands::fd::{
    open_absolute_dir, open_bound_root_fd, open_file_at, open_or_create_dir_at, read_fd_text,
    sync_dir_fd,
};
use crate::commands::path::{is_safe_path, random_suffix};
use crate::commands::steam::WriteResult;
use crate::commands::steam_layout;

/// Gedeckelter Text-Read für Steam-Config-Dateien im Write-Gate (16 MiB).
/// Eine präparierte oder aufgeblähte Datei darf keinen Speicherversuch
/// in eine Voll-Allokation (OOM) treiben.
pub(super) const MAX_CONFIG_VDF_BYTES: u64 = crate::commands::scope::MAX_VDF_READ_BYTES;

/// Das Write-Gate schreibt nur Text, den es anschließend selbst wieder lesen
/// kann: ein gepatchter Text über der Lesegrenze erzeugte sonst eine dauerhaft
/// unlesbare Config.
pub(super) fn ensure_size(text: &str, limit: u64, label: &str) -> Result<(), errcode::AppError> {
    if text.len() as u64 > limit {
        return Err(errcode::AppError::with_detail(errcode::SIZE_LIMIT, label));
    }
    Ok(())
}

/// r-01: der read läuft wie der harte lesepfad in environment_io über eine gebundene
/// no-follow-deskriptorkette: der parent wird identitätsgeprüft gebunden, die
/// datei per `open_file_at` (O_NOFOLLOW) daraus geöffnet. ein im fenster
/// zwischen pfadprüfung und open getauschter symlink würde sonst fremden
/// inhalt ins backup und durch den patch lassen.
#[cfg(target_os = "linux")]
fn read_config_text_bounded(path: &Path, label: &str) -> Result<(String, u32), errcode::AppError> {
    use std::os::unix::fs::MetadataExt;
    let parent = path.parent().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNREADABLE, format!("{label}: no parent directory"))
    })?;
    let file_name = path.file_name().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNREADABLE, format!("{label}: no file name"))
    })?;
    let parent_fd =
        open_bound_root_fd(parent, &mut || {}).map_err(|error| error.with_context(label))?;
    let mut file = open_file_at(parent_fd.as_raw_fd(), file_name)
        .map_err(|error| errcode::AppError::label_error(label, &error))?;
    // Der Modus stammt aus demselben gebundenen Deskriptor wie der Inhalt: ein
    // zweiter Pfad-Stat wäre ein eigenes Tauschfenster.
    let mode = file
        .metadata()
        .map_err(|error| errcode::AppError::label_error(label, &error))?
        .mode()
        & 0o7777;
    let text = read_fd_text(&mut file, label, MAX_CONFIG_VDF_BYTES)?;
    Ok((text, mode))
}

/// Kanonische positive Steam3-Account-ID: ausschließlich ASCII-Ziffern, keine
/// führende Null, `u64 > 0` (Auflage A-2: schließt `+123`, `0` und `0123` aus).
pub(super) fn is_valid_account_id(id: &str) -> bool {
    crate::commands::scope::is_ascii_digits(id)
        && !id.starts_with('0')
        && id.parse::<u64>().is_ok_and(|value| value > 0)
}

/// S-13.3 / Auflage B-3: Trennt `config/config.vdf` und
/// `userdata/<account_id>/config/localconfig.vdf` im Write-Gate, damit ein
/// Cross-File- oder Cross-Account-Symlink nach `canonicalize` nicht das
/// falsche Ziel oder ein umgelenktes `auth_root` trifft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExpectedConfigTarget<'a> {
    Config,
    Localconfig { account_id: &'a str },
}

/// Erlaubt nur exakt das erwartete Steam-Config-Ziel unter genau diesem
/// kanonischen Steam-Root (INV-1, S-13.3). Der Root kommt aus dem Snapshot,
/// nicht aus einer zweiten fest kodierten Wurzelliste: Discovery kennt fünf
/// Kandidaten und kanonisiert `$HOME`, das Write-Gate folgt dem.
fn is_steam_config_path(
    file: &Path,
    steam_root: &Path,
    expected: ExpectedConfigTarget<'_>,
) -> bool {
    match expected {
        ExpectedConfigTarget::Config => file == steam_layout::config_vdf(steam_root),
        ExpectedConfigTarget::Localconfig { account_id } => {
            is_valid_account_id(account_id)
                && file == steam_layout::localconfig_vdf(steam_root, account_id)
        }
    }
}

/// Bindet den angeforderten Steam-Root an den schon kanonischen Snapshot-Root
/// (FR-3): der eine Vergleich für Write-Gate und Delete-Pfad. Der gespeicherte
/// Root wird nicht noch einmal aufgelöst: sonst folgt die Bindung einem
/// Symlink, der den Snapshot-Ordner nach der Discovery ersetzt hat.
///
/// Nur die Abbildung des canonicalize-fehlers ist caller-spezifisch: das
/// Write-Gate meldet pauschal `not-found` (FR-3, benanntes Restrisiko),
/// `delete_ops` folgt der io-Regel (`code_for_io`).
pub(super) fn bind_steam_root(
    steam_root: &str,
    allowed_steam_root: &Path,
    io_error: impl FnOnce(std::io::Error) -> errcode::AppError,
) -> Result<PathBuf, errcode::AppError> {
    let root = fs::canonicalize(steam_root).map_err(io_error)?;
    if root != allowed_steam_root {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            "steam root is not the current environment root",
        ));
    }
    Ok(root)
}

/// Write-Gate-Fassung von `bind_steam_root`: der Prolog braucht den kanonischen
/// Root als Rückgabe, die Ablehnung bleibt pauschal `not-found`.
pub(super) fn canonical_allowed_steam_root(
    steam_root: &str,
    allowed_steam_root: &Path,
) -> Result<PathBuf, errcode::AppError> {
    bind_steam_root(steam_root, allowed_steam_root, |error| {
        errcode::AppError::with_detail(
            errcode::NOT_FOUND,
            format!("steam root canonicalize: {error}"),
        )
    })
}

/// Öffnet das Backup-Ziel exklusiv und symlinkfrei entlang gebundener
/// Deskriptoren. Die Datei selbst legt `fd::create_exclusive_at` an, damit es
/// nur eine Stelle mit diesen Flags gibt.
#[cfg(target_os = "linux")]
fn open_backup_target_no_follow(
    relative: &Path,
    backup_dir: &Path,
) -> io::Result<(std::fs::File, OwnedFd, OsString)> {
    let mut components = relative.components().peekable();
    let file_name = match components.next_back() {
        Some(std::path::Component::Normal(name)) => name.to_os_string(),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "backup relative path must end in a normal file name",
            ))
        }
    };

    let mut current_dir = open_absolute_dir(backup_dir)?;

    for component in components {
        let name = match component {
            std::path::Component::Normal(name) => name,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "backup relative path contains non-normal component",
                ))
            }
        };
        current_dir = open_or_create_dir_at(current_dir.as_raw_fd(), name)?;
    }

    let file = fd::create_exclusive_at(current_dir.as_raw_fd(), &file_name, 0o600)?;
    Ok((file, current_dir, file_name))
}

#[cfg(target_os = "linux")]
fn unlink_backup_entry(dir_fd: RawFd, file_name: &OsStr) {
    let _ = fd::unlink_at(dir_fd, file_name);
}

#[cfg(target_os = "linux")]
fn write_backup_no_follow_with_sync<F>(
    relative: &Path,
    backup_dir: &Path,
    original: &str,
    sync_directory: &mut F,
) -> Result<(), errcode::AppError>
where
    F: FnMut(RawFd) -> io::Result<()>,
{
    let (mut file, dir_fd, file_name) = open_backup_target_no_follow(relative, backup_dir)
        .map_err(|e| {
            errcode::AppError::with_detail(
                errcode::UNREADABLE,
                format!("backup open (no-follow): {e}"),
            )
        })?;
    if let Err(e) = file
        .write_all(original.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        unlink_backup_entry(dir_fd.as_raw_fd(), &file_name);
        let _ = sync_directory(dir_fd.as_raw_fd());
        return Err(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            format!("backup write: {e}"),
        ));
    }
    drop(file);
    if let Err(e) = sync_directory(dir_fd.as_raw_fd()) {
        unlink_backup_entry(dir_fd.as_raw_fd(), &file_name);
        let _ = sync_directory(dir_fd.as_raw_fd());
        // Anders als beim Ziel-rename bleibt hier keine mögliche Mutation
        // zurück: das unvollständige backup wird verworfen und das Ziel nicht
        // angefasst. `write-may-have-applied` wäre deshalb falsch; kodiert
        // wird das unbrauchbare backup als `unreadable`.
        return Err(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            format!("backup directory sync: {e}"),
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn write_backup_no_follow(
    relative: &Path,
    backup_dir: &Path,
    original: &str,
) -> Result<(), errcode::AppError> {
    let mut sync_directory = sync_dir_fd;
    write_backup_no_follow_with_sync(relative, backup_dir, original, &mut sync_directory)
}

#[derive(Debug, PartialEq, Eq)]
enum PersistAtomicError {
    /// Vor dem rename abgebrochen (z. B. Steam gestartet): das Ziel ist
    /// byteidentisch, der Fehler trägt einen kanonischen Code.
    Aborted(errcode::AppError),
    BeforeRename(errcode::AppError),
    AfterRename(String),
}

impl PersistAtomicError {
    fn into_app_error(self) -> errcode::AppError {
        match self {
            Self::Aborted(error) => error,
            // der bindefehler des parents traegt (target-changed) bereits einen
            // code; with_context haelt ihn im leitfeld, sonst waere der code
            // hinter dem kontext verborgen
            Self::BeforeRename(error) => error.with_context("write not applied"),
            // Der Code muss bis in die Oberfläche durchkommen: dieser Fall ist
            // kein "nichts verändert" (SECURITY.md).
            Self::AfterRename(error) => {
                errcode::AppError::with_detail(errcode::WRITE_UNCERTAIN, error)
            }
        }
    }
}

impl std::fmt::Display for PersistAtomicError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Aborted(error) => write!(formatter, "{error}"),
            Self::BeforeRename(error) => {
                write!(
                    formatter,
                    "{}",
                    error.clone().with_context("write not applied")
                )
            }
            Self::AfterRename(error) => {
                write!(formatter, "{}: {error}", errcode::WRITE_UNCERTAIN)
            }
        }
    }
}

// Testhaken der descriptorgebundenen Sequenz: im Bindefenster (zwischen Stat
// und Open des Parents), unmittelbar vor der Temp-Anlage und unmittelbar vor
// dem Rename. Produktionsbuilds enthalten sie nicht, damit es dort keinen
// Aufsatzpunkt gibt, über den sich der Pfad austauschen ließe.
#[cfg(test)]
type PersistProbe = Box<dyn FnMut()>;
#[cfg(test)]
type PersistTempProbe = Box<dyn FnMut(&OsStr)>;

#[cfg(test)]
thread_local! {
    static PERSIST_BIND_PROBE: std::cell::RefCell<Option<PersistProbe>> =
        const { std::cell::RefCell::new(None) };
    static PERSIST_TEMP_PROBE: std::cell::RefCell<Option<PersistTempProbe>> =
        const { std::cell::RefCell::new(None) };
    static PERSIST_RENAME_PROBE: std::cell::RefCell<Option<PersistProbe>> =
        const { std::cell::RefCell::new(None) };
}

/// Die fehler-injizierbaren Schritte der Sequenz. Produktiv sind sie die
/// echten Deskriptor-Operationen; Fehlerpfadtests ersetzen einzelne davon.
struct PersistOps<'a> {
    sync_file: &'a mut dyn FnMut(&mut fs::File) -> io::Result<()>,
    /// Setzt den Zielmodus auf der Temp-Datei vor dem Rename; produktiv
    /// `fchmod`, im Fehlerpfadtest injizierbar.
    set_mode: &'a mut dyn FnMut(&mut fs::File, u32) -> io::Result<()>,
    before_rename: &'a mut dyn FnMut() -> Result<(), errcode::AppError>,
    rename: &'a mut dyn FnMut(RawFd, &OsStr, RawFd, &OsStr) -> io::Result<()>,
    sync_parent: &'a mut dyn FnMut(RawFd) -> io::Result<()>,
}

/// Crash-durable Sequenz über den gebundenen Parent-Deskriptor: exklusive und
/// symlinkfreie Temp-Anlage, Daten-fsync, Prüfung unmittelbar vor der
/// irreversiblen Mutation, `renameat` auf denselben Deskriptor und Parent-fsync
/// über denselben Deskriptor. Ein Fehler vor dem Rename lässt das Ziel
/// unverändert und räumt die Temp-Datei auf; nach dem Rename meldet ein
/// Parent-fsync-Fehler eine mögliche Mutation.
fn persist_atomic_with_ops(
    dir_fd: RawFd,
    tmp_name: &OsStr,
    target_name: &OsStr,
    bytes: &[u8],
    target_mode: u32,
    ops: &mut PersistOps<'_>,
) -> Result<(), PersistAtomicError> {
    // Das Temp entsteht mit Schreibrecht, damit dieser Prozess hineinschreiben
    // kann; der Zielmodus wird erst nach dem Daten-fsync gesetzt.
    let mut file = match fd::create_exclusive_at(dir_fd, tmp_name, 0o600) {
        Ok(file) => file,
        Err(error) => {
            return Err(PersistAtomicError::BeforeRename(
                errcode::AppError::with_detail(
                    errcode::code_for_io(&error),
                    format!("atomic write: {error}"),
                ),
            ))
        }
    };
    if let Err(error) = file
        .write_all(bytes)
        .and_then(|()| (ops.sync_file)(&mut file))
    {
        drop(file);
        let _ = fd::unlink_at(dir_fd, tmp_name);
        return Err(PersistAtomicError::BeforeRename(
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("atomic write: {error}"),
            ),
        ));
    }
    if let Err(error) = (ops.set_mode)(&mut file, target_mode) {
        drop(file);
        let _ = fd::unlink_at(dir_fd, tmp_name);
        return Err(PersistAtomicError::BeforeRename(
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("atomic write (mode): {error}"),
            ),
        ));
    }
    // Der Modus ist eine Metadatenänderung; ohne zweiten fsync überlebt er
    // einen Stromausfall nicht und das Ziel erschiene danach mit dem
    // Temp-Modus. Ein Fehler hier ist weiterhin ein Fehler VOR dem Rename.
    if let Err(error) = (ops.sync_file)(&mut file) {
        drop(file);
        let _ = fd::unlink_at(dir_fd, tmp_name);
        return Err(PersistAtomicError::BeforeRename(
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("atomic write (mode sync): {error}"),
            ),
        ));
    }
    drop(file);
    if let Err(error) = (ops.before_rename)() {
        let _ = fd::unlink_at(dir_fd, tmp_name);
        return Err(PersistAtomicError::Aborted(error));
    }
    if let Err(error) = (ops.rename)(dir_fd, tmp_name, dir_fd, target_name) {
        let _ = fd::unlink_at(dir_fd, tmp_name);
        return Err(PersistAtomicError::BeforeRename(
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("atomic write: {error}"),
            ),
        ));
    }
    if let Err(error) = (ops.sync_parent)(dir_fd) {
        return Err(PersistAtomicError::AfterRename(format!(
            "atomic write (parent sync): {error}"
        )));
    }
    Ok(())
}

/// Bindet den Parent-Deskriptor des Ziels und führt die Sequenz mit den
/// produktiven Operationen aus. `process_reader` wird unmittelbar vor dem
/// Rename ein letztes Mal befragt: startet Steam in diesem Fenster, endet der
/// Vorgang ohne Mutation.
fn persist_atomic<F>(
    target: &Path,
    bytes: &[u8],
    target_mode: u32,
    process_reader: &mut F,
) -> Result<(), PersistAtomicError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
{
    let parent = target.parent().ok_or_else(|| {
        PersistAtomicError::BeforeRename(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            "atomic write: no parent dir",
        ))
    })?;
    let target_name = target.file_name().ok_or_else(|| {
        PersistAtomicError::BeforeRename(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            "atomic write: no file name",
        ))
    })?;
    let dir = open_bound_root_fd(parent, &mut || {
        #[cfg(test)]
        PERSIST_BIND_PROBE.with(|slot| {
            if let Some(hook) = slot.borrow_mut().as_mut() {
                hook();
            }
        });
    })
    .map_err(PersistAtomicError::BeforeRename)?;
    let tmp_name = OsString::from(format!(
        ".{}.{}.tmp",
        target_name.to_string_lossy(),
        random_suffix()
    ));
    #[cfg(test)]
    PERSIST_TEMP_PROBE.with(|slot| {
        if let Some(hook) = slot.borrow_mut().as_mut() {
            hook(&tmp_name);
        }
    });
    let mut sync_file = |file: &mut fs::File| file.sync_all();
    let mut set_mode = |file: &mut fs::File, mode: u32| {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(mode))
    };
    let mut before_rename = || {
        if process_reader()? {
            return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
        }
        #[cfg(test)]
        PERSIST_RENAME_PROBE.with(|slot| {
            if let Some(hook) = slot.borrow_mut().as_mut() {
                hook();
            }
        });
        Ok(())
    };
    let mut rename = |from_dir: RawFd, from: &OsStr, to_dir: RawFd, to: &OsStr| {
        fd::rename_at(from_dir, from, to_dir, to)
    };
    let mut sync_parent = fd::sync_dir_fd;
    let mut ops = PersistOps {
        sync_file: &mut sync_file,
        set_mode: &mut set_mode,
        before_rename: &mut before_rename,
        rename: &mut rename,
        sync_parent: &mut sync_parent,
    };
    persist_atomic_with_ops(
        dir.as_raw_fd(),
        &tmp_name,
        target_name,
        bytes,
        target_mode,
        &mut ops,
    )
}

/// Serialisiert den Read–Modify–Write-vorgang pro zieldatei (INV-1): zwei
/// gleichzeitige speichervorgänge auf derselben config (zwei AppIDs in
/// `localconfig.vdf`, zwei Compat-zuordnungen in `config.vdf`) dürfen einander
/// nicht mit einem veralteten zwischenstand überschreiben.
static TARGET_WRITE_LOCKS: std::sync::Mutex<
    Option<std::collections::HashMap<std::path::PathBuf, &'static std::sync::Mutex<()>>>,
> = std::sync::Mutex::new(None);

/// Registrierte sperren werden nie entfernt (`Box::leak`), damit derselbe pfad
/// in jedem aufruf dieselbe sperre trifft (INV-1).
fn write_lock_for_target(canon: &Path) -> &'static std::sync::Mutex<()> {
    let mut registry = TARGET_WRITE_LOCKS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let locks = registry.get_or_insert_with(std::collections::HashMap::new);
    if let Some(lock) = locks.get(canon) {
        return lock;
    }
    let lock: &'static std::sync::Mutex<()> = Box::leak(Box::new(std::sync::Mutex::new(())));
    locks.insert(canon.to_path_buf(), lock);
    lock
}

/// Erwirbt den write-lock für `canon`; der aufrufer hält den guard bis zum ende
/// des Read–Modify–Write-vorgangs (INV-1).
fn lock_write_target(canon: &Path) -> std::sync::MutexGuard<'static, ()> {
    write_lock_for_target(canon)
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// Streng steigender Millisekunden-Stempel je Prozess: zwei Writes in
/// derselben Millisekunde oder nach einem Uhrsprung zurück bekämen sonst
/// denselben Backup-Namen, und `O_EXCL` bräche den zweiten Write ab.
fn next_backup_timestamp() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let previous = LAST
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |last| {
            Some(now.max(last.saturating_add(1)))
        })
        // FR-4: `try_update` wiederholt den CAS intern; die closure liefert
        // immer `Some` und kann nicht scheitern, der `Err`-zweig ist damit
        // unerreichbar. `unwrap_or(0)` bleibt als toter zweig stehen
        // (Audit 3.1 erledigt, keine Codeänderung).
        .unwrap_or(0);
    u128::from(now.max(previous.saturating_add(1)))
}

#[cfg(target_os = "linux")]
const MAX_BACKUPS_PER_TARGET: usize = 5;
#[cfg(target_os = "linux")]
const MAX_BACKUPS_PER_KIND: usize = 200;

#[cfg(target_os = "linux")]
fn kind_bucket(kind: crate::commands::steam::ConfigBackupKind) -> usize {
    match kind {
        crate::commands::steam::ConfigBackupKind::Localconfig => 0,
        crate::commands::steam::ConfigBackupKind::Config => 1,
    }
}

#[cfg(target_os = "linux")]
struct BackupCandidate {
    file_name: String,
    target_id: String,
    timestamp_ms: u64,
}

#[cfg(target_os = "linux")]
fn prune_backups_in_dir_with_unlink(
    backup_dir: &Path,
    keep_file_name: &str,
    unlink: &mut dyn FnMut(RawFd, &OsStr) -> io::Result<()>,
) -> Result<(), errcode::AppError> {
    let base_fd = open_absolute_dir(backup_dir)?;
    let dir_fd = fd::open_dir_at(base_fd.as_raw_fd(), OsStr::new("backups"))?;
    let proc_dir = Path::new("/proc/self/fd").join(dir_fd.as_raw_fd().to_string());
    let entries = fs::read_dir(&proc_dir)?;

    let mut by_kind: [Vec<BackupCandidate>; 2] = [Vec::new(), Vec::new()];
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let os_name = entry.file_name();
        let Ok(snapshot) = fd::entry_snapshot_at(dir_fd.as_raw_fd(), &os_name) else {
            continue;
        };
        if snapshot.kind != fd::DirEntryKind::Other {
            continue;
        }
        let Some(file_name) = os_name.to_str() else {
            continue;
        };
        let Some((kind, target_id, timestamp_ms)) =
            crate::commands::steam::parse_backup_file_name(file_name)
        else {
            continue;
        };
        by_kind[kind_bucket(kind)].push(BackupCandidate {
            file_name: file_name.to_string(),
            target_id,
            timestamp_ms,
        });
    }

    let mut to_delete: Vec<String> = Vec::new();
    for mut group in by_kind {
        group.sort_by(|a, b| {
            let a_is_keep = a.file_name == keep_file_name;
            let b_is_keep = b.file_name == keep_file_name;
            b_is_keep
                .cmp(&a_is_keep)
                .then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms))
                .then_with(|| b.file_name.cmp(&a.file_name))
        });

        let mut per_target_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let mut kind_kept = 0usize;
        for item in group {
            let target_count = per_target_counts.entry(item.target_id).or_insert(0);
            if *target_count < MAX_BACKUPS_PER_TARGET && kind_kept < MAX_BACKUPS_PER_KIND {
                *target_count += 1;
                kind_kept += 1;
            } else if item.file_name != keep_file_name {
                to_delete.push(item.file_name);
            }
        }
    }

    if to_delete.is_empty() {
        return Ok(());
    }
    for file_name in to_delete {
        unlink(dir_fd.as_raw_fd(), OsStr::new(&file_name))?;
    }
    sync_dir_fd(dir_fd.as_raw_fd())?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn prune_backups_in_dir(backup_dir: &Path, keep_file_name: &str) -> Result<(), errcode::AppError> {
    #[cfg(test)]
    if let Some(err) = BACKUP_PRUNE_PROBE.with(|slot| slot.borrow().clone()) {
        return Err(errcode::AppError::with_detail(errcode::UNREADABLE, err));
    }
    let mut unlink = fd::unlink_at;
    prune_backups_in_dir_with_unlink(backup_dir, keep_file_name, &mut unlink)
}

/// Gemeinsames Grundgerüst beider Steam-Config-Schreibpfade (INV-1):
/// Pfadprüfung, Lock, gedeckelter Read, Patch, Größenprüfung,
/// Steam-Läuft-Nachprüfung, Backup und atomarer Write. Die Aufrufer liefern
/// nur ihren Patch; die Reihenfolge bleibt genau die des bisherigen Gates.
/// `patch` liefert `None`, wenn nichts zu ändern ist.
///
/// Die Präambel (sanitize, Argumentprüfung, Eingabegröße, Prozess-Vorprüfung,
/// Auflösung von Root und Ziel) bleibt bewusst beim Aufrufer: sie ist nicht
/// gleich (Account-ID nur im Launch-Pfad, Bindung des Steam-Roots vor der
/// Zielauflösung nur im Compat-Pfad, andere Limits und Labels). Ein Helfer
/// dafür bräuchte mehrere Schalter und zwei Closures und wäre schwerer zu
/// prüfen als die sechs ausgeschriebenen Zeilen (R-04, bewusster Schnitt).
pub(super) fn apply_write_gate<F, P>(
    canon: &Path,
    steam_root: &Path,
    expected: ExpectedConfigTarget<'_>,
    backup_dir: &Path,
    backup_name: impl Fn(u128) -> String,
    process_reader: &mut F,
    patch: P,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
    P: FnOnce(&str) -> Result<Option<String>, errcode::AppError>,
{
    if !is_safe_path(&canon.to_string_lossy()) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }
    if !is_steam_config_path(canon, steam_root, expected) {
        return Err(errcode::AppError::new(errcode::NOT_A_STEAM_CONFIG));
    }
    // der guard deckt read, patch, backup und target-write ab (INV-1)
    let _write_guard = lock_write_target(canon);
    #[cfg(test)]
    WRITE_LOCK_ENTRY_PROBE.with(|slot| {
        if let Some(sender) = slot.borrow().as_ref() {
            let _ = sender.send(());
        }
    });

    let (original, original_mode) = read_config_text_bounded(canon, "read target")?;
    let Some(patched) = patch(&original)? else {
        return Ok(WriteResult::Unchanged);
    };
    if patched == original {
        return Ok(WriteResult::Unchanged);
    }
    ensure_size(&patched, MAX_CONFIG_VDF_BYTES, "patched config")?;

    let backup_file_name = backup_name(next_backup_timestamp());
    let backup_rel = Path::new("backups").join(&backup_file_name);
    if process_reader()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }
    write_backup_no_follow(&backup_rel, backup_dir, &original)?;

    let write_result = persist_atomic(
        canon,
        patched.as_bytes(),
        fd::config_target_mode(original_mode),
        process_reader,
    );
    if let Err(e) = write_result {
        return Err(e.into_app_error());
    }

    // Best-Effort-Aufraeumen alter Backups: der konfigurierte Write ist zu diesem
    // Zeitpunkt bereits crash-durable gelandet; ein Fehler hier darf `Written` nie
    // in einen Fehler umdeuten.
    #[cfg(target_os = "linux")]
    let _ = prune_backups_in_dir(backup_dir, &backup_file_name);

    Ok(WriteResult::Written)
}

// test-naht: meldet den erwerb des ziel-locks, damit ein regressionstest die
// serialisierung deterministisch beobachten kann. im produktionsbuild entfällt
// der gesamte block (F2).
#[cfg(test)]
thread_local! {
    static WRITE_LOCK_ENTRY_PROBE: std::cell::RefCell<Option<std::sync::mpsc::Sender<()>>> =
        const { std::cell::RefCell::new(None) };
    static BACKUP_PRUNE_PROBE: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct BackupPruneProbeGuard;

#[cfg(test)]
impl Drop for BackupPruneProbeGuard {
    fn drop(&mut self) {
        BACKUP_PRUNE_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn inject_backup_prune_error(message: &str) -> BackupPruneProbeGuard {
    BACKUP_PRUNE_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(message.to_string());
    });
    BackupPruneProbeGuard
}

#[cfg(test)]
pub(super) struct WriteLockProbeGuard;

#[cfg(test)]
impl Drop for WriteLockProbeGuard {
    fn drop(&mut self) {
        WRITE_LOCK_ENTRY_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_write_lock_entry_probe(
    sender: std::sync::mpsc::Sender<()>,
) -> WriteLockProbeGuard {
    WRITE_LOCK_ENTRY_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(sender);
    });
    WriteLockProbeGuard
}

#[cfg(test)]
#[path = "write_gate_tests.rs"]
mod tests;
