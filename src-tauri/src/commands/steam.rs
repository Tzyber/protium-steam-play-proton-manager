// Steam-Config-Commands: Startoptionen und Compat-Tool über das Write-Gate
// (write_gate.rs) sowie die Backup-Liste.

use std::fs;
use std::path::{Path, PathBuf};

use tauri::Manager;

use crate::commands::compat_auth::is_authorized_compat_tool;
use crate::commands::errcode;
#[cfg(target_os = "linux")]
use crate::commands::fd::open_bound_root_fd;
use crate::commands::path::sanitize_path;
use crate::commands::scope::EnvironmentState;
use crate::commands::spawn_blocking_io;
use crate::commands::steam_layout;
use crate::commands::steam_process::is_steam_running_sync;
use crate::commands::vdf_patch;
use crate::commands::write_gate::{apply_write_gate, canonical_allowed_steam_root, ensure_size};

/// steam-schreibweise der compat-tool-priority im mapping.
const STEAM_COMPAT_PRIORITY: &str = "250";

/// Gedeckelter Eingabewert des Write-Gate-IPC. Der Wert wird gepatcht,
/// mehrfach kopiert und landet in der Config; ein beliebig großer String ist
/// weder ein realistischer Startoptionen-Wert noch ein realistischer Toolname.
const MAX_PATCH_VALUE_BYTES: u64 = 16 * 1024;

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum WriteResult {
    Written,
    Unchanged,
}

/// Der gemeinsame Prolog beider Steam-Schreibpfade (FR-1, 1.9/6.3): Pfad-
/// prüfung, optionale Account-Prüfung, App-ID, Eingabegröße, Prozess-Vorprüfung,
/// Root-Bindung, Ziel-Kanonisierung und Write-Gate laufen in genau dieser
/// Reihenfolge. `target` baut der Aufrufer aus `allowed_steam_root`;
/// `canonical_allowed_steam_root` belegt, dass der gebundene Root genau dieser
/// kanonische Snapshot-Root ist. Die Patch-Closure bekommt das kanonisierte
/// Ziel, damit `save_compat_tool` seine Tool-Autorität daran bindet.
pub(super) struct GuardedWriteRequest<'a, F, P>
where
    F: FnMut() -> Result<bool, String>,
    P: FnOnce(&Path, &str) -> Result<Option<String>, String>,
{
    pub(super) steam_root: &'a str,
    pub(super) allowed_steam_root: &'a Path,
    pub(super) backup_dir: &'a Path,
    /// `None`: dieser Pfad hat keinen Account (Compat-Tool).
    pub(super) account_id: Option<&'a str>,
    pub(super) app_id: u32,
    pub(super) value: &'a str,
    pub(super) value_label: &'a str,
    pub(super) target: PathBuf,
    pub(super) backup_name: Box<dyn Fn(u128) -> String + 'a>,
    pub(super) process_reader: &'a mut F,
    pub(super) patch: P,
}

pub(super) fn run_guarded_write<F, P>(
    request: GuardedWriteRequest<'_, F, P>,
) -> Result<WriteResult, String>
where
    F: FnMut() -> Result<bool, String>,
    P: FnOnce(&Path, &str) -> Result<Option<String>, String>,
{
    let GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id,
        app_id,
        value,
        value_label,
        target,
        backup_name,
        process_reader,
        patch,
    } = request;
    sanitize_path(steam_root, "steam root")?;
    // Der Account-Check gilt nur für den Launch-Pfad; `None` heißt: dieser
    // Pfad hat keinen Account (FR-1).
    let is_invalid_account = |id: &str| id.parse::<u64>().map_or(true, |value| value == 0);
    if account_id.is_some_and(is_invalid_account) {
        return Err(errcode::INVALID_ACCOUNT_ID.into());
    }
    crate::commands::scope::parse_app_id(&app_id.to_string())
        .map_err(|error| errcode::with_detail(errcode::INVALID_APPID, error))?;
    ensure_size(value, MAX_PATCH_VALUE_BYTES, value_label)?;
    if process_reader()? {
        return Err(errcode::STEAM_RUNNING.into());
    }
    let root = canonical_allowed_steam_root(steam_root, allowed_steam_root)?;
    let canon = fs::canonicalize(&target).map_err(|e| {
        errcode::with_detail(
            errcode::NOT_FOUND,
            format!("write target canonicalize: {e}"),
        )
    })?;
    apply_write_gate(
        &canon,
        &root,
        backup_dir,
        backup_name,
        process_reader,
        |original| patch(&canon, original),
    )
}

pub(super) fn save_launch_options_inner<F>(
    steam_root: &str,
    account_id: &str,
    app_id: u32,
    launch_options: &str,
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, String>
where
    F: FnMut() -> Result<bool, String>,
{
    let app_id_str = app_id.to_string();
    run_guarded_write(GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id: Some(account_id),
        app_id,
        value: launch_options,
        value_label: "launch options",
        target: steam_layout::localconfig_vdf(allowed_steam_root, account_id),
        backup_name: Box::new(move |timestamp| format!("localconfig-{account_id}-{timestamp}.vdf")),
        process_reader,
        patch: |_canon: &Path, original: &str| {
            let path = [
                "UserLocalConfigStore",
                "Software",
                "Valve",
                "Steam",
                "Apps",
                &app_id_str,
                "LaunchOptions",
            ];
            let current_val = vdf_patch::get_vdf_value(original, &path)?;

            if launch_options.trim().is_empty() {
                if current_val.is_none() {
                    return Ok(None);
                }
                return Ok(Some(vdf_patch::remove_vdf_entry(original, &path)?));
            }
            if current_val.as_deref() == Some(launch_options) {
                return Ok(None);
            }
            Ok(Some(vdf_patch::set_vdf_value(
                original,
                &path,
                launch_options,
            )?))
        },
    })
}

pub(super) fn save_compat_tool_inner<F>(
    steam_root: &str,
    app_id: u32,
    tool_name: Option<&str>,
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, String>
where
    F: FnMut() -> Result<bool, String>,
{
    let app_id_str = app_id.to_string();
    run_guarded_write(GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id: None,
        app_id,
        value: tool_name.unwrap_or_default(),
        value_label: "compat tool name",
        target: steam_layout::config_vdf(allowed_steam_root),
        backup_name: Box::new(move |timestamp| format!("config-{app_id}-{timestamp}.vdf")),
        process_reader,
        patch: |target: &Path, original: &str| {
            // INV-7: die tool-autorität wird am schreibziel gebunden, nicht am
            // übergebenen root. ein präpariertes root mit eigenem
            // compatibilitytools.d und einem config-symlink aufs echte
            // verzeichnis würde sonst beliebige tool-namen autorisieren,
            // während die echte config.vdf geschrieben wird.
            let auth_root = target
                .parent()
                .and_then(Path::parent)
                .ok_or_else(|| String::from(errcode::NOT_A_STEAM_CONFIG))?;
            #[cfg(target_os = "linux")]
            let steam_root_fd = open_bound_root_fd(auth_root, &mut || {})?;
            let base = steam_layout::compat_tool_mapping_path(&app_id_str);
            let mut name_path = base.clone();
            name_path.push(steam_layout::NAME);
            let current_name = vdf_patch::get_vdf_value(original, &name_path)?;

            match tool_name {
                None | Some("default") => {
                    if current_name.is_none() {
                        return Ok(None);
                    }
                    Ok(Some(vdf_patch::remove_vdf_entry(original, &base)?))
                }
                Some(tool) => {
                    if !is_authorized_compat_tool(auth_root, &steam_root_fd, tool)? {
                        return Err(errcode::UNKNOWN_TOOL.into());
                    }
                    if current_name.as_deref() == Some(tool) {
                        return Ok(None);
                    }
                    let mut p = vdf_patch::set_vdf_value(original, &name_path, tool)?;
                    let mut config_path = base.to_vec();
                    config_path.push("config");
                    p = vdf_patch::set_vdf_value(&p, &config_path, "")?;
                    let mut priority_path = base.to_vec();
                    priority_path.push("priority");
                    p = vdf_patch::set_vdf_value(&p, &priority_path, STEAM_COMPAT_PRIORITY)?;
                    Ok(Some(p))
                }
            }
        },
    })
}

/// Meldung für eine fehlgeschlagene pfadbeschaffung der tauri-commands
/// (home/app-cache). Der code `unavailable` ist der belegte präzedenzfall aus
/// `open_backups_folder`; der rohe satz der runtime ist kein vertrag (A-04).
fn path_resolution_error(label: &str, error: impl std::fmt::Display) -> String {
    errcode::with_detail(
        errcode::UNAVAILABLE,
        format!("cannot resolve {label}: {error}"),
    )
}

/// Schreibt die startoptionen der app über das write-gate in die
/// `localconfig.vdf` des accounts.
async fn save_launch_options_cmd(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    account_id: String,
    app_id: u32,
    launch_options: String,
) -> Result<WriteResult, String> {
    let backup_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| path_resolution_error("app cache dir", e))?;
    let env = env.inner().clone();
    spawn_blocking_io(move || {
        let allowed_root = env.current()?.steam_root;
        let mut process_reader = || is_steam_running_sync();
        save_launch_options_inner(
            &steam_root,
            &account_id,
            app_id,
            &launch_options,
            &backup_dir,
            &allowed_root,
            &mut process_reader,
        )
    })
    .await
}

#[tauri::command]
pub async fn save_launch_options(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    account_id: String,
    app_id: u32,
    launch_options: String,
) -> Result<WriteResult, errcode::AppError> {
    save_launch_options_cmd(app, env, steam_root, account_id, app_id, launch_options)
        .await
        .map_err(errcode::AppError::from_text)
}

async fn save_compat_tool_cmd(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    app_id: u32,
    tool_name: Option<String>,
) -> Result<WriteResult, String> {
    let backup_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| path_resolution_error("app cache dir", e))?;
    let env = env.inner().clone();
    spawn_blocking_io(move || {
        let allowed_root = env.current()?.steam_root;
        let mut process_reader = || is_steam_running_sync();
        save_compat_tool_inner(
            &steam_root,
            app_id,
            tool_name.as_deref(),
            &backup_dir,
            &allowed_root,
            &mut process_reader,
        )
    })
    .await
}

#[tauri::command]
pub async fn save_compat_tool(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    app_id: u32,
    tool_name: Option<String>,
) -> Result<WriteResult, errcode::AppError> {
    save_compat_tool_cmd(app, env, steam_root, app_id, tool_name)
        .await
        .map_err(errcode::AppError::from_text)
}

/// Art eines config-backups. Der Wire-Name (`localconfig`, `config`) kommt aus
/// dem serde-Rename (FR-3).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConfigBackupKind {
    Localconfig,
    Config,
}

#[derive(serde::Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConfigBackupEntry {
    pub file_name: String,
    pub kind: ConfigBackupKind,
    pub target_id: String,
    pub timestamp_ms: u64,
    pub size_bytes: u64,
}

pub(crate) fn parse_backup_file_name(name: &str) -> Option<(ConfigBackupKind, String, u64)> {
    let stem = name.strip_suffix(".vdf")?;
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let kind = match parts[0] {
        "localconfig" => ConfigBackupKind::Localconfig,
        "config" => ConfigBackupKind::Config,
        _ => return None,
    };
    let target_id = parts[1];
    if !crate::commands::scope::is_ascii_digits(target_id) {
        return None;
    }
    let timestamp_ms = parts[2].parse::<u64>().ok()?;
    Some((kind, target_id.to_string(), timestamp_ms))
}

pub(super) fn list_config_backups_in_dir(
    backup_dir: &Path,
) -> Result<Vec<ConfigBackupEntry>, String> {
    // WARUM eigene Pruefung statt prepare_app_dir: die Liste darf nichts
    // anlegen (fehlender Ordner heisst "keine Backups") und muss einen
    // symlinkten Ordner als Blockade melden.
    match fs::symlink_metadata(backup_dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(errcode::with_detail(errcode::UNAVAILABLE, error)),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(errcode::BLOCKED.into());
        }
        Ok(_) => {}
    }
    let entries =
        fs::read_dir(backup_dir).map_err(|e| errcode::with_detail(errcode::UNREADABLE, e))?;
    let mut results = Vec::new();
    for entry in entries.flatten() {
        // Ein defekter Eintrag darf die Liste nicht als Ganzes verhindern.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // 6.11: `file_type()` beschreibt den Verzeichniseintrag selbst, folgt
        // also keinem Symlink. Ein Symlink auf eine fremde Datei ist kein
        // Backup, auch wenn sein Name passt.
        if !file_type.is_file() {
            continue;
        }
        // Kein `entry.metadata()`: das hängt zwar ebenfalls am Eintrag, die
        // Größe kommt aber ausdrücklich ohne Folge aus `symlink_metadata`. Ein
        // zwischen Klassifikation und Stat getauschter Eintrag bleibt damit
        // ein Nicht-Datei-Fall und wird übersprungen.
        let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if let Some((kind, target_id, timestamp_ms)) = parse_backup_file_name(&file_name) {
            results.push(ConfigBackupEntry {
                file_name,
                kind,
                target_id,
                timestamp_ms,
                size_bytes: metadata.len(),
            });
        }
    }
    results.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp_ms));
    Ok(results)
}

async fn list_config_backups_cmd(app: tauri::AppHandle) -> Result<Vec<ConfigBackupEntry>, String> {
    let backup_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| path_resolution_error("app cache dir", e))?
        .join("backups");
    spawn_blocking_io(move || list_config_backups_in_dir(&backup_dir)).await
}

#[tauri::command]
pub async fn list_config_backups(
    app: tauri::AppHandle,
) -> Result<Vec<ConfigBackupEntry>, errcode::AppError> {
    list_config_backups_cmd(app)
        .await
        .map_err(errcode::AppError::from_text)
}

async fn open_backups_folder_cmd(app: tauri::AppHandle) -> Result<(), String> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| errcode::with_detail(errcode::UNAVAILABLE, e))?;
    #[cfg(target_os = "linux")]
    {
        // FR-7: anlegen und verengen sind blockierende io und laufen deshalb im
        // blocking-pool, nicht auf dem Tokio-Worker.
        spawn_blocking_io(move || {
            // WARUM prepare_app_dir und nicht der Environment-Snapshot: die
            // Backups gehoeren der App, die Anzeige muss auch ohne
            // Steam-Installation funktionieren. prepare_app_dir bringt dieselbe
            // Haertung (keine Symlink-Komponenten, regulaeres Verzeichnis,
            // kanonischer Pfad, 0700). keine Wurzel heisst: der plattformpfad
            // ist unbrauchbar (interne Invariante), kein Nutzerfehler.
            let cache_root = cache_dir.parent().ok_or_else(|| {
                errcode::with_detail(errcode::UNAVAILABLE, "app cache: no parent root")
            })?;
            let backup_dir = crate::commands::scope::prepare_app_dir(
                &cache_dir.join("backups"),
                cache_root,
                "app backups",
            )?;
            crate::commands::external::open_directory_with_handler(
                &mut crate::commands::external::spawn_detached_os,
                &backup_dir,
            )
        })
        .await
    }
}

#[tauri::command]
pub async fn open_backups_folder(app: tauri::AppHandle) -> Result<(), errcode::AppError> {
    open_backups_folder_cmd(app)
        .await
        .map_err(errcode::AppError::from_text)
}

#[cfg(test)]
#[path = "steam_tests.rs"]
mod tests;
