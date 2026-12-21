// Config-Backup-Commands: Liste und typisiertes Lesen von Config-Backups
// sowie das Öffnen des Backup-Ordners.

use std::collections::HashSet;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::Path;

use tauri::Manager;

use crate::commands::errcode;
use crate::commands::fd;
use crate::commands::spawn_blocking_io;
use crate::commands::steam::{path_resolution_error, LAUNCH_OPTIONS_KEY, LOCALCONFIG_APPS_PATH};
use crate::commands::steam_layout;
use crate::commands::vdf_patch;
use crate::commands::write_gate::{is_valid_account_id, MAX_CONFIG_VDF_BYTES};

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

/// Typisierte Werte eines Config-Backups (F2, INV-T): nur Compat-Zuordnungen
/// bzw. Startoptionen verlassen das Backend. `ConnectCache`-Tokens, Account-
/// Namen und fremde VDF-Blöcke kommen in dieser Struktur nicht vor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConfigBackupValues {
    Config {
        #[serde(rename = "globalDefault")]
        global_default: Option<String>,
        #[serde(rename = "compatMappings")]
        compat_mappings: std::collections::BTreeMap<u32, String>,
    },
    Localconfig {
        #[serde(rename = "accountId")]
        account_id: String,
        #[serde(rename = "launchOptions")]
        launch_options: std::collections::BTreeMap<u32, String>,
    },
}

/// Tokenbereich des Blocks unter `path` im bereits tokenisierten Strom.
/// Fehlt ein Glied oder ist der Wert kein Block, gibt es keinen Bereich.
fn vdf_block_range(
    tokens: &[vdf_patch::Token],
    path: &[&str],
) -> Result<Option<(usize, usize)>, errcode::AppError> {
    let (mut from, mut to) = (0, tokens.len());
    for key in path {
        match vdf_patch::find_entry(tokens, from, to, key)? {
            Some(entry) => match entry.block {
                Some((sub_from, sub_to)) => {
                    from = sub_from;
                    to = sub_to;
                }
                None => return Ok(None),
            },
            None => return Ok(None),
        }
    }
    Ok(Some((from, to)))
}

/// Skalarer Stringwert unter `key` in einem Tokenbereich; Block oder Abwesenheit
/// liefern `None`. Läuft auf dem gemeinsamen Strom (ein Tokenizer-Lauf je Datei).
fn vdf_scalar_in_range(
    tokens: &[vdf_patch::Token],
    from: usize,
    to: usize,
    key: &str,
) -> Result<Option<String>, errcode::AppError> {
    match vdf_patch::find_entry(tokens, from, to, key)? {
        Some(entry) => match (&entry.value.kind, entry.block) {
            (vdf_patch::TokenKind::String(value), None) => Ok(Some(value.clone())),
            _ => Ok(None),
        },
        None => Ok(None),
    }
}

/// Liest `CompatToolMapping` aus einem `config.vdf`-Backup (INV-T): `"0"`
/// wird der globale Standard, kanonische AppIDs 1..=u32::MAX werden Mappings,
/// alles andere (Tokens, Accounts, Pfade) bleibt draußen. Bei doppelten
/// AppIDs gewinnt das erste Layout, wie im TS-Lesepfad.
fn parse_config_backup_mappings(
    text: &str,
) -> Result<(Option<String>, std::collections::BTreeMap<u32, String>), errcode::AppError> {
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    enum MappingTarget {
        GlobalDefault,
        App(u32),
    }

    let tokens = vdf_patch::tokenize(text)?;
    let mut global_default: Option<String> = None;
    let mut mappings = std::collections::BTreeMap::new();
    for layout in steam_layout::COMPAT_TOOL_MAPPING_BASE_PATHS {
        let Some((from, to)) = vdf_block_range(&tokens, layout)? else {
            continue;
        };
        let mut seen_in_layout = HashSet::new();
        for entry in vdf_patch::scan_entries(&tokens, from, to)? {
            let vdf_patch::TokenKind::String(key) = &entry.key.kind else {
                continue;
            };
            let target = if steam_layout::is_global_default_compat_tool_key(key) {
                MappingTarget::GlobalDefault
            } else if let Some(app_id) = parse_canonical_app_id_u32(key) {
                MappingTarget::App(app_id)
            } else {
                continue;
            };
            if !seen_in_layout.insert(target) {
                continue;
            }
            let Some((app_from, app_to)) = entry.block else {
                continue;
            };
            let Some(name) = vdf_scalar_in_range(&tokens, app_from, app_to, steam_layout::NAME)?
            else {
                continue;
            };
            if name.trim().is_empty() {
                continue;
            }
            match target {
                MappingTarget::GlobalDefault => {
                    if global_default.is_none() {
                        global_default = Some(name);
                    }
                }
                MappingTarget::App(app_id) => {
                    mappings.entry(app_id).or_insert(name);
                }
            }
        }
    }
    Ok((global_default, mappings))
}

/// Liest `Apps/<appId>/LaunchOptions` aus einem `localconfig.vdf`-Backup
/// (INV-T). Apps ohne Startoptionen und alle übrigen Felder bleiben draußen.
fn parse_localconfig_backup_launch_options(
    text: &str,
) -> Result<std::collections::BTreeMap<u32, String>, errcode::AppError> {
    let tokens = vdf_patch::tokenize(text)?;
    let mut launch_options = std::collections::BTreeMap::new();
    let Some((from, to)) = vdf_block_range(&tokens, &LOCALCONFIG_APPS_PATH)? else {
        return Ok(launch_options);
    };
    let mut seen_apps = HashSet::new();
    for entry in vdf_patch::scan_entries(&tokens, from, to)? {
        let vdf_patch::TokenKind::String(key) = &entry.key.kind else {
            continue;
        };
        let Some(app_id) = parse_canonical_app_id_u32(key) else {
            continue;
        };
        if !seen_apps.insert(app_id) {
            continue;
        }
        let Some((app_from, app_to)) = entry.block else {
            continue;
        };
        if let Some(options) = vdf_scalar_in_range(&tokens, app_from, app_to, LAUNCH_OPTIONS_KEY)? {
            launch_options.insert(app_id, options);
        }
    }
    Ok(launch_options)
}

/// Reine numerische Account-ID eines localconfig-Backups (Auflage C-1): der
/// `-bulk`-Suffix des target_id ist ein Retention-Detail des Write-Gates,
/// nicht Teil der Account-Identität.
fn localconfig_account_id(target_id: &str) -> &str {
    target_id.strip_suffix("-bulk").unwrap_or(target_id)
}

/// Öffnet eine Komponente unter einem Deskriptor und bewertet die zwei
/// Sicherheits-Fehlerklassen vor den allgemeinen: ein Verweis
/// (`ELOOP`/`ENOTDIR`) ist `SYMLINK_REJECTED`, Abwesenheit `NOT_FOUND`.
fn map_backup_open_error(error: std::io::Error, label: &str) -> errcode::AppError {
    match error.raw_os_error() {
        Some(libc::ELOOP) | Some(libc::ENOTDIR) => {
            errcode::AppError::with_detail(errcode::SYMLINK_REJECTED, label)
        }
        _ => errcode::AppError::from(error),
    }
}

/// Liest ein Backup typisiert aus (F2). `cache_dir` ist das App-Cache-Verzeichnis;
/// `backups` und die Datei werden wie im Write-Gate deskriptorgebunden geöffnet
/// (Auflage C-2): kein zweiter Listing-Scan, kein Symlink-Folgen, kein Pfad
/// aus dem Webview. Der Dateiname muss die kanonische Backup-Form tragen.
pub(super) fn read_config_backup_values_in_dir(
    cache_dir: &Path,
    file_name: &str,
) -> Result<ConfigBackupValues, errcode::AppError> {
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            "backup file name must be a plain canonical name",
        ));
    }
    let Some((kind, target_id, _)) = parse_backup_file_name(file_name) else {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            "not a canonical backup file name",
        ));
    };
    let base_fd =
        fd::open_absolute_dir(cache_dir).map_err(|e| map_backup_open_error(e, "app cache dir"))?;
    let dir_fd = fd::open_dir_at(base_fd.as_raw_fd(), std::ffi::OsStr::new("backups"))
        .map_err(|e| map_backup_open_error(e, "backups dir"))?;
    let mut file = fd::open_file_at(dir_fd.as_raw_fd(), std::ffi::OsStr::new(file_name))
        .map_err(|e| map_backup_open_error(e, "backup file"))?;
    let text = fd::read_fd_text(&mut file, file_name, MAX_CONFIG_VDF_BYTES)?;
    match kind {
        ConfigBackupKind::Config => {
            let (global_default, compat_mappings) = parse_config_backup_mappings(&text)?;
            Ok(ConfigBackupValues::Config {
                global_default,
                compat_mappings,
            })
        }
        ConfigBackupKind::Localconfig => Ok(ConfigBackupValues::Localconfig {
            account_id: localconfig_account_id(&target_id).to_string(),
            launch_options: parse_localconfig_backup_launch_options(&text)?,
        }),
    }
}

fn parse_backup_timestamp(raw: &str) -> Option<u64> {
    if !crate::commands::scope::is_ascii_digits(raw) || raw.starts_with('0') {
        return None;
    }
    raw.parse::<u64>().ok().filter(|value| *value > 0)
}

fn parse_canonical_app_id_u32(raw: &str) -> Option<u32> {
    if raw.starts_with('0') {
        return None;
    }
    crate::commands::scope::parse_app_id(raw).ok()
}

fn parse_canonical_app_id(raw: &str) -> Option<&str> {
    parse_canonical_app_id_u32(raw)?;
    Some(raw)
}

/// Parst kanonische Backup-Dateinamen (Auflage A-2):
/// - `config-<appId>-<ts>.vdf` (AppID via `parse_app_id`, ohne führende Null)
/// - `config-bulk-<ts>.vdf` (`target_id = "bulk"`)
/// - `localconfig-<acc>-<ts>.vdf` (`is_valid_account_id`)
/// - `localconfig-<acc>-bulk-<ts>.vdf` (`target_id = "<acc>-bulk"`)
pub(crate) fn parse_backup_file_name(name: &str) -> Option<(ConfigBackupKind, String, u64)> {
    let stem = name.strip_suffix(".vdf")?;
    let parts: Vec<&str> = stem.split('-').collect();
    match parts.as_slice() {
        ["config", "bulk", ts] => Some((
            ConfigBackupKind::Config,
            "bulk".to_string(),
            parse_backup_timestamp(ts)?,
        )),
        ["config", "default", ts] => Some((
            ConfigBackupKind::Config,
            "default".to_string(),
            parse_backup_timestamp(ts)?,
        )),
        ["config", app_id, ts] => Some((
            ConfigBackupKind::Config,
            parse_canonical_app_id(app_id)?.to_string(),
            parse_backup_timestamp(ts)?,
        )),
        ["localconfig", account_id, "bulk", ts] if is_valid_account_id(account_id) => Some((
            ConfigBackupKind::Localconfig,
            format!("{account_id}-bulk"),
            parse_backup_timestamp(ts)?,
        )),
        ["localconfig", account_id, ts] if is_valid_account_id(account_id) => Some((
            ConfigBackupKind::Localconfig,
            (*account_id).to_string(),
            parse_backup_timestamp(ts)?,
        )),
        _ => None,
    }
}

pub(super) fn list_config_backups_in_dir(
    backup_dir: &Path,
) -> Result<Vec<ConfigBackupEntry>, errcode::AppError> {
    // WARUM eigene Pruefung statt prepare_app_dir: die Liste darf nichts
    // anlegen (fehlender Ordner heisst "keine Backups") und muss einen
    // symlinkten Ordner als Blockade melden.
    match fs::symlink_metadata(backup_dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(errcode::AppError::with_detail(errcode::UNAVAILABLE, error)),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(errcode::AppError::new(errcode::BLOCKED));
        }
        Ok(_) => {}
    }
    let entries = fs::read_dir(backup_dir)
        .map_err(|e| errcode::AppError::with_detail(errcode::UNREADABLE, e))?;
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

#[tauri::command]
pub async fn list_config_backups(
    app: tauri::AppHandle,
) -> Result<Vec<ConfigBackupEntry>, errcode::AppError> {
    let backup_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| path_resolution_error("app cache dir", e))?
        .join("backups");
    spawn_blocking_io(move || list_config_backups_in_dir(&backup_dir)).await
}

#[tauri::command]
pub async fn read_config_backup_values(
    app: tauri::AppHandle,
    file_name: String,
) -> Result<ConfigBackupValues, errcode::AppError> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| path_resolution_error("app cache dir", e))?;
    spawn_blocking_io(move || read_config_backup_values_in_dir(&cache_dir, &file_name)).await
}

#[tauri::command]
pub async fn open_backups_folder(app: tauri::AppHandle) -> Result<(), errcode::AppError> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| errcode::AppError::with_detail(errcode::UNAVAILABLE, e))?;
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
                errcode::AppError::with_detail(errcode::UNAVAILABLE, "app cache: no parent root")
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

#[cfg(test)]
#[path = "steam_backups_tests.rs"]
mod tests;
