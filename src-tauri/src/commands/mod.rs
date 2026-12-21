// rust-commands für operationen außerhalb des webviews.
//
// die anwendung ist linux-only: gebaut und geprüft wird ausschließlich
// `target_os = "linux"`; `lib.rs` erzwingt das mit `compile_error!` (r-12).

pub(crate) mod cleanup;
pub(crate) mod compat_auth;
pub(crate) mod delete_claim;
pub(crate) mod delete_inspect;
pub(crate) mod delete_ops;
pub(crate) mod delete_usage;
pub(crate) mod diagnostics;
pub(crate) mod discovery;
pub(crate) mod download;
pub(crate) mod environment_io;
pub(crate) mod errcode;
pub(crate) mod external;
pub(crate) mod extract;
pub(crate) mod fd;
pub(crate) mod ge_confirm;
pub(crate) mod ge_install;
pub(crate) mod http_get;
pub(crate) mod libraryfolders;
pub(crate) mod limits;
pub(crate) mod manifest;
pub(crate) mod measure;
pub(crate) mod orphan_saves;
pub(crate) mod path;
pub(crate) mod prefix;
pub(crate) mod prefix_batch;
pub(crate) mod prefix_meta;
pub(crate) mod scope;
pub(crate) mod settings;
pub(crate) mod shortcuts_bin;
pub(crate) mod steam;
pub(crate) mod steam_backups;
pub(crate) mod steam_layout;
pub(crate) mod steam_process;
pub(crate) mod trash_restore;
pub(crate) mod vdf_patch;
pub(crate) mod write_gate;

/// spawn_blocking + join-handle-fehler -> AppError. die sync-commands laufen
/// bei tauri v2 auf dem main-thread, blockierende IO gehört in den
/// blocking-pool (batch C1).
///
/// 3.5: ein JoinError ist ein ausgefallener pool (panic/abbruch), kein
/// fachlicher Fehler des commands; er trägt deshalb `unavailable` mit dem
/// JoinError als detail statt eines rohtextes.
pub(crate) async fn spawn_blocking_io<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, errcode::AppError> + Send + 'static,
) -> Result<T, errcode::AppError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "test_util.rs"]
pub(crate) mod test_util;
