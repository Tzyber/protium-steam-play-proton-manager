use super::*;
use crate::commands::download::set_network_origin_probe;
use crate::commands::errcode;
use crate::commands::extract::set_extract_bind_probe;
use crate::commands::scope::{EnvironmentSnapshot, EnvironmentState};
use crate::commands::test_util::TestDir;
use std::sync::{Arc, Barrier};
use std::thread;

fn ge_snapshot(root: &Path) -> EnvironmentSnapshot {
    EnvironmentSnapshot::for_test(
        root.to_path_buf(),
        vec![root.to_path_buf()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    )
}

#[test]
fn ge_install_direct_ipc_snapshot_authority_is_current_and_exact() {
    let root = TestDir::new("ge", "snapshot");
    let other = TestDir::new("ge", "snapshot-other");

    let undiscovered = EnvironmentState::default();
    assert!(undiscovered
        .authorize_ge_install_paths(root.to_str().unwrap())
        .is_err());

    let state = EnvironmentState::for_test(ge_snapshot(&root));
    let (authorized_root, tools_dir) = state
        .authorize_ge_install_paths(root.to_str().unwrap())
        .unwrap();
    assert_eq!(authorized_root, root.path());
    assert_eq!(tools_dir, root.join("compatibilitytools.d"));
    assert!(state.is_current_ge_install_path(&authorized_root, &authorized_root, &tools_dir));
    assert!(state.is_current_ge_install_path(&tools_dir, &authorized_root, &tools_dir));
    assert!(state
        .authorize_ge_install_paths(other.to_str().unwrap())
        .is_err());

    state.replace_for_test(ge_snapshot(&other));
    assert!(state
        .authorize_ge_install_paths(root.to_str().unwrap())
        .is_err());
    assert!(!state.is_current_ge_install_path(&authorized_root, &authorized_root, &tools_dir));
    assert!(state
        .authorize_ge_install_paths(other.to_str().unwrap())
        .is_ok());
}

const GE_NAME: &str = "GE-Proton11-5-x86_64";

/// 6.9: der entpack-cap ist ein eigener cap. Der download-cap (8 GiB) ist
/// keine obergrenze für entpackte bytes; der quelltext-pin hält beide
/// extract-arme auf `MAX_UNPACK_BYTES`.
#[test]
fn ge_install_entpackt_mit_dem_unpack_cap() {
    // Der Download-Cap ist keine Obergrenze für entpackte Bytes.
    const {
        assert!(
            crate::commands::limits::MAX_UNPACK_BYTES
                < crate::commands::download::MAX_DOWNLOAD_BYTES
        )
    };
    let production = crate::commands::test_util::production_source(include_str!("ge_install.rs"));
    // import + `max_bytes` des download-speichers: `MAX_DOWNLOAD_BYTES` steht
    // nur am download, nie am extract.
    assert_eq!(
        production.matches("MAX_DOWNLOAD_BYTES").count(),
        2,
        "MAX_DOWNLOAD_BYTES gehört nur zum download"
    );
    // import + die beiden extract-arme (autorisiert und test-scope).
    assert_eq!(
        production.matches("MAX_UNPACK_BYTES").count(),
        3,
        "beide extract-arme entpacken mit dem unpack-cap"
    );
    // Der autorisierte arm reicht beide caps als `ExtractLimits` durch. Der
    // exakte aufruf-ausschnitt hält auch die reihenfolge: `u64::MAX`/
    // `usize::MAX` oder ein vertauschter cap bricht den pin.
    let arm = crate::commands::test_util::funktion_body(
        production,
        "fn extract_in_authorized_environment(",
    );
    let arm = normalisiert(arm);
    assert!(
        arm.contains("max_unpack_bytes: MAX_UNPACK_BYTES, max_entries: MAX_ENTRIES"),
        "unpack-arm muss beide caps durchreichen: {arm}"
    );
}

/// 6.9: auch der extract-seam reicht den eintrags-cap als `ExtractLimits`
/// durch, statt ihn offen zu lassen. `usize::MAX` an dieser stelle bricht den pin.
#[test]
fn extract_seam_reicht_den_entry_cap_durch() {
    let production = crate::commands::test_util::production_source(include_str!("extract.rs"));
    let body =
        crate::commands::test_util::funktion_body(production, "fn extract_blocking_with_tag(");
    let body = normalisiert(body);
    assert!(
        body.contains("ExtractLimits { max_unpack_bytes, max_entries: MAX_ENTRIES"),
        "seam muss den entry-cap durchreichen: {body}"
    );
}

/// P15/FR-1 (Review P2-2): Signatur-Pins dürfen nicht an Einrückung oder
/// Zeilenumbrüchen hängen; `rustfmt` bricht lange Signaturen und Feldlisten um,
/// ohne die Signatur zu ändern. Deshalb läuft jeder Vergleich über den
/// whitespace-normalisierten Text.
fn normalisiert(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// P15/FR-2 (Review P2-1): die pipeline reicht sowohl den äußeren fehler
/// (scope, autorisierung, cancel) als auch den inneren fehler (extraktion) als
/// typisierten `AppError` mit seinem kanonischen code unverändert durch, ohne
/// einen pauschalen `unavailable`-umschluss.
#[test]
fn extract_pipeline_reicht_beide_apperror_ebenen_unveraendert_durch() {
    let production = crate::commands::test_util::production_source(include_str!("ge_install.rs"));
    let rumpf = normalisiert(crate::commands::test_util::funktion_body(
        production,
        "async fn install_ge_proton_inner",
    ));
    assert!(
        rumpf.contains("let (extract_result, _downloaded_file) = extract_res?; extract_result?;"),
        "äußerer und innerer AppError müssen unverändert durchgereicht werden: {rumpf}"
    );
}

#[test]
fn install_pipeline_prueft_checksum_vor_download() {
    let production = crate::commands::test_util::production_source(include_str!("ge_install.rs"));
    let body = normalisiert(crate::commands::test_util::funktion_body(
        production,
        "async fn install_ge_proton_inner",
    ));
    let preflight = body
        .find("prepare_checksum_then_download(")
        .expect("install_ge_proton_inner muss prepare_checksum_then_download nutzen");
    let download = body
        .find("|| download_archive(")
        .expect("install_ge_proton_inner muss den download erst nach der pruefsumme starten");
    let helper = normalisiert(crate::commands::test_util::funktion_body(
        production,
        "async fn download_archive<P>(",
    ));
    assert!(
        preflight < download,
        "checksum-pruefung muss vor dem download starten"
    );
    assert!(
        helper.contains("download_stream_in_directory("),
        "download_archive muss den archiv-download aufrufen: {helper}"
    );
}

fn ge_archive(root: &Path) -> fs::File {
    let mut bytes = Vec::new();
    {
        let encoder = flate2::write::GzEncoder::new(&mut bytes, flate2::Compression::default());
        let mut archive = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_path(GE_NAME).unwrap();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_cksum();
        archive.append(&header, std::io::empty()).unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path(format!("{GE_NAME}/version")).unwrap();
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
        archive.finish().unwrap();
    }
    let source = root.join("download");
    fs::write(&source, bytes).unwrap();
    fs::File::open(&source).unwrap()
}

fn has_extract_leftovers(tools: &Path) -> bool {
    fs::read_dir(tools)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(steam_layout::EXTRACT_PREFIX)
        })
}

/// Läuft den Authorized-Arm mit der Scope-Closure aus `install_ge_proton`;
/// `during_extract` läuft zwischen Autorisierung und Rename.
fn run_authorized_extract(
    state: &EnvironmentState,
    root: &Path,
    tools: &Path,
    during_extract: impl FnOnce() + 'static,
) -> Result<Result<(), errcode::AppError>, errcode::AppError> {
    let mut during_extract = Some(during_extract);
    let _probe = set_extract_bind_probe(move || {
        if let Some(hook) = during_extract.take() {
            hook();
        }
    });
    let mut handle = ge_archive(root);
    extract_in_authorized_environment(AuthorizedExtract {
        environment: state,
        scope_ok: &|path: &Path| state.is_current_ge_install_path(path, root, tools),
        root_canon: root,
        tools_dir: tools,
        install_name: GE_NAME,
        downloaded_file: &mut handle,
        cancel: &CancelSignal::new(),
    })
}

#[test]
fn rescan_mit_gleichem_root_waehrend_der_extraktion_installiert() {
    let root = TestDir::new("ge", "rescan");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    let state = EnvironmentState::for_test(ge_snapshot(&root));
    let generation = state.current().unwrap().generation;

    let probe_state = state.clone();
    let probe_root = root.to_path_buf();
    let result = run_authorized_extract(&state, &root, &tools, move || {
        probe_state.replace_for_test(ge_snapshot(&probe_root));
    });

    assert!(matches!(result, Ok(Ok(()))), "{result:?}");
    assert!(
        state.current().unwrap().generation > generation,
        "der rescan muss während der extraktion gelaufen sein"
    );
    assert!(tools.join(GE_NAME).join("version").exists());
    assert!(!has_extract_leftovers(&tools));
}

/// A-10: Lesen und Ersetzen des Snapshots aus einem anderen Thread warten
/// nicht auf das Ende der Extraktion. Ein gehaltener Mutex liefe in den
/// Timeout, statt den Test hängen zu lassen.
#[test]
fn snapshot_read_waehrend_der_extraktion_blockiert_nicht() {
    use std::sync::mpsc;
    use std::time::Duration;

    let root = TestDir::new("ge", "read");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    let state = EnvironmentState::for_test(ge_snapshot(&root));
    let (seen_tx, seen_rx) = mpsc::channel();
    let seen = Arc::new(std::sync::Mutex::new(None));
    let seen_for_probe = Arc::clone(&seen);
    let probe_state = state.clone();
    let probe_root = root.to_path_buf();

    let result = run_authorized_extract(&state, &root, &tools, move || {
        let other = probe_state.clone();
        let rescan_root = probe_root.clone();
        thread::spawn(move || {
            other.replace_for_test(ge_snapshot(&rescan_root));
            let _ = seen_tx.send(other.current().map(|snapshot| snapshot.steam_root));
        });
        *seen_for_probe.lock().unwrap() = Some(seen_rx.recv_timeout(Duration::from_secs(5)));
    });

    assert_eq!(*seen.lock().unwrap(), Some(Ok(Ok(root.to_path_buf()))));
    assert!(matches!(result, Ok(Ok(()))), "{result:?}");
    assert!(tools.join(GE_NAME).join("version").exists());
}

/// A-10: die Operation (in Produktion der finale Rename) läuft unter dem
/// Environment-Mutex. Ein paralleles `replace` wartet, bis sie fertig ist.
#[test]
fn ge_install_operation_laeuft_unter_dem_environment_mutex() {
    use std::sync::mpsc;
    use std::time::Duration;

    let root = TestDir::new("ge", "locked");
    let other = root.join("other");
    let tools = root.join("compatibilitytools.d");
    let state = EnvironmentState::for_test(ge_snapshot(&root));
    let (done_tx, done_rx) = mpsc::channel();
    let (replacer, other_snapshot) = (state.clone(), ge_snapshot(&other));

    state
        .with_authorized_ge_install(&root, &tools, || {
            thread::spawn(move || {
                replacer.replace_for_test(other_snapshot);
                let _ = done_tx.send(());
            });
            assert!(
                done_rx.recv_timeout(Duration::from_millis(100)).is_err(),
                "replace darf nicht zwischen prüfung und rename fallen"
            );
            Ok(())
        })
        .unwrap();
    done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(state.current().unwrap().steam_root, other);
}

#[test]
fn root_wechsel_waehrend_der_extraktion_verhindert_den_rename() {
    let root = TestDir::new("ge", "root-switch");
    let other = TestDir::new("ge", "root-other");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    let state = EnvironmentState::for_test(ge_snapshot(&root));

    let probe_state = state.clone();
    let probe_other = other.to_path_buf();
    let result = run_authorized_extract(&state, &root, &tools, move || {
        probe_state.replace_for_test(ge_snapshot(&probe_other));
    });

    let error = result.unwrap().unwrap_err();
    assert!(
        error.has_code(errcode::BLOCKED_LOCATION),
        "root-wechsel muss vor dem rename abbrechen: {error}"
    );
    assert!(!tools.join(GE_NAME).exists());
    assert!(!has_extract_leftovers(&tools));
}

#[test]
fn parse_sha512_hash_extrahiert_128_hex_zeichen() {
    let text = "a1b2c3d4e5f60718293a4b5c6d7e8f901234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef  GE-Proton9-27.tar.gz\n";
    let hash = parse_sha512_hash(text, "GE-Proton9-27.tar.gz").unwrap();
    assert_eq!(
        hash,
        "a1b2c3d4e5f60718293a4b5c6d7e8f901234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef"
    );
}

#[test]
fn parse_sha512_hash_lehnt_ungueltigen_text_ab() {
    assert!(parse_sha512_hash("kein hash hier", "GE-Proton9-27.tar.gz").is_err());
    assert!(parse_sha512_hash("12345 short", "GE-Proton9-27.tar.gz").is_err());
    assert!(parse_sha512_hash("", "GE-Proton9-27.tar.gz").is_err());
}

#[test]
fn parse_sha512_hash_bindet_exakten_assetnamen_und_gnu_starformat() {
    let hash = "a".repeat(128);
    let text = format!("{hash}  other.tar.gz\n{hash} *GE-Proton11-4-x86_64.tar.gz\n");
    assert_eq!(
        parse_sha512_hash(&text, "GE-Proton11-4-x86_64.tar.gz").unwrap(),
        hash
    );
    assert!(parse_sha512_hash(&text, "missing.tar.gz").is_err());
}

#[test]
fn target_arch_normalisierung_ist_injizierbar_und_fail_closed() {
    assert_eq!(normalize_target_arch("x86_64"), Ok(TargetArch::X86_64));
    assert_eq!(normalize_target_arch("aarch64"), Ok(TargetArch::Aarch64));
    assert!(normalize_target_arch("amd64").is_err());
    assert!(normalize_target_arch("arm64").is_err());
    assert!(normalize_target_arch("unknown").is_err());
}

#[test]
fn ge_target_arch_nutzt_die_compile_architektur_ohne_webview_input() {
    let expected = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => panic!("testsystemarchitektur {other:?} ist für GE nicht freigegeben"),
    };
    assert_eq!(ge_target_arch().unwrap(), expected);
}

#[test]
fn release_identity_koppelt_tag_asset_installname_und_checksum_url() {
    let identity = validate_release_identity(
        TargetArch::X86_64,
        "GE-Proton11-4",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4-x86_64.tar.gz",
    )
    .unwrap();
    assert_eq!(identity.install_name, "GE-Proton11-4-x86_64");
    assert_eq!(identity.checksum_asset_name, "GE-Proton11-4-x86_64.tar.gz");
    assert_eq!(
        checksum_url("GE-Proton11-4", &identity),
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4-x86_64.sha512sum"
    );

    for download in [
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4-aarch64.tar.gz",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4-x86_64.tar.gz?x=1",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4-x86_64.tar.gz#fragment",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4-x86_64.tar.gz/extra",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton%31%31-4/GE-Proton11-4-x86_64.tar.gz",
    ] {
        assert!(validate_release_identity(TargetArch::X86_64, "GE-Proton11-4", download).is_err());
    }

    let legacy = validate_release_identity(
        TargetArch::X86_64,
        "GE-Proton11-3",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-3/GE-Proton11-3.tar.gz",
    );
    assert!(legacy.is_ok());
    assert!(validate_release_identity(
        TargetArch::X86_64,
        "GE-Proton11-4",
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-4/GE-Proton11-4.tar.gz",
    )
    .is_err());
}

#[test]
fn verify_file_hash_on_disk_erkennt_abweichungen() {
    let temp_dir = TestDir::new("ge", "verify-hash");
    let file_path = temp_dir.join("test.bin");
    fs::write(&file_path, b"hello world").unwrap();
    let mut file = fs::File::open(&file_path).unwrap();
    let cancel = CancelSignal::new();

    let mut hasher = Sha512::new();
    hasher.update(b"hello world");
    let good_hash = hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();

    assert!(verify_file_hash_on_disk(&mut file, &good_hash, &cancel).is_ok());
    assert!(verify_file_hash_on_disk(&mut file, &"0".repeat(128), &cancel).is_err());
}

#[test]
fn verify_file_hash_on_disk_bricht_bei_cancel_ab() {
    let temp_dir = TestDir::new("ge", "verify-hash-cancel");
    let file_path = temp_dir.join("test.bin");
    fs::write(&file_path, b"hello world").unwrap();
    let mut file = fs::File::open(&file_path).unwrap();
    let cancel = CancelSignal::new();

    let mut hasher = Sha512::new();
    hasher.update(b"hello world");
    let good_hash = hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();

    cancel.cancel();
    let error = verify_file_hash_on_disk(&mut file, &good_hash, &cancel).unwrap_err();
    assert_eq!(error, errcode::AppError::new(errcode::CANCELLED));
}

#[test]
fn nur_http_404_ist_ein_fehlendes_checksum_asset() {
    assert!(is_missing_checksum_asset(&Sha512FetchError::Http(404)));
    assert!(!is_missing_checksum_asset(&Sha512FetchError::Http(403)));
    assert!(!is_missing_checksum_asset(&Sha512FetchError::Failed(
        "timeout".into()
    )));
}

#[test]
fn cancel_nach_sha_vor_extract_raeumt_datei_und_registry_auf() {
    let root = TestDir::new("ge", "cancel-boundary");
    let path = root.join("download.tar.gz");
    fs::write(&path, b"attacker path").unwrap();
    let registry = CancelRegistry::default();
    let cancel = crate::commands::download::register_download(&registry, "post-sha").unwrap();

    cancel.cancel();
    let result = cancel_before_extract(&cancel);
    assert_eq!(
        result.unwrap_err(),
        errcode::AppError::new(errcode::CANCELLED)
    );
    assert!(
        path.exists(),
        "cancel vor extract darf keinen später angelegten pfad löschen"
    );
    assert_eq!(fs::read(&path).unwrap(), b"attacker path");

    crate::commands::download::clear_registered_download(&registry, "post-sha");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "registry muss nach dem install-wrapper leer sein"
    );
}

#[test]
fn cancel_nach_guard_check_verhindert_extract_mutation() {
    let root = TestDir::new("ge", "cancel-guard");
    let tools = root.join("compatibilitytools.d");
    let state = EnvironmentState::for_test(ge_snapshot(&root));
    let registry = CancelRegistry::default();
    let cancel = crate::commands::download::register_download(&registry, "guard-cancel").unwrap();
    let entered_guard = Arc::new(Barrier::new(2));
    let release_closure = Arc::new(Barrier::new(2));
    let worker_entered = Arc::clone(&entered_guard);
    let worker_release = Arc::clone(&release_closure);
    let worker_cancel = Arc::clone(&cancel);
    let worker_state = state.clone();
    let worker_root = root.to_path_buf();
    let worker_tools = tools.clone();
    let worker = thread::spawn(move || {
        worker_state.with_authorized_ge_install(&worker_root, &worker_tools, || Ok(()))?;
        worker_entered.wait();
        worker_release.wait();
        extract_after_cancel_check(&worker_cancel, || {
            fs::create_dir_all(&worker_tools)?;
            Ok(())
        })
    });

    entered_guard.wait();
    cancel.cancel();
    release_closure.wait();
    let result = worker.join().unwrap();
    assert_eq!(
        result.unwrap_err(),
        errcode::AppError::new(errcode::CANCELLED)
    );
    assert!(!tools.exists(), "cancel vor extract darf kein ziel anlegen");

    let mut map = registry.0.lock().unwrap();
    map.remove("guard-cancel");
    assert!(map.is_empty(), "registry muss nach cancel bereinigt werden");
}

/// Körper von `install_ge_proton_inner` bis zum nächsten Command-Attribut;
/// gemeinsamer slice für die quelltext-pins der pipeline.
fn pipeline_body() -> &'static str {
    let source = include_str!("ge_install.rs");
    let start = source
        .find("pub(super) async fn install_ge_proton_inner")
        .expect("install_ge_proton_inner fehlt");
    &source[start
        ..source
            .find("#[tauri::command]")
            .expect("kein #[tauri::command] nach der pipeline")]
}

#[test]
fn install_pipeline_oeffnet_downloadpfad_nicht_erneut() {
    let body = pipeline_body();
    assert!(!body.contains("File::open(&download_path"));
    assert!(!body.contains("cleanup_download_path"));
    assert!(!body.contains("download_file_name"));
    assert!(!body.contains("download_path"));
    assert!(!body.contains("download_path_str"));
    // der disk-hash läuft über denselben owned-handle, nie über einen pfad
    assert!(body.contains("verify_file_hash_on_disk("));
    assert!(body.contains("= extract_in_authorized_environment("));
    assert!(body.contains("extract_blocking_with_tag_with_hook("));
    assert!(body.contains("&mut downloaded_file"));
}

/// R-01 (Audit 2026-11-17): `open_downloads_directory` macht mkdir,
/// canonicalize und stat und gehört wie alle Nachbarschritte der Phase in den
/// blocking-pool; auf dem Tokio-Worker würde es mitten im Download Progress
/// und Cancel auf langsamem I/O blockieren. Der Pin schlägt an, sobald der
/// Aufruf ausserhalb eines spawn_blocking_io-Abschnitts steht.
#[test]
fn open_downloads_directory_laeuft_im_blocking_pool() {
    let body = pipeline_body();
    let call = body
        .find("open_downloads_directory(")
        .expect("kein open_downloads_directory-aufruf im pipeline-koerper");
    let spawn = body[..call]
        .rfind("spawn_blocking_io(")
        .expect("kein spawn_blocking_io vor dem aufruf");
    let awaited = spawn
        + body[spawn..]
            .find(".await")
            .expect("kein .await nach dem spawn");
    assert!(
        call < awaited,
        "open_downloads_directory liegt nicht im blocking-pool: {}",
        &body[call..(call + 80).min(body.len())]
    );
}

/// R5: ein vorhandener, offen angelegter Cache und `downloads` werden beim
/// Öffnen verengt, damit ein gelöschter und neu entstandener Cache nicht offen
/// bleibt.
#[cfg(unix)]
#[test]
fn open_downloads_directory_verengt_cache_und_downloads_auf_0700() {
    use std::os::unix::fs::PermissionsExt;
    let root = TestDir::new("ge", "downloads-mode");
    let cache = root.join("cache");
    let downloads = cache.join("downloads");
    fs::create_dir_all(&downloads).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&downloads, fs::Permissions::from_mode(0o755)).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&cache), 0o755);
    assert_eq!(mode(&downloads), 0o755);

    let (_directory, _identity) = open_downloads_directory(&cache).unwrap();

    assert_eq!(mode(&cache), 0o700);
    assert_eq!(mode(&downloads), 0o700);
}

/// B8: fehlt `downloads` in einem bereits vorhandenen, offen angelegten Cache,
/// entsteht es privat; der Bestand des Caches wird dabei mitverengt.
#[cfg(unix)]
#[test]
fn open_downloads_directory_legt_fehlendes_downloads_privat_an() {
    use std::os::unix::fs::PermissionsExt;
    let root = TestDir::new("ge", "downloads-create");
    let cache = root.join("cache");
    let downloads = cache.join("downloads");
    fs::create_dir_all(&cache).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!downloads.exists(), "fixture muss ohne downloads starten");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let (_directory, _identity) = open_downloads_directory(&cache).unwrap();

    assert_eq!(mode(&cache), 0o700);
    assert_eq!(mode(&downloads), 0o700);
}

#[tokio::test]
async fn install_ge_proton_validiert_release_tag() {
    let temp_dir = TestDir::new("ge", "tag");
    let cache_dir = temp_dir.join("cache");

    let res = install_ge_proton_inner(
        InstallJob {
            steam_root: temp_dir.to_str().unwrap(),
            target_arch: TargetArch::X86_64,
            release_tag: "Proton-9.0",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz",
            download_id: "dl-1",
            cache_dir: &cache_dir,
            cancel_flag: Arc::new(CancelSignal::new()),
            dialog_locale: DialogLocale::De,
            scope_ok: Arc::new(|_: &Path| true),
            environment: ExtractEnvironment::StaticScopeOnly,
        },
        InstallSinks {
            on_progress: |_: u64, _: Option<u64>| {},
            on_phase: |_: &str, _: bool| {},
            confirm_unverified: |_: UnverifiedConfirmationRequest| std::future::ready(Ok(true)),
        },
    )
    .await;

    assert!(res.is_err(), "non-GE tag muss abgewiesen werden: {res:?}");
    assert!(res.unwrap_err().has_code(errcode::INVALID_ID));
}

#[tokio::test]
async fn install_ge_proton_validiert_download_url() {
    let temp_dir = TestDir::new("ge", "url");
    let cache_dir = temp_dir.join("cache");

    let res = install_ge_proton_inner(
        InstallJob {
            steam_root: temp_dir.to_str().unwrap(),
            target_arch: TargetArch::X86_64,
            release_tag: "GE-Proton9-27",
            download_url: "https://evil.com/GE-Proton9-27.tar.gz",
            download_id: "dl-1",
            cache_dir: &cache_dir,
            cancel_flag: Arc::new(CancelSignal::new()),
            dialog_locale: DialogLocale::De,
            scope_ok: Arc::new(|_: &Path| true),
            environment: ExtractEnvironment::StaticScopeOnly,
        },
        InstallSinks {
            on_progress: |_: u64, _: Option<u64>| {},
            on_phase: |_: &str, _: bool| {},
            confirm_unverified: |_: UnverifiedConfirmationRequest| std::future::ready(Ok(true)),
        },
    )
    .await;

    assert!(
        res.is_err(),
        "evil download URL muss abgewiesen werden: {res:?}"
    );
}

#[tokio::test]
async fn install_ge_proton_lehnt_existierendes_ziel_ab() {
    let temp_dir = TestDir::new("ge", "exists");
    let tools_dir = temp_dir.join("compatibilitytools.d").join("GE-Proton9-27");
    fs::create_dir_all(&tools_dir).unwrap();
    let cache_dir = temp_dir.join("cache");

    let res = install_ge_proton_inner(
        InstallJob {
            steam_root: temp_dir.to_str().unwrap(),
            target_arch: TargetArch::X86_64,
            release_tag: "GE-Proton9-27",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz",
            download_id: "dl-1",
            cache_dir: &cache_dir,
            cancel_flag: Arc::new(CancelSignal::new()),
            dialog_locale: DialogLocale::De,
            scope_ok: Arc::new(|_: &Path| true),
            environment: ExtractEnvironment::StaticScopeOnly,
        },
        InstallSinks {
            on_progress: |_: u64, _: Option<u64>| {},
            on_phase: |_: &str, _: bool| {},
            confirm_unverified: |_: UnverifiedConfirmationRequest| std::future::ready(Ok(true)),
        },
    )
    .await;

    assert!(
        res.is_err(),
        "bereits existierendes Ziel muss abgewiesen werden: {res:?}"
    );
    assert!(res.unwrap_err().has_code(errcode::TOOL_EXISTS));
}

#[tokio::test]
async fn install_ge_proton_meldet_extract_crash_reste_und_loescht_nicht() {
    let temp_dir = TestDir::new("ge", "leftover");
    let tools = temp_dir.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    let leftover = tools.join(format!(
        "{}{}-leftover",
        steam_layout::EXTRACT_PREFIX,
        std::process::id()
    ));
    fs::create_dir(&leftover).unwrap();
    let cache_dir = temp_dir.join("cache");

    let res = install_ge_proton_inner(
        InstallJob {
            steam_root: temp_dir.to_str().unwrap(),
            target_arch: TargetArch::X86_64,
            release_tag: "GE-Proton9-27",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz",
            download_id: "dl-1",
            cache_dir: &cache_dir,
            cancel_flag: Arc::new(CancelSignal::new()),
            dialog_locale: DialogLocale::De,
            scope_ok: Arc::new(|_: &Path| true),
            environment: ExtractEnvironment::StaticScopeOnly,
        },
        InstallSinks {
            on_progress: |_: u64, _: Option<u64>| {},
            on_phase: |_: &str, _: bool| {},
            confirm_unverified: |_: UnverifiedConfirmationRequest| std::future::ready(Ok(true)),
        },
    )
    .await;

    let err = res.unwrap_err();
    assert!(
        err.has_code(errcode::INCOMPLETE),
        "crash-reste müssen als incomplete gemeldet werden: {err}"
    );
    assert!(
        err.detail.contains(steam_layout::EXTRACT_PREFIX),
        "err: {err}"
    );
    assert!(
        leftover.exists(),
        "crash-rest darf nie automatisch gelöscht werden"
    );
}

#[test]
fn extract_fehler_behalten_ihren_code_statt_unavailable() {
    // r-09: der frühere pauschale umschluss auf unavailable hat einem abbruch
    // oder einem belegten ziel die klasse genommen; mit AppError tragen alle
    // extract-fehler ihren kanonischen code typsicher ohne umschluss.
    let root = TestDir::new("ge", "extract-codes");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(tools.join(GE_NAME)).unwrap();
    let state = EnvironmentState::for_test(ge_snapshot(&root));

    let exists_err = run_authorized_extract(&state, &root, &tools, || {})
        .unwrap()
        .unwrap_err();
    assert!(exists_err.has_code(errcode::TOOL_EXISTS), "{exists_err}");
    assert!(!exists_err.has_code(errcode::UNAVAILABLE), "{exists_err}");
}

#[tokio::test]
async fn install_ge_proton_lehnt_unscoped_steam_root_ab() {
    let temp_dir = TestDir::new("ge", "unscope");
    let cache_dir = temp_dir.join("cache");

    let res = install_ge_proton_inner(
        InstallJob {
            steam_root: temp_dir.to_str().unwrap(),
            target_arch: TargetArch::X86_64,
            release_tag: "GE-Proton9-27",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz",
            download_id: "dl-1",
            cache_dir: &cache_dir,
            cancel_flag: Arc::new(CancelSignal::new()),
            dialog_locale: DialogLocale::De,
            scope_ok: Arc::new(|_: &Path| false),
            environment: ExtractEnvironment::StaticScopeOnly,
        },
        InstallSinks {
            on_progress: |_: u64, _: Option<u64>| {},
            on_phase: |_: &str, _: bool| {},
            confirm_unverified: |_: UnverifiedConfirmationRequest| std::future::ready(Ok(true)),
        },
    )
    .await;

    assert!(
        res.is_err(),
        "unscoped steam_root muss abgewiesen werden: {res:?}"
    );
    assert!(res.unwrap_err().has_code(errcode::BLOCKED_LOCATION));
}

fn serve_ge_release(archive: &[u8], checksum: &str) -> String {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let archive = archive.to_vec();
    let checksum = checksum.to_string();
    thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        request.extend_from_slice(&buf[..n]);
                        if request.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let request_line = String::from_utf8_lossy(&request);
            let path = request_line
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, body): (&str, &[u8]) = if path.ends_with(".sha512sum") {
                ("200 OK", checksum.as_bytes())
            } else if path.ends_with(".tar.gz") {
                ("200 OK", archive.as_slice())
            } else {
                ("404 Not Found", b"")
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn install_ge_proton_authorized_arm_installiert_tool_end_to_end() {
    use std::io::Read as _;

    let root = TestDir::new("ge", "authorized-e2e");
    let cache_dir = root.join("cache");
    let state = EnvironmentState::for_test(ge_snapshot(&root));
    let (authorized_root, authorized_tools) = state
        .authorize_ge_install_paths(root.to_str().unwrap())
        .unwrap();

    let mut archive_file = ge_archive(&root);
    let mut archive_bytes = Vec::new();
    archive_file.read_to_end(&mut archive_bytes).unwrap();
    let mut hasher = Sha512::new();
    hasher.update(&archive_bytes);
    let hash = crate::commands::fd::hex_lower(&hasher.finalize());
    let checksum = format!("{hash}  GE-Proton11-5-x86_64.tar.gz\n");
    let origin = serve_ge_release(&archive_bytes, &checksum);
    let _origin_probe = set_network_origin_probe(&origin);

    let scope_state = state.clone();
    let scope_ok: Arc<dyn Fn(&Path) -> bool + Send + Sync> = Arc::new(move |path| {
        scope_state.is_current_ge_install_path(path, &authorized_root, &authorized_tools)
    });

    let res = install_ge_proton_inner(
        InstallJob {
            steam_root: root.to_str().unwrap(),
            target_arch: TargetArch::X86_64,
            release_tag: "GE-Proton11-5",
            download_url: "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-5/GE-Proton11-5-x86_64.tar.gz",
            download_id: "dl-authorized",
            cache_dir: &cache_dir,
            cancel_flag: Arc::new(CancelSignal::new()),
            dialog_locale: DialogLocale::De,
            scope_ok,
            environment: ExtractEnvironment::Authorized(state.clone()),
        },
        InstallSinks {
            on_progress: |_: u64, _: Option<u64>| {},
            on_phase: |_: &str, _: bool| {},
            confirm_unverified: |_: UnverifiedConfirmationRequest| std::future::ready(Ok(true)),
        },
    )
    .await;

    let status = res.expect("autorisierter e2e-install muss gelingen");
    assert_eq!(status, InstallGeResult::Verified);
    let tools = root.join("compatibilitytools.d");
    assert_eq!(
        fs::read_to_string(tools.join(GE_NAME).join("version")).unwrap(),
        "ok\n"
    );
    assert!(!has_extract_leftovers(&tools));
}

// ---- FR-5: existenzprüfung ohne symlink-verfolgung ----

const GE_RELEASE_URL: &str = "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton11-5/GE-Proton11-5-x86_64.tar.gz";

fn ge_resolve(root: &Path) -> Result<GeInstallTargets, errcode::AppError> {
    resolve_ge_install_targets(
        root.to_str().unwrap(),
        TargetArch::X86_64,
        "GE-Proton11-5",
        GE_RELEASE_URL,
        "dl-1",
        &|_: &Path| true,
    )
}

/// `.exists()` folgt dem symlink und sah ein totes ziel als frei; der rename
/// hätte es verdrängt. Ein vorhandener eintrag bleibt ein vorhandener eintrag.
#[cfg(unix)]
#[test]
fn resolve_zaehlt_einen_toten_symlink_als_belegtes_ziel() {
    let root = TestDir::new("ge", "dangling");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    std::os::unix::fs::symlink(tools.join("fehlt"), tools.join(GE_NAME)).unwrap();

    let error = ge_resolve(&root).err().expect("fehler erwartet");

    assert!(error.has_code(errcode::TOOL_EXISTS), "{error}");
}

/// EACCES beim stat des ziels ist keine abwesenheit. `0o400` lässt `read_dir`
/// zu und den stat des kindes scheitern, damit genau die zielprüfung greift.
#[cfg(unix)]
#[test]
fn resolve_meldet_eacces_des_zielpfads_als_unreadable() {
    use std::os::unix::fs::PermissionsExt;
    let root = TestDir::new("ge", "target-eacces");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    fs::set_permissions(&tools, fs::Permissions::from_mode(0o400)).unwrap();
    let unreadable = fs::symlink_metadata(tools.join(GE_NAME)).is_err();

    let result = ge_resolve(&root);

    fs::set_permissions(&tools, fs::Permissions::from_mode(0o700)).unwrap();
    if !unreadable {
        // root umgeht den rechtecheck des kernels; der EACCES-fall ist dann
        // nicht herstellbar (derselbe guard wie in libraryfolders_tests).
        return;
    }
    let error = result.err().expect("fehler erwartet");
    assert!(error.has_code(errcode::UNREADABLE), "{error}");
}

/// Ein unlesbares `compatibilitytools.d` ist ein fehler, nicht "keine reste".
/// Unter root macht ein selbstreferenz-symlink aus dem fall ein belegtes ELOOP.
#[cfg(unix)]
#[test]
fn resolve_meldet_eacces_des_toolverzeichnisses_als_unreadable() {
    use std::os::unix::fs::PermissionsExt;
    let root = TestDir::new("ge", "tools-eacces");
    let tools = root.join("compatibilitytools.d");
    fs::create_dir_all(&tools).unwrap();
    fs::set_permissions(&tools, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&tools).is_ok() {
        fs::set_permissions(&tools, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir(&tools).unwrap();
        std::os::unix::fs::symlink(&tools, &tools).unwrap();
    }

    let error = ge_resolve(&root).err().expect("fehler erwartet");

    assert!(error.has_code(errcode::UNREADABLE), "{error}");
    assert!(
        error.detail.contains("read compatibilitytools.d"),
        "read_dir-zweig nicht getroffen: {error}"
    );
    let _ = fs::set_permissions(&tools, fs::Permissions::from_mode(0o700));
}

#[test]
fn eintragsfehler_im_toolverzeichnis_wird_kodiert() {
    let error = leftover_name(Err(std::io::Error::from(
        std::io::ErrorKind::PermissionDenied,
    )))
    .unwrap_err();

    assert!(error.has_code(errcode::UNREADABLE), "{error}");
}

#[tokio::test]
async fn prepare_checksum_lehnt_404_ohne_bestaetigung_vor_download_ab() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let identity = GeReleaseIdentity {
        install_name: "GE-Proton11-5".to_string(),
        checksum_asset_name: "GE-Proton11-5.tar.gz".to_string(),
    };
    let cancel = Arc::new(CancelSignal::new());
    let downloads = Arc::new(AtomicUsize::new(0));
    let downloads_spy = Arc::clone(&downloads);

    let err = prepare_checksum_then_download(
        "GE-Proton11-5",
        &identity,
        &cancel,
        DialogLocale::De,
        |_, _| async { Err(Sha512FetchError::Http(404)) },
        |_| std::future::ready(Ok(false)),
        || async move {
            downloads_spy.fetch_add(1, Ordering::SeqCst);
            Ok::<(), errcode::AppError>(())
        },
    )
    .await
    .unwrap_err();

    assert!(err.has_code(errcode::UNVERIFIED_REJECTED), "{err}");
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn prepare_checksum_laedt_nach_404_bestaetigung_und_verifiziert_unverified() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let temp_dir = TestDir::new("ge", "404-ok");
    let archive_path = temp_dir.join("archive.tar.gz");
    fs::write(&archive_path, b"payload").unwrap();

    let identity = GeReleaseIdentity {
        install_name: "GE-Proton11-5".to_string(),
        checksum_asset_name: "GE-Proton11-5.tar.gz".to_string(),
    };
    let cancel = Arc::new(CancelSignal::new());
    let downloads = Arc::new(AtomicUsize::new(0));
    let downloads_spy = Arc::clone(&downloads);
    let path_for_dl = archive_path.clone();

    let (expected, file) = prepare_checksum_then_download(
        "GE-Proton11-5",
        &identity,
        &cancel,
        DialogLocale::De,
        |_, _| async { Err(Sha512FetchError::Http(404)) },
        |_| std::future::ready(Ok(true)),
        || async move {
            downloads_spy.fetch_add(1, Ordering::SeqCst);
            Ok::<fs::File, errcode::AppError>(fs::File::open(&path_for_dl).unwrap())
        },
    )
    .await
    .unwrap();

    assert_eq!(downloads.load(Ordering::SeqCst), 1);
    assert_eq!(expected, ExpectedChecksum::UnverifiedConfirmed);
    let (status, _) = verify_downloaded_artifact(file, String::new(), expected, &cancel)
        .await
        .unwrap();
    assert_eq!(status, InstallGeResult::Unverified);
}

#[tokio::test]
async fn prepare_checksum_bricht_bei_http_500_und_defektem_hash_vor_download_ab() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let identity = GeReleaseIdentity {
        install_name: "GE-Proton11-5".to_string(),
        checksum_asset_name: "GE-Proton11-5.tar.gz".to_string(),
    };
    let cancel = Arc::new(CancelSignal::new());
    let downloads = Arc::new(AtomicUsize::new(0));

    let dl = Arc::clone(&downloads);
    let http_err = prepare_checksum_then_download(
        "GE-Proton11-5",
        &identity,
        &cancel,
        DialogLocale::En,
        |_, _| async { Err(Sha512FetchError::Http(500)) },
        |_| std::future::ready(Ok(true)),
        || async move {
            dl.fetch_add(1, Ordering::SeqCst);
            Ok::<(), errcode::AppError>(())
        },
    )
    .await
    .unwrap_err();
    assert!(http_err.has_code(errcode::CHECKSUM_FAILED), "{http_err}");

    let dl = Arc::clone(&downloads);
    let parse_err = prepare_checksum_then_download(
        "GE-Proton11-5",
        &identity,
        &cancel,
        DialogLocale::En,
        |_, _| async { Ok("broken-checksum-line".to_string()) },
        |_| std::future::ready(Ok(true)),
        || async move {
            dl.fetch_add(1, Ordering::SeqCst);
            Ok::<(), errcode::AppError>(())
        },
    )
    .await
    .unwrap_err();
    assert!(parse_err.has_code(errcode::CHECKSUM_FAILED), "{parse_err}");
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn prepare_checksum_laedt_bei_gueltigem_hash_und_verifiziert_auf_disk() {
    use std::io::Read as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let temp_dir = TestDir::new("ge", "hash-ok");
    let archive_path = temp_dir.join("archive.tar.gz");
    let content = b"ge-proton-verified-payload";
    fs::write(&archive_path, content).unwrap();
    let mut hasher = Sha512::new();
    hasher.update(content);
    let hex_hash: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let identity = GeReleaseIdentity {
        install_name: "GE-Proton11-5".to_string(),
        checksum_asset_name: "GE-Proton11-5.tar.gz".to_string(),
    };
    let cancel = Arc::new(CancelSignal::new());
    let downloads = Arc::new(AtomicUsize::new(0));
    let dl = Arc::clone(&downloads);
    let path_for_dl = archive_path.clone();
    let sum_line = format!("{hex_hash}  GE-Proton11-5.tar.gz\n");

    let (expected, file) = prepare_checksum_then_download(
        "GE-Proton11-5",
        &identity,
        &cancel,
        DialogLocale::De,
        |_, _| {
            let line = sum_line.clone();
            async move { Ok(line) }
        },
        |_| std::future::ready(Ok(false)),
        || async move {
            dl.fetch_add(1, Ordering::SeqCst);
            Ok::<fs::File, errcode::AppError>(fs::File::open(&path_for_dl).unwrap())
        },
    )
    .await
    .unwrap();

    assert_eq!(downloads.load(Ordering::SeqCst), 1);
    let (status, mut verified_file) = verify_downloaded_artifact(file, hex_hash, expected, &cancel)
        .await
        .unwrap();
    assert_eq!(status, InstallGeResult::Verified);
    let mut roundtrip = Vec::new();
    verified_file.read_to_end(&mut roundtrip).unwrap();
    assert_eq!(roundtrip, content);
}

#[test]
fn registry_entry_cleared_when_guard_drops_during_unwind() {
    let registry = CancelRegistry::default();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (_cancel, _guard) = RegisteredDownload::register(&registry, "dl-unwind").unwrap();
        panic!("simulated panic while download registered");
    }));
    assert!(panicked.is_err());

    let (_next, _next_guard) = RegisteredDownload::register(&registry, "dl-after-panic")
        .expect("registry muss nach Unwind wieder frei sein");
}

#[cfg(unix)]
fn assert_open_downloads_eacces(locked_dir: &Path, cache_dir: &Path, expected_detail: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(locked_dir, fs::Permissions::from_mode(0o500)).unwrap();
    let eacces_active = fs::create_dir(locked_dir.join("probe")).is_err();

    let result = if eacces_active {
        Some(open_downloads_directory(cache_dir))
    } else {
        None
    };

    fs::set_permissions(locked_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let Some(result) = result else {
        // root umgeht den rechtecheck des kernels; der EACCES-fall ist dann
        // nicht herstellbar.
        return;
    };
    let error = result.expect_err("fehler erwartet");
    assert!(error.has_code(errcode::PERMISSION_DENIED), "{error}");
    assert!(
        error.detail.contains(expected_detail),
        "erwarteter Fehlerzweig ({expected_detail}) nicht getroffen: {error}"
    );
}

#[cfg(unix)]
#[test]
fn open_downloads_directory_meldet_eacces_bei_cache_anlage_als_permission_denied() {
    let root = TestDir::new("ge", "cache-eacces");
    let parent = root.join("parent");
    let cache_dir = parent.join("cache");
    fs::create_dir_all(&parent).unwrap();
    assert_open_downloads_eacces(&parent, &cache_dir, "create app cache dir");
}

#[cfg(unix)]
#[test]
fn open_downloads_directory_meldet_eacces_bei_downloads_anlage_als_permission_denied() {
    let root = TestDir::new("ge", "downloads-eacces");
    let cache_dir = root.join("cache");
    fs::create_dir_all(&cache_dir).unwrap();
    assert_open_downloads_eacces(&cache_dir, &cache_dir, "create downloads dir");
}

#[tokio::test]
async fn authorize_with_registered_cancel_ist_waehrend_authorize_abbrechbar_und_raeumt_auf() {
    let registry = CancelRegistry::default();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();

    let auth_fut = authorize_with_registered_cancel(&registry, "dl-auth-cancel", async {
        let _ = started_tx.send(());
        let _ = release_rx.await;
        Ok::<&'static str, errcode::AppError>("authorized")
    });
    let cancel_fut = async {
        started_rx.await.unwrap();
        let cancel_res =
            crate::commands::download::cancel_registered_download(&registry, "dl-auth-cancel");
        assert!(cancel_res.is_ok(), "{cancel_res:?}");
        let _ = release_tx.send(());
    };

    let (auth_res, ()) = tokio::join!(auth_fut, cancel_fut);
    let Err(err) = auth_res else {
        panic!("cancel waehrend authorize muss CANCELLED liefern");
    };
    assert_eq!(err, errcode::AppError::new(errcode::CANCELLED));
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "registry muss durch Drop von RegisteredDownload wieder leer sein"
    );
}

#[tokio::test]
async fn authorize_with_registered_cancel_propagiert_fehler_und_raeumt_registry_auf() {
    let registry = CancelRegistry::default();
    let auth_res = authorize_with_registered_cancel(&registry, "dl-auth-fail", async {
        Err::<(), errcode::AppError>(errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            "auth failed",
        ))
    })
    .await;

    let Err(err) = auth_res else {
        panic!("authorize-fehler muss propagiert werden");
    };
    assert!(err.has_code(errcode::UNAVAILABLE), "{err}");
    assert_eq!(err.detail, "auth failed");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "registry muss nach authorize-fehler wieder leer sein"
    );
}
