use crate::commands::errcode;
use crate::commands::fd::{self, DirEntryKind};
use crate::commands::prefix_batch::{self, CompatdataBatch, DirOpenOutcome};
use crate::commands::scope::EnvironmentState;
use crate::commands::spawn_blocking_io;
use std::ffi::OsStr;
use std::fs;
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use tauri::State;

pub const MAX_ORPHAN_SAVE_BATCH: usize = 512;
pub(crate) const MAX_ORPHAN_SAVE_ENTRIES: usize = 5_000;
pub(crate) const MAX_ORPHAN_SAVE_DEPTH: usize = 8;

const OPTIONAL_PREFIX_CHAIN: [&str; 4] = ["pfx", "drive_c", "users", "steamuser"];

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanSaveRequest {
    pub app_id: u32,
    pub library: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OrphanSaveState {
    Found,
    Empty,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanSaveHint {
    pub app_id: u32,
    pub library: String,
    pub state: OrphanSaveState,
    pub file_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_modified_secs: Option<u64>,
}

impl OrphanSaveHint {
    fn unknown(app_id: u32, library: String) -> Self {
        Self {
            app_id,
            library,
            state: OrphanSaveState::Unknown,
            file_count: 0,
            latest_modified_secs: None,
        }
    }

    fn empty(app_id: u32, library: String) -> Self {
        Self {
            app_id,
            library,
            state: OrphanSaveState::Empty,
            file_count: 0,
            latest_modified_secs: None,
        }
    }
}

struct WalkBudget {
    visited_entries: usize,
    file_count: u32,
    latest_modified_secs: Option<u64>,
    max_entries: usize,
    max_depth: usize,
}

fn walk_save_dir(dir_fd: &impl AsRawFd, depth: usize, budget: &mut WalkBudget) -> Result<(), ()> {
    if depth > budget.max_depth {
        return Err(());
    }
    let proc_path = Path::new("/proc/self/fd").join(dir_fd.as_raw_fd().to_string());
    let rd = fs::read_dir(&proc_path).map_err(|_| ())?;
    for entry in rd {
        let entry = entry.map_err(|_| ())?;
        budget.visited_entries = budget.visited_entries.saturating_add(1);
        if budget.visited_entries > budget.max_entries {
            return Err(());
        }
        let name = entry.file_name();
        let snap = fd::entry_snapshot_at(dir_fd.as_raw_fd(), name.as_os_str()).map_err(|_| ())?;
        match snap.kind {
            DirEntryKind::Symlink => return Err(()),
            DirEntryKind::Directory => {
                let child_fd =
                    fd::open_dir_at(dir_fd.as_raw_fd(), name.as_os_str()).map_err(|_| ())?;
                let actual = fd::fd_identity(child_fd.as_raw_fd()).map_err(|_| ())?;
                if actual != snap.identity {
                    return Err(());
                }
                walk_save_dir(&child_fd, depth + 1, budget)?;
            }
            DirEntryKind::Other if snap.is_regular_file => {
                budget.file_count = budget.file_count.checked_add(1).ok_or(())?;
                if let Some(secs) = snap.modified_secs {
                    budget.latest_modified_secs = Some(
                        budget
                            .latest_modified_secs
                            .map_or(secs, |prev| prev.max(secs)),
                    );
                }
            }
            DirEntryKind::Other => {}
        }
    }
    Ok(())
}

fn walk_optional_subtree(
    parent_fd: RawFd,
    name: &OsStr,
    budget: &mut WalkBudget,
) -> Result<(), ()> {
    match prefix_batch::open_dir_checked(parent_fd, name) {
        DirOpenOutcome::Missing => Ok(()),
        DirOpenOutcome::Symlink | DirOpenOutcome::Unreadable => Err(()),
        DirOpenOutcome::Opened(root_fd) => walk_save_dir(&root_fd, 0, budget),
    }
}

fn inspect_orphan_app(
    compatdata_fd: RawFd,
    app_id: u32,
    library: String,
    max_entries: usize,
    max_depth: usize,
) -> OrphanSaveHint {
    let app_name = app_id.to_string();
    let mut current_fd = match prefix_batch::open_dir_checked(compatdata_fd, OsStr::new(&app_name))
    {
        DirOpenOutcome::Opened(fd) => fd,
        DirOpenOutcome::Missing | DirOpenOutcome::Symlink | DirOpenOutcome::Unreadable => {
            return OrphanSaveHint::unknown(app_id, library);
        }
    };

    for segment in OPTIONAL_PREFIX_CHAIN {
        match prefix_batch::open_dir_checked(current_fd.as_raw_fd(), OsStr::new(segment)) {
            DirOpenOutcome::Opened(next_fd) => current_fd = next_fd,
            DirOpenOutcome::Missing => return OrphanSaveHint::empty(app_id, library),
            DirOpenOutcome::Symlink | DirOpenOutcome::Unreadable => {
                return OrphanSaveHint::unknown(app_id, library);
            }
        }
    }

    let steamuser_fd = current_fd;
    let mut budget = WalkBudget {
        visited_entries: 0,
        file_count: 0,
        latest_modified_secs: None,
        max_entries,
        max_depth,
    };

    if walk_optional_subtree(
        steamuser_fd.as_raw_fd(),
        OsStr::new("Documents"),
        &mut budget,
    )
    .is_err()
    {
        return OrphanSaveHint::unknown(app_id, library);
    }

    match prefix_batch::open_dir_checked(steamuser_fd.as_raw_fd(), OsStr::new("AppData")) {
        DirOpenOutcome::Missing => {}
        DirOpenOutcome::Symlink | DirOpenOutcome::Unreadable => {
            return OrphanSaveHint::unknown(app_id, library);
        }
        DirOpenOutcome::Opened(appdata_fd) => {
            if walk_optional_subtree(appdata_fd.as_raw_fd(), OsStr::new("Roaming"), &mut budget)
                .is_err()
                || walk_optional_subtree(appdata_fd.as_raw_fd(), OsStr::new("Local"), &mut budget)
                    .is_err()
                || walk_optional_subtree(
                    appdata_fd.as_raw_fd(),
                    OsStr::new("LocalLow"),
                    &mut budget,
                )
                .is_err()
            {
                return OrphanSaveHint::unknown(app_id, library);
            }
        }
    }

    if walk_optional_subtree(
        steamuser_fd.as_raw_fd(),
        OsStr::new("Saved Games"),
        &mut budget,
    )
    .is_err()
    {
        return OrphanSaveHint::unknown(app_id, library);
    }

    if budget.file_count == 0 {
        OrphanSaveHint::empty(app_id, library)
    } else {
        OrphanSaveHint {
            app_id,
            library,
            state: OrphanSaveState::Found,
            file_count: budget.file_count,
            latest_modified_secs: budget.latest_modified_secs,
        }
    }
}

struct OrphanSaveLimits {
    max_entries: usize,
    max_depth: usize,
}

struct OrphanSaveBatch;

impl CompatdataBatch for OrphanSaveBatch {
    type Entry = OrphanSaveRequest;
    type Item = OrphanSaveHint;
    type Context = OrphanSaveLimits;

    const MAX_BATCH: usize = MAX_ORPHAN_SAVE_BATCH;
    const BATCH_DETAIL: &'static str = "orphan save batch";
    const ITEM_MESSAGE: &'static str = "every request entry produces an OrphanSaveHint";

    fn app_id(entry: &Self::Entry) -> u32 {
        entry.app_id
    }

    fn library(entry: &Self::Entry) -> &str {
        &entry.library
    }

    fn invalid_item(app_id: u32, library: String) -> Self::Item {
        OrphanSaveHint::unknown(app_id, library)
    }

    fn library_open_error_item(
        _error: &errcode::AppError,
        app_id: u32,
        library: String,
    ) -> Self::Item {
        OrphanSaveHint::unknown(app_id, library)
    }

    fn dir_failure_item(_outcome: &DirOpenOutcome, app_id: u32, library: String) -> Self::Item {
        OrphanSaveHint::unknown(app_id, library)
    }

    fn inspect_app(
        compatdata_fd: RawFd,
        app_id: u32,
        library: String,
        context: &Self::Context,
    ) -> Self::Item {
        inspect_orphan_app(
            compatdata_fd,
            app_id,
            library,
            context.max_entries,
            context.max_depth,
        )
    }
}

pub(crate) fn inspect_orphan_saves_with_limits(
    state: &EnvironmentState,
    entries: Vec<OrphanSaveRequest>,
    max_entries: usize,
    max_depth: usize,
) -> Result<Vec<OrphanSaveHint>, errcode::AppError> {
    prefix_batch::run_compatdata_batch::<OrphanSaveBatch>(
        state,
        entries,
        &OrphanSaveLimits {
            max_entries,
            max_depth,
        },
    )
}

pub(crate) fn inspect_orphan_saves_with_state(
    state: &EnvironmentState,
    entries: Vec<OrphanSaveRequest>,
) -> Result<Vec<OrphanSaveHint>, errcode::AppError> {
    inspect_orphan_saves_with_limits(
        state,
        entries,
        MAX_ORPHAN_SAVE_ENTRIES,
        MAX_ORPHAN_SAVE_DEPTH,
    )
}

#[tauri::command]
pub async fn inspect_orphan_saves(
    state: State<'_, EnvironmentState>,
    entries: Vec<OrphanSaveRequest>,
) -> Result<Vec<OrphanSaveHint>, errcode::AppError> {
    let state = state.inner().clone();
    spawn_blocking_io(move || inspect_orphan_saves_with_state(&state, entries)).await
}

#[cfg(test)]
#[path = "orphan_saves_tests.rs"]
mod tests;
