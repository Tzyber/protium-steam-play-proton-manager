use super::spawn_blocking_io;
use crate::commands::errcode;

fn collect_source_files(root: &std::path::Path, files: &mut Vec<(std::path::PathBuf, String)>) {
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_source_files(&path, files);
        } else if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("rs" | "ts" | "vue")
        ) {
            files.push((path.clone(), std::fs::read_to_string(path).unwrap()));
        }
    }
}

#[test]
fn dialog_sicherheitsgrenze_bleibt_statisch_geschlossen() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut source_files = Vec::new();
    collect_source_files(&manifest_dir.join("src"), &mut source_files);
    collect_source_files(&manifest_dir.join("../src"), &mut source_files);

    let forbidden = [
        ["dialog", ":"].concat(),
        ["@tauri-apps/plugin-", "dialog"].concat(),
        ["zen", "ity"].concat(),
        ["k", "dialog"].concat(),
        ["PROTIUM", "_TEST_CONFIRM"].concat(),
    ];
    let capabilities =
        std::fs::read_to_string(manifest_dir.join("capabilities/default.json")).unwrap();
    assert!(!capabilities.contains(&forbidden[0]));
    for (path, content) in &source_files {
        for pattern in forbidden.iter().skip(1) {
            assert!(
                !content.contains(pattern),
                "forbidden dialog hook in {}",
                path.display()
            );
        }
    }

    let rust_plugin = ["tauri", "_plugin_", "dialog"].concat();
    let allowed = [
        manifest_dir.join("src/commands/ge_confirm.rs"),
        manifest_dir.join("src/commands/ge_install.rs"),
        manifest_dir.join("src/lib.rs"),
    ];
    for (path, content) in source_files
        .iter()
        .filter(|(path, _)| path.extension().and_then(|ext| ext.to_str()) == Some("rs"))
    {
        if content.contains(&rust_plugin) {
            assert!(
                allowed.iter().any(|candidate| candidate == path),
                "dialog plugin outside delete adapter: {}",
                path.display()
            );
        }
    }
}

/// 3.5: ein JoinError ist ein ausgefallener blocking-pool, kein fachlicher
/// fehler des commands. Ohne die abbildung landet sein display-text als
/// rohfehler in der oberfläche.
#[tokio::test(flavor = "current_thread")]
async fn join_error_traegt_unavailable() {
    let error = spawn_blocking_io(|| -> Result<(), errcode::AppError> { panic!("pool kaputt") })
        .await
        .unwrap_err();

    assert!(error.has_code(errcode::UNAVAILABLE), "{error}");
}

// ---- B1-Pins: nur im Quelltext prüfbare Zweige und Platzierungen ----

/// `production_source` schneidet an der Moduldeklaration, nicht am ersten
/// `#[cfg(test)]`. Eine Datei mit frühem `#[cfg(test)]`-Import und
/// eingebettetem `mod tests {` am Ende liefert weiterhin den späten
/// Produktions-Anker; fällt die `#[path =`-Bindung aus dem Marker, schneidet
/// schon der frühe Import und der Anker verschwindet.
#[test]
fn production_source_behaelt_spaeten_produktions_anker() {
    let source = concat!(
        "fn frueh() {}\n\n",
        "#[cfg(test)]\nuse crate::x;\n\n",
        "fn spaeter_anker() {}\n\n",
        "#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n",
    );
    let production = crate::commands::test_util::production_source(source);
    assert!(production.contains("fn spaeter_anker()"), "{production}");
    assert!(!production.contains("mod tests {"), "{production}");
    assert!(
        production.contains("use crate::x;"),
        "der frühe `#[cfg(test)]`-Import ist keine Modulgrenze: {production}"
    );
    // Dieselbe Grenze an einer echten Datei mit eingebettetem `mod tests {`
    // am Ende: `unix_millis` steht vor dem Testmodul und muss im
    // Produktionsschnitt liegen.
    let path = crate::commands::test_util::production_source(include_str!("path.rs"));
    assert!(path.contains("fn unix_millis"), "{path}");
    assert!(!path.contains("mod tests {"), "{path}");
}

/// r-12: die Anwendung ist Linux-only. `lib.rs` trägt genau einen
/// Nicht-Linux-Zweig, den `compile_error!`; jede weitere solche Bedingung
/// würde auf dem einzigen gebauten Ziel nie kompilieren und wäre unbelegt.
#[test]
fn kein_nicht_linux_zweig_im_quelltext() {
    // Die Suchstrings werden zusammengesetzt, damit dieser Test nicht sich
    // selbst findet.
    let not_linux_needle = concat!("not(target_os", " = \"linux\")");
    let lib_cfg_needle = concat!("#[cfg(not(target_os", " = \"linux\"))]");
    let not_unix_needle = concat!("not(", "unix)");
    let unsupported_needle = concat!("\"unsupported-", "platform\"");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let allowed = root.join("lib.rs");
    let mut stack = vec![root];
    let mut visited_lib_rs = false;
    let mut offenders = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let not_linux_hits = text.matches(not_linux_needle).count();
            let not_unix_hits = text.matches(not_unix_needle).count();
            let unsupported_hits = text.matches(unsupported_needle).count();
            if path == allowed {
                visited_lib_rs = true;
                assert_eq!(
                    not_linux_hits, 1,
                    "lib.rs traegt genau einen Nicht-Linux-Zweig"
                );
                assert!(
                    text.contains(lib_cfg_needle) && text.contains("compile_error!"),
                    "der eine Zweig in lib.rs muss #[cfg(...)] + compile_error! sein"
                );
                assert_eq!(
                    not_unix_hits, 0,
                    "lib.rs darf keinen Nicht-Unix-Zweig tragen"
                );
                assert_eq!(
                    unsupported_hits, 0,
                    "lib.rs darf kein verbotenes Plattform-Fehlerliteral tragen"
                );
                continue;
            }
            if not_linux_hits > 0 || not_unix_hits > 0 || unsupported_hits > 0 {
                offenders.push((path, not_linux_hits, not_unix_hits, unsupported_hits));
            }
        }
    }
    assert!(visited_lib_rs, "lib.rs wurde im Walk nicht besucht");
    assert!(
        offenders.is_empty(),
        "Verbotene Nicht-Linux-Bedingungen oder Plattform-Fehlerliterale gefunden: {offenders:?}"
    );
}

/// FR-7: `prepare_app_dir` ist blockierende io und gehört in den
/// blocking-pool. Der Pin schlägt an, wenn der Aufruf vor
/// `spawn_blocking_io(` oder nach dem `.await` steht.
#[test]
fn prepare_app_dir_laeuft_im_blocking_pool() {
    for (source, command) in [
        (
            include_str!("diagnostics.rs"),
            "pub async fn read_log_tail(",
        ),
        (
            include_str!("diagnostics.rs"),
            "pub async fn log_diagnostic(",
        ),
        (
            include_str!("diagnostics.rs"),
            "pub async fn open_logs_folder(",
        ),
        (
            include_str!("steam_backups.rs"),
            "pub async fn open_backups_folder(",
        ),
        (
            include_str!("settings.rs"),
            "pub async fn load_app_settings(",
        ),
        (
            include_str!("settings.rs"),
            "pub async fn save_app_settings(",
        ),
    ] {
        let start = source
            .find(command)
            .unwrap_or_else(|| panic!("command fehlt: {command}"));
        let rest = &source[start..];
        let end = rest
            .find("\n}")
            .unwrap_or_else(|| panic!("ende fehlt: {command}"));
        let body = &rest[..end];
        let spawn = body
            .find("spawn_blocking_io(")
            .unwrap_or_else(|| panic!("kein spawn_blocking_io: {command}"));
        let prepare = body
            .find("prepare_app_dir(")
            .unwrap_or_else(|| panic!("kein prepare_app_dir: {command}"));
        let awaited = spawn
            + body[spawn..]
                .find(".await")
                .unwrap_or_else(|| panic!("kein .await: {command}"));
        assert!(
            spawn < prepare && prepare < awaited,
            "prepare_app_dir liegt nicht im blocking-pool: {command}"
        );
        assert_eq!(
            body.matches("prepare_app_dir(").count(),
            1,
            "prepare_app_dir mehrfach in {command}"
        );
    }
}

fn forbidden_transition_glue_hits(production: &str) -> Vec<&'static str> {
    // Suchmuster über concat!, damit der Pin sich selbst nicht trifft.
    let needles: [(&'static str, &'static str); 5] = [
        ("cmd-wrapper", concat!("_c", "md(")),
        ("from-text", concat!("from_", "text")),
        ("has-known-code", concat!("has_known_", "code")),
        ("from-string", concat!("From<String>", " for AppError")),
        ("into-string", concat!("From<AppError>", " for String")),
    ];
    needles
        .into_iter()
        .filter_map(|(label, needle)| production.contains(needle).then_some(label))
        .collect()
}

/// Stufe B Pin: kein Produktionsmodul unter `src-tauri/src/commands/` darf
/// Übergangsbrücken (Command-Suffix-Wrapper, Text-Erkenner, String-Konvertierungen)
/// oder die früheren freien String-Helfer in `errcode.rs` wiedereinführen.
#[test]
fn kein_string_error_wrapper_im_quelltext() {
    // Gegenprobe: die Prüflogik erkennt jedes verbotene Muster zuverlässig.
    assert_eq!(
        forbidden_transition_glue_hits(concat!("fn foo_c", "md() {}")),
        vec!["cmd-wrapper"]
    );
    assert_eq!(
        forbidden_transition_glue_hits(concat!("AppError::from_", "text(x)")),
        vec!["from-text"]
    );
    assert_eq!(
        forbidden_transition_glue_hits(concat!("errcode::has_known_", "code(x)")),
        vec!["has-known-code"]
    );
    assert_eq!(
        forbidden_transition_glue_hits(concat!("impl From<String>", " for AppError {}")),
        vec!["from-string"]
    );
    assert_eq!(
        forbidden_transition_glue_hits(concat!("impl From<AppError>", " for String {}")),
        vec!["into-string"]
    );

    let commands_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut visited = 0usize;
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&commands_dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(std::ffi::OsStr::to_str) != Some("rs") {
            continue;
        }
        let file_name = path.file_name().unwrap().to_string_lossy();
        if file_name.ends_with("_tests.rs") || file_name == "test_util.rs" {
            continue;
        }
        visited += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        let has_test_module = text.contains("\n#[cfg(test)]\n#[path =")
            || text.contains("\n#[cfg(test)]\nmod tests {");
        let production = if has_test_module {
            crate::commands::test_util::production_source(&text)
        } else {
            text.as_str()
        };
        let hits = forbidden_transition_glue_hits(production);
        if !hits.is_empty() {
            offenders.push((file_name.into_owned(), hits));
        }
    }
    assert!(
        visited >= 25,
        "erwartet alle Command-Module, besucht: {visited}"
    );
    assert!(
        offenders.is_empty(),
        "verbotene String-Error-Übergangsbrücken gefunden: {offenders:?}"
    );

    let errcode_prod = crate::commands::test_util::production_source(include_str!("errcode.rs"));
    for helper in [
        "pub(crate) fn with_detail(",
        "pub(crate) fn has_code(",
        "pub(crate) fn with_context(",
        "pub(crate) fn label_error(",
        "pub(crate) fn read_error(",
        "pub(crate) fn remap_size_limit(",
    ] {
        assert!(
            !errcode_prod.contains(helper),
            "freier String-Helfer darf nicht zurückkehren: {helper}"
        );
    }
}
