// Steam-Config-Commands: Startoptionen und Compat-Tool über das Write-Gate
// (write_gate.rs) sowie die Backup-Liste.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use tauri::Manager;

use crate::commands::compat_auth::is_authorized_compat_tool;
use crate::commands::errcode;
use crate::commands::fd;
#[cfg(target_os = "linux")]
use crate::commands::fd::open_bound_root_fd;
use crate::commands::path::sanitize_path;
use crate::commands::scope::EnvironmentState;
use crate::commands::spawn_blocking_io;
use crate::commands::steam_layout;
use crate::commands::steam_process::is_steam_running_sync;
use crate::commands::vdf_patch;
use crate::commands::write_gate::{
    apply_write_gate, canonical_allowed_steam_root, ensure_size, is_valid_account_id,
    ExpectedConfigTarget, MAX_CONFIG_VDF_BYTES,
};

/// Obergrenze für Bulk-Schreibvorgänge in einem Write-Gate-Lauf (F3).
pub(super) const MAX_BULK_WRITE_ENTRIES: usize = 500;

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatToolBulkEntry {
    pub app_id: u32,
    pub tool_name: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOptionsBulkEntry {
    pub app_id: u32,
    pub launch_options: String,
}

/// steam-schreibweise der compat-tool-priority im mapping.
const STEAM_COMPAT_PRIORITY: &str = "250";

/// Steam schreibt für den globalen Standard (`CompatToolMapping["0"]`) die
/// Priority `"75"`; Spiel-Overrides tragen `"250"` (Auflage B-2).
const STEAM_GLOBAL_DEFAULT_PRIORITY: &str = "75";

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

/// Der gemeinsame Prolog aller Steam-Schreibpfade (FR-1, F3, 1.9/6.3):
/// Pfadprüfung, optionale Account-Prüfung, Batch-Cap/Leer-Check, App-IDs,
/// Duplikatprüfung, Eingabegrößen, Prozess-Vorprüfung, Root-Bindung,
/// Ziel-Kanonisierung und Write-Gate laufen in genau dieser Reihenfolge.
/// `target` baut der Aufrufer aus `allowed_steam_root`;
/// `canonical_allowed_steam_root` belegt, dass der gebundene Root genau dieser
/// kanonische Snapshot-Root ist. Die Patch-Closure bekommt das kanonisierte
/// Ziel, damit die Compat-Pfade ihre Tool-Autorität daran binden.
pub(super) struct GuardedWriteRequest<'a, F, P>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
    P: FnOnce(&Path, &str) -> Result<Option<String>, errcode::AppError>,
{
    pub(super) steam_root: &'a str,
    pub(super) allowed_steam_root: &'a Path,
    pub(super) backup_dir: &'a Path,
    /// `None`: dieser Pfad hat keinen Account (Compat-Tool).
    pub(super) account_id: Option<&'a str>,
    pub(super) entries: Vec<(u32, &'a str)>,
    pub(super) value_label: &'a str,
    pub(super) target: PathBuf,
    pub(super) backup_name: Box<dyn Fn(u128) -> String + 'a>,
    pub(super) process_reader: &'a mut F,
    pub(super) patch: P,
}

pub(super) fn run_guarded_write<F, P>(
    request: GuardedWriteRequest<'_, F, P>,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
    P: FnOnce(&Path, &str) -> Result<Option<String>, errcode::AppError>,
{
    let GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id,
        entries,
        value_label,
        target,
        backup_name,
        process_reader,
        patch,
    } = request;
    sanitize_path(steam_root, "steam root")?;
    // Der Account-Check gilt nur für den Launch-Pfad; `None` heißt: dieser
    // Pfad hat keinen Account (FR-1, Auflage A-2 / B-3).
    let expected_target = match account_id {
        Some(id) => {
            if !is_valid_account_id(id) {
                return Err(errcode::AppError::new(errcode::INVALID_ACCOUNT_ID));
            }
            ExpectedConfigTarget::Localconfig { account_id: id }
        }
        None => ExpectedConfigTarget::Config,
    };
    if entries.len() > MAX_BULK_WRITE_ENTRIES {
        return Err(errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "bulk write entries",
        ));
    }
    if entries.is_empty() {
        return Ok(WriteResult::Unchanged);
    }
    let mut seen_app_ids = HashSet::with_capacity(entries.len());
    for (app_id, value) in entries {
        crate::commands::scope::parse_app_id(&app_id.to_string())
            .map_err(|error| errcode::AppError::with_detail(errcode::INVALID_APPID, error))?;
        if !seen_app_ids.insert(app_id) {
            return Err(errcode::AppError::with_detail(
                errcode::INVALID_VALUE,
                format!("duplicate appId: {app_id}"),
            ));
        }
        ensure_size(value, MAX_PATCH_VALUE_BYTES, value_label)?;
    }
    if process_reader()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }
    let root = canonical_allowed_steam_root(steam_root, allowed_steam_root)?;
    let canon = fs::canonicalize(&target).map_err(|e| {
        errcode::AppError::with_detail(
            errcode::NOT_FOUND,
            format!("write target canonicalize: {e}"),
        )
    })?;
    apply_write_gate(
        &canon,
        &root,
        expected_target,
        backup_dir,
        backup_name,
        process_reader,
        |original| patch(&canon, original),
    )
}

/// Schlüsselkette des Apps-Blocks in `localconfig.vdf`; Schreibpfad (FR-1)
/// und Backup-Lesepfad (F2) teilen sie, damit beide denselben Ort meinen.
const LOCALCONFIG_APPS_PATH: [&str; 5] =
    ["UserLocalConfigStore", "Software", "Valve", "Steam", "Apps"];

const LAUNCH_OPTIONS_KEY: &str = "LaunchOptions";

fn patch_single_launch_options(
    current: &str,
    app_id: u32,
    launch_options: &str,
) -> Result<Option<String>, errcode::AppError> {
    let app_id_str = app_id.to_string();
    let mut path: Vec<&str> = LOCALCONFIG_APPS_PATH.to_vec();
    path.push(&app_id_str);
    path.push(LAUNCH_OPTIONS_KEY);
    let current_val = vdf_patch::get_vdf_value(current, &path)?;

    if launch_options.trim().is_empty() {
        if current_val.is_none() {
            return Ok(None);
        }
        return Ok(Some(vdf_patch::remove_vdf_entry(current, &path)?));
    }
    if current_val.as_deref() == Some(launch_options) {
        return Ok(None);
    }
    Ok(Some(vdf_patch::set_vdf_value(
        current,
        &path,
        launch_options,
    )?))
}

fn patch_launch_options_entries(
    original: &str,
    entries: &[LaunchOptionsBulkEntry],
) -> Result<Option<String>, errcode::AppError> {
    let mut patched = Cow::Borrowed(original);
    for entry in entries {
        if let Some(next) =
            patch_single_launch_options(&patched, entry.app_id, &entry.launch_options)?
        {
            // F3: Größenlimit in jeder Iteration prüfen statt erst nach 500 Patches.
            ensure_size(&next, MAX_CONFIG_VDF_BYTES, "patched config")?;
            patched = Cow::Owned(next);
        }
    }
    Ok(match patched {
        Cow::Borrowed(_) => None,
        Cow::Owned(updated) => Some(updated),
    })
}

fn authorize_compat_tools<'a>(
    target: &Path,
    tools: impl IntoIterator<Item = Option<&'a str>>,
) -> Result<(), errcode::AppError> {
    let unique_tools: BTreeSet<&str> = tools
        .into_iter()
        .flatten()
        .filter(|tool| *tool != "default")
        .collect();
    if unique_tools.is_empty() {
        return Ok(());
    }
    // INV-7: die tool-autorität wird am schreibziel gebunden, nicht am
    // übergebenen root. ein präpariertes root mit eigenem
    // compatibilitytools.d und einem config-symlink aufs echte
    // verzeichnis würde sonst beliebige tool-namen autorisieren,
    // während die echte config.vdf geschrieben wird.
    let auth_root = target
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| errcode::AppError::new(errcode::NOT_A_STEAM_CONFIG))?;
    #[cfg(target_os = "linux")]
    let steam_root_fd = open_bound_root_fd(auth_root, &mut || {})?;
    for tool in unique_tools {
        if !is_authorized_compat_tool(auth_root, &steam_root_fd, tool)? {
            return Err(errcode::AppError::new(errcode::UNKNOWN_TOOL));
        }
    }
    Ok(())
}

/// Auflage B-1: getrennte, getypte Ziele für App-Mapping und globalen Standard.
/// `"0"` ist kein App-Ziel; der globale Pfad hat einen eigenen Konstruktor.
#[derive(Debug, Clone, Copy)]
enum CompatMappingTarget {
    App(u32),
    GlobalDefault,
}

impl CompatMappingTarget {
    fn with_path<R>(
        self,
        run: impl FnOnce(&[&str], &'static str) -> Result<R, errcode::AppError>,
    ) -> Result<R, errcode::AppError> {
        match self {
            Self::App(app_id) => {
                let app_id = app_id.to_string();
                let base = steam_layout::compat_tool_mapping_path(&app_id);
                run(&base, STEAM_COMPAT_PRIORITY)
            }
            Self::GlobalDefault => run(
                &steam_layout::global_default_compat_tool_mapping_path(),
                STEAM_GLOBAL_DEFAULT_PRIORITY,
            ),
        }
    }
}

fn patch_single_compat_tool(
    current: &str,
    target: CompatMappingTarget,
    tool_name: Option<&str>,
) -> Result<Option<String>, errcode::AppError> {
    target.with_path(|base, priority| {
        let mut name_path = base.to_vec();
        name_path.push(steam_layout::NAME);
        let current_name = vdf_patch::get_vdf_value(current, &name_path)?;

        match tool_name {
            None | Some("default") => {
                if current_name.is_none() {
                    return Ok(None);
                }
                Ok(Some(vdf_patch::remove_vdf_entry(current, base)?))
            }
            Some(tool) => {
                if current_name.as_deref() == Some(tool) {
                    return Ok(None);
                }
                let mut patched = vdf_patch::set_vdf_value(current, &name_path, tool)?;
                let mut config_path = base.to_vec();
                config_path.push("config");
                patched = vdf_patch::set_vdf_value(&patched, &config_path, "")?;
                let mut priority_path = base.to_vec();
                priority_path.push("priority");
                patched = vdf_patch::set_vdf_value(&patched, &priority_path, priority)?;
                Ok(Some(patched))
            }
        }
    })
}

fn patch_compat_tool_entries(
    target: &Path,
    original: &str,
    entries: &[CompatToolBulkEntry],
) -> Result<Option<String>, errcode::AppError> {
    // Auflage A-1: Alle eindeutigen Tools (ohne "default") vor dem ersten Patch
    // und vor der No-op-Prüfung gegen das gebundene Ziel-Root autorisieren.
    authorize_compat_tools(
        target,
        entries.iter().map(|entry| entry.tool_name.as_deref()),
    )?;
    let mut patched = Cow::Borrowed(original);
    for entry in entries {
        if let Some(next) = patch_single_compat_tool(
            &patched,
            CompatMappingTarget::App(entry.app_id),
            entry.tool_name.as_deref(),
        )? {
            // F3: Größenlimit in jeder Iteration prüfen statt erst nach 500 Patches.
            ensure_size(&next, MAX_CONFIG_VDF_BYTES, "patched config")?;
            patched = Cow::Owned(next);
        }
    }
    Ok(match patched {
        Cow::Borrowed(_) => None,
        Cow::Owned(updated) => Some(updated),
    })
}

pub(super) fn save_launch_options_inner<F>(
    steam_root: &str,
    account_id: &str,
    app_id: u32,
    launch_options: &str,
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
{
    run_guarded_write(GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id: Some(account_id),
        entries: vec![(app_id, launch_options)],
        value_label: "launch options",
        target: steam_layout::localconfig_vdf(allowed_steam_root, account_id),
        backup_name: Box::new(move |timestamp| format!("localconfig-{account_id}-{timestamp}.vdf")),
        process_reader,
        patch: |_canon: &Path, original: &str| {
            patch_single_launch_options(original, app_id, launch_options)
        },
    })
}

pub(super) fn save_launch_options_bulk_inner<F>(
    steam_root: &str,
    account_id: &str,
    entries: &[LaunchOptionsBulkEntry],
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
{
    run_guarded_write(GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id: Some(account_id),
        entries: entries
            .iter()
            .map(|entry| (entry.app_id, entry.launch_options.as_str()))
            .collect(),
        value_label: "launch options",
        target: steam_layout::localconfig_vdf(allowed_steam_root, account_id),
        backup_name: Box::new(move |timestamp| {
            format!("localconfig-{account_id}-bulk-{timestamp}.vdf")
        }),
        process_reader,
        patch: |_canon: &Path, original: &str| patch_launch_options_entries(original, entries),
    })
}

pub(super) fn save_compat_tool_inner<F>(
    steam_root: &str,
    app_id: u32,
    tool_name: Option<&str>,
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
{
    run_guarded_write(GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id: None,
        entries: vec![(app_id, tool_name.unwrap_or_default())],
        value_label: "compat tool name",
        target: steam_layout::config_vdf(allowed_steam_root),
        backup_name: Box::new(move |timestamp| format!("config-{app_id}-{timestamp}.vdf")),
        process_reader,
        patch: |target: &Path, original: &str| {
            authorize_compat_tools(target, [tool_name])?;
            patch_single_compat_tool(original, CompatMappingTarget::App(app_id), tool_name)
        },
    })
}

pub(super) fn save_compat_tools_bulk_inner<F>(
    steam_root: &str,
    entries: &[CompatToolBulkEntry],
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
{
    run_guarded_write(GuardedWriteRequest {
        steam_root,
        allowed_steam_root,
        backup_dir,
        account_id: None,
        entries: entries
            .iter()
            .map(|entry| (entry.app_id, entry.tool_name.as_deref().unwrap_or_default()))
            .collect(),
        value_label: "compat tool name",
        target: steam_layout::config_vdf(allowed_steam_root),
        backup_name: Box::new(move |timestamp| format!("config-bulk-{timestamp}.vdf")),
        process_reader,
        patch: |target: &Path, original: &str| patch_compat_tool_entries(target, original, entries),
    })
}

/// F3 Teil 2 (Auflagen B-1/B-2): schreibt oder entfernt ausschließlich den
/// globalen Standard `CompatToolMapping["0"]` mit Priority `"75"`. App-Mappings
/// und `scope::parse_app_id("0")` bleiben unberührt.
pub(super) fn save_global_default_compat_tool_inner<F>(
    steam_root: &str,
    tool_name: Option<&str>,
    backup_dir: &Path,
    allowed_steam_root: &Path,
    process_reader: &mut F,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnMut() -> Result<bool, errcode::AppError>,
{
    sanitize_path(steam_root, "steam root")?;
    if let Some(tool) = tool_name {
        ensure_size(tool, MAX_PATCH_VALUE_BYTES, "compat tool name")?;
    }
    if process_reader()? {
        return Err(errcode::AppError::new(errcode::STEAM_RUNNING));
    }
    let root = canonical_allowed_steam_root(steam_root, allowed_steam_root)?;
    let canon = fs::canonicalize(steam_layout::config_vdf(&root)).map_err(|e| {
        errcode::AppError::with_detail(
            errcode::NOT_FOUND,
            format!("write target canonicalize: {e}"),
        )
    })?;
    apply_write_gate(
        &canon,
        &root,
        ExpectedConfigTarget::Config,
        backup_dir,
        |timestamp| format!("config-default-{timestamp}.vdf"),
        process_reader,
        |original| {
            authorize_compat_tools(&canon, [tool_name])?;
            patch_single_compat_tool(original, CompatMappingTarget::GlobalDefault, tool_name)
        },
    )
}

/// Meldung für eine fehlgeschlagene pfadbeschaffung der tauri-commands
/// (home/app-cache). Der code `unavailable` ist der belegte präzedenzfall aus
/// `open_backups_folder`; der rohe satz der runtime ist kein vertrag (A-04).
fn path_resolution_error(label: &str, error: impl std::fmt::Display) -> errcode::AppError {
    errcode::AppError::with_detail(
        errcode::UNAVAILABLE,
        format!("cannot resolve {label}: {error}"),
    )
}

async fn run_steam_write_command<F>(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    write: F,
) -> Result<WriteResult, errcode::AppError>
where
    F: FnOnce(
            &Path,
            &Path,
            &mut fn() -> Result<bool, errcode::AppError>,
        ) -> Result<WriteResult, errcode::AppError>
        + Send
        + 'static,
{
    let backup_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| path_resolution_error("app cache dir", e))?;
    let env = env.inner().clone();
    spawn_blocking_io(move || {
        let allowed_root = env.current()?.steam_root;
        let mut process_reader: fn() -> Result<bool, errcode::AppError> = is_steam_running_sync;
        write(&backup_dir, &allowed_root, &mut process_reader)
    })
    .await
}

/// Schreibt die startoptionen der app über das write-gate in die
/// `localconfig.vdf` des accounts.
#[tauri::command]
pub async fn save_launch_options(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    account_id: String,
    app_id: u32,
    launch_options: String,
) -> Result<WriteResult, errcode::AppError> {
    run_steam_write_command(app, env, move |backup_dir, allowed_root, process_reader| {
        save_launch_options_inner(
            &steam_root,
            &account_id,
            app_id,
            &launch_options,
            backup_dir,
            allowed_root,
            process_reader,
        )
    })
    .await
}

#[tauri::command]
pub async fn save_launch_options_bulk(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    account_id: String,
    entries: Vec<LaunchOptionsBulkEntry>,
) -> Result<WriteResult, errcode::AppError> {
    run_steam_write_command(app, env, move |backup_dir, allowed_root, process_reader| {
        save_launch_options_bulk_inner(
            &steam_root,
            &account_id,
            &entries,
            backup_dir,
            allowed_root,
            process_reader,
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
    run_steam_write_command(app, env, move |backup_dir, allowed_root, process_reader| {
        save_compat_tool_inner(
            &steam_root,
            app_id,
            tool_name.as_deref(),
            backup_dir,
            allowed_root,
            process_reader,
        )
    })
    .await
}

#[tauri::command]
pub async fn save_compat_tools_bulk(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    entries: Vec<CompatToolBulkEntry>,
) -> Result<WriteResult, errcode::AppError> {
    run_steam_write_command(app, env, move |backup_dir, allowed_root, process_reader| {
        save_compat_tools_bulk_inner(
            &steam_root,
            &entries,
            backup_dir,
            allowed_root,
            process_reader,
        )
    })
    .await
}

/// Setzt oder entfernt den globalen Proton-Standard (`CompatToolMapping["0"]`).
#[tauri::command]
pub async fn save_global_default_compat_tool(
    app: tauri::AppHandle,
    env: tauri::State<'_, EnvironmentState>,
    steam_root: String,
    tool_name: Option<String>,
) -> Result<WriteResult, errcode::AppError> {
    run_steam_write_command(app, env, move |backup_dir, allowed_root, process_reader| {
        save_global_default_compat_tool_inner(
            &steam_root,
            tool_name.as_deref(),
            backup_dir,
            allowed_root,
            process_reader,
        )
    })
    .await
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
#[path = "steam_tests.rs"]
mod tests;
