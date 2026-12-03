mod commands;

// Die Anwendung ist Linux-only: gebaut und geprüft wird ausschließlich
// `target_os = "linux"` (CI und Release bauen nur Ubuntu). Ohne diese Schranke
// wären die Nicht-Linux-Zweige ein zweiter, ungeprüfter Codepfad.
#[cfg(not(target_os = "linux"))]
compile_error!(
    "protium ist Linux-only: gebaut und geprüft wird ausschließlich target_os = \"linux\""
);

// whitelist statt blacklist: nur die eigene app (bzw. der vite-dev-server)
// darf in die webview navigieren. alles andere, auch file:/data:/mailto:,
// gehört in den system-browser (openExternal). die alte blacklist liess
// alle unbekannten Schemes durch. auch beim `tauri:`-schema zählt der host:
// auf linux liefert tauri die app unter `tauri://localhost` aus.
fn navigation_allowed(url: &tauri::Url, dev: bool) -> bool {
    let localhost = url.host_str() == Some("localhost");
    localhost && (url.scheme() == "tauri" || (dev && url.scheme() == "http"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Die Reihenfolge folgt der Empfehlung des Plugins: der Einzelinstanz-
    // Waechter steht vor allen anderen Plugins. Nur Desktop, der Crate-Code
    // ist fuer Mobile per cfg ausgeschlossen.
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            use tauri::Manager;
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .setup(|app| {
            #[cfg(not(mobile))]
            {
                use tauri::{
                    utils::config::{Color, WebviewUrl},
                    Manager, WebviewWindowBuilder,
                };
                // stderr kann geschlossen sein; `eprintln!` panikt dann, `writeln!`
                // mit verworfenem Ergebnis nicht.
                use std::io::Write as _;
                // Panic-Hook vor dem Fenster: ein Panic soll lokal sichtbar
                // bleiben, auch wenn er waehrend eines Steam-Writes passiert.
                let log_dir_for_close = app.path().app_local_data_dir().ok().and_then(|data_dir| {
                    commands::scope::prepare_app_dir(&data_dir.join("logs"), &data_dir, "app logs")
                        .ok()
                });
                if let Some(log_dir) = &log_dir_for_close {
                    commands::diagnostics::install_panic_hook(log_dir.clone());
                }
                // R4: Bestand beim Start nachziehen, damit ein 0755-Ordner aus
                // einer aelteren Version nicht bis zum ersten Öffnen offen
                // bleibt. Best-effort heisst hier: JEDER Fehler dieses Aufrufs
                // wird geschluckt (fehlender Root, fehlende Rechte,
                // Symlink-Ablehnung, ...), der Start darf an der Verengung
                // nicht scheitern. Damit das stille Scheitern sichtbar bleibt,
                // loggt jeder fehlgeschlagene Aufruf eine statische Zeile ohne
                // Pfad; Rohpfade gehoeren nicht ins Log. Die Zeile erscheint bei
                // jedem Start, solange die Ursache bleibt.
                let narrow =
                    |path: &std::path::Path, root: &std::path::Path, label: &str, note: &str| {
                        match commands::scope::prepare_app_dir(path, root, label) {
                            Ok(prepared) => Some(prepared),
                            Err(_) => {
                                // `eprintln!` panikt bei geschlossenem stderr (etwa
                                // `2>&-`): dann wuerde die Diagnose den Start
                                // abbrechen, den sie nur begleiten soll.
                                let _ = writeln!(std::io::stderr(), "{note}");
                                None
                            }
                        }
                    };
                if let Ok(cache_dir) = app.path().app_cache_dir() {
                    if let Some(cache_root) = cache_dir.parent() {
                        narrow(
                            &cache_dir,
                            cache_root,
                            "app cache",
                            "protium: app cache permissions not narrowed",
                        );
                        narrow(
                            &cache_dir.join("backups"),
                            cache_root,
                            "app backups",
                            "protium: app backup permissions not narrowed",
                        );
                    }
                }
                let config_dir_for_close =
                    app.path().app_config_dir().ok().and_then(|config_dir| {
                        let config_root = config_dir.parent()?;
                        narrow(
                            &config_dir,
                            config_root,
                            "app config",
                            "protium: app config permissions not narrowed",
                        )
                    });
                let monitor_logical = app.primary_monitor().ok().flatten().map(|monitor| {
                    let size = monitor.size();
                    commands::settings::physical_to_logical(
                        (size.width, size.height),
                        monitor.scale_factor(),
                    )
                });
                let saved_size = commands::settings::read_window_setting(app.handle());
                let (width, height) = commands::settings::clamp_window_size(
                    saved_size,
                    commands::settings::MIN_WINDOW_SIZE,
                    monitor_logical,
                );
                let (min_width, min_height) = commands::settings::MIN_WINDOW_SIZE;
                // fenster wird hier statt in tauri.conf gebaut, weil nur der
                // builder einen navigation-handler setzen kann: eigener origin
                // durchlassen, alles externe blocken, externe links gehören
                // in den system-browser (openExternal), nicht in die webview
                // (rechtsklick-open-link liess die app sonst auf protondb.com
                // hängen, kein zurück).
                let window =
                    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                        .title("protium")
                        .inner_size(f64::from(width), f64::from(height))
                        .min_inner_size(f64::from(min_width), f64::from(min_height))
                        .background_color(Color(10, 11, 17, 255))
                        .on_navigation(|url| navigation_allowed(url, cfg!(dev)))
                        .build()?;
                let window_handle = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { .. } = event {
                        // WARUM best-effort ohne das Schliessen aufzuhalten: die
                        // Fenstergroesse ist rein kosmetisch; ein Schreibfehler
                        // darf das Beenden nie blockieren (gleiche Abwaegung wie
                        // R-04, bewusst ohne Zaehler).
                        if let (Some(config_dir), Ok(size), Ok(scale)) = (
                            config_dir_for_close.as_deref(),
                            window_handle.inner_size(),
                            window_handle.scale_factor(),
                        ) {
                            if let Err(error) = commands::settings::save_window_setting_at(
                                config_dir,
                                (size.width, size.height),
                                scale,
                            ) {
                                if let Some(log_dir) = log_dir_for_close.as_deref() {
                                    let _ = commands::diagnostics::append_log_entry(
                                        log_dir,
                                        "warn",
                                        &format!("window size save failed: {error}"),
                                    );
                                }
                            }
                        }
                    }
                });
            }
            Ok(())
        })
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::download::CancelRegistry::default())
        .manage(commands::delete_ops::PendingDeleteRegistry::default())
        .manage(commands::scope::EnvironmentState::default())
        .invoke_handler(tauri::generate_handler![
            commands::steam_process::is_steam_running,
            commands::external::open_external,
            commands::http_get::http_get,
            commands::prefix::open_prefix_folder,
            commands::prefix_meta::read_prefix_versions,
            commands::orphan_saves::inspect_orphan_saves,
            commands::measure::dir_size,
            commands::measure::batch_dir_sizes,
            commands::environment_io::environment_exists,
            commands::environment_io::environment_read_text,
            commands::environment_io::environment_read_binary,
            commands::environment_io::environment_read_dir,
            commands::scope::discover_steam_environment,
            commands::environment_io::path_identity,
            commands::ge_install::ge_target_arch,
            commands::ge_install::install_ge_proton,
            commands::download::cancel_download,
            commands::delete_ops::prepare_delete,
            commands::delete_ops::execute_delete,
            commands::delete_ops::cancel_delete,
            commands::cleanup::list_trash_entries,
            commands::trash_restore::restore_trash_entry,
            commands::steam::save_launch_options,
            commands::steam::save_launch_options_bulk,
            commands::steam::save_compat_tool,
            commands::steam::save_compat_tools_bulk,
            commands::steam::save_global_default_compat_tool,
            commands::steam::list_config_backups,
            commands::steam::read_config_backup_values,
            commands::steam::open_backups_folder,
            commands::diagnostics::log_diagnostic,
            commands::diagnostics::open_logs_folder,
            commands::diagnostics::read_log_tail,
            commands::settings::load_app_settings,
            commands::settings::save_app_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running protium");
}

#[cfg(test)]
mod tests {
    use super::navigation_allowed;
    use tauri::Url;

    fn parse(raw: &str) -> Url {
        Url::parse(raw).unwrap_or_else(|error| panic!("{raw}: {error}"))
    }

    #[test]
    fn tauri_localhost_ist_erlaubt() {
        let url = parse("tauri://localhost");
        assert!(navigation_allowed(&url, false));
        assert!(navigation_allowed(&url, true));
    }

    #[test]
    fn tauri_mit_fremdem_host_wird_abgelehnt() {
        for raw in ["tauri://evil.com", "tauri://localhost.evil"] {
            let url = parse(raw);
            assert!(!navigation_allowed(&url, true), "{raw}");
            assert!(!navigation_allowed(&url, false), "{raw}");
        }
    }

    #[test]
    fn http_localhost_nur_bei_dev() {
        let url = parse("http://localhost");
        assert!(navigation_allowed(&url, true));
        assert!(!navigation_allowed(&url, false));
    }

    #[test]
    fn https_file_data_javascript_werden_abgelehnt() {
        for raw in [
            "https://www.protondb.com/",
            "file:///etc/passwd",
            "data:text/html,hi",
            "javascript:alert(1)",
        ] {
            let url = parse(raw);
            assert!(!navigation_allowed(&url, true), "{raw}");
            assert!(!navigation_allowed(&url, false), "{raw}");
        }
    }
}
