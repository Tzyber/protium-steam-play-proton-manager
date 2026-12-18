// Discovery und Snapshot-Aufbau der Steam-Umgebung (Audit 3.11).

use std::fs;
use std::path::{Path, PathBuf};

use crate::commands::errcode;
use crate::commands::libraryfolders::read_library_folders_with_failures;
use crate::commands::path::{is_descendant_of, is_safe_path};
use crate::commands::scope::{
    prepare_app_dir, reject_symlink_components, EnvironmentSnapshot, LibraryUnavailable,
    LibraryUnavailableReason, UnavailableSystemCompatDir, SYSTEM_COMPAT_DIRS,
};
use crate::commands::steam_layout;

/// Discovery-Kandidaten für den Steam-Root, relativ zum Home. Das Write-Gate
/// erlaubt Config-Dateien nur unter dem hier entdeckten `steam_root`, nicht
/// unter einer zweiten fest kodierten Wurzelliste. Ein neuer Kandidat ist
/// schreibbar, sobald die Discovery ihn auswählt.
pub(crate) const ROOT_CANDIDATES: [&str; 6] = [
    ".local/share/Steam",
    ".steam/steam",
    ".steam/root",
    // debians `steam-installer` (debian-bug #916303); `.steam/steam` zeigt dorthin.
    ".steam/debian-installation",
    ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    "snap/steam/common/.local/share/Steam",
];

fn build_fixed_system_compat_root(path: &Path) -> Result<Option<PathBuf>, errcode::AppError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(errcode::AppError::label_error("system compat root", &error)),
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(errcode::AppError::with_detail(
            errcode::NOT_A_DIRECTORY,
            format!("system compat root is not a regular directory: {path:?}"),
        ));
    }
    reject_symlink_components(path, true, "system compat root")?;
    let canonical = fs::canonicalize(path).map_err(|error| {
        errcode::AppError::label_error("system compat root canonicalize", &error)
    })?;
    if canonical != path {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            format!("system compat root changed identity: {path:?}"),
        ));
    }
    if !is_safe_path(&canonical.to_string_lossy()) {
        return Err(errcode::AppError::with_detail(
            errcode::BLOCKED_LOCATION,
            format!("blocked system compat root: {path:?}"),
        ));
    }
    Ok(Some(canonical))
}

/// Die festen system-compat-wurzeln als pfade, die `build_environment_snapshot`
/// durchreicht. Die liste ist `SYSTEM_COMPAT_DIRS` vollständig: eine weitere
/// feste wurzel darf nicht still wegfallen.
pub(crate) fn fixed_system_compat_roots() -> [&'static Path; SYSTEM_COMPAT_DIRS.len()] {
    SYSTEM_COMPAT_DIRS.map(Path::new)
}

pub(crate) fn build_environment_snapshot(
    home: &Path,
    app_cache_dir: &Path,
    app_config_dir: &Path,
) -> Result<EnvironmentSnapshot, errcode::AppError> {
    let fixed = fixed_system_compat_roots();
    build_environment_snapshot_with(home, app_cache_dir, app_config_dir, &fixed)
}

pub(crate) fn build_environment_snapshot_with(
    home: &Path,
    app_cache_dir: &Path,
    app_config_dir: &Path,
    system_compat_roots: &[&Path],
) -> Result<EnvironmentSnapshot, errcode::AppError> {
    let home = fs::canonicalize(home)
        .map_err(|error| errcode::AppError::label_error("home canonicalize", &error))?;
    let fixed_candidates: Vec<PathBuf> = ROOT_CANDIDATES
        .iter()
        .map(|relative| home.join(relative))
        .collect();
    let mut steam_root = None;
    let mut skipped_symlink_target: Option<PathBuf> = None;
    let mut skipped_steamapps_symlink: Option<PathBuf> = None;
    for relative in ROOT_CANDIDATES {
        let candidate = home.join(relative);
        if !candidate.exists() {
            continue;
        }
        let canonical = fs::canonicalize(&candidate).map_err(|error| {
            errcode::AppError::label_error("steam candidate canonicalize", &error)
        })?;
        // ein alias auf ein fremdes ziel wird nie root; nur dieser kandidat
        // entfällt, die übrigen festen kandidaten bleiben auffindbar.
        if !fixed_candidates.iter().any(|fixed| fixed == &canonical)
            || !is_descendant_of(&canonical, &home)
        {
            skipped_symlink_target.get_or_insert(canonical);
            continue;
        }
        let steamapps = steam_layout::steamapps(&canonical);
        let Ok(metadata) = fs::symlink_metadata(&steamapps) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            skipped_steamapps_symlink.get_or_insert(steamapps);
            continue;
        }
        if metadata.is_dir() {
            steam_root = Some(canonical);
            break;
        }
    }
    let steam_root = steam_root.ok_or_else(|| {
        if let Some(steamapps) = skipped_steamapps_symlink {
            errcode::AppError::with_detail(
                errcode::STEAMAPPS_SYMLINK_UNSUPPORTED,
                format!("steamapps is a symbolic link ({})", steamapps.display()),
            )
        } else if let Some(target) = skipped_symlink_target {
            errcode::AppError::with_detail(
                errcode::STEAM_ROOT_SYMLINK_UNSUPPORTED,
                format!(
                    "steam root symlink points outside supported candidates ({})",
                    target.display()
                ),
            )
        } else {
            errcode::AppError::new(errcode::STEAM_NOT_FOUND)
        }
    })?;

    let (unique, mut unavailable_libraries) = read_library_folders_with_failures(&steam_root)?;

    // Root ist jeweils das Elternverzeichnis: fachlich die App-Basis, unter der
    // Cache und Config liegen, nicht das Verzeichnis selbst (sonst wäre der
    // descendant-check tautologisch).
    let cache_root = app_cache_dir.parent().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNAVAILABLE, "app cache: no parent root")
    })?;
    let app_cache_dir = prepare_app_dir(app_cache_dir, cache_root, "app cache")?;
    let config_root = app_config_dir.parent().ok_or_else(|| {
        errcode::AppError::with_detail(errcode::UNAVAILABLE, "app config: no parent root")
    })?;
    let app_config_dir = prepare_app_dir(app_config_dir, config_root, "app config")?;

    // S-11: `$HOME` und Vorfahren von `$HOME`, `$APPCACHE` oder `$APPCONFIG`
    // dürfen auch außerhalb des Steam-Roots nie als Library autorisiert werden.
    let mut libraries = Vec::with_capacity(unique.len());
    for lib in unique {
        if is_descendant_of(&home, &lib)
            || is_descendant_of(&app_cache_dir, &lib)
            || is_descendant_of(&app_config_dir, &lib)
        {
            unavailable_libraries.push(LibraryUnavailable {
                path: lib.to_string_lossy().into_owned(),
                reason: LibraryUnavailableReason::ScopeFailed,
            });
        } else {
            libraries.push(lib);
        }
    }

    let mut system_compat_dirs = Vec::new();
    let mut unavailable_system_compat_dirs = Vec::new();
    for path in system_compat_roots {
        match build_fixed_system_compat_root(path) {
            Ok(Some(canonical)) => {
                if !system_compat_dirs.contains(&canonical) {
                    system_compat_dirs.push(canonical);
                }
            }
            Ok(None) => {}
            Err(error) => {
                let raw = path.to_string_lossy().into_owned();
                if !unavailable_system_compat_dirs
                    .iter()
                    .any(|entry: &UnavailableSystemCompatDir| entry.path == raw)
                {
                    unavailable_system_compat_dirs.push(UnavailableSystemCompatDir {
                        path: raw,
                        code: error.code.to_string(),
                    });
                }
            }
        }
    }

    Ok(EnvironmentSnapshot {
        generation: 0,
        steam_root,
        libraries,
        unavailable_libraries,
        system_compat_dirs,
        unavailable_system_compat_dirs,
        app_cache_dir,
        app_config_dir,
    })
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
