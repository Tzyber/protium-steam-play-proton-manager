use crate::commands::errcode;
use crate::commands::fd::{self, DirEntryKind};
use crate::commands::scope::EnvironmentState;
use crate::commands::spawn_blocking_io;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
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

enum DirOpenOutcome {
    Opened(OwnedFd),
    Missing,
    Failed,
}

struct WalkBudget {
    visited_entries: usize,
    file_count: u32,
    latest_modified_secs: Option<u64>,
    max_entries: usize,
    max_depth: usize,
}

fn open_dir_with(
    parent_fd: RawFd,
    name: &OsStr,
    opener: impl FnOnce(RawFd) -> io::Result<OwnedFd>,
) -> DirOpenOutcome {
    let snap = match fd::entry_snapshot_at(parent_fd, name) {
        Ok(snap) => snap,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DirOpenOutcome::Missing,
        Err(_) => return DirOpenOutcome::Failed,
    };
    if snap.kind != DirEntryKind::Directory {
        return DirOpenOutcome::Failed;
    }
    let dir_fd = match opener(parent_fd) {
        Ok(dir_fd) => dir_fd,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DirOpenOutcome::Missing,
        Err(_) => return DirOpenOutcome::Failed,
    };
    match fd::fd_identity(dir_fd.as_raw_fd()) {
        Ok(identity) if identity == snap.identity => DirOpenOutcome::Opened(dir_fd),
        _ => DirOpenOutcome::Failed,
    }
}

fn open_dir_checked(parent_fd: RawFd, name: &OsStr) -> DirOpenOutcome {
    open_dir_with(parent_fd, name, |parent| fd::open_dir_at(parent, name))
}

fn open_steamapps_checked(library_fd: RawFd) -> DirOpenOutcome {
    open_dir_with(library_fd, OsStr::new("steamapps"), fd::open_steamapps_fd)
}

fn walk_save_dir(dir_fd: &OwnedFd, depth: usize, budget: &mut WalkBudget) -> Result<(), ()> {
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
    match open_dir_checked(parent_fd, name) {
        DirOpenOutcome::Missing => Ok(()),
        DirOpenOutcome::Failed => Err(()),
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
    let mut current_fd = match open_dir_checked(compatdata_fd, OsStr::new(&app_name)) {
        DirOpenOutcome::Opened(fd) => fd,
        DirOpenOutcome::Missing | DirOpenOutcome::Failed => {
            return OrphanSaveHint::unknown(app_id, library);
        }
    };

    for segment in OPTIONAL_PREFIX_CHAIN {
        match open_dir_checked(current_fd.as_raw_fd(), OsStr::new(segment)) {
            DirOpenOutcome::Opened(next_fd) => current_fd = next_fd,
            DirOpenOutcome::Missing => return OrphanSaveHint::empty(app_id, library),
            DirOpenOutcome::Failed => return OrphanSaveHint::unknown(app_id, library),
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

    match open_dir_checked(steamuser_fd.as_raw_fd(), OsStr::new("AppData")) {
        DirOpenOutcome::Missing => {}
        DirOpenOutcome::Failed => return OrphanSaveHint::unknown(app_id, library),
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

pub(crate) fn inspect_orphan_saves_with_limits(
    state: &EnvironmentState,
    entries: Vec<OrphanSaveRequest>,
    max_entries: usize,
    max_depth: usize,
) -> Result<Vec<OrphanSaveHint>, errcode::AppError> {
    if entries.len() > MAX_ORPHAN_SAVE_BATCH {
        return Err(errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "orphan save batch",
        ));
    }
    let initial_generation = state.current()?.generation;
    if entries.is_empty() {
        return Ok(Vec::new());
    }

    let mut results: Vec<Option<OrphanSaveHint>> = vec![None; entries.len()];
    let mut grouped: HashMap<String, Vec<usize>> = HashMap::new();
    let mut library_order: Vec<String> = Vec::new();

    for (index, entry) in entries.iter().enumerate() {
        if entry.app_id == 0 {
            results[index] = Some(OrphanSaveHint::unknown(0, entry.library.clone()));
            continue;
        }
        let bucket = grouped.entry(entry.library.clone()).or_insert_with(|| {
            library_order.push(entry.library.clone());
            Vec::new()
        });
        bucket.push(index);
    }

    for library in library_order {
        let Some(indices) = grouped.remove(&library) else {
            continue;
        };
        let auth_result = state.with_authorized_library(&library, |canonical_library| {
            let unknown_all = || {
                indices
                    .iter()
                    .map(|&index| {
                        (
                            index,
                            OrphanSaveHint::unknown(entries[index].app_id, library.clone()),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let Ok(library_fd) = fd::open_bound_root_fd(&canonical_library, &mut || {}) else {
                return Ok(unknown_all());
            };
            let DirOpenOutcome::Opened(steamapps_fd) =
                open_steamapps_checked(library_fd.as_raw_fd())
            else {
                return Ok(unknown_all());
            };
            let DirOpenOutcome::Opened(compatdata_fd) =
                open_dir_checked(steamapps_fd.as_raw_fd(), OsStr::new("compatdata"))
            else {
                return Ok(unknown_all());
            };
            Ok(indices
                .iter()
                .map(|&index| {
                    (
                        index,
                        inspect_orphan_app(
                            compatdata_fd.as_raw_fd(),
                            entries[index].app_id,
                            library.clone(),
                            max_entries,
                            max_depth,
                        ),
                    )
                })
                .collect())
        });

        match auth_result {
            Ok(batch) => {
                for (index, item) in batch {
                    results[index] = Some(item);
                }
            }
            Err(error)
                if error.has_code(errcode::UNAVAILABLE)
                    || error.has_code(errcode::TARGET_CHANGED) =>
            {
                return Err(error);
            }
            Err(_) => {
                for index in indices {
                    results[index] = Some(OrphanSaveHint::unknown(
                        entries[index].app_id,
                        library.clone(),
                    ));
                }
            }
        }
    }

    if state.current()?.generation != initial_generation {
        return Err(errcode::AppError::with_detail(
            errcode::TARGET_CHANGED,
            "environment snapshot replaced during operation",
        ));
    }

    Ok(results
        .into_iter()
        .map(|item| item.expect("every request entry produces an OrphanSaveHint"))
        .collect())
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
