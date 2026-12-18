// F5 Trash-Restore: legt ein gelöschtes Prefix aus `.protium-trash` zurück
// nach `compatdata/<appId>` (Auflagen D-1..D-3).

use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::ffi::OsStr;
#[cfg(target_os = "linux")]
use std::fs;
use std::io;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::os::fd::RawFd;
use std::path::Path;
use tauri::State;

use crate::commands::errcode;
use crate::commands::scope::{EnvironmentSnapshot, EnvironmentState};
use crate::commands::spawn_blocking_io;
#[cfg(target_os = "linux")]
use crate::commands::steam_layout::TRASH_DIR_NAME;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreTrashResult {
    pub restored_path: String,
    pub app_id: u32,
}

/// Die eine Regel für fehlgeschlagene Verzeichnis-Opens dieses Commands:
/// `ELOOP`/`ENOTDIR`/`ENOENT` behalten ihren Code, alles andere trägt den
/// io-Code des Aufrufers (`code_for_io` beim Lesen, `code_for_write_io` beim
/// Anlegen) samt Label.
#[cfg(target_os = "linux")]
fn map_dir_io_error(
    label: &str,
    error: io::Error,
    io_code: fn(&io::Error) -> &'static str,
) -> errcode::AppError {
    match error.raw_os_error() {
        Some(libc::ELOOP) => errcode::AppError::new(errcode::SYMLINK_REJECTED),
        Some(libc::ENOTDIR) => errcode::AppError::new(errcode::NOT_A_DIRECTORY),
        Some(libc::ENOENT) => errcode::AppError::new(errcode::NOT_FOUND),
        _ => errcode::AppError::with_detail(io_code(&error), format!("{label}: {error}")),
    }
}

#[cfg(target_os = "linux")]
fn check_steam_stopped(
    is_steam_running_fn: &impl Fn() -> Result<bool, errcode::AppError>,
) -> Result<(), errcode::AppError> {
    if is_steam_running_fn()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn parse_restorable_trash_entry_name(entry_name: &str) -> Result<(u32, &str), errcode::AppError> {
    if entry_name.is_empty()
        || entry_name == "."
        || entry_name == ".."
        || entry_name.contains('/')
        || entry_name.contains('\\')
        || entry_name.contains('\0')
    {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "invalid trash entry name",
        ));
    }

    let mut fields = entry_name.split('_');
    let Some(typ) = fields.next() else {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "invalid trash entry format",
        ));
    };
    let Some(app_id_str) = fields.next() else {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "invalid trash entry format",
        ));
    };
    let Some(ts_str) = fields.next() else {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "invalid trash entry format",
        ));
    };
    if fields.next().is_some() {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "invalid trash entry format",
        ));
    }

    if typ == "shadercache" {
        return Err(errcode::AppError::with_detail(
            errcode::UNSUPPORTED_TARGET,
            "shader caches are not restored from trash",
        ));
    }
    if typ != "compatdata" {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "unsupported trash entry prefix",
        ));
    }

    let app_id = crate::commands::scope::parse_app_id(app_id_str)?;
    if app_id.to_string() != app_id_str {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            format!("non-canonical appId in trash entry: {app_id_str}"),
        ));
    }

    if !crate::commands::scope::is_ascii_digits(ts_str) {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            format!("invalid timestamp in trash entry: {ts_str}"),
        ));
    }
    let ts = ts_str.parse::<u64>().map_err(|_| {
        errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            format!("timestamp out of range in trash entry: {ts_str}"),
        )
    })?;
    if ts == 0 || ts.to_string() != ts_str {
        return Err(errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            format!("invalid timestamp in trash entry: {ts_str}"),
        ));
    }

    Ok((app_id, app_id_str))
}

#[cfg(target_os = "linux")]
fn authorize_restore_library(
    snapshot: &EnvironmentSnapshot,
    library: &str,
) -> Result<std::path::PathBuf, errcode::AppError> {
    crate::commands::path::sanitize_path(library, "library path")?;
    let raw_lib = Path::new(library);
    if !crate::commands::path::is_safe_path(library) || !snapshot.authorizes(raw_lib) {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            format!("outside snapshot: {library}"),
        ));
    }
    crate::commands::scope::reject_symlink_components(raw_lib, true, "library path")?;

    let canonical_lib = crate::commands::path::canonicalize_no_symlink(library)?;
    if !snapshot
        .libraries
        .iter()
        .any(|entry| entry == &canonical_lib)
    {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            format!("path is not a current Steam library: {library}"),
        ));
    }

    // S-07: Live-Abgleich gegen libraryfolders.vdf.
    let verified_libs =
        crate::commands::delete_inspect::read_verified_libraries(&snapshot.steam_root)?;
    if !verified_libs.iter().any(|entry| entry == &canonical_lib) {
        return Err(errcode::AppError::with_detail(
            errcode::LIBRARY_NOT_LISTED,
            library,
        ));
    }

    Ok(canonical_lib)
}

#[cfg(target_os = "linux")]
fn ensure_existing_dir_entry(
    parent_fd: RawFd,
    name: &OsStr,
    label: &str,
) -> Result<(), errcode::AppError> {
    let snap = crate::commands::fd::entry_snapshot_at(parent_fd, name)
        .map_err(|error| map_dir_io_error(label, error, errcode::code_for_io))?;
    match snap.kind {
        crate::commands::fd::DirEntryKind::Directory => Ok(()),
        crate::commands::fd::DirEntryKind::Symlink => {
            Err(errcode::AppError::new(errcode::SYMLINK_REJECTED))
        }
        crate::commands::fd::DirEntryKind::Other => {
            Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY))
        }
    }
}

#[cfg(target_os = "linux")]
fn ensure_target_parent_not_symlink(
    parent_fd: RawFd,
    name: &OsStr,
    label: &str,
) -> Result<(), errcode::AppError> {
    match crate::commands::fd::entry_snapshot_at(parent_fd, name) {
        Ok(snap) => match snap.kind {
            crate::commands::fd::DirEntryKind::Directory => Ok(()),
            crate::commands::fd::DirEntryKind::Symlink => {
                Err(errcode::AppError::new(errcode::SYMLINK_REJECTED))
            }
            crate::commands::fd::DirEntryKind::Other => {
                Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY))
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(map_dir_io_error(label, error, errcode::code_for_io)),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn restore_trash_entry_inner(
    snapshot: &EnvironmentSnapshot,
    library: &str,
    entry_name: &str,
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
) -> Result<RestoreTrashResult, errcode::AppError> {
    restore_trash_entry_inner_with_hooks(
        snapshot,
        library,
        entry_name,
        is_steam_running_fn,
        &mut || {},
        &mut crate::commands::fd::sync_dir_fd,
    )
}

#[cfg(target_os = "linux")]
fn restore_trash_entry_inner_with_hooks(
    snapshot: &EnvironmentSnapshot,
    library: &str,
    entry_name: &str,
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
    before_second_steam_check: &mut dyn FnMut(),
    sync_fn: &mut dyn FnMut(RawFd) -> io::Result<()>,
) -> Result<RestoreTrashResult, errcode::AppError> {
    // D-1: erster fail-closed Steam-Check vor jeder Dateisystem-Prüfung.
    check_steam_stopped(&is_steam_running_fn)?;

    // D-2: Eintragsnamen streng validieren und Library autorisieren, bevor irgendein Verzeichnis entsteht.
    let (app_id, app_id_str) = parse_restorable_trash_entry_name(entry_name)?;
    let canonical_lib = authorize_restore_library(snapshot, library)?;

    let library_fd = crate::commands::fd::open_bound_root_fd(&canonical_lib, &mut || {})?;
    let steamapps_fd = crate::commands::fd::open_steamapps_fd(library_fd.as_raw_fd())
        .map_err(|error| map_dir_io_error("cannot open steamapps", error, errcode::code_for_io))?;

    // D-2: .protium-trash niemals anlegen; Quelle vor compatdata-Anlage als reales Verzeichnis belegen.
    let trash_name = OsStr::new(TRASH_DIR_NAME);
    ensure_existing_dir_entry(steamapps_fd.as_raw_fd(), trash_name, "trash dir")?;
    let trash_fd = crate::commands::fd::open_dir_at(steamapps_fd.as_raw_fd(), trash_name)
        .map_err(|error| map_dir_io_error("cannot open trash dir", error, errcode::code_for_io))?;
    let trash_dir = fs::File::from(trash_fd);

    ensure_existing_dir_entry(trash_dir.as_raw_fd(), OsStr::new(entry_name), "trash entry")?;

    // Erst nach belegter Quelle wird compatdata geprüft und bei Bedarf angelegt.
    let compatdata_os = OsStr::new("compatdata");
    ensure_target_parent_not_symlink(steamapps_fd.as_raw_fd(), compatdata_os, "compatdata dir")?;
    let compatdata_fd =
        crate::commands::fd::open_or_create_dir_at(steamapps_fd.as_raw_fd(), compatdata_os)
            .map_err(|error| {
                map_dir_io_error(
                    "cannot open compatdata dir",
                    error,
                    errcode::code_for_write_io,
                )
            })?;
    let compatdata_dir = fs::File::from(compatdata_fd);

    before_second_steam_check();
    // D-1: zweiter fail-closed Steam-Check unmittelbar vor dem atomaren Move.
    check_steam_stopped(&is_steam_running_fn)?;
    ensure_existing_dir_entry(trash_dir.as_raw_fd(), OsStr::new(entry_name), "trash entry")?;

    // D-3: atomarer Move ohne Überschreiben bestehender Prefixe.
    crate::commands::delete_ops::renameat2_no_replace(
        &trash_dir,
        OsStr::new(entry_name),
        &compatdata_dir,
        OsStr::new(app_id_str),
    )
    .map_err(|error| match error.raw_os_error() {
        Some(libc::EEXIST | libc::ENOTEMPTY) => errcode::AppError::with_detail(
            errcode::TARGET_EXISTS,
            format!("compatdata/{app_id_str} already exists"),
        ),
        Some(libc::ENOENT) => errcode::AppError::new(errcode::NOT_FOUND),
        Some(libc::ELOOP) => errcode::AppError::new(errcode::SYMLINK_REJECTED),
        _ => errcode::AppError::with_detail(
            errcode::code_for_rename_io(&error),
            format!("cannot restore trash entry: {error}"),
        ),
    })?;

    // D-3: nach erfolgreichem Move Ziel- und Quell-Verzeichnis synchronisieren; Fehler -> write-may-have-applied.
    sync_fn(compatdata_dir.as_raw_fd()).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::WRITE_UNCERTAIN,
            format!("trash restore target sync: {error}"),
        )
    })?;
    sync_fn(trash_dir.as_raw_fd()).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::WRITE_UNCERTAIN,
            format!("trash restore source sync: {error}"),
        )
    })?;

    let compatdata_path = crate::commands::fd::read_fd_path(&compatdata_dir).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::WRITE_UNCERTAIN,
            format!("cannot verify restored directory path: {error}"),
        )
    })?;
    let restored_path = compatdata_path
        .join(app_id_str)
        .to_string_lossy()
        .into_owned();

    Ok(RestoreTrashResult {
        restored_path,
        app_id,
    })
}

#[tauri::command]
pub async fn restore_trash_entry(
    state: State<'_, EnvironmentState>,
    library: String,
    entry_name: String,
) -> Result<RestoreTrashResult, errcode::AppError> {
    // D-1: Snapshot klonen statt einer Wrapper-Prüfung mit Post-Op-Generationscheck.
    let state = state.inner().clone();
    spawn_blocking_io(move || {
        let snapshot = state.current()?;
        restore_trash_entry_inner(
            &snapshot,
            &library,
            &entry_name,
            crate::commands::steam_process::is_steam_running_sync,
        )
    })
    .await
}

#[cfg(test)]
#[path = "trash_restore_tests.rs"]
mod tests;
