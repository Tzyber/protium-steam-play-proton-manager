use crate::commands::errcode;
use crate::commands::fd::{self, DirEntryKind};
use crate::commands::scope::EnvironmentState;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::Path;

pub(super) enum DirOpenOutcome {
    Opened(fs::File),
    Missing,
    Symlink,
    Unreadable,
}

pub(super) fn open_dir_with(
    parent_fd: RawFd,
    name: &OsStr,
    opener: impl FnOnce(RawFd) -> io::Result<OwnedFd>,
) -> DirOpenOutcome {
    let snap = match fd::entry_snapshot_at(parent_fd, name) {
        Ok(snap) => snap,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DirOpenOutcome::Missing,
        Err(_) => return DirOpenOutcome::Unreadable,
    };
    match snap.kind {
        DirEntryKind::Symlink => return DirOpenOutcome::Symlink,
        DirEntryKind::Other => return DirOpenOutcome::Unreadable,
        DirEntryKind::Directory => {}
    }
    let dir_fd = match opener(parent_fd) {
        Ok(dir_fd) => dir_fd,
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => return DirOpenOutcome::Symlink,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DirOpenOutcome::Missing,
        Err(_) => return DirOpenOutcome::Unreadable,
    };
    match fd::fd_identity(dir_fd.as_raw_fd()) {
        Ok(identity) if identity == snap.identity => DirOpenOutcome::Opened(fs::File::from(dir_fd)),
        _ => DirOpenOutcome::Symlink,
    }
}

pub(super) fn open_dir_checked(parent_fd: RawFd, name: &OsStr) -> DirOpenOutcome {
    open_dir_with(parent_fd, name, |parent| fd::open_dir_at(parent, name))
}

pub(super) fn open_steamapps_checked(library_fd: RawFd) -> DirOpenOutcome {
    open_dir_with(library_fd, OsStr::new("steamapps"), fd::open_steamapps_fd)
}

enum OpenChainOutcome {
    Opened(fs::File),
    LibraryOpenFailed(errcode::AppError),
    DirFailed(DirOpenOutcome),
}

fn open_compatdata_chain(canonical_library: &Path) -> OpenChainOutcome {
    let library_fd = match fd::open_bound_root_fd(canonical_library, &mut || {}) {
        Ok(fd) => fd,
        Err(error) => return OpenChainOutcome::LibraryOpenFailed(error),
    };
    let steamapps_fd = match open_steamapps_checked(library_fd.as_raw_fd()) {
        DirOpenOutcome::Opened(fd) => fd,
        other => return OpenChainOutcome::DirFailed(other),
    };
    let compatdata_fd = match open_dir_checked(steamapps_fd.as_raw_fd(), OsStr::new("compatdata")) {
        DirOpenOutcome::Opened(fd) => fd,
        other => return OpenChainOutcome::DirFailed(other),
    };
    OpenChainOutcome::Opened(compatdata_fd)
}

pub(super) trait CompatdataBatch {
    type Entry;
    type Item;
    type Context;

    const MAX_BATCH: usize;
    const BATCH_DETAIL: &'static str;
    const ITEM_MESSAGE: &'static str;

    fn app_id(entry: &Self::Entry) -> u32;
    fn library(entry: &Self::Entry) -> &str;
    fn invalid_item(app_id: u32, library: String) -> Self::Item;
    fn library_open_error_item(
        error: &errcode::AppError,
        app_id: u32,
        library: String,
    ) -> Self::Item;
    fn dir_failure_item(outcome: &DirOpenOutcome, app_id: u32, library: String) -> Self::Item;
    fn inspect_app(
        compatdata_fd: RawFd,
        app_id: u32,
        library: String,
        context: &Self::Context,
    ) -> Self::Item;
}

pub(super) fn run_compatdata_batch<B: CompatdataBatch>(
    state: &EnvironmentState,
    entries: Vec<B::Entry>,
    context: &B::Context,
) -> Result<Vec<B::Item>, errcode::AppError> {
    if entries.len() > B::MAX_BATCH {
        return Err(errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            B::BATCH_DETAIL,
        ));
    }
    let initial_generation = state.current()?.generation;
    if entries.is_empty() {
        return Ok(Vec::new());
    }

    let mut results: Vec<Option<B::Item>> = (0..entries.len()).map(|_| None).collect();
    let mut grouped: HashMap<String, Vec<usize>> = HashMap::new();
    let mut library_order: Vec<String> = Vec::new();

    for (index, entry) in entries.iter().enumerate() {
        if B::app_id(entry) == 0 {
            results[index] = Some(B::invalid_item(0, B::library(entry).to_string()));
            continue;
        }
        let library = B::library(entry).to_string();
        let bucket = grouped.entry(library.clone()).or_insert_with(|| {
            library_order.push(library);
            Vec::new()
        });
        bucket.push(index);
    }

    for library in library_order {
        let Some(indices) = grouped.remove(&library) else {
            continue;
        };
        let auth_result = state.with_authorized_library(&library, |canonical_library| {
            let mut items = Vec::with_capacity(indices.len());
            match open_compatdata_chain(&canonical_library) {
                OpenChainOutcome::Opened(compatdata_fd) => {
                    for &index in &indices {
                        let app_id = B::app_id(&entries[index]);
                        items.push((
                            index,
                            B::inspect_app(
                                compatdata_fd.as_raw_fd(),
                                app_id,
                                library.clone(),
                                context,
                            ),
                        ));
                    }
                }
                OpenChainOutcome::LibraryOpenFailed(error) => {
                    for &index in &indices {
                        let app_id = B::app_id(&entries[index]);
                        items.push((
                            index,
                            B::library_open_error_item(&error, app_id, library.clone()),
                        ));
                    }
                }
                OpenChainOutcome::DirFailed(outcome) => {
                    for &index in &indices {
                        let app_id = B::app_id(&entries[index]);
                        items.push((
                            index,
                            B::dir_failure_item(&outcome, app_id, library.clone()),
                        ));
                    }
                }
            }
            Ok(items)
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
                    let app_id = B::app_id(&entries[index]);
                    results[index] = Some(B::invalid_item(app_id, library.clone()));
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
        .map(|item| item.expect(B::ITEM_MESSAGE))
        .collect())
}

#[cfg(test)]
#[path = "prefix_batch_tests.rs"]
mod tests;
