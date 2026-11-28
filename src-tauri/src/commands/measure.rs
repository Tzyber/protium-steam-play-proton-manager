use crate::commands::errcode;
use crate::commands::fd::{open_bound_root_fd, open_dir_at, open_file_at, regular_file_usage};
use crate::commands::limits::MAX_ENTRIES;
use crate::commands::scope::EnvironmentState;
use crate::commands::spawn_blocking_io;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use tauri::State;

const MAX_BATCH_DIR_SIZE_PATHS: usize = 4096;
/// Maximale Walk-Tiefe für die Größenmessung: echte Steam-Bäume sind flach,
/// ohne Cap liesse ein künstlich tiefer Baum den rekursiven Walker den
/// Blocking-Thread-Stack überlaufen lassen (abort).
const MAX_DIRECTORY_WALK_DEPTH: usize = 256;
const MAX_SAFE_JS_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
#[serde(tag = "status", rename_all = "camelCase")]
pub(crate) enum DirectorySize {
    Measured {
        #[serde(rename = "sizeBytes")]
        size_bytes: u64,
    },
    Missing,
    Failed {
        /// Immer gesetzt; ein leerer String bleibt aus dem Wire-Format heraus
        /// (r-18: `Option<String>` hatte einen nie konstruierten `None`-Zustand).
        #[serde(skip_serializing_if = "String::is_empty")]
        detail: String,
    },
}

fn checked_size_add(total: u64, next: u64) -> Result<u64, errcode::AppError> {
    let total = total.checked_add(next).ok_or_else(|| {
        errcode::AppError::with_detail(errcode::SIZE_LIMIT, "directory size sum overflow")
    })?;
    if total > MAX_SAFE_JS_INTEGER {
        return Err(errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "javascript safe integer",
        ));
    }
    Ok(total)
}

/// fd-gebundener Verzeichnis-Walk: Der Root wurde bereits als Deskriptor
/// gebunden; jeder Unterbaum wird per `openat(O_NOFOLLOW)` aus dem
/// Parent-Deskriptor geöffnet. Ein Tausch des Roots oder eines Kindes nach
/// der Bindung misst den gebundenen alten Stand, nie einen fremden Baum.
/// Symlinks zählen weder als Verzeichnis noch als Datei und werden
/// übersprungen, aber als Eintrag mitgezählt. `relative` ist der Pfad vom Root
/// (für Fehlermeldungen und Test-Hooks). Die Tiefe und die Eintragszahl sind
/// gedeckelt, damit ein künstlich tiefer oder breiter Baum den
/// Blocking-Thread-Stack nicht überlaufen lässt und den Environment-Mutex
/// nicht minutenlang hält (fail-closed wie beim binären VDF-Parser).
#[cfg(target_os = "linux")]
fn walk_directory_fd(
    dir_fd: &std::os::unix::io::OwnedFd,
    relative: &Path,
    depth: usize,
    before_read: &mut dyn FnMut(&Path) -> Result<(), errcode::AppError>,
    state: &mut WalkState,
    max_entries: usize,
) -> Result<(), errcode::AppError> {
    if depth > MAX_DIRECTORY_WALK_DEPTH {
        return Err(errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "walk depth",
        ));
    }
    let proc_path = Path::new("/proc/self/fd").join(dir_fd.as_raw_fd().to_string());
    let rd = fs::read_dir(&proc_path).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("read_dir {relative:?}: {error}"),
        )
    })?;
    for entry in rd {
        let entry = entry.map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("read_dir entry {relative:?}: {error}"),
            )
        })?;
        state.entries += 1;
        if state.entries > max_entries {
            return Err(errcode::AppError::with_detail(
                errcode::SIZE_LIMIT,
                "walk entries",
            ));
        }
        let file_type = entry.file_type().map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("file_type {relative:?}: {error}"),
            )
        })?;
        let name = entry.file_name();
        let child = relative.join(&name);
        if file_type.is_dir() {
            before_read(&child)?;
            let child_fd = open_dir_at(dir_fd.as_raw_fd(), name.as_os_str()).map_err(|error| {
                errcode::AppError::with_detail(
                    errcode::code_for_io(&error),
                    format!("open_dir {child:?}: {error}"),
                )
            })?;
            walk_directory_fd(
                &child_fd,
                &child,
                depth + 1,
                before_read,
                state,
                max_entries,
            )?;
        } else if file_type.is_file() {
            before_read(&child)?;
            let file = open_file_at(dir_fd.as_raw_fd(), name.as_os_str()).map_err(|error| {
                errcode::AppError::with_detail(
                    errcode::code_for_io(&error),
                    format!("open_file {child:?}: {error}"),
                )
            })?;
            let (identity, used) = regular_file_usage(&file, &child.to_string_lossy())?;
            // Hardlinks belegen ihren Platz einmal; ohne den Inode-Vergleich
            // zählte jeder zweite Name derselben Datei erneut.
            if state.seen.insert(identity) {
                state.total = checked_size_add(state.total, used)?;
            }
        }
    }
    Ok(())
}

/// Laufender Walk-Zähler: belegte Bytes und Einträge, beide gedeckelt.
/// `seen` trägt die bereits gezählten Datei-Inodes; die Geltung ist pro
/// Messung (ein Root), nicht über zwei Roots hinweg.
#[cfg(target_os = "linux")]
struct WalkState {
    total: u64,
    entries: usize,
    seen: std::collections::HashSet<crate::commands::fd::FdIdentity>,
}

/// Misst ein Verzeichnis fd-gebunden. `before_metadata` läuft vor dem ersten
/// Stat des Roots (fehlender Root bleibt `missing`), `before_bind` zwischen
/// Stat und Open der Root-Bindung (Root-Tausch wird erkannt), `before_read`
/// vor jedem Open mit dem Pfad relativ zum Root ("" = Root selbst).
#[cfg(target_os = "linux")]
fn measure_directory_with_hook(
    path: &Path,
    before_metadata: &mut dyn FnMut(&Path) -> Result<(), errcode::AppError>,
    before_bind: &mut dyn FnMut(),
    before_read: &mut dyn FnMut(&Path) -> Result<(), errcode::AppError>,
) -> Result<DirectorySize, errcode::AppError> {
    measure_directory_with_hook_cap(path, before_metadata, before_bind, before_read, MAX_ENTRIES)
}

/// Derselbe Walk mit explizitem Eintrags-Cap: die Produktion reicht
/// `MAX_ENTRIES` durch, Tests einen kleinen Cap (100 000 Fixture-Einträge wären
/// unverhältnismäßig).
#[cfg(target_os = "linux")]
fn measure_directory_with_hook_cap(
    path: &Path,
    before_metadata: &mut dyn FnMut(&Path) -> Result<(), errcode::AppError>,
    before_bind: &mut dyn FnMut(),
    before_read: &mut dyn FnMut(&Path) -> Result<(), errcode::AppError>,
    max_entries: usize,
) -> Result<DirectorySize, errcode::AppError> {
    before_metadata(path)?;
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(DirectorySize::Missing);
        }
        Err(error) => {
            return Ok(DirectorySize::Failed {
                detail: format!("directory size: {error}"),
            });
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(errcode::AppError::new(errcode::NOT_A_DIRECTORY));
    }
    let root_fd = open_bound_root_fd(path, before_bind)
        .map_err(|error| error.with_context("directory size"))?;
    let mut state = WalkState {
        total: 0,
        entries: 0,
        seen: std::collections::HashSet::new(),
    };
    before_read(Path::new(""))?;
    match walk_directory_fd(
        &root_fd,
        Path::new(""),
        0,
        before_read,
        &mut state,
        max_entries,
    ) {
        Ok(()) => Ok(DirectorySize::Measured {
            size_bytes: state.total,
        }),
        Err(error) => Ok(DirectorySize::Failed {
            detail: error.to_string(),
        }),
    }
}

#[cfg(target_os = "linux")]
fn measure_directory(path: &Path) -> Result<DirectorySize, errcode::AppError> {
    measure_directory_with_hook(path, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(()))
}

/// Test-Seam: derselbe Walk mit kleinem Eintrags-Cap.
#[cfg(all(test, target_os = "linux"))]
fn measure_directory_with_cap(
    path: &Path,
    max_entries: usize,
) -> Result<DirectorySize, errcode::AppError> {
    measure_directory_with_hook_cap(
        path,
        &mut |_| Ok(()),
        &mut || {},
        &mut |_| Ok(()),
        max_entries,
    )
}

/// Berechnet die Größe eines Verzeichnisses.
/// async + spawn_blocking: der rekursive walk darf nicht auf dem main-thread laufen.
#[tauri::command]
pub async fn dir_size(
    state: State<'_, EnvironmentState>,
    path: String,
) -> Result<DirectorySize, errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || {
        state.with_authorized_optional(&path, "dir_size", |real| {
            let Some(real) = real else {
                return Ok(DirectorySize::Missing);
            };
            measure_directory(&real)
        })
    })
    .await
}

/// Berechnet Verzeichnisgrößen sequenziell; der Vorgang ist I/O-gebunden.
/// Synchroner Kern getrennt vom `tauri::State`-Wrapper, damit Unit-Tests
/// den Batch-Pfad ohne Tauri-Runtime prüfen können.
pub(crate) fn batch_dir_sizes_with_state(
    state: &EnvironmentState,
    paths: Vec<String>,
) -> Result<HashMap<String, DirectorySize>, errcode::AppError> {
    if paths.len() > MAX_BATCH_DIR_SIZE_PATHS {
        return Err(errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "path batch",
        ));
    }
    state.with_authorized_batch(&paths, |authorized| {
        let mut result = HashMap::with_capacity(authorized.len());
        for authorized_path in authorized {
            let size = match authorized_path.real {
                Err(error) => DirectorySize::Failed {
                    detail: error.to_string(),
                },
                Ok(None) => DirectorySize::Missing,
                Ok(Some(real)) => {
                    measure_directory(&real).unwrap_or_else(|error| DirectorySize::Failed {
                        detail: error.to_string(),
                    })
                }
            };
            result.insert(authorized_path.requested, size);
        }
        Ok(result)
    })
}

/// Berechnet Verzeichnisgrößen sequenziell; der Vorgang ist I/O-gebunden.
/// async + spawn_blocking: walkt GB-große bäume, gehört nicht auf den main-thread.
#[tauri::command]
pub async fn batch_dir_sizes(
    state: State<'_, EnvironmentState>,
    paths: Vec<String>,
) -> Result<HashMap<String, DirectorySize>, errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || batch_dir_sizes_with_state(&state, paths)).await
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
