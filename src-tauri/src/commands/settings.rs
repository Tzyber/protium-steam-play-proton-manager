// Persistenz fuer App-Settings (`ui-settings.json`) und Fenstergroesse
// (`protium-window`) im bestehenden 0700-`$APPCONFIG`.

#[cfg(target_os = "linux")]
use std::ffi::{OsStr, OsString};
#[cfg(target_os = "linux")]
use std::io::{self, Write};
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::path::Path;

use tauri::Manager;

use crate::commands::errcode;
#[cfg(target_os = "linux")]
use crate::commands::fd;
#[cfg(target_os = "linux")]
use crate::commands::path::random_suffix;
#[cfg(target_os = "linux")]
use crate::commands::scope::prepare_app_dir;
#[cfg(target_os = "linux")]
use crate::commands::spawn_blocking_io;
#[cfg(target_os = "linux")]
use crate::commands::write_gate::ensure_size;

pub(crate) const DEFAULT_WINDOW_SIZE: (u32, u32) = (1480, 920);
pub(crate) const MAX_INITIAL_WINDOW_SIZE: (u32, u32) = (1600, 980);
pub(crate) const MIN_WINDOW_SIZE: (u32, u32) = (960, 600);

#[cfg(target_os = "linux")]
const SETTINGS_FILE_NAME: &str = "ui-settings.json";
#[cfg(target_os = "linux")]
const WINDOW_FILE_NAME: &str = "protium-window";
#[cfg(target_os = "linux")]
const MAX_SETTINGS_BYTES: u64 = 16 * 1024;
#[cfg(target_os = "linux")]
const MAX_WINDOW_BYTES: u64 = 64;

pub(super) fn parse_window_size(raw: &str) -> Option<(u32, u32)> {
    let (width, height) = raw.trim().split_once('x')?;
    if !width.bytes().all(|byte| byte.is_ascii_digit())
        || !height.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let width = width.parse::<u32>().ok()?;
    let height = height.parse::<u32>().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

pub(crate) fn physical_to_logical(physical: (u32, u32), scale: f64) -> (u32, u32) {
    let effective_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = (f64::from(physical.0) / effective_scale).round() as u32;
    let height = (f64::from(physical.1) / effective_scale).round() as u32;
    (width, height)
}

pub(crate) fn format_window_size(physical: (u32, u32), scale: f64) -> String {
    let (width, height) = physical_to_logical(physical, scale);
    format!("{width}x{height}")
}

pub(crate) fn clamp_window_size(
    size: (u32, u32),
    min: (u32, u32),
    monitor: Option<(u32, u32)>,
) -> (u32, u32) {
    // WARUM kein `Ord::clamp(min, max)`: auf kleinen oder hochskalierten Displays
    // (z. B. Steam Deck 1280x800 bei 1,5x = 853x533 logisch) ist `monitor < min`,
    // worauf `u32::clamp` beim Start paniken wuerde. Erst deckeln, dann Mindestgroesse.
    let capped = match monitor {
        Some((max_w, max_h)) => (size.0.min(max_w), size.1.min(max_h)),
        None => size,
    };
    (capped.0.max(min.0), capped.1.max(min.1))
}

pub(crate) fn initial_window_size(
    saved: Option<(u32, u32)>,
    monitor: Option<(u32, u32)>,
) -> (u32, u32) {
    let valid_monitor = monitor.filter(|&(w, h)| w > 0 && h > 0);
    if let Some(size) = saved {
        return clamp_window_size(size, MIN_WINDOW_SIZE, valid_monitor);
    }
    if let Some((mon_w, mon_h)) = valid_monitor {
        let target = (
            (mon_w.saturating_mul(85) / 100).min(MAX_INITIAL_WINDOW_SIZE.0),
            (mon_h.saturating_mul(85) / 100).min(MAX_INITIAL_WINDOW_SIZE.1),
        );
        return clamp_window_size(target, MIN_WINDOW_SIZE, Some((mon_w, mon_h)));
    }
    clamp_window_size(DEFAULT_WINDOW_SIZE, MIN_WINDOW_SIZE, None)
}

#[cfg(target_os = "linux")]
fn write_atomic_at(
    dir: &Path,
    target_name: &str,
    content: &[u8],
    label: &str,
) -> Result<(), errcode::AppError> {
    let dir_fd = fd::open_absolute_dir(dir)
        .map_err(|error| errcode::AppError::label_error(label, &error))?;
    let tmp_name = OsString::from(format!(".{target_name}.{}.tmp", random_suffix()));
    let mut file = fd::create_exclusive_at(dir_fd.as_raw_fd(), &tmp_name, 0o600)
        .map_err(|error| errcode::AppError::label_error(label, &error))?;

    let write_result = file.write_all(content).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = write_result {
        let _ = fd::unlink_at(dir_fd.as_raw_fd(), &tmp_name);
        return Err(errcode::AppError::label_error(label, &error));
    }

    if let Err(error) = fd::rename_at(
        dir_fd.as_raw_fd(),
        &tmp_name,
        dir_fd.as_raw_fd(),
        OsStr::new(target_name),
    ) {
        let _ = fd::unlink_at(dir_fd.as_raw_fd(), &tmp_name);
        return Err(errcode::AppError::label_error(label, &error));
    }

    fd::sync_dir_fd(dir_fd.as_raw_fd())
        .map_err(|error| errcode::AppError::label_error(label, &error))?;
    Ok(())
}

pub(crate) fn read_window_setting_at(dir: &Path) -> Option<(u32, u32)> {
    let dir_fd = fd::open_absolute_dir(dir).ok()?;
    let mut file = fd::open_file_at(dir_fd.as_raw_fd(), OsStr::new(WINDOW_FILE_NAME)).ok()?;
    let raw = fd::read_fd_text(&mut file, "window size", MAX_WINDOW_BYTES).ok()?;
    parse_window_size(&raw)
}

pub(crate) fn read_window_setting(app: &tauri::AppHandle) -> Option<(u32, u32)> {
    let dir = app.path().app_config_dir().ok()?;
    read_window_setting_at(&dir)
}

pub(crate) fn save_window_setting_at(
    dir: &Path,
    physical: (u32, u32),
    scale: f64,
) -> Result<(), errcode::AppError> {
    if physical.0 == 0 || physical.1 == 0 {
        return Ok(());
    }
    let formatted = format_window_size(physical, scale);
    write_atomic_at(dir, WINDOW_FILE_NAME, formatted.as_bytes(), "window size")
}

pub(super) fn load_settings_at(dir: &Path) -> Result<Option<String>, errcode::AppError> {
    let dir_fd = fd::open_absolute_dir(dir)
        .map_err(|error| errcode::AppError::label_error("app settings", &error))?;
    let mut file = match fd::open_file_at(dir_fd.as_raw_fd(), OsStr::new(SETTINGS_FILE_NAME)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(errcode::AppError::label_error("app settings", &error)),
    };
    fd::read_fd_text(&mut file, "app settings", MAX_SETTINGS_BYTES).map(Some)
}

pub(super) fn save_settings_at(dir: &Path, value: &str) -> Result<(), errcode::AppError> {
    ensure_size(value, MAX_SETTINGS_BYTES, "app settings")?;
    write_atomic_at(dir, SETTINGS_FILE_NAME, value.as_bytes(), "app settings")
}

#[tauri::command]
pub async fn load_app_settings(app: tauri::AppHandle) -> Result<Option<String>, errcode::AppError> {
    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
    spawn_blocking_io(move || {
        let config_root = config_dir.parent().ok_or_else(|| {
            errcode::AppError::with_detail(errcode::UNAVAILABLE, "app config: no parent root")
        })?;
        let prepared = prepare_app_dir(&config_dir, config_root, "app config")?;
        load_settings_at(&prepared)
    })
    .await
}

#[tauri::command]
pub async fn save_app_settings(
    app: tauri::AppHandle,
    value: String,
) -> Result<(), errcode::AppError> {
    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
    spawn_blocking_io(move || {
        let config_root = config_dir.parent().ok_or_else(|| {
            errcode::AppError::with_detail(errcode::UNAVAILABLE, "app config: no parent root")
        })?;
        let prepared = prepare_app_dir(&config_dir, config_root, "app config")?;
        save_settings_at(&prepared, &value)
    })
    .await
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
