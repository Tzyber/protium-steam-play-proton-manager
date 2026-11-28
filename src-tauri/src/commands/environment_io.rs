use crate::commands::errcode;
use crate::commands::fd::{open_bound_root_fd, open_file_at, read_fd_bytes};
use crate::commands::scope::{ContentRead, EnvironmentState, MAX_ENVIRONMENT_READ_BYTES};
use crate::commands::spawn_blocking_io;
use crate::commands::steam_layout;
use crate::commands::vdf_patch;
use serde::Serialize;
use std::fs;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use tauri::State;

/// Obergrenze der Einträge eines autorisierten Verzeichnis-Listings.
const MAX_ENVIRONMENT_DIR_ENTRIES: usize = 8192;

/// Reduziert `config.vdf` auf beide Mapping-Layouts: `extract_vdf_blocks`
/// tokenisiert die Datei einmal und liefert beide Blöcke in fester Reihenfolge,
/// verbunden mit `\n`. Das Ergebnis hat zwei Root-Knoten; der TS-Parser liest
/// sie als zwei Wurzeln. Fremde Teilbäume (Login-Tokens und Ähnliches) fallen
/// weg (INV-7, S-03).
#[cfg(target_os = "linux")]
fn reduce_compat_config(text: &str) -> Result<String, String> {
    vdf_patch::extract_vdf_blocks(text, &steam_layout::COMPAT_TOOL_MAPPING_BASE_PATHS)
}

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EnvironmentDirEntry {
    pub name: String,
    pub is_directory: bool,
    pub is_symlink: bool,
}

fn read_environment_file(
    state: &EnvironmentState,
    path: &str,
    label: &str,
) -> Result<Vec<u8>, String> {
    read_environment_file_with_hook(state, path, label, &mut || {}, &mut |_| {})
}

/// Liest eine autorisierte Datei unter Linux über eine gebundene no-follow-
/// Deskriptorkette: Der Parent wird als Root gebunden (dev/ino-Check gegen
/// Tausch zwischen stat und open), die Datei per `openat(O_NOFOLLOW)` aus dem
/// gebundenen Parent geöffnet. Größenlimit und Read beziehen sich auf den
/// geöffneten Deskriptor (`cap + 1`-Read), nicht auf einen zuvor geprüften
/// Pfad.
#[cfg(target_os = "linux")]
fn read_environment_file_with_hook(
    state: &EnvironmentState,
    path: &str,
    label: &str,
    before_open: &mut dyn FnMut(),
    after_open: &mut dyn FnMut(&mut std::fs::File),
) -> Result<Vec<u8>, String> {
    state.with_authorized_content(path, label, |real, read| {
        let parent = real.parent().ok_or_else(|| {
            errcode::with_detail(
                errcode::UNAVAILABLE,
                format!("{label}: no parent directory"),
            )
        })?;
        let file_name = real.file_name().ok_or_else(|| {
            errcode::with_detail(errcode::UNAVAILABLE, format!("{label}: no file name"))
        })?;
        let parent_fd = open_bound_root_fd(parent, before_open)
            .map_err(|error| errcode::with_context(label, &error))?;
        let mut file = open_file_at(parent_fd.as_raw_fd(), file_name)
            .map_err(|error| errcode::label_error(label, &error))?;
        after_open(&mut file);
        let bytes = read_fd_bytes(&mut file, label, MAX_ENVIRONMENT_READ_BYTES, &mut |_| {})?;
        let reduce_utf8 = |raw: Vec<u8>,
                           reducer: fn(&str) -> Result<String, String>|
         -> Result<Vec<u8>, String> {
            let text = String::from_utf8(raw).map_err(|error| {
                errcode::with_detail(errcode::UNREADABLE, format!("{label}: {error}"))
            })?;
            Ok(reducer(&text)?.into_bytes())
        };
        match read {
            ContentRead::Full => Ok(bytes),
            ContentRead::CompatToolMappingOnly => reduce_utf8(bytes, reduce_compat_config),
            ContentRead::LoginUsersMostRecentOnly => {
                reduce_utf8(bytes, vdf_patch::extract_loginusers_most_recent)
            }
        }
    })
}

#[tauri::command]
pub async fn environment_exists(
    state: State<'_, EnvironmentState>,
    path: String,
) -> Result<bool, crate::commands::errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || state.environment_exists(&path))
        .await
        .map_err(crate::commands::errcode::AppError::from_text)
}

#[tauri::command]
pub async fn environment_read_text(
    state: State<'_, EnvironmentState>,
    path: String,
) -> Result<String, crate::commands::errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || {
        let bytes = read_environment_file(&state, &path, "environment read text")?;
        String::from_utf8(bytes).map_err(|error| {
            errcode::with_detail(
                errcode::UNREADABLE,
                format!("environment read text: {error}"),
            )
        })
    })
    .await
    .map_err(crate::commands::errcode::AppError::from_text)
}

#[tauri::command]
pub async fn environment_read_binary(
    state: State<'_, EnvironmentState>,
    path: String,
) -> Result<tauri::ipc::Response, crate::commands::errcode::AppError> {
    let state = state.inner().clone();
    let bytes =
        spawn_blocking_io(move || read_environment_file(&state, &path, "environment read binary"))
            .await
            .map_err(crate::commands::errcode::AppError::from_text)?;
    // binäre ipc-response statt serde-json-zahlen-array: cover-bytes (~100 KB)
    // wären als json-array 3-5× so groß und müssten im webview geparst werden.
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub async fn environment_read_dir(
    state: State<'_, EnvironmentState>,
    path: String,
) -> Result<Vec<EnvironmentDirEntry>, crate::commands::errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || {
        read_environment_dir_with_hook(&state, &path, "environment read dir", &mut || {})
    })
    .await
    .map_err(crate::commands::errcode::AppError::from_text)
}

/// Liest eine autorisierte Verzeichnisliste unter Linux über einen gebundenen
/// no-follow-Deskriptor (Tausch zwischen stat und open bricht ab). Das
/// Entry-Limit gilt für die Liste des geöffneten Deskriptors.
#[cfg(target_os = "linux")]
fn read_environment_dir_with_hook(
    state: &EnvironmentState,
    path: &str,
    label: &str,
    before_open: &mut dyn FnMut(),
) -> Result<Vec<EnvironmentDirEntry>, String> {
    state.with_authorized_existing(path, label, |real| {
        let dir_fd = open_bound_root_fd(&real, before_open)
            .map_err(|error| errcode::with_context(label, &error))?;
        let proc_path = Path::new("/proc/self/fd").join(dir_fd.as_raw_fd().to_string());
        let mut entries = Vec::new();
        for (index, entry) in fs::read_dir(&proc_path)
            .map_err(|error| errcode::label_error(label, &error))?
            .enumerate()
        {
            if index >= MAX_ENVIRONMENT_DIR_ENTRIES {
                return Err(errcode::with_detail(errcode::SIZE_LIMIT, label));
            }
            let entry = entry.map_err(|error| errcode::label_error(label, &error))?;
            let file_type = entry
                .file_type()
                .map_err(|error| errcode::label_error(label, &error))?;
            entries.push(EnvironmentDirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                is_directory: file_type.is_dir(),
                is_symlink: file_type.is_symlink(),
            });
        }
        Ok(entries)
    })
}

/// Kanonischer Pfad und `(dev, ino)` zur Library-Deduplizierung.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub(crate) struct PathIdentity {
    pub realpath: String,
    pub dev: String,
    pub ino: String,
}

/// Liefert kanonischen Pfad und `(dev, ino)` zur Library-Deduplizierung.
/// Nutzt `canonicalize_no_symlink()` (Symlink-Guard auf dem roh-input vor dem
/// Realpath). async + spawn_blocking: metadata ist Dateisystem-I/O und darf
/// keinen Command-Thread blockieren.
#[tauri::command]
pub async fn path_identity(
    state: State<'_, EnvironmentState>,
    path: String,
) -> Result<PathIdentity, crate::commands::errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || {
        state.with_authorized_existing(&path, "path_identity", |real| {
            let md = fs::metadata(&real).map_err(|error| {
                errcode::with_detail(
                    errcode::code_for_io(&error),
                    format!("path_identity: {error}"),
                )
            })?;
            use std::os::unix::fs::MetadataExt;
            let identity = (md.dev().to_string(), md.ino().to_string());
            Ok(PathIdentity {
                realpath: real.to_string_lossy().into_owned(),
                dev: identity.0,
                ino: identity.1,
            })
        })
    })
    .await
    .map_err(crate::commands::errcode::AppError::from_text)
}

#[cfg(test)]
#[path = "environment_io_tests.rs"]
mod tests;
