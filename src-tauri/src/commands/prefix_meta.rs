use crate::commands::errcode;
use crate::commands::fd::{self, DirEntryKind};
use crate::commands::prefix_batch::{self, CompatdataBatch, DirOpenOutcome};
use crate::commands::scope::EnvironmentState;
use crate::commands::spawn_blocking_io;
use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use tauri::State;

pub const MAX_PREFIX_VERSION_ENTRIES: usize = 4096;
const MAX_PREFIX_META_BYTES: u64 = 4096;
const MAX_META_VALUE_BYTES: usize = 128;

const TOOL_DIR_MARKERS: [&str; 2] = ["/compatibilitytools.d/", "/steamapps/common/"];

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefixVersionRequest {
    pub app_id: u32,
    pub library: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PrefixMetaState {
    Ok,
    Missing,
    Unreadable,
    Unclear,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefixVersion {
    pub app_id: u32,
    pub library: String,
    pub state: PrefixMetaState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_dir: Option<String>,
}

impl PrefixVersion {
    fn empty_state(app_id: u32, library: String, state: PrefixMetaState) -> Self {
        Self {
            app_id,
            library,
            state,
            version: None,
            tool_dir: None,
        }
    }
}

enum MetaFileRead {
    Content(String),
    Missing,
    Symlink,
    Unreadable,
}

fn is_safe_meta_value(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_META_VALUE_BYTES
        && value != "."
        && value != ".."
        && !value.contains('/')
        && !value.contains('\\')
        && value.chars().all(|ch| !ch.is_control())
}

pub(crate) fn parse_version_text(content: &str) -> Option<String> {
    let first = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    is_safe_meta_value(first).then(|| first.to_string())
}

/// Extrahiert ausschliesslich das einzelne Tool-Verzeichnissegment aus
/// `config_info` (Roadmap Abschnitt P). Rohpfade verlassen Rust nie.
pub(crate) fn parse_config_info_tool_dir(content: &str) -> Result<Option<String>, ()> {
    let mut found: Option<&str> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        let normalized = trimmed
            .strip_prefix("/run/host")
            .filter(|rest| rest.starts_with('/'))
            .unwrap_or(trimmed);

        if !normalized.starts_with('/') {
            continue;
        }
        if !TOOL_DIR_MARKERS
            .iter()
            .any(|marker| normalized.contains(marker))
        {
            continue;
        }
        if normalized.split('/').any(|segment| segment == "..") {
            return Err(());
        }

        for marker in TOOL_DIR_MARKERS {
            for (index, _) in normalized.match_indices(marker) {
                let after = &normalized[index + marker.len()..];
                let Some((segment, rest)) = after.split_once('/') else {
                    continue;
                };
                let valid_suffix = rest == "files"
                    || rest.starts_with("files/")
                    || rest == "dist"
                    || rest.starts_with("dist/");
                if !valid_suffix {
                    continue;
                }
                if !is_safe_meta_value(segment) {
                    return Err(());
                }
                match found {
                    None => found = Some(segment),
                    Some(previous) if previous == segment => {}
                    Some(_) => return Err(()),
                }
            }
        }
    }

    Ok(found.map(str::to_string))
}

fn read_meta_file_at(app_fd: RawFd, name: &OsStr, label: &str) -> MetaFileRead {
    let snap = match fd::entry_snapshot_at(app_fd, name) {
        Ok(snap) => snap,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return MetaFileRead::Missing,
        Err(_) => return MetaFileRead::Unreadable,
    };
    match snap.kind {
        DirEntryKind::Symlink => return MetaFileRead::Symlink,
        DirEntryKind::Directory => return MetaFileRead::Unreadable,
        DirEntryKind::Other if !snap.is_regular_file => return MetaFileRead::Unreadable,
        DirEntryKind::Other => {}
    }
    let mut file = match fd::open_file_at(app_fd, name) {
        Ok(file) => file,
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => return MetaFileRead::Symlink,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return MetaFileRead::Missing,
        Err(_) => return MetaFileRead::Unreadable,
    };
    match fd::fd_identity(file.as_raw_fd()) {
        Ok(identity) if identity == snap.identity => {}
        _ => return MetaFileRead::Symlink,
    }
    match fd::read_fd_text(&mut file, label, MAX_PREFIX_META_BYTES) {
        Ok(text) => MetaFileRead::Content(text),
        Err(_) => MetaFileRead::Unreadable,
    }
}

fn inspect_prefix_meta_at(compatdata_fd: RawFd, app_id: u32, library: String) -> PrefixVersion {
    let app_name = app_id.to_string();
    let app_fd = match prefix_batch::open_dir_checked(compatdata_fd, OsStr::new(&app_name)) {
        DirOpenOutcome::Opened(fd) => fd,
        DirOpenOutcome::Missing => {
            return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Missing);
        }
        DirOpenOutcome::Symlink => {
            return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unclear);
        }
        DirOpenOutcome::Unreadable => {
            return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unreadable);
        }
    };

    let version_read = read_meta_file_at(app_fd.as_raw_fd(), OsStr::new("version"), "version");
    let config_read =
        read_meta_file_at(app_fd.as_raw_fd(), OsStr::new("config_info"), "config_info");

    if matches!(version_read, MetaFileRead::Symlink) || matches!(config_read, MetaFileRead::Symlink)
    {
        return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unclear);
    }
    if matches!(version_read, MetaFileRead::Unreadable)
        || matches!(config_read, MetaFileRead::Unreadable)
    {
        return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unreadable);
    }
    if matches!(version_read, MetaFileRead::Missing) && matches!(config_read, MetaFileRead::Missing)
    {
        return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Missing);
    }

    let version = match version_read {
        MetaFileRead::Content(text) => parse_version_text(&text),
        MetaFileRead::Missing | MetaFileRead::Symlink | MetaFileRead::Unreadable => None,
    };
    let tool_dir = match config_read {
        MetaFileRead::Content(text) => match parse_config_info_tool_dir(&text) {
            Ok(tool_dir) => tool_dir,
            Err(()) => {
                return PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unclear);
            }
        },
        MetaFileRead::Missing | MetaFileRead::Symlink | MetaFileRead::Unreadable => None,
    };

    if version.is_some() || tool_dir.is_some() {
        PrefixVersion {
            app_id,
            library,
            state: PrefixMetaState::Ok,
            version,
            tool_dir,
        }
    } else {
        PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unclear)
    }
}

struct PrefixMetaBatch;

impl CompatdataBatch for PrefixMetaBatch {
    type Entry = PrefixVersionRequest;
    type Item = PrefixVersion;
    type Context = ();

    const MAX_BATCH: usize = MAX_PREFIX_VERSION_ENTRIES;
    const BATCH_DETAIL: &'static str = "prefix version batch";
    const ITEM_MESSAGE: &'static str = "every request entry produces a PrefixVersion";

    fn app_id(entry: &Self::Entry) -> u32 {
        entry.app_id
    }

    fn library(entry: &Self::Entry) -> &str {
        &entry.library
    }

    fn invalid_item(app_id: u32, library: String) -> Self::Item {
        PrefixVersion::empty_state(app_id, library, PrefixMetaState::Unclear)
    }

    fn library_open_error_item(
        error: &errcode::AppError,
        app_id: u32,
        library: String,
    ) -> Self::Item {
        let state = if error.has_code(errcode::TARGET_CHANGED) {
            PrefixMetaState::Unclear
        } else if error.has_code(errcode::NOT_FOUND) {
            PrefixMetaState::Missing
        } else {
            PrefixMetaState::Unreadable
        };
        PrefixVersion::empty_state(app_id, library, state)
    }

    fn dir_failure_item(outcome: &DirOpenOutcome, app_id: u32, library: String) -> Self::Item {
        let state = match outcome {
            DirOpenOutcome::Missing => PrefixMetaState::Missing,
            DirOpenOutcome::Symlink => PrefixMetaState::Unclear,
            DirOpenOutcome::Unreadable | DirOpenOutcome::Opened(_) => PrefixMetaState::Unreadable,
        };
        PrefixVersion::empty_state(app_id, library, state)
    }

    fn inspect_app(
        compatdata_fd: RawFd,
        app_id: u32,
        library: String,
        _context: &Self::Context,
    ) -> Self::Item {
        inspect_prefix_meta_at(compatdata_fd, app_id, library)
    }
}

pub(crate) fn read_prefix_versions_with_state(
    state: &EnvironmentState,
    entries: Vec<PrefixVersionRequest>,
) -> Result<Vec<PrefixVersion>, errcode::AppError> {
    prefix_batch::run_compatdata_batch::<PrefixMetaBatch>(state, entries, &())
}

#[tauri::command]
pub async fn read_prefix_versions(
    state: State<'_, EnvironmentState>,
    entries: Vec<PrefixVersionRequest>,
) -> Result<Vec<PrefixVersion>, errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || read_prefix_versions_with_state(&state, entries)).await
}

#[cfg(test)]
#[path = "prefix_meta_tests.rs"]
mod tests;
