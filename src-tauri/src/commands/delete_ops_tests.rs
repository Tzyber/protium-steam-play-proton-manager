use super::*;
use crate::commands::delete_inspect::DeleteAction;
use crate::commands::test_util::{production_source, wsg_fixture};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn orphan_fixture(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = wsg_fixture(tag);
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    let compatdata = steamapps.join("compatdata/999999");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&compatdata).unwrap();

    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        steam.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), lf_vdf).unwrap();
    (root, steam)
}

fn orphan_request(steam: &std::path::Path) -> PrepareDeleteRequest {
    PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: steam
            .join("steamapps/compatdata/999999")
            .to_str()
            .unwrap()
            .to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    }
}

/// Snapshot, der genau diese Wurzel als Steam-Root führt. Ersetzt das frühere
/// permissive Prädikat, damit die Root-Bindung aus F1 wirklich greift.
fn snapshot_for(steam_root: &std::path::Path) -> EnvironmentSnapshot {
    EnvironmentSnapshot::for_test(
        std::fs::canonicalize(steam_root).unwrap(),
        Vec::new(),
        Vec::new(),
        std::path::PathBuf::from("/nonexistent-cache"),
        std::path::PathBuf::from("/nonexistent-config"),
    )
}

fn prepare_with_snapshot(
    registry: &PendingDeleteRegistry,
    request: &PrepareDeleteRequest,
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
) -> Result<PendingDeleteInfo, errcode::AppError> {
    let snapshot = snapshot_for(std::path::Path::new(&request.steam_root));
    prepare_delete_inner(registry, request, &snapshot, is_steam_running_fn)
}

fn execute_confirmed(
    registry: &PendingDeleteRegistry,
    token: &str,
    is_steam_running: impl Fn() -> Result<bool, errcode::AppError>,
) -> Result<DeleteResult, errcode::AppError> {
    execute_delete_pipeline(registry, token, &|_| true, is_steam_running)
}

#[cfg(target_os = "linux")]
fn claimed_test_path(claimed: &ClaimedDeleteTarget, parent: &fs::File) -> std::path::PathBuf {
    use std::os::fd::AsRawFd;
    std::path::PathBuf::from(format!(
        "/proc/self/fd/{}/{}",
        parent.as_raw_fd(),
        claimed.name.to_string_lossy()
    ))
}

fn execute_delete_after_inspection(
    registry: &PendingDeleteRegistry,
    token: &str,
    scope_ok: &(dyn Fn(&Path) -> bool + Send + Sync),
    is_steam_running_fn: impl Fn() -> Result<bool, errcode::AppError>,
    before_claim_fn: impl FnOnce(),
    remove_dir_all_fn: &mut dyn FnMut(&Path) -> std::io::Result<()>,
) -> Result<DeleteResult, errcode::AppError> {
    execute_delete_pipeline_inner(
        registry,
        token,
        scope_ok,
        is_steam_running_fn,
        before_claim_fn,
        || {},
        &mut |claimed, parent| remove_dir_all_fn(&claimed_test_path(claimed, parent)),
    )
}

/// Wie `execute_delete_after_inspection`, aber mit Haken zwischen Claim und
/// Identitätsprüfung des Claims.
fn execute_delete_after_claim(
    registry: &PendingDeleteRegistry,
    token: &str,
    after_claim_fn: impl FnOnce(),
    remove_dir_all_fn: &mut dyn FnMut(&Path) -> std::io::Result<()>,
) -> Result<DeleteResult, errcode::AppError> {
    execute_delete_pipeline_inner(
        registry,
        token,
        &|_| true,
        || Ok(false),
        || {},
        after_claim_fn,
        &mut |claimed, parent| remove_dir_all_fn(&claimed_test_path(claimed, parent)),
    )
}

/// Standard-Remove für Tests, die keinen Fehler injizieren.
fn standard_remove(path: &Path) -> std::io::Result<()> {
    std::fs::remove_dir_all(path)
}

/// Fehlerinjektion für den Remove-Haken: der Abbau hat begonnen (ein Kind ist
/// weg) und bricht dann mit EIO ab.
fn teilweiser_remove(path: &Path) -> std::io::Result<()> {
    let kind = std::fs::read_dir(path)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|candidate| candidate.is_dir())
        .ok_or_else(|| std::io::Error::from_raw_os_error(libc::EIO))?;
    std::fs::remove_dir_all(&kind)?;
    Err(std::io::Error::from_raw_os_error(libc::EIO))
}

/// Fehlerinjektion: das Ziel ist beim Remove bereits verschwunden.
fn fehlendes_remove(_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::NotFound))
}

/// Steam-Check-Reader mit fester Antwortfolge. Ein Aufruf mehr als geplant
/// panikt, damit ein zusätzlicher Check nicht stillschweigend durchgeht.
fn steam_checks(
    states: Vec<Result<bool, errcode::AppError>>,
) -> impl Fn() -> Result<bool, errcode::AppError> {
    let states = std::cell::RefCell::new(states.into_iter());
    move || {
        states
            .borrow_mut()
            .next()
            .expect("steam-check wurde öfter gerufen als geplant")
    }
}

/// Fixture für ein orphan-Ziel unter `relative`; die Wurzel ist als einzige
/// Library gelistet und das Ziel ist kein installiertes Spiel.
fn orphan_fixture_mit_ziel(
    tag: &str,
    relative: &str,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let (root, steam) = orphan_fixture(tag);
    let target = steam.join(relative);
    std::fs::create_dir_all(&target).unwrap();
    (root, steam, target)
}

fn ziel_request(
    steam: &Path,
    target_type: DeleteTargetType,
    target: &Path,
) -> PrepareDeleteRequest {
    PrepareDeleteRequest {
        target_type,
        path: target.to_string_lossy().into_owned(),
        steam_root: steam.to_string_lossy().into_owned(),
    }
}

/// Pfad des einzigen Claim-Verzeichnisses unter `dir`.
fn claim_pfad(dir: &Path) -> std::path::PathBuf {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".protium-delete-claim-"))
        })
        .expect("claim-verzeichnis fehlt")
        .path()
}

fn write_shortcuts_fixture(path: &std::path::Path, app_id: u32) {
    let mut bytes = vec![0x00];
    bytes.extend_from_slice(b"shortcuts\0");
    bytes.extend_from_slice(&[0x00]);
    bytes.extend_from_slice(b"0\0");
    bytes.extend_from_slice(&[0x02]);
    bytes.extend_from_slice(b"appid\0");
    bytes.extend_from_slice(&app_id.to_le_bytes());
    bytes.extend_from_slice(&[0x08, 0x08]);
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn prepare_bindet_den_steam_root_exakt_an_den_snapshot() {
    // F1: die externe library ist autorisiert, aber nicht der steam-root. Mit
    // ihr als request-root läse die inspektion ein fremdes userdata, sähe die
    // shortcuts des echten roots nicht und hielte einen echten shortcut für
    // einen orphan. Der root-vergleich muss das vor der inspektion beenden.
    let (root, steam) = orphan_fixture("prepare-root-binding");
    let library = root.join("library-external");
    let target = library.join("steamapps/compatdata/999999");
    std::fs::create_dir_all(&target).unwrap();
    let shortcuts = steam.join("userdata/123/config");
    std::fs::create_dir_all(&shortcuts).unwrap();
    write_shortcuts_fixture(&shortcuts.join("shortcuts.vdf"), 999999);

    let snapshot = EnvironmentSnapshot::for_test(
        std::fs::canonicalize(&steam).unwrap(),
        vec![std::fs::canonicalize(&library).unwrap()],
        Vec::new(),
        std::path::PathBuf::from("/nonexistent-cache"),
        std::path::PathBuf::from("/nonexistent-config"),
    );
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: target.to_string_lossy().into_owned(),
        steam_root: library.to_string_lossy().into_owned(),
    };
    let registry = PendingDeleteRegistry::default();

    let error = prepare_delete_inner(&registry, &request, &snapshot, || Ok(false)).unwrap_err();

    assert!(
        error.has_code(errcode::BLOCKED_LOCATION),
        "unexpected error: {error}"
    );
    assert!(
        error.detail.contains("not the current environment root"),
        "unexpected error: {error}"
    );
    assert!(target.exists(), "nichts darf angefasst worden sein");

    // gegenprobe: derselbe fall mit dem echten root erreicht die inspektion
    // und wird dort als nicht-verwaister shortcut abgelehnt
    let honest = orphan_request(&steam);
    let error = prepare_delete_inner(&registry, &honest, &snapshot, || Ok(false)).unwrap_err();
    assert!(
        error.has_code(errcode::NOT_AN_ORPHAN),
        "unexpected error: {error}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn prepare_lehnt_einen_nicht_aufloesbaren_steam_root_ab() {
    let root = wsg_fixture("prepare-root-missing");
    let snapshot = snapshot_for(&root);
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: root
            .join("steamapps/compatdata/999999")
            .to_string_lossy()
            .into_owned(),
        steam_root: root.join("gibt-es-nicht").to_string_lossy().into_owned(),
    };

    let error = prepare_delete_inner(
        &PendingDeleteRegistry::default(),
        &request,
        &snapshot,
        || Ok(false),
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::NOT_FOUND),
        "unexpected error: {error}"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// FR-2: nur ein belegtes NotFound heisst "root weg". Ein Zwischenpfad, der
/// eine Datei ist, scheitert mit ENOTDIR und ist ein lesefehler (`unreadable`),
/// keine abwesenheit.
#[test]
fn prepare_meldet_enotdir_des_steam_roots_als_unreadable() {
    let root = wsg_fixture("prepare-root-enotdir");
    std::fs::write(root.join("datei"), b"x").unwrap();
    let snapshot = snapshot_for(&root);
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: root
            .join("steamapps/compatdata/999999")
            .to_string_lossy()
            .into_owned(),
        steam_root: root.join("datei/kind").to_string_lossy().into_owned(),
    };

    let error = prepare_delete_inner(
        &PendingDeleteRegistry::default(),
        &request,
        &snapshot,
        || Ok(false),
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::UNREADABLE),
        "unexpected error: {error}"
    );
    assert!(
        error.detail.contains("steam root"),
        "detail verloren: {error}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn token_generierung_ist_128_bit_hex() {
    let token1 = generate_os_random_128().unwrap();
    let token2 = generate_os_random_128().unwrap();
    assert_eq!(token1.len(), 32);
    assert_eq!(token2.len(), 32);
    assert_ne!(token1, token2);
    assert!(token1.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn tokenquelle_bleibt_plattformunabhaengig_und_os_gesichert() {
    let source = include_str!("delete_ops.rs");
    assert!(source.contains("getrandom::fill"));
    assert!(!source.contains(&["/dev/", "urandom"].concat()));
    assert!(!source.contains(&["cfg(", "not(", "unix))"].concat()));
    assert!(!source.contains(&["as_", "nanos"].concat()));
}

#[test]
fn destruktive_mutation_laueft_nur_ueber_claim() {
    let production = production_source(include_str!("delete_ops.rs"));
    assert!(production.contains("renameat2_no_replace"));
    assert!(!production.contains("fs::rename(&pending.canonical_path"));
    assert!(!production.contains("fs::remove_dir_all(&pending.canonical_path"));
}

/// Der strukturfehler des suffix-parse ist über die pipeline unerreichbar
/// (inspect_orphan_target prüft dasselbe suffix vorher und kodiert bereits),
/// deshalb hält nur ein quelltext-pin den code der defensivzeile fest.
#[test]
fn orphan_suffix_parse_fehler_traegt_invalid_value() {
    let production = production_source(include_str!("delete_ops.rs"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        production.contains("errcode::INVALID_VALUE, \"invalid suffix structure\""),
        "der suffix-parse der orphan-mutation muss den fehlercode tragen"
    );
    assert!(
        !production.contains("\"invalid suffix structure\".to_string()"),
        "roher fehlerstring ohne code"
    );
}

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

#[test]
fn produktionswrapper_bindet_nur_löschpipeline() {
    let source = production_source(include_str!("delete_ops.rs"));
    let start = source
        .find("pub async fn execute_delete(")
        .expect("tauri execute wrapper must exist");
    let command = &source[start..];
    assert!(command.contains("token: String"));
    assert!(command.contains("execute_delete_pipeline"));
    // die bestätigung kommt aus dem webview-dialog des hauptfensters; der
    // wrapper selbst darf nie bejahen oder fenster bauen.
    assert!(!command.contains("Ok(true)"));
    assert!(!command.contains("bool"));
    assert!(!command.contains("invoke"));
    assert!(!command.contains("webview"));
    assert!(!command.contains("confirm"));
    assert!(!command.contains("WebviewWindow"));
}

#[test]
fn prepare_und_execute_happy_path_und_replay_schutz() {
    let root = wsg_fixture("delete-ops-replay");
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    let compatdata = steamapps.join("compatdata/999999");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&compatdata).unwrap();

    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        steam.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), &lf_vdf).unwrap();

    let registry = PendingDeleteRegistry::default();
    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: compatdata.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };

    // 1. Prepare
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    assert_eq!(info.target_type, DeleteTargetType::Orphan);
    assert_eq!(info.consequences.len(), 1);
    assert_eq!(info.consequences[0].action, DeleteAction::Trash);

    // 2. Execute 1st time -> Erfolg ist ein Ok (kein bool-flag)
    let res = execute_delete_pipeline(&registry, &info.token, &|_| true, || Ok(false)).unwrap();
    assert_eq!(res.deleted_path, compatdata.to_string_lossy());
    assert!(!compatdata.exists());

    // N3: der orphan landet im papierkorb der gebundenen library, nicht daneben
    let trash_entries: Vec<String> = std::fs::read_dir(steamapps.join(".protium-trash"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(trash_entries.len(), 1);
    assert!(
        trash_entries[0].starts_with("compatdata_999999_"),
        "unerwarteter papierkorbeintrag: {trash_entries:?}"
    );

    // 3. Execute 2nd time (Replay): das Token ist verdrängt, nicht syntaktisch
    // falsch. Ein unbekanntes Token ist eine Blockade, kein "unbekannt".
    let res_replay = execute_delete_pipeline(&registry, &info.token, &|_| true, || Ok(false));
    let error = res_replay.unwrap_err();
    // 5.8: der code steht im leitfeld, nicht nur irgendwo im text; und ein
    // verdrängtes token ist keine syntaktisch falsche ID.
    assert!(
        error.has_code(errcode::TOKEN_UNKNOWN),
        "unerwarteter fehler: {error}"
    );
    assert!(
        !error.has_code(errcode::INVALID_ID),
        "replay darf nicht als invalid-id gelten: {error}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn unbekanntes_token_traegt_token_unknown() {
    let registry = PendingDeleteRegistry::default();

    let error =
        execute_delete_pipeline(&registry, "gibt-es-nicht", &|_| true, || Ok(false)).unwrap_err();

    assert!(
        error.has_code(errcode::TOKEN_UNKNOWN),
        "unerwarteter fehler: {error}"
    );
}

#[test]
fn abgelaufenes_token_wird_abgelehnt() {
    let registry = PendingDeleteRegistry::default();
    let mut map = registry.0.lock().unwrap();
    let expired_pending = PendingDelete {
        created_at: 0,
        expires_at: 1000, // weit in der Vergangenheit
        target_type: DeleteTargetType::Orphan,
        target_path: "/tmp/foo".to_string(),
        canonical_path: PathBuf::from("/tmp/foo"),
        steam_root: PathBuf::from("/tmp/steam"),
        dev: 0,
        ino: 0,
        target_handle: None,
        parent_handle: None,
        target_name: None,
        consequences: vec![],
    };
    map.insert("expired123".to_string(), expired_pending);
    drop(map);

    let res = execute_delete_pipeline(&registry, "expired123", &|_| true, || Ok(false));
    assert!(res.is_err());
    assert!(res.unwrap_err().has_code(errcode::TOKEN_EXPIRED));
}

#[test]
fn steam_laeuft_zwischen_prepare_und_execute_blockiert_loeschung() {
    let root = wsg_fixture("delete-ops-steam-running");
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    let compatdata = steamapps.join("compatdata/999999");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&compatdata).unwrap();

    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        steam.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), &lf_vdf).unwrap();

    let registry = PendingDeleteRegistry::default();
    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: compatdata.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };

    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    // Steam läuft beim Execute -> Abbruch
    let res = execute_delete_pipeline(&registry, &info.token, &|_| true, || Ok(true));
    assert!(res.is_err());
    assert!(res.unwrap_err().has_code(errcode::STEAM_RUNNING));
    assert!(compatdata.exists());

    let _ = std::fs::remove_dir_all(&root);
}

/// Audit 5.5 / FR-4: ein nicht prüfbarer Steam-Status ist keine Freigabe. Der
/// Fehler des Checks geht unverändert zurück (der Code bleibt im Leitfeld), das
/// Ziel wird nicht angefasst und es entsteht kein Token.
#[test]
fn prepare_blockiert_bei_nicht_pruefbarem_steam_status_ohne_mutation() {
    let (root, steam) = orphan_fixture("prepare-steam-check-unavailable");
    let target = steam.join("steamapps/compatdata/999999");
    let registry = PendingDeleteRegistry::default();

    let error = prepare_with_snapshot(&registry, &orphan_request(&steam), || {
        Err(errcode::AppError::with_detail(
            errcode::STEAM_CHECK_UNAVAILABLE,
            "probe /proc: permission denied",
        ))
    })
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "ohne belegten steam-status darf kein token entstehen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Dieselbe Blockade für den Inspektionspfad mit Haken: der Fehler steht vor
/// der Inspektion, sie startet gar nicht.
#[cfg(target_os = "linux")]
#[test]
fn prepare_with_hook_blockiert_bei_nicht_pruefbarem_steam_status_ohne_mutation() {
    let (root, steam) = orphan_fixture("prepare-hook-steam-check-unavailable");
    let target = steam.join("steamapps/compatdata/999999");
    let registry = PendingDeleteRegistry::default();
    let inspection_started = Arc::new(AtomicBool::new(false));
    let started = Arc::clone(&inspection_started);
    let mut hook = move |_, _: Option<&mut std::fs::File>| {
        started.store(true, Ordering::SeqCst);
    };

    let error = prepare_delete_inner_with_hook(
        &registry,
        &orphan_request(&steam),
        &|_| true,
        || {
            Err(errcode::AppError::with_detail(
                errcode::STEAM_CHECK_UNAVAILABLE,
                "probe /proc: permission denied",
            ))
        },
        &mut hook,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "ohne belegten steam-status darf kein token entstehen"
    );
    assert!(
        !inspection_started.load(Ordering::SeqCst),
        "die inspektion darf ohne belegten steam-status nicht starten"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.5: der Execute-Pfad prüft zweimal; scheitert schon der erste Check,
/// bleibt das Ziel unberührt und der Claim ungelegt. Das Token ist wie bei jedem
/// Fehler nach `map.remove` verbraucht (Plan P8 Punkt 8).
#[test]
fn execute_blockiert_bei_nicht_pruefbarem_steam_status_und_verbraucht_das_token() {
    let (root, steam) = orphan_fixture("execute-steam-check-unavailable");
    let target = steam.join("steamapps/compatdata/999999");
    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    let error = execute_confirmed(&registry, &info.token, || {
        Err(errcode::AppError::with_detail(
            errcode::STEAM_CHECK_UNAVAILABLE,
            "probe /proc: permission denied",
        ))
    })
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        !claim_leftovers(target.parent().unwrap()),
        "vor dem claim darf kein claim-rest entstehen"
    );

    let replay = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap_err();
    assert!(
        replay.has_code(errcode::TOKEN_UNKNOWN),
        "das token muss verbraucht sein: {replay}"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.5: der execute-Pfad prüft zweimal. Scheitert der zweite Check (nach
/// der ersten Inspektion), ist das ebenfalls eine Blockade: kein Claim, keine
/// Mutation, das Token ist wie nach jedem Fehler verbraucht.
#[test]
fn execute_zweiter_check_blockiert_bei_nicht_pruefbarem_steam_status() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "delete-exec-second-check-unavailable",
        "compatibilitytools.d/GE-Proton9-27",
    );
    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::CompatTool, &target),
        || Ok(false),
    )
    .unwrap();

    let claim_reached = std::cell::Cell::new(false);
    let error = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        steam_checks(vec![
            Ok(false),
            Err(errcode::AppError::with_detail(
                errcode::STEAM_CHECK_UNAVAILABLE,
                "/proc",
            )),
        ]),
        || claim_reached.set(true),
        &mut standard_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(!error.detail.is_empty(), "detail fehlt: {error}");
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        !claim_leftovers(target.parent().unwrap()),
        "vor dem claim darf kein claim-rest entstehen"
    );
    assert!(
        !claim_reached.get(),
        "ohne belegten steam-status darf der claim nicht erreicht werden"
    );

    let replay = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap_err();
    assert!(
        replay.has_code(errcode::TOKEN_UNKNOWN),
        "das token muss verbraucht sein: {replay}"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Derselbe Vertrag für den shadercache-zweig: der Check steht vor der
/// Inspektion, das Ziel bleibt unberührt und es entsteht kein Token.
#[test]
fn prepare_blockiert_shadercache_bei_nicht_pruefbarem_steam_status() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "prepare-shadercache-unavailable",
        "steamapps/shadercache/999999",
    );
    let registry = PendingDeleteRegistry::default();

    let error = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Orphan, &target),
        || {
            Err(errcode::AppError::with_detail(
                errcode::STEAM_CHECK_UNAVAILABLE,
                "/proc",
            ))
        },
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(!error.detail.is_empty(), "detail fehlt: {error}");
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "ohne belegten steam-status darf kein token entstehen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Derselbe Vertrag für den compatTool-zweig.
#[test]
fn prepare_blockiert_compat_tool_bei_nicht_pruefbarem_steam_status() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "prepare-compat-tool-unavailable",
        "compatibilitytools.d/GE-Proton9-27",
    );
    let registry = PendingDeleteRegistry::default();

    let error = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::CompatTool, &target),
        || {
            Err(errcode::AppError::with_detail(
                errcode::STEAM_CHECK_UNAVAILABLE,
                "/proc",
            ))
        },
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(!error.detail.is_empty(), "detail fehlt: {error}");
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "ohne belegten steam-status darf kein token entstehen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Auch der Inspektionspfad mit Haken blockiert vor der Inspektion: der Haken
/// läuft nicht, das Ziel bleibt unberührt, kein Token.
#[cfg(target_os = "linux")]
#[test]
fn prepare_with_hook_blockiert_shadercache_bei_nicht_pruefbarem_steam_status() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "prepare-hook-shadercache-unavailable",
        "steamapps/shadercache/999999",
    );
    let registry = PendingDeleteRegistry::default();
    let hook_calls = std::cell::Cell::new(0u32);
    let mut hook = |_, _: Option<&mut std::fs::File>| {
        hook_calls.set(hook_calls.get() + 1);
    };

    let error = prepare_delete_inner_with_hook(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Orphan, &target),
        &|_| true,
        || {
            Err(errcode::AppError::with_detail(
                errcode::STEAM_CHECK_UNAVAILABLE,
                "/proc",
            ))
        },
        &mut hook,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(!error.detail.is_empty(), "detail fehlt: {error}");
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert_eq!(
        hook_calls.get(),
        0,
        "die inspektion darf ohne belegten steam-status nicht starten"
    );
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "ohne belegten steam-status darf kein token entstehen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Derselbe Vertrag für den compatTool-zweig im Inspektionspfad.
#[cfg(target_os = "linux")]
#[test]
fn prepare_with_hook_blockiert_compat_tool_bei_nicht_pruefbarem_steam_status() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "prepare-hook-compat-tool-unavailable",
        "compatibilitytools.d/GE-Proton9-27",
    );
    let registry = PendingDeleteRegistry::default();
    let hook_calls = std::cell::Cell::new(0u32);
    let mut hook = |_, _: Option<&mut std::fs::File>| {
        hook_calls.set(hook_calls.get() + 1);
    };

    let error = prepare_delete_inner_with_hook(
        &registry,
        &ziel_request(&steam, DeleteTargetType::CompatTool, &target),
        &|_| true,
        || {
            Err(errcode::AppError::with_detail(
                errcode::STEAM_CHECK_UNAVAILABLE,
                "/proc",
            ))
        },
        &mut hook,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(!error.detail.is_empty(), "detail fehlt: {error}");
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert_eq!(
        hook_calls.get(),
        0,
        "die inspektion darf ohne belegten steam-status nicht starten"
    );
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "ohne belegten steam-status darf kein token entstehen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Und der execute-Pfad beim ersten Check: shadercache-ziel, Blockade vor jeder
/// Mutation, kein claim-rest.
#[test]
fn execute_erster_check_blockiert_shadercache_bei_nicht_pruefbarem_steam_status() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "execute-shadercache-unavailable",
        "steamapps/shadercache/999999",
    );
    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Orphan, &target),
        || Ok(false),
    )
    .unwrap();

    let error = execute_confirmed(&registry, &info.token, || {
        Err(errcode::AppError::with_detail(
            errcode::STEAM_CHECK_UNAVAILABLE,
            "/proc",
        ))
    })
    .unwrap_err();

    assert!(
        error.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(!error.detail.is_empty(), "detail fehlt: {error}");
    assert!(target.exists(), "das ziel darf nicht angefasst werden");
    assert!(
        !claim_leftovers(target.parent().unwrap()),
        "vor dem claim darf kein claim-rest entstehen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// FR-4: für `trash` darf der Check gar nicht laufen, sonst blockierte ein
/// nicht prüfbarer Status den Papierkorb. Die panikende Closure belegt den
/// Nicht-Aufruf an beiden Stellen (prepare und execute).
#[cfg(target_os = "linux")]
#[test]
fn papierkorb_loescht_trotz_nicht_pruefbarem_steam_status() {
    let root = wsg_fixture("delete-trash-steam-check-unavailable");
    let steam = root.join("steam");
    let trash = steam.join("steamapps/.protium-trash");
    let target = trash.join("compatdata_999999_1700000000000");
    std::fs::create_dir_all(target.join("pfx/drive_c")).unwrap();

    let registry = PendingDeleteRegistry::default();
    // auch die vierte lazy Stelle (Inspektionspfad mit Haken) ruft den Check
    // für `trash` nicht auf
    let hooked = prepare_delete_inner_with_hook(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        &|_| true,
        || -> Result<bool, errcode::AppError> {
            panic!("steam-check darf für trash nicht laufen")
        },
        &mut |_, _: Option<&mut std::fs::File>| {},
    )
    .unwrap();
    assert_eq!(hooked.target_type, DeleteTargetType::Trash);

    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        || -> Result<bool, errcode::AppError> {
            panic!("steam-check darf für trash nicht laufen")
        },
    )
    .unwrap();

    let result = execute_confirmed(
        &registry,
        &info.token,
        || -> Result<bool, errcode::AppError> {
            panic!("steam-check darf für trash nicht laufen")
        },
    )
    .unwrap();

    assert_eq!(result.deleted_path, target.to_string_lossy());
    assert!(!target.exists(), "der papierkorb-eintrag muss weg sein");
    assert!(!claim_leftovers(&trash), "kein claim-rest nach erfolg");

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn registry_groesse_bleibt_auf_32_und_verdrängt_aeltesten() {
    let root = wsg_fixture("delete-ops-limit");
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    let compatdata = steamapps.join("compatdata/999999");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&compatdata).unwrap();

    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        steam.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), &lf_vdf).unwrap();

    let registry = PendingDeleteRegistry::default();
    let mut map = registry.0.lock().unwrap();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    for i in 0..MAX_PENDING_DELETES {
        let token = format!("token_{i}");
        map.insert(
            token.clone(),
            PendingDelete {
                created_at: now_ms.saturating_sub(MAX_PENDING_DELETES as u64 - i as u64),
                expires_at: now_ms + 100_000,
                target_type: DeleteTargetType::Orphan,
                target_path: compatdata.to_str().unwrap().to_string(),
                canonical_path: compatdata.clone(),
                steam_root: steam.clone(),
                dev: 0,
                ino: 0,
                target_handle: None,
                parent_handle: None,
                target_name: None,
                consequences: vec![],
            },
        );
    }
    drop(map);

    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: compatdata.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };

    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    let map = registry.0.lock().unwrap();
    assert_eq!(map.len(), MAX_PENDING_DELETES);
    assert!(!map.contains_key("token_0"));
    assert!(map.contains_key(&info.token));
    let inserted = map.get(&info.token).unwrap();
    assert_eq!(
        inserted.expires_at - inserted.created_at,
        DELETE_TOKEN_TTL_SECS * 1000
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ino_mismatch_oder_symlink_mutation_zwischen_prepare_und_execute_wird_abgelehnt() {
    let root = wsg_fixture("delete-ops-inode");
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    let compatdata = steamapps.join("compatdata/999999");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&compatdata).unwrap();

    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        steam.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), &lf_vdf).unwrap();

    let registry = PendingDeleteRegistry::default();
    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: compatdata.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };

    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    // Ersetze Ordner durch neuen Ordner (neues Inode)
    std::fs::remove_dir_all(&compatdata).unwrap();
    std::fs::create_dir_all(&compatdata).unwrap();

    // Simuliere deterministisch das auf Linux mögliche Inode-Recycling:
    // der neue Pfad bekommt absichtlich dieselbe gespeicherte `(dev, ino)`-
    // Identität. Eine reine Metadatenprüfung dürfte hier nicht löschen.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let replacement = std::fs::metadata(&compatdata).unwrap();
        let mut pending = registry.0.lock().unwrap();
        let entry = pending.get_mut(&info.token).unwrap();
        entry.dev = replacement.dev();
        entry.ino = replacement.ino();
    }

    let res = execute_delete_pipeline(&registry, &info.token, &|_| true, || Ok(false));
    let error = res.unwrap_err();
    assert!(
        error.has_code(errcode::TARGET_CHANGED),
        "unexpected error: {error}"
    );

    // Symlink mutation
    let info2 = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    std::fs::remove_dir_all(&compatdata).unwrap();
    let target_real = root.join("real");
    std::fs::create_dir_all(&target_real).unwrap();
    std::os::unix::fs::symlink(&target_real, &compatdata).unwrap();

    let res2 = execute_delete_pipeline(&registry, &info2.token, &|_| true, || Ok(false));
    assert!(res2.is_err());
    assert!(res2.unwrap_err().has_code(errcode::SYMLINK_REJECTED));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn replacement_nach_letzter_inspektion_wird_vor_mutation_geclaimt_und_nicht_geloescht() {
    let (root, steam) = orphan_fixture("delete-ops-after-inspection-race");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let target = steam.join("steamapps/compatdata/999999");
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    let result = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        || {
            std::fs::remove_dir_all(&target).unwrap();
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("replacement-marker"), b"must survive").unwrap();
        },
        &mut standard_remove,
    );

    let error = result.unwrap_err();
    assert!(
        error.detail.contains("target changed before mutation"),
        "error: {error}"
    );
    // das replacement wurde geclaimt, aber nicht gelöscht: der
    // claim-restore benennt es unbeschadet auf den originalnamen zurück.
    assert!(target.exists());
    assert!(target.join("replacement-marker").exists());
    assert!(!claim_leftovers(target.parent().unwrap()));
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn trash_revalidierung_lehnt_verschachteltes_ziel_vor_claim_ab() {
    let root = wsg_fixture("delete-ops-trash-boundary");
    let steam = root.join("steam");
    let trash_dir = steam.join("steamapps/.protium-trash");
    let target = trash_dir.join("compatdata_123_1700000000000");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("replacement-marker"), b"must survive").unwrap();

    let registry = PendingDeleteRegistry::default();
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::Trash,
        path: target.to_string_lossy().into_owned(),
        steam_root: steam.to_string_lossy().into_owned(),
    };
    let info = prepare_with_snapshot(&registry, &request, || Ok(false)).unwrap();

    let nested_parent = trash_dir.join("nested");
    let nested_target = nested_parent.join("compatdata_123_1700000000000");
    std::fs::create_dir_all(&nested_parent).unwrap();
    std::fs::rename(&target, &nested_target).unwrap();

    {
        let mut pending = registry.0.lock().unwrap();
        let entry = pending.get_mut(&info.token).unwrap();
        entry.target_path = nested_target.to_string_lossy().into_owned();
        entry.canonical_path = nested_target.clone();
        entry.parent_handle = Some(open_delete_target_handle(&nested_parent).unwrap());
        entry.target_name = Some(nested_target.file_name().unwrap().to_os_string());
        entry.consequences[0].path = nested_target.to_string_lossy().into_owned();
    }

    let claim_called = Arc::new(AtomicBool::new(false));
    let claim_called_for_hook = Arc::clone(&claim_called);
    let result = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        move || {
            claim_called_for_hook.store(true, Ordering::SeqCst);
        },
        &mut standard_remove,
    );
    let error = result.unwrap_err();
    // A-04: die ablehnung eines verschachtelten ziels trägt jetzt ihren code
    // statt des rohtexts ("must be a direct child of .protium-trash").
    assert!(error.has_code(errcode::NOT_AN_ORPHAN), "error: {error}");
    assert!(!claim_called.load(Ordering::SeqCst));
    assert!(nested_target.join("replacement-marker").exists());

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neues_gueltiges_manifest_zwischen_prepare_und_execute_blockiert_orphan_delete() {
    let (root, steam) = orphan_fixture("delete-ops-live-manifest-valid");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    std::fs::write(
        steam.join("steamapps/appmanifest_999999.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"999999\"\n}\n",
    )
    .unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(
        result.is_err(),
        "live manifest must block stale orphan delete"
    );
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neues_unlesbares_manifest_zwischen_prepare_und_execute_blockiert_fail_closed() {
    let (root, steam) = orphan_fixture("delete-ops-live-manifest-unreadable");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    std::fs::create_dir(steam.join("steamapps/appmanifest_999999.acf")).unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(result.is_err(), "unreadable manifest must block deletion");
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neues_defektes_manifest_zwischen_prepare_und_execute_blockiert_fail_closed() {
    let (root, steam) = orphan_fixture("delete-ops-live-manifest-broken");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    std::fs::write(
        steam.join("steamapps/appmanifest_999999.acf"),
        "\"AppState\" { \"appid\" \"999999\"",
    )
    .unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(result.is_err(), "broken manifest must block deletion");
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neues_dateiname_appid_inkonsistentes_manifest_blockiert_fail_closed() {
    let (root, steam) = orphan_fixture("delete-ops-live-manifest-mismatch");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    std::fs::write(
        steam.join("steamapps/appmanifest_999999.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"570\"\n}\n",
    )
    .unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(
        result.is_err(),
        "manifest identity drift must block deletion"
    );
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn delete_prepare_erlaubt_non_steam_shortcut_appid() {
    // bit-31-appids (non-steam-shortcuts) sind legitime u32-ids:
    // compatdata/<id> kann sein, darf der orphan-pfad nicht ablehnen.
    let root = wsg_fixture("delete-appid-non-steam");
    let steam = root.join("steam");
    let target = steam.join("steamapps/compatdata/2207218128");
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(
        steam.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} }}",
            steam.display()
        ),
    )
    .unwrap();
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::Orphan,
        path: target.to_string_lossy().into_owned(),
        steam_root: steam.to_string_lossy().into_owned(),
    };

    let result = prepare_with_snapshot(&PendingDeleteRegistry::default(), &request, || Ok(false));
    assert!(
        result.is_ok(),
        "delete darf bit-31-appids nicht ablehnen: {:?}",
        result.err()
    );
    assert!(target.exists()); // prepare löscht noch nicht

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neuer_non_steam_shortcut_zwischen_prepare_und_execute_blockiert_orphan_delete() {
    let (root, steam) = orphan_fixture("delete-ops-live-shortcut");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    let shortcuts = steam.join("userdata/123/config");
    std::fs::create_dir_all(&shortcuts).unwrap();
    write_shortcuts_fixture(&shortcuts.join("shortcuts.vdf"), 999999);

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(result.is_err(), "new shortcut must block orphan deletion");
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn manifest_replacement_nach_openat_in_prepare_wird_vor_execute_erkannt() {
    let (root, steam) = orphan_fixture("delete-ops-manifest-after-openat");
    let target = steam.join("steamapps/compatdata/999999");
    let manifest = steam.join("steamapps/appmanifest_570.acf");
    std::fs::write(&manifest, "\"AppState\" { \"appid\" \"570\" }").unwrap();
    let replacement = manifest.clone();
    let mut hook = move |stage, _: Option<&mut std::fs::File>| {
        if stage == crate::commands::delete_inspect::DeleteReadStage::ManifestAfterOpen {
            std::fs::rename(&replacement, replacement.with_extension("bound")).unwrap();
            std::fs::write(&replacement, "\"AppState\" { \"appid\" \"999999\" }").unwrap();
        }
    };

    let registry = PendingDeleteRegistry::default();
    let info = prepare_delete_inner_with_hook(
        &registry,
        &orphan_request(&steam),
        &|_| true,
        || Ok(false),
        &mut hook,
    )
    .unwrap();

    assert!(execute_confirmed(&registry, &info.token, || Ok(false)).is_err());
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn shortcut_replacement_nach_openat_in_prepare_wird_vor_execute_erkannt() {
    let (root, steam) = orphan_fixture("delete-ops-shortcut-after-openat");
    let target = steam.join("steamapps/compatdata/999999");
    let shortcuts = steam.join("userdata/123/config/shortcuts.vdf");
    std::fs::create_dir_all(shortcuts.parent().unwrap()).unwrap();
    write_shortcuts_fixture(&shortcuts, 42);
    let replacement = shortcuts.clone();
    let mut hook = move |stage, _: Option<&mut std::fs::File>| {
        if stage == crate::commands::delete_inspect::DeleteReadStage::ShortcutsAfterOpen {
            std::fs::rename(&replacement, replacement.with_extension("bound")).unwrap();
            write_shortcuts_fixture(&replacement, 999999);
        }
    };

    let registry = PendingDeleteRegistry::default();
    let info = prepare_delete_inner_with_hook(
        &registry,
        &orphan_request(&steam),
        &|_| true,
        || Ok(false),
        &mut hook,
    )
    .unwrap();

    assert!(execute_confirmed(&registry, &info.token, || Ok(false)).is_err());
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neue_gueltige_compat_mapping_aendert_folgen_und_blockiert_delete() {
    let root = wsg_fixture("delete-ops-live-compat-valid");
    let steam = root.join("steam");
    let target = steam.join("compatibilitytools.d/GE-Proton9-27");
    std::fs::create_dir_all(&target).unwrap();
    let registry = PendingDeleteRegistry::default();
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::CompatTool,
        path: target.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let info = prepare_with_snapshot(&registry, &request, || Ok(false)).unwrap();

    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::write(
        steam.join("config/config.vdf"),
        "\"InstallConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"CompatToolMapping\" { \"620\" { \"name\" \"GE-Proton9-27\" } } } } } }",
    )
    .unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(
        result.is_err(),
        "changed compat consequences must block delete"
    );
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn config_replacement_nach_openat_in_prepare_wird_vor_execute_erkannt() {
    let root = wsg_fixture("delete-ops-config-after-openat");
    let steam = root.join("steam");
    let target = steam.join("compatibilitytools.d/GE-Proton9-27");
    let config = steam.join("config/config.vdf");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        "\"InstallConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"CompatToolMapping\" { \"620\" { \"name\" \"Other\" } } } } } }",
    )
    .unwrap();
    let replacement = config.clone();
    let mut hook = move |stage, _: Option<&mut std::fs::File>| {
        if stage == crate::commands::delete_inspect::DeleteReadStage::ConfigAfterOpen {
            std::fs::rename(&replacement, replacement.with_extension("bound")).unwrap();
            std::fs::write(
                &replacement,
                "\"InstallConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"CompatToolMapping\" { \"620\" { \"name\" \"GE-Proton9-27\" } } } } } }",
            )
            .unwrap();
        }
    };
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::CompatTool,
        path: target.to_string_lossy().into_owned(),
        steam_root: steam.to_string_lossy().into_owned(),
    };

    let registry = PendingDeleteRegistry::default();
    let info =
        prepare_delete_inner_with_hook(&registry, &request, &|_| true, || Ok(false), &mut hook)
            .unwrap();

    assert!(execute_confirmed(&registry, &info.token, || Ok(false)).is_err());
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neue_unlesbare_compat_config_blockiert_fail_closed() {
    let root = wsg_fixture("delete-ops-live-compat-unreadable");
    let steam = root.join("steam");
    let target = steam.join("compatibilitytools.d/GE-Proton9-27");
    std::fs::create_dir_all(&target).unwrap();
    let registry = PendingDeleteRegistry::default();
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::CompatTool,
        path: target.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let info = prepare_with_snapshot(&registry, &request, || Ok(false)).unwrap();

    std::fs::create_dir_all(steam.join("config/config.vdf")).unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    assert!(
        result.is_err(),
        "unreadable compat config must block delete"
    );
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn neue_defekte_compat_config_blockiert_fail_closed() {
    let root = wsg_fixture("delete-ops-live-compat-broken");
    let steam = root.join("steam");
    let target = steam.join("compatibilitytools.d/GE-Proton9-27");
    std::fs::create_dir_all(&target).unwrap();
    let registry = PendingDeleteRegistry::default();
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::CompatTool,
        path: target.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let info = prepare_with_snapshot(&registry, &request, || Ok(false)).unwrap();

    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::write(steam.join("config/config.vdf"), "\"broken\" {").unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false));
    let error = match result {
        Ok(_) => panic!("broken compat config must block delete"),
        Err(error) => error,
    };
    // Pin (heute grün): der fehler aus dem eintrags-scanner trägt seinen code
    // bereits im leitfeld. Die lücke sitzt im tokenizer-zweig, der eigene test
    // steht direkt darunter.
    assert!(
        error.has_code(errcode::UNREADABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

/// Producer 7 (A-04): der tokenizer-fehler trug `unreadable` bereits, wurde aber
/// mit einem rohtext-kontext verdeckt (`cannot tokenize config.vdf: …`), sodass
/// die oberfläche nur „unbekannt" sah. Der fall oben läuft über den scanner
/// (`unbalanced braces`), dieser über den tokenizer.
#[cfg(target_os = "linux")]
#[test]
fn unterminierte_compat_config_traegt_den_io_code() {
    let root = wsg_fixture("delete-ops-live-compat-unterminated");
    let steam = root.join("steam");
    let target = steam.join("compatibilitytools.d/GE-Proton9-27");
    std::fs::create_dir_all(&target).unwrap();
    let registry = PendingDeleteRegistry::default();
    let request = PrepareDeleteRequest {
        target_type: DeleteTargetType::CompatTool,
        path: target.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let info = prepare_with_snapshot(&registry, &request, || Ok(false)).unwrap();

    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::write(steam.join("config/config.vdf"), "\"unterminated").unwrap();

    let error = match execute_confirmed(&registry, &info.token, || Ok(false)) {
        Ok(_) => panic!("unterminated compat config must block delete"),
        Err(error) => error,
    };
    assert!(
        error.has_code(errcode::UNREADABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(target.exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn steam_start_zwischen_den_checks_blockiert_mutation() {
    let (root, steam) = orphan_fixture("delete-ops-live-steam-race");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    // erster steam-check: läuft nicht; zweiter: läuft, die pipeline
    // prüft zweimal (vor und nach der inspection), der start zwischen
    // den checks muss die mutation blockieren.
    let checks = Arc::new(AtomicUsize::new(0));
    let check_run = Arc::clone(&checks);
    let result = execute_delete_pipeline(&registry, &info.token, &|_| true, move || {
        Ok(check_run.fetch_add(1, Ordering::SeqCst) == 1)
    });
    assert!(
        result.is_err(),
        "steam start between checks must block mutation"
    );
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn live_aenderung_zwischen_checks_wird_unmittelbar_vor_mutation_erkannt() {
    let (root, steam) = orphan_fixture("delete-ops-live-dialog-change");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    let manifest_path = steam.join("steamapps/appmanifest_999999.acf");
    // die änderung passiert im ersten steam-check (zwischen erster und
    // zweiter inspection): die zweite inspection muss sie sehen.
    let written = Arc::new(AtomicBool::new(false));
    let write_done = Arc::clone(&written);
    let result = execute_delete_pipeline(&registry, &info.token, &|_| true, move || {
        if !write_done.swap(true, Ordering::SeqCst) {
            std::fs::write(
                &manifest_path,
                "\"AppState\"\n{\n\t\"appid\"\t\t\"999999\"\n}\n",
            )
            .unwrap();
        }
        Ok(false)
    });
    assert!(
        result.is_err(),
        "live drift between checks must block mutation"
    );
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

/// Regression: Scheitert die Mutation VOR dem destruktiven Aufruf, muss das
/// Ziel unter seinem Originalnamen zurückkommen. Fehlerinjektion ohne
/// Rechtetricks (läuft damit auch als root): `.protium-trash` liegt als
/// reguläre Datei im Weg, `create_dir_all` scheitert deterministisch.
///
/// Audit 5.1: ein Fehler vor begonnener Mutation ist kein unsicherer Zustand;
/// gemeldet wird der ursprüngliche Code, nicht `write-may-have-applied`.
#[cfg(target_os = "linux")]
#[test]
fn fehler_vor_der_mutation_stellt_originalnamen_wieder_her() {
    let (root, steam) = orphan_fixture("delete-ops-restore-after-failure");
    let target = steam.join("steamapps/compatdata/999999");
    std::fs::write(target.join("savegame-marker"), b"must survive").unwrap();
    std::fs::write(steam.join("steamapps/.protium-trash"), b"blockiert").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    let error =
        execute_delete_pipeline(&registry, &info.token, &|_| true, || Ok(false)).unwrap_err();
    assert!(
        error.detail.contains("cannot create trash dir"),
        "error: {error}"
    );
    // ohne begonnene Mutation bleibt der bisherige Code stehen.
    assert!(
        error.has_code(errcode::UNREADABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(
        !error.has_code(errcode::WRITE_UNCERTAIN),
        "vor der mutation darf nichts unsicher sein: {error}"
    );

    assert!(
        target.exists(),
        "Ziel muss unter dem Originalnamen zurück sein"
    );
    assert!(target.join("savegame-marker").exists());
    assert!(
        !claim_leftovers(target.parent().unwrap()),
        "kein .protium-delete-claim-* darf zurückbleiben"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1: ein begonnener `remove_dir_all` ist keine unlesbare Abwesenheit.
/// Der Claim bleibt liegen, der Originalname ist leer, gemeldet wird
/// `write-may-have-applied` mit dem ursprünglichen Fehler im Detail.
#[cfg(target_os = "linux")]
#[test]
fn shadercache_teilweiser_remove_meldet_write_uncertain() {
    let (root, steam, target) =
        orphan_fixture_mit_ziel("delete-partial-shadercache", "steamapps/shadercache/999999");
    std::fs::create_dir_all(target.join("shader-cache")).unwrap();
    std::fs::write(target.join("rest-marker"), b"rest").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Orphan, &target),
        || Ok(false),
    )
    .unwrap();

    let error = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        || {},
        &mut teilweiser_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    assert!(
        error
            .detail
            .contains("claim may be gone or partial: shadercache:"),
        "{error}"
    );
    assert!(error.detail.contains("os error 5"), "{error}");
    assert!(
        !target.exists(),
        "der Originalname bleibt nach begonnener Mutation leer"
    );
    let claim = claim_pfad(target.parent().unwrap());
    assert!(
        !claim.join("shader-cache").exists(),
        "der abgebrochene remove hat ein kind bereits entfernt"
    );
    assert!(
        claim.join("rest-marker").exists(),
        "der rest bleibt unter dem claim sichtbar"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1, Papierkorb-Zweig: derselbe Vertrag wie beim Shadercache.
#[cfg(target_os = "linux")]
#[test]
fn papierkorb_teilweiser_remove_meldet_write_uncertain() {
    let root = wsg_fixture("delete-partial-trash");
    let steam = root.join("steam");
    let target = steam.join("steamapps/.protium-trash/compatdata_999999_1700000000000");
    std::fs::create_dir_all(target.join("pfx/drive_c")).unwrap();
    std::fs::write(target.join("rest-marker"), b"rest").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        || Ok(false),
    )
    .unwrap();

    let error = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        || {},
        &mut teilweiser_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    assert!(
        error
            .detail
            .contains("claim may be gone or partial: trash item:"),
        "{error}"
    );
    assert!(
        !target.exists(),
        "der Originalname bleibt nach begonnener Mutation leer"
    );
    let claim = claim_pfad(target.parent().unwrap());
    assert!(
        claim.join("rest-marker").exists(),
        "der rest bleibt unter dem claim sichtbar"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Erfolgsfall über die Produktionspipeline: der Standard-Haken ist
/// `std::fs::remove_dir_all`, der Eintrag ist danach weg und kein Claim bleibt
/// liegen.
#[cfg(target_os = "linux")]
#[test]
fn papierkorb_loeschung_ueber_die_produktionspipeline_entfernt_den_eintrag() {
    let root = wsg_fixture("delete-trash-happy-path");
    let steam = root.join("steam");
    let trash = steam.join("steamapps/.protium-trash");
    let target = trash.join("compatdata_999999_1700000000000");
    std::fs::create_dir_all(target.join("pfx/drive_c")).unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        || Ok(false),
    )
    .unwrap();

    let result = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap();

    assert_eq!(result.deleted_path, target.to_string_lossy());
    assert!(!target.exists(), "der papierkorb-eintrag muss weg sein");
    assert!(!claim_leftovers(&trash), "kein claim-rest nach erfolg");

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1, Compat-Tool-Zweig: derselbe Vertrag wie beim Shadercache.
#[cfg(target_os = "linux")]
#[test]
fn compat_tool_teilweiser_remove_meldet_write_uncertain() {
    let (root, steam, target) = orphan_fixture_mit_ziel(
        "delete-partial-compat-tool",
        "compatibilitytools.d/GE-Proton9-27",
    );
    std::fs::create_dir_all(target.join("files/lib")).unwrap();
    std::fs::write(target.join("rest-marker"), b"rest").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::CompatTool, &target),
        || Ok(false),
    )
    .unwrap();

    let error = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        || {},
        &mut teilweiser_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    assert!(
        error
            .detail
            .contains("claim may be gone or partial: compat tool:"),
        "{error}"
    );
    assert!(
        !target.exists(),
        "der Originalname bleibt nach begonnener Mutation leer"
    );
    let claim = claim_pfad(target.parent().unwrap());
    assert!(
        claim.join("rest-marker").exists(),
        "der rest bleibt unter dem claim sichtbar"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1: `NotFound` beim Remove ist kein Erfolg. Das Kind kann mitten im
/// Abbau verschwunden sein oder eine zweite Instanz hat den Claim
/// zurückbenannt; beides ist eine Unsicherheitsaussage, kein `Ok`.
#[cfg(target_os = "linux")]
#[test]
fn fehlendes_ziel_beim_remove_meldet_write_uncertain() {
    let (root, steam, target) =
        orphan_fixture_mit_ziel("delete-partial-notfound", "steamapps/shadercache/999999");
    std::fs::create_dir_all(target.join("shader-cache")).unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Orphan, &target),
        || Ok(false),
    )
    .unwrap();

    let error = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        || {},
        &mut fehlendes_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    assert!(
        !error.has_code(errcode::NOT_FOUND),
        "belegte Abwesenheit darf hier kein Erfolg sein: {error}"
    );
    assert!(
        error
            .detail
            .contains("claim may be gone or partial: shadercache:"),
        "{error}"
    );
    assert!(
        claim_leftovers(target.parent().unwrap()),
        "der Claim muss liegen bleiben"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1: bleibt der Originalname beim Rückweg belegt, kommt das Ziel nicht
/// zurück; der Claim-Rest bleibt liegen. Der Fehler nach dem Claim ist dann
/// keine „unlesbare Abwesenheit" mehr, sondern eine Unsicherheitsaussage mit
/// dem ursprünglichen Fehler im Detail.
#[cfg(target_os = "linux")]
#[test]
fn restore_fehlschlag_nach_claim_meldet_write_uncertain() {
    let (root, steam) = orphan_fixture("delete-ops-restore-fails");
    let target = steam.join("steamapps/compatdata/999999");
    std::fs::write(target.join("savegame-marker"), b"must survive").unwrap();
    // scheitert die papierkorb-anlage (reguläre datei im weg), bricht die
    // mutation VOR dem remove ab: der rückweg ist der einzige ausweg.
    std::fs::write(steam.join("steamapps/.protium-trash"), b"blockiert").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    // der Originalname wird im Fenster nach dem Claim belegt: NOREPLACE kann
    // nicht zurückbenennen.
    let occupied = target.clone();
    let error = execute_delete_after_claim(
        &registry,
        &info.token,
        move || {
            std::fs::create_dir_all(&occupied).unwrap();
            std::fs::write(occupied.join("belegt-marker"), b"belegt").unwrap();
        },
        &mut standard_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    assert!(error.detail.contains("claim restore failed"), "{error}");
    assert!(error.detail.contains("cannot create trash dir"), "{error}");
    assert!(
        claim_leftovers(target.parent().unwrap()),
        "der claim-rest muss liegen bleiben"
    );
    assert!(
        target.join("belegt-marker").exists(),
        "der belegte Originalname darf unberührt bleiben"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1: scheitert das Öffnen des Claim-Namens (hier: der Claim-Name ist
/// eine reguläre Datei, `O_DIRECTORY` schlägt fehl), ist das ein Fehler VOR der
/// Mutation. Gelingt der Rückweg, bleibt der bisherige Code (`unreadable`)
/// stehen; nur ein gescheiterter Rückweg wäre unsicher.
#[cfg(target_os = "linux")]
#[test]
fn claim_handle_fehler_nach_claim_bleibt_unreadable() {
    let (root, steam) = orphan_fixture("delete-ops-claim-handle-error");
    let target = steam.join("steamapps/compatdata/999999");
    std::fs::write(target.join("savegame-marker"), b"must survive").unwrap();
    let parent = target.parent().unwrap().to_path_buf();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    let swap_parent = parent.clone();
    let error = execute_delete_after_claim(
        &registry,
        &info.token,
        move || {
            let claim = claim_pfad(&swap_parent);
            std::fs::rename(&claim, swap_parent.join("beiseite")).unwrap();
            std::fs::write(&claim, b"fremd").unwrap();
        },
        &mut standard_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::UNREADABLE),
        "unerwarteter fehler: {error}"
    );
    assert!(
        !error.has_code(errcode::WRITE_UNCERTAIN),
        "gelungener Rückweg ist kein unsicherer Zustand: {error}"
    );
    assert!(
        !claim_leftovers(&parent),
        "der Rückweg benennt den Eintrag auf den Originalnamen zurück"
    );
    assert!(
        parent.join("beiseite").join("savegame-marker").exists(),
        "das echte ziel muss erhalten bleiben"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Audit 5.1: scheitert der Rückweg selbst (hier: Claim-Name als reguläre Datei
/// plus belegter Originalname), bleibt der Claim liegen und der ursprüngliche
/// Fehler wird zur Unsicherheitsaussage statt zu `unreadable`.
#[cfg(target_os = "linux")]
#[test]
fn claim_handle_und_restore_fehler_melden_write_uncertain() {
    let (root, steam) = orphan_fixture("delete-ops-claim-restore-both-fail");
    let target = steam.join("steamapps/compatdata/999999");
    std::fs::write(target.join("savegame-marker"), b"must survive").unwrap();
    let parent = target.parent().unwrap().to_path_buf();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    let swap_parent = parent.clone();
    let occupied = target.clone();
    let error = execute_delete_after_claim(
        &registry,
        &info.token,
        move || {
            let claim = claim_pfad(&swap_parent);
            std::fs::rename(&claim, swap_parent.join("beiseite")).unwrap();
            std::fs::write(&claim, b"fremd").unwrap();
            std::fs::create_dir_all(&occupied).unwrap();
            std::fs::write(occupied.join("belegt-marker"), b"belegt").unwrap();
        },
        &mut standard_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    assert!(error.detail.contains("claim restore failed"), "{error}");
    assert!(
        parent.join("beiseite").join("savegame-marker").exists(),
        "das echte ziel muss erhalten bleiben"
    );
    assert!(
        target.join("belegt-marker").exists(),
        "der belegte Originalname darf unberührt bleiben"
    );
    assert!(
        claim_leftovers(&parent),
        "der gescheiterte Rückweg lässt den Claim liegen"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Review C: der Claim-Name ist im Verzeichnis sichtbar. Wird er zwischen
/// Claim und Mutation durch ein gleichnamiges Fremdverzeichnis ersetzt, muss
/// die Identitaetspruefung fail-closed enden, der Ersatz bleibt erhalten.
///
/// Audit 5.1: der Fehler liegt VOR der Mutation; der Rückweg gelingt und
/// benennt den Ersatz auf den Originalnamen zurück, deshalb bleibt es bei
/// `target-changed` (mit ausgewiesenem Rückweg), nicht bei einer
/// Unsicherheitsaussage.
#[cfg(target_os = "linux")]
#[test]
fn claim_identitaet_wird_unmittelbar_vor_der_mutation_geprueft() {
    let (root, steam) = orphan_fixture("delete-ops-claim-identity");
    let target = steam.join("steamapps/compatdata/999999");
    std::fs::write(target.join("savegame-marker"), b"must survive").unwrap();
    let parent = target.parent().unwrap().to_path_buf();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    // im fenster nach dem claim: das geclaimte verzeichnis beiseite schieben und
    // ein gleichnamiges fremdverzeichnis an seine stelle setzen
    let swap_parent = parent.clone();
    let error = execute_delete_after_claim(
        &registry,
        &info.token,
        move || {
            let claim = claim_pfad(&swap_parent);
            std::fs::rename(&claim, swap_parent.join("beiseite")).unwrap();
            std::fs::create_dir(&claim).unwrap();
            std::fs::write(claim.join("fremd-marker"), b"fremd").unwrap();
        },
        &mut standard_remove,
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::TARGET_CHANGED),
        "der ersetzte claim muss abgelehnt werden: {error}"
    );
    assert!(error.detail.contains("claim restored"), "{error}");

    // nichts wurde geloescht: der fremde marker liegt unter dem originalnamen,
    // das echte ziel unberührt daneben, kein claim-rest.
    assert!(
        target.join("fremd-marker").exists(),
        "der fremde ersatz darf nicht geloescht werden: {error}"
    );
    assert!(
        parent.join("beiseite").join("savegame-marker").exists(),
        "das echte ziel muss erhalten bleiben"
    );
    assert!(!claim_leftovers(&parent), "kein claim-rest");
    let _ = std::fs::remove_dir_all(root);
}

/// N3: der library-parent wird im bindefenster ausgetauscht. Die kette
/// library, steamapps, papierkorb muss fail-closed enden und darf im fremden
/// verzeichnis keinen papierkorb anlegen.
#[cfg(target_os = "linux")]
#[test]
fn trash_anlage_bleibt_an_die_gebundene_library_gebunden() {
    let root = wsg_fixture("delete-ops-trash-binding");
    let library = root.join("steam");
    std::fs::create_dir_all(library.join("steamapps")).unwrap();
    let moved = root.join("echte-library");
    let fremd = root.join("fremd");
    std::fs::create_dir_all(&fremd).unwrap();

    let (swap_library, swap_moved, swap_fremd) = (library.clone(), moved.clone(), fremd.clone());
    let mut hook = move || {
        std::fs::rename(&swap_library, &swap_moved).unwrap();
        std::os::unix::fs::symlink(&swap_fremd, &swap_library).unwrap();
    };

    let error = open_trash_dir(Path::new(&library), &mut hook).unwrap_err();

    assert!(error.detail.contains("descriptor open"), "error: {error}");
    assert!(
        !fremd.join("steamapps").join(TRASH_DIR_NAME).exists(),
        "im fremden verzeichnis darf kein papierkorb entstehen"
    );
    assert!(
        !moved.join("steamapps").join(TRASH_DIR_NAME).exists(),
        "der papierkorb entsteht erst im gebundenen verzeichnis, hier gar nicht"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// F-01: die beiden verzeichnis-oeffnungen des papierkorbs tragen ihren
/// kanonischen code; als rohtext erschienen sie in der oberflaeche als
/// "unbekannt". Belegt zugleich, dass der pfad fail-closed bleibt: es
/// entsteht kein papierkorb, wenn die bindekette nicht durchgeht.
#[cfg(target_os = "linux")]
#[test]
fn open_trash_dir_fehler_tragen_ihren_code() {
    let root = wsg_fixture("open-trash-dir-codes");
    let library = root.join("library");
    std::fs::create_dir_all(&library).unwrap();

    // fehlendes steamapps: belegte abwesenheit -> not-found
    let error = open_trash_dir(&library, &mut || {}).unwrap_err();
    assert!(error.has_code(errcode::NOT_FOUND), "{error}");
    assert!(!library.join("steamapps").exists());

    // steamapps liegt als regulaere datei im weg: ENOTDIR -> unreadable
    std::fs::write(library.join("steamapps"), b"x").unwrap();
    let error = open_trash_dir(&library, &mut || {}).unwrap_err();
    assert!(error.has_code(errcode::UNREADABLE), "{error}");
    assert!(!library.join("steamapps").join(TRASH_DIR_NAME).exists());

    let _ = std::fs::remove_dir_all(root);
}

/// P9: das Listing öffnet den Papierkorb gebunden, legt ihn aber nicht an; der
/// Löschpfad legt weiterhin an.
#[cfg(target_os = "linux")]
#[test]
fn listing_legt_den_papierkorb_nicht_an_und_meldet_present_false() {
    let root = wsg_fixture("trash-listing-missing");
    let library = root.join("library");
    let trash = library.join("steamapps").join(TRASH_DIR_NAME);
    std::fs::create_dir_all(library.join("steamapps")).unwrap();

    let handle = open_trash_dir_for_listing(&library).unwrap();

    assert!(!handle.present());
    assert!(handle.entries_path().is_none());
    assert_eq!(
        handle.wire_dir(),
        std::fs::canonicalize(&library)
            .unwrap()
            .join("steamapps")
            .join(TRASH_DIR_NAME)
            .as_path()
    );
    assert_eq!(handle.recheck_after_read(), Ok(()));
    assert!(
        !trash.exists(),
        "das listing darf den papierkorb nicht anlegen"
    );

    // gegenprobe: der löschpfad legt weiterhin an.
    open_trash_dir(&library, &mut || {}).unwrap();
    assert!(trash.is_dir());

    let _ = std::fs::remove_dir_all(root);
}

/// P9: das Listing liest über den geöffneten Deskriptor. Nach einem Rename
/// liefert der positive Anker den Original-Marker, nicht den Fremd-Marker am
/// Referenzpfad; die Nachprüfung meldet den Bindungsbruch.
#[cfg(target_os = "linux")]
#[test]
fn listing_liest_das_original_und_die_nachpruefung_meldet_den_rename() {
    let root = wsg_fixture("trash-listing-anchor");
    let library = root.join("library");
    let steamapps = library.join("steamapps");
    let trash = steamapps.join(TRASH_DIR_NAME);
    std::fs::create_dir_all(&trash).unwrap();
    std::fs::write(trash.join("original-marker"), b"original").unwrap();
    let reference = std::fs::canonicalize(&library)
        .unwrap()
        .join("steamapps")
        .join(TRASH_DIR_NAME);

    let handle = open_trash_dir_for_listing(&library).unwrap();
    let entries_path = handle
        .entries_path()
        .expect("geöffneter papierkorb liefert einen pfad")
        .to_path_buf();
    assert!(
        entries_path.starts_with("/proc/self/fd/"),
        "gelesen wird der deskriptor-pfad, nicht der referenzpfad: {}",
        entries_path.display()
    );

    // rename und fremder ersatz am referenzpfad
    std::fs::rename(&trash, steamapps.join("trash-weg")).unwrap();
    std::fs::create_dir(&trash).unwrap();
    std::fs::write(trash.join("fremd-marker"), b"fremd").unwrap();

    let names: Vec<String> = std::fs::read_dir(&entries_path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().any(|name| name == "original-marker"),
        "der gebundene deskriptor liest den originalinhalt: {names:?}"
    );
    assert!(
        !names.iter().any(|name| name == "fremd-marker"),
        "der fremde marker darf nie gelesen werden: {names:?}"
    );

    assert_eq!(
        handle.recheck_after_read(),
        Err(errcode::AppError::new(errcode::UNREADABLE))
    );
    assert_eq!(handle.wire_dir(), reference.as_path());

    let _ = std::fs::remove_dir_all(root);
}

/// P9: der Verzeichnis-gegen-Verzeichnis-Tausch im Klassifikationsfenster wird
/// über die gemerkte Identität erkannt.
#[cfg(target_os = "linux")]
#[test]
fn listing_hook_after_classify_erkennt_den_verzeichnistausch() {
    let root = wsg_fixture("trash-listing-classify-swap");
    let library = root.join("library");
    let trash = library.join("steamapps").join(TRASH_DIR_NAME);
    std::fs::create_dir_all(&trash).unwrap();
    let moved = root.join("echter-papierkorb");
    let foreign = root.join("fremd");
    std::fs::create_dir_all(&foreign).unwrap();

    let (swap_trash, swap_moved, swap_foreign) = (trash.clone(), moved.clone(), foreign.clone());
    let mut hook = move |stage: TrashListingStage| {
        if stage == TrashListingStage::AfterClassify {
            std::fs::rename(&swap_trash, &swap_moved).unwrap();
            std::fs::rename(&swap_foreign, &swap_trash).unwrap();
        }
    };

    let error = open_trash_dir_for_listing_with_hook(&library, &mut hook).unwrap_err();

    assert_eq!(
        error,
        errcode::AppError::new(errcode::UNREADABLE),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// P9: Pfadwechsel nach Öffnen des Trash-Deskriptors (AfterTrashOpen) wird
/// bereits am Handle vor dem Directory-Read als `unreadable` erkannt.
#[cfg(target_os = "linux")]
#[test]
fn listing_hook_after_trash_open_erkennt_den_pfadwechsel() {
    let root = wsg_fixture("trash-listing-after-open-swap");
    let library = root.join("library");
    let trash = library.join("steamapps").join(TRASH_DIR_NAME);
    std::fs::create_dir_all(&trash).unwrap();
    let moved = root.join("echter-papierkorb");
    let foreign = root.join("fremd");
    std::fs::create_dir_all(&foreign).unwrap();

    let (swap_trash, swap_moved, swap_foreign) = (trash.clone(), moved.clone(), foreign.clone());
    let mut hook = move |stage: TrashListingStage| {
        if stage == TrashListingStage::AfterTrashOpen {
            std::fs::rename(&swap_trash, &swap_moved).unwrap();
            std::os::unix::fs::symlink(&swap_foreign, &swap_trash).unwrap();
        }
    };

    let error = open_trash_dir_for_listing_with_hook(&library, &mut hook).unwrap_err();

    assert_eq!(
        error,
        errcode::AppError::new(errcode::UNREADABLE),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// Regression: Wird zwischen letzter Inspektion und Claim ein Replacement
/// untergeschoben, claimt Protium es und erkennt den Identity-Mismatch.
/// Der Claim-Restore benennt das Replacement best-effort per NOREPLACE auf
/// den Originalnamen zurück, fremde Daten bleiben am sichtbaren Ort
/// statt unter .protium-delete-claim-*.
#[cfg(target_os = "linux")]
#[test]
fn claim_mismatch_benennt_replacement_zurueck() {
    let (root, steam) = orphan_fixture("delete-ops-restore-replacement");
    let target = steam.join("steamapps/compatdata/999999");
    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();

    let error = execute_delete_after_inspection(
        &registry,
        &info.token,
        &|_| true,
        || Ok(false),
        || {
            std::fs::remove_dir_all(&target).unwrap();
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("replacement-marker"), b"must survive").unwrap();
        },
        &mut standard_remove,
    )
    .unwrap_err();

    assert!(
        error.detail.contains("target changed before mutation"),
        "error: {error}"
    );
    assert!(
        error.has_code(errcode::TARGET_CHANGED),
        "unerwarteter fehler: {error}"
    );
    assert!(
        target.exists(),
        "Replacement muss am Originalnamen zurück sein"
    );
    assert!(target.join("replacement-marker").exists());
    assert!(
        !claim_leftovers(target.parent().unwrap()),
        "kein .protium-delete-claim-* darf zurückbleiben"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// Fall 2: Ist der Originalname beim Restore-Versuch erneut belegt, darf
/// NOREPLACE nichts überschreiben: das neue Original bleibt unberührt,
/// der Claim-Rest bleibt liegen und wird später vom Cleanup erkannt.
#[cfg(target_os = "linux")]
#[test]
fn claim_restore_ueberschreibt_neues_original_nicht() {
    use crate::commands::delete_claim::{claim_delete_target, ClaimRestoreGuard};

    let (root, steam) = orphan_fixture("delete-ops-restore-blocked");
    let target = steam.join("steamapps/compatdata/999999");
    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();
    let registry_guard = registry.0.lock().unwrap();
    let pending = registry_guard.get(&info.token).unwrap();
    let claim = claim_delete_target(pending).unwrap();

    // originalnamen erneut belegen, bevor der restore zurückbenennen will
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("new-marker"), b"must survive").unwrap();

    drop(ClaimRestoreGuard {
        parent: pending.parent_handle.as_ref().unwrap(),
        claim_name: claim.name.as_os_str(),
        original_name: pending.target_name.as_deref().unwrap(),
        armed: true,
    });

    assert!(
        target.join("new-marker").exists(),
        "neu entstandener Originalpfad muss unberührt bleiben"
    );
    assert!(
        claim_leftovers(target.parent().unwrap()),
        "claim-rest muss liegen bleiben, wenn der originalname belegt ist"
    );

    let _ = std::fs::remove_dir_all(root);
}

fn claim_leftovers(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries.filter_map(Result::ok).any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(".protium-delete-claim-"))
            })
        })
        .unwrap_or(false)
}

#[test]
fn rename_mutationen_synchronisieren_quell_und_zielverzeichnis() {
    // r-08: papierkorb-move und claim-restore brauchen nach der mutation ein
    // verzeichnis-fsync. die fsync-fehlerpfade sind ohne injektionshaken nicht
    // testbar (prüflücke); dieser statische beleg fällt beim verlust der
    // syncs auf.
    let production = production_source(include_str!("delete_ops.rs"));

    let trash_move = production
        .find("cannot move to trash")
        .expect("papierkorb-move muss vorhanden sein");
    let target_sync = production[trash_move..]
        .find("sync_dir_fd(trash_parent.as_raw_fd())")
        .map(|offset| trash_move + offset)
        .expect("papierkorb-move braucht ein ziel-verzeichnis-fsync");
    let source_sync = production[trash_move..]
        .find("sync_dir_fd(source_parent.as_raw_fd())")
        .map(|offset| trash_move + offset)
        .expect("papierkorb-move braucht ein quell-verzeichnis-fsync");
    assert!(
        target_sync < source_sync,
        "zielverzeichnis muss vor dem quellverzeichnis synchronisiert werden"
    );

    // Prüflücke: "Rename ok, fsync fehlgeschlagen" ist ohne Injektionshaken
    // nicht beobachtbar. Der Rückweg liegt deshalb als eine Funktion vor:
    // Rename und fsync in `restore`, `Drop` nur als best-effort-Aufrufer ohne
    // zweiten Rename.
    let claim = production_source(include_str!("delete_claim.rs"));
    let restore = claim
        .find("fn restore(&mut self) -> bool")
        .expect("claim-restore muss eine eigene funktion sein");
    let restore_body = &claim[restore..];
    let restore_end = restore_body
        .find("\n    }\n")
        .expect("claim-restore braucht einen funktionskörper");
    assert!(
        restore_body[..restore_end].contains("sync_dir_fd(self.parent.as_raw_fd())"),
        "claim-restore braucht ein verzeichnis-fsync im rückweg"
    );
    assert!(
        restore_body[..restore_end].contains("renameat2_no_replace"),
        "der rückweg ist ein NOREPLACE-rename"
    );
    assert!(
        restore_body[..restore_end].contains("sync_dir_fd(self.parent.as_raw_fd()).is_err()"),
        "ein fsync-fehler muss den Rückweg als unsicher melden"
    );
    assert!(
        restore_body[..restore_end].contains("return false;"),
        "der Rückweg muss seinen Fehlschlag zurückmelden"
    );
    // Audit 5.1: auch ein gescheiterter Rename disarmt, sonst versucht der
    // Drop einen zweiten Rename auf einen möglicherweise fremden Namen.
    assert_eq!(
        restore_body[..restore_end]
            .matches("self.armed = false;")
            .count(),
        2,
        "armed muss im Erfolgs- und im Rename-Fehlerzweig fallen"
    );
    // Die Fehlerzuweisung muss im Rename-Fehlerzweig stehen, nicht ein zweites
    // Mal im Erfolgszweig.
    let err_branch = restore_body[..restore_end]
        .find(".is_err()")
        .expect("restore braucht einen rename-fehlerzweig");
    let err_return = restore_body[err_branch..]
        .find("return false;")
        .map(|offset| err_branch + offset)
        .expect("rename-fehlerzweig muss false liefern");
    assert!(
        restore_body[err_branch..err_return].contains("self.armed = false;"),
        "der Rename-Fehlerzweig muss disarmen"
    );

    let drop_start = claim
        .find("impl Drop for ClaimRestoreGuard")
        .expect("claim-restore muss vorhanden sein");
    let drop_body = &claim[drop_start..];
    let drop_end = drop_body
        .find("\n    }\n")
        .expect("claim-restore braucht einen funktionskörper");
    assert!(
        drop_body[..drop_end].contains("self.restore()"),
        "Drop muss den Rückweg rufen (und damit den fsync)"
    );
    assert!(
        !drop_body[..drop_end].contains("renameat2_no_replace"),
        "kein zweiter Rename neben dem Rückweg"
    );

    // Audit 5.1: der remove-helfer synchronisiert genau zweimal (erfolg und
    // fehler); die mutation selbst enthält keinen eigenen erfolgs-fsync mehr.
    let helper_start = production
        .find("fn remove_claimed_dir(")
        .expect("remove-helfer muss vorhanden sein");
    let helper_body = &production[helper_start..];
    let helper_end = helper_body
        .find("\n}\n")
        .expect("remove-helfer braucht einen funktionskörper");
    assert_eq!(
        helper_body[..helper_end]
            .matches("sync_deleted_parent(")
            .count(),
        2,
        "der remove-helfer braucht genau einen erfolgs- und einen fehler-fsync"
    );
    // Die beiden Syncs müssen in getrennten Armen liegen: wandern beide in
    // den Fehlerarm, bliebe der Erfolg ohne Durabilität.
    let ok_arm_start = helper_body
        .find("Ok(()) =>")
        .expect("remove-helfer braucht einen erfolgsarm");
    let err_arm_start = helper_body
        .find("Err(error) =>")
        .expect("remove-helfer braucht einen fehlerarm");
    assert!(
        ok_arm_start < err_arm_start,
        "der erfolgsarm steht vor dem fehlerarm"
    );
    assert_eq!(
        helper_body[ok_arm_start..err_arm_start]
            .matches("sync_deleted_parent(")
            .count(),
        1,
        "der erfolgsarm synchronisiert genau einmal"
    );
    assert_eq!(
        helper_body[err_arm_start..helper_end]
            .matches("sync_deleted_parent(")
            .count(),
        1,
        "der fehlerarm synchronisiert best effort genau einmal"
    );
    assert!(
        helper_body[err_arm_start..helper_end].contains("WRITE_UNCERTAIN"),
        "der fehlerarm meldet eine unsichere mutation, keinen lesefehler"
    );

    let mutation_start = production
        .find("fn apply_delete_mutation(")
        .expect("mutation muss vorhanden sein");
    let mutation_body = &production[mutation_start..];
    let mutation_end = mutation_body
        .find("\n}\n")
        .expect("mutation braucht einen funktionskörper");
    assert_eq!(
        mutation_body[..mutation_end]
            .matches("sync_deleted_parent(")
            .count(),
        0,
        "der parent-fsync gehört in den remove-helfer, nicht in die mutation"
    );

    // Audit 5.1: auch ein gescheiterter Papierkorb-Move muss den Claim
    // zurückholen, nicht nur der Rename der drei remove-zweige.
    let move_marker = production
        .find("cannot move to trash")
        .expect("papierkorb-move muss vorhanden sein");
    let move_start = production[..move_marker]
        .rfind("renameat2_no_replace(")
        .expect("papierkorb-move muss ein rename sein");
    let move_disarm = production[move_start..]
        .find("restore.disarm()")
        .map(|offset| move_start + offset)
        .expect("papierkorb-move muss nach dem rename disarmen");
    assert!(
        production[move_start..move_disarm].contains("restore_or_write_uncertain"),
        "ein move-fehler muss über den restore-vertrag laufen"
    );
}

/// Verhaltenstest für den r-08-Helfer: fsync auf einem Socket (kein
/// dateisystem-objekt) schlägt fehl und muss als `write-may-have-applied`
/// gemeldet werden, nicht unkodiert oder still.
#[cfg(target_os = "linux")]
#[test]
fn sync_deleted_parent_meldet_write_uncertain() {
    use std::os::fd::{AsRawFd, FromRawFd};

    let (stream, _other) = std::os::unix::net::UnixStream::pair().unwrap();
    let raw = stream.as_raw_fd();
    std::mem::forget(stream);
    // SAFETY: genau ein owner übernimmt den gelösten fd und schließt ihn,
    // wenn `file` fällt.
    let file = unsafe { std::fs::File::from_raw_fd(raw) };

    let error = sync_deleted_parent(&file, "test parent sync").unwrap_err();

    assert!(error.has_code(errcode::WRITE_UNCERTAIN), "{error}");
    assert!(error.detail.contains("test parent sync"), "{error}");
}

/// S-05: Die Produktions-Löschpipeline darf `std::fs::remove_dir_all` nicht
/// mehr aufrufen; stattdessen läuft eine fd-gebundene Rekursion mit `st_dev`-Check.
#[test]
fn produktions_loeschung_nutzt_kein_std_fs_remove_dir_all() {
    for (name, source) in [
        ("delete_ops.rs", include_str!("delete_ops.rs")),
        ("delete_claim.rs", include_str!("delete_claim.rs")),
    ] {
        let production = production_source(source);
        assert!(
            !production.contains("remove_dir_all("),
            "{name} ruft im produktionscode noch remove_dir_all auf"
        );
    }
}

/// S-05: Die fd-gebundene Vorprüfung bricht bei abweichender `st_dev` vor dem
/// ersten `unlink` ab (`blocked-location`), der destruktive Remove wird nullmal
/// gerufen und `ClaimRestoreGuard` benennt den Claim sauber zurück.
#[cfg(target_os = "linux")]
#[test]
fn remove_claimed_dir_bricht_bei_abweichender_st_dev_vor_erstem_unlink_ab_und_stellt_claim_wieder_her(
) {
    let root = wsg_fixture("delete-crossdev-precheck");
    let steam = root.join("steam");
    let trash = steam.join("steamapps/.protium-trash");
    let target = trash.join("compatdata_999999_1700000000000");
    let docs = target.join("pfx/drive_c/users/steamuser/Documents");
    let sibling = target.join("pfx/other");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    std::fs::write(docs.join("save.txt"), b"important").unwrap();
    std::fs::write(sibling.join("sibling.txt"), b"untouched").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        || Ok(false),
    )
    .unwrap();
    let pending = registry.0.lock().unwrap().remove(&info.token).unwrap();
    let parent = bound_parent(&pending).unwrap();
    let original_name = pending.target_name.as_deref().unwrap();
    let claimed = claim_delete_target(&pending).unwrap();
    let mut restore = ClaimRestoreGuard {
        parent,
        claim_name: &claimed.name,
        original_name,
        armed: true,
    };

    let remove_calls = Arc::new(AtomicUsize::new(0));
    let remove_calls_spy = Arc::clone(&remove_calls);
    let error = remove_claimed_dir(
        &claimed,
        parent,
        &mut restore,
        "trash item",
        &mut |handle| {
            crate::commands::delete_claim::verify_claimed_tree_no_crossdev_with_dev_fn(
                handle,
                &mut |name, dev| {
                    if name == "Documents" {
                        dev ^ 1
                    } else {
                        dev
                    }
                },
            )
        },
        &mut |_claimed, _parent| {
            remove_calls_spy.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::BLOCKED_LOCATION),
        "unerwarteter fehler: {error}"
    );
    assert!(error.detail.contains("cross-device"), "{error}");
    assert_eq!(remove_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        std::fs::read(docs.join("save.txt")).unwrap(),
        b"important".to_vec()
    );
    assert_eq!(
        std::fs::read(sibling.join("sibling.txt")).unwrap(),
        b"untouched".to_vec()
    );
    assert!(!claim_leftovers(&trash), "claim muss zurückgerollt sein");

    // Auch eine einzelne Datei mit abweichendem `st_dev` (Bind-Mount auf Datei)
    // muss vor jedem `unlink` als `blocked-location` abgelehnt werden.
    let file_err = crate::commands::delete_claim::verify_claimed_tree_no_crossdev_with_dev_fn(
        &open_delete_target_handle(&target).unwrap(),
        &mut |name, dev| if name == "save.txt" { dev ^ 1 } else { dev },
    )
    .unwrap_err();
    assert!(
        file_err.has_code(errcode::BLOCKED_LOCATION),
        "unerwarteter fehler: {file_err}"
    );
    assert!(file_err.detail.contains("cross-device"), "{file_err}");

    let _ = std::fs::remove_dir_all(root);
}

/// S-05: Die Produktions-Rekursion entfernt verschachtelte Dateien, Unterordner
/// und Symlinks vollständig, ohne dem Symlink in das externe Ziel zu folgen.
#[cfg(target_os = "linux")]
#[test]
fn fd_rekursion_loescht_verschachtelten_baum_und_laesst_symlink_ziel_ausserhalb_unberuehrt() {
    let root = wsg_fixture("delete-fd-tree-symlink");
    let steam = root.join("steam");
    let outside = root.join("outside-saves");
    let target = steam.join("steamapps/.protium-trash/compatdata_999999_1700000000000");
    let nested = target.join("pfx/drive_c/ProgramData");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(outside.join("keep.txt"), b"external").unwrap();
    std::fs::write(nested.join("inner.bin"), b"inner").unwrap();
    std::os::unix::fs::symlink(&outside, target.join("pfx/drive_c/link-out")).unwrap();
    std::os::unix::fs::symlink(outside.join("keep.txt"), nested.join("file-link.txt")).unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        || Ok(false),
    )
    .unwrap();

    let res = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap();
    assert_eq!(res.deleted_path, target.to_string_lossy());
    assert!(!target.exists());
    assert!(!claim_leftovers(target.parent().unwrap()));
    assert_eq!(
        std::fs::read(outside.join("keep.txt")).unwrap(),
        b"external".to_vec()
    );

    let _ = std::fs::remove_dir_all(root);
}

/// S-05: Stößt `empty_dir_no_crossdev_with_dev_fn` während des Abbaus auf ein
/// abweichendes `st_dev`, bricht die Rekursion mit `EXDEV` vor dem Inhalt des
/// Mount-Ordners ab und `remove_claimed_dir` meldet `write-may-have-applied`.
#[cfg(target_os = "linux")]
#[test]
fn fd_rekursion_meldet_exdev_waehrend_abbau_als_write_uncertain() {
    use std::os::fd::AsRawFd;

    let root = wsg_fixture("delete-crossdev-exdev");
    let steam = root.join("steam");
    let trash = steam.join("steamapps/.protium-trash");
    let target = trash.join("compatdata_999999_1700000000000");
    let mount_dir = target.join("mnt");
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(mount_dir.join("mounted.txt"), b"must survive").unwrap();

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(
        &registry,
        &ziel_request(&steam, DeleteTargetType::Trash, &target),
        || Ok(false),
    )
    .unwrap();
    let pending = registry.0.lock().unwrap().remove(&info.token).unwrap();
    let parent = bound_parent(&pending).unwrap();
    let original_name = pending.target_name.as_deref().unwrap();
    let claimed = claim_delete_target(&pending).unwrap();
    let mut restore = ClaimRestoreGuard {
        parent,
        claim_name: &claimed.name,
        original_name,
        armed: true,
    };

    let error = remove_claimed_dir(
        &claimed,
        parent,
        &mut restore,
        "trash item",
        &mut |_| Ok(()),
        &mut |claimed, _parent| {
            let root_dev = delete_handle_identity(&claimed.handle)
                .map_err(|error| std::io::Error::other(error.to_string()))?
                .dev;
            crate::commands::delete_claim::empty_dir_no_crossdev_with_dev_fn(
                claimed.handle.as_raw_fd(),
                root_dev,
                0,
                &mut |name, dev| {
                    if name == "mnt" {
                        dev ^ 1
                    } else {
                        dev
                    }
                },
            )
        },
    )
    .unwrap_err();

    assert!(
        error.has_code(errcode::WRITE_UNCERTAIN),
        "unerwarteter fehler: {error}"
    );
    let claim = claim_pfad(&trash);
    assert_eq!(
        std::fs::read(claim.join("mnt/mounted.txt")).unwrap(),
        b"must survive".to_vec()
    );

    let _ = std::fs::remove_dir_all(root);
}

/// S-10: `cancel_delete` entfernt ein wartendes Token samt offenen
/// Deskriptoren sofort aus `PendingDeleteRegistry` und bleibt idempotent.
#[test]
fn cancel_delete_entfernt_token_sofort_und_ist_idempotent() {
    let (root, steam) = orphan_fixture("cancel-delete");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    assert!(registry.0.lock().unwrap().contains_key(&info.token));

    cancel_delete_inner(&registry, &info.token).unwrap();
    assert!(!registry.0.lock().unwrap().contains_key(&info.token));

    let err = execute_delete_pipeline(&registry, &info.token, &|_| true, || Ok(false)).unwrap_err();
    assert!(err.has_code(errcode::TOKEN_UNKNOWN), "{err}");

    cancel_delete_inner(&registry, &info.token).unwrap();

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn compatdata_trash_move_bricht_bei_entry_limit_vor_move_ab_und_stellt_claim_wieder_her() {
    let (root, steam) = orphan_fixture("compatdata-too-large-for-trash");
    let target = steam.join("steamapps/compatdata/999999");
    let trash = steam.join("steamapps/.protium-trash");

    let registry = PendingDeleteRegistry::default();
    let info = prepare_with_snapshot(&registry, &orphan_request(&steam), || Ok(false)).unwrap();
    let pending = registry.0.lock().unwrap().remove(&info.token).unwrap();
    let parent = bound_parent(&pending).unwrap();
    let original_name = pending.target_name.as_deref().unwrap();
    let claimed = claim_delete_target(&pending).unwrap();
    let mut restore = ClaimRestoreGuard {
        parent,
        claim_name: &claimed.name,
        original_name,
        armed: true,
    };

    let err = apply_delete_mutation_with_precheck(
        &pending,
        &claimed,
        1_700_000_000_000,
        &mut restore,
        &mut |_| {
            Err(errcode::AppError::with_detail(
                errcode::SIZE_LIMIT,
                "delete walk entries",
            ))
        },
        &mut |_claimed, _parent| Ok(()),
    )
    .unwrap_err();

    assert!(
        err.has_code(errcode::TOO_LARGE_FOR_TRASH),
        "unerwarteter fehler: {err}"
    );
    assert!(target.exists(), "compatdata muss wiederhergestellt sein");
    assert!(
        !claim_leftovers(target.parent().unwrap()),
        "kein claim darf liegenbleiben"
    );
    assert!(!trash.exists(), ".protium-trash darf nicht entstanden sein");

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn prepare_und_execute_entfernt_extract_leftover_dauerhaft() {
    let (root, steam) = orphan_fixture("extract-leftover-delete");
    let leftover = steam.join("compatibilitytools.d").join(format!(
        "{}999999-stale1",
        crate::commands::steam_layout::EXTRACT_PREFIX
    ));
    std::fs::create_dir_all(leftover.join("sub")).unwrap();
    std::fs::write(leftover.join("sub/file.bin"), b"partial").unwrap();

    let registry = PendingDeleteRegistry::default();
    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::ExtractLeftover,
        path: leftover.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    assert_eq!(info.target_type, DeleteTargetType::ExtractLeftover);
    assert_eq!(info.consequences.len(), 1);
    assert_eq!(
        info.consequences[0].action,
        crate::commands::delete_inspect::DeleteAction::PermanentDelete
    );

    let result = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap();
    assert_eq!(result.deleted_path, leftover.to_string_lossy());
    assert!(!leftover.exists());

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn game_prefix_reset_prueft_steam_status_und_too_large_for_trash() {
    let (root, steam) = orphan_fixture("game-prefix-guards");
    let steamapps = steam.join("steamapps");
    crate::commands::test_util::write_appmanifest(&steamapps, 620);
    let target = steamapps.join("compatdata/620");
    std::fs::create_dir_all(target.join("pfx")).unwrap();

    let registry = PendingDeleteRegistry::default();
    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::GamePrefix,
        path: target.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };

    // Steam läuft -> STEAM_RUNNING
    let err_running = prepare_with_snapshot(&registry, &req, || Ok(true)).unwrap_err();
    assert!(
        err_running.has_code(errcode::STEAM_RUNNING),
        "{err_running}"
    );

    // Steam-Check unavailable -> STEAM_CHECK_UNAVAILABLE
    let err_unavail = prepare_with_snapshot(&registry, &req, || {
        Err(errcode::AppError::new(errcode::STEAM_CHECK_UNAVAILABLE))
    })
    .unwrap_err();
    assert!(
        err_unavail.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "{err_unavail}"
    );

    // Zweiter Steam-Check bei Execute (Steam läuft nach Prepare) -> STEAM_RUNNING, Prefix bleibt
    let info_exec_steam = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    let err_exec_steam =
        execute_delete_pipeline(&registry, &info_exec_steam.token, &|_| true, || Ok(true))
            .unwrap_err();
    assert!(
        err_exec_steam.has_code(errcode::STEAM_RUNNING),
        "{err_exec_steam}"
    );
    assert!(
        target.exists(),
        "compatdata/620 muss bei STEAM_RUNNING erhalten bleiben"
    );

    // too-large-for-trash -> Claim wird zurückgerollt, kein Claim-Rest und kein .protium-trash
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();
    let pending = registry.0.lock().unwrap().remove(&info.token).unwrap();
    let parent = bound_parent(&pending).unwrap();
    let original_name = pending.target_name.as_deref().unwrap();
    let claimed = claim_delete_target(&pending).unwrap();
    let mut restore = ClaimRestoreGuard {
        parent,
        claim_name: &claimed.name,
        original_name,
        armed: true,
    };

    let err_large = apply_delete_mutation_with_precheck(
        &pending,
        &claimed,
        1_700_000_000_000,
        &mut restore,
        &mut |_| {
            Err(errcode::AppError::with_detail(
                errcode::SIZE_LIMIT,
                "delete walk entries",
            ))
        },
        &mut |_claimed, _parent| {
            panic!("E-2: GamePrefix darf niemals remove_tree_fn aufrufen");
        },
    )
    .unwrap_err();
    assert!(
        err_large.has_code(errcode::TOO_LARGE_FOR_TRASH),
        "{err_large}"
    );
    assert!(target.exists(), "compatdata/620 muss zurückgerollt sein");
    assert!(
        !claim_leftovers(&steamapps.join("compatdata")),
        "nach rollback duerfen keine claim-reste bleiben"
    );
    assert!(
        !steamapps.join(".protium-trash").exists(),
        ".protium-trash darf bei too-large-for-trash nicht angelegt werden"
    );

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn pin_game_prefix_arm_in_delete_ops_nutzt_nur_trash() {
    let source = crate::commands::test_util::production_source(include_str!("delete_ops.rs"));
    let start = source
        .find("DeleteTargetType::GamePrefix => {")
        .expect("GamePrefix-Match-Arm in delete_ops.rs fehlt");
    let rest = &source[start..];
    let end = rest
        .find("DeleteTargetType::Trash")
        .expect("folgender Trash-Arm in delete_ops.rs fehlt");
    let arm = &rest[..end];
    assert!(
        arm.contains("move_claimed_compatdata_to_trash("),
        "E-2: GamePrefix muss move_claimed_compatdata_to_trash nutzen"
    );
    assert!(
        !arm.contains("remove_claimed_dir") && !arm.contains("remove_tree_fn"),
        "E-2: GamePrefix darf niemals remove_claimed_dir oder remove_tree_fn aufrufen"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn prefix_reset_und_trash_restore_roundtrip() {
    let (root, steam) = orphan_fixture("prefix-reset-restore-roundtrip");
    let steamapps = steam.join("steamapps");
    crate::commands::test_util::write_appmanifest(&steamapps, 620);
    let prefix = steamapps.join("compatdata/620");
    let save_dir = prefix.join("pfx/drive_c/users/steamuser/Documents");
    std::fs::create_dir_all(&save_dir).unwrap();
    std::fs::write(save_dir.join("save1.bin"), b"roundtrip-save-payload").unwrap();

    let canonical_steam = std::fs::canonicalize(&steam).unwrap();
    let snapshot = EnvironmentSnapshot::for_test(
        canonical_steam.clone(),
        vec![canonical_steam.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    );

    // 1. F6 Prefix-Reset: prepare + execute
    let registry = PendingDeleteRegistry::default();
    let req = PrepareDeleteRequest {
        target_type: DeleteTargetType::GamePrefix,
        path: prefix.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let info = prepare_delete_inner(&registry, &req, &snapshot, || Ok(false)).unwrap();
    assert_eq!(info.target_type, DeleteTargetType::GamePrefix);
    assert_eq!(info.consequences.len(), 1);
    assert_eq!(info.consequences[0].action, DeleteAction::Trash);

    let deleted = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap();
    assert_eq!(deleted.deleted_path, prefix.to_string_lossy());
    assert!(
        !prefix.exists(),
        "compatdata/620 muss in trash verschoben sein"
    );

    let trash_dir = steamapps.join(".protium-trash");
    let trash_entries: Vec<String> = std::fs::read_dir(&trash_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(trash_entries.len(), 1);
    let entry_name = &trash_entries[0];
    assert!(
        entry_name.starts_with("compatdata_620_"),
        "unerwarteter trash-eintrag: {entry_name}"
    );
    assert_eq!(
        std::fs::read(
            trash_dir
                .join(entry_name)
                .join("pfx/drive_c/users/steamuser/Documents/save1.bin")
        )
        .unwrap(),
        b"roundtrip-save-payload"
    );

    // 2. F5 Trash-Restore zurück nach compatdata/620
    let restored = crate::commands::trash_restore::restore_trash_entry_inner(
        &snapshot,
        canonical_steam.to_str().unwrap(),
        entry_name,
        || Ok(false),
    )
    .expect("F5 restore nach F6 reset muss gelingen");

    assert_eq!(restored.app_id, 620);
    assert_eq!(
        restored.restored_path,
        canonical_steam
            .join("steamapps/compatdata/620")
            .to_string_lossy()
    );
    assert!(!trash_dir.join(entry_name).exists());
    assert_eq!(
        std::fs::read(prefix.join("pfx/drive_c/users/steamuser/Documents/save1.bin")).unwrap(),
        b"roundtrip-save-payload"
    );

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn claim_rename_einval_reports_rename_unsupported() {
    let (root, steam) = orphan_fixture("claim-rename-einval");
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);
    let info = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap();

    let _probe = set_rename_probe(libc::EINVAL);
    let err = execute_confirmed(&registry, &info.token, || Ok(false)).unwrap_err();
    drop(_probe);

    assert!(err.has_code(errcode::RENAME_UNSUPPORTED), "{err}");
    assert!(steam.join("steamapps/compatdata/999999").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn prepare_rejects_trash_move_across_devices_before_claim() {
    let (root, steam) = orphan_fixture("prepare-exdev-trash");
    let registry = PendingDeleteRegistry::default();

    // 1. Orphan-Compatdata (soll in den Papierkorb)
    let orphan_req = orphan_request(&steam);
    let _probe = set_trash_dev_probe(TrashDevProbeValues {
        trash: u64::MAX,
        steamapps: u64::MAX,
    });
    let orphan_err = prepare_with_snapshot(&registry, &orphan_req, || Ok(false)).unwrap_err();
    assert!(orphan_err.has_code(errcode::CROSS_DEVICE), "{orphan_err}");

    // 2. GamePrefix-Reset (soll ebenfalls in den Papierkorb)
    let compat_parent = steam.join("steamapps/compatdata");
    let prefix = compat_parent.join("620");
    std::fs::create_dir_all(&prefix).unwrap();
    let manifest = "\"AppState\"\n{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"Portal 2\"\n}";
    std::fs::write(steam.join("steamapps/appmanifest_620.acf"), manifest).unwrap();
    let reset_req = PrepareDeleteRequest {
        target_type: DeleteTargetType::GamePrefix,
        path: prefix.to_str().unwrap().to_string(),
        steam_root: steam.to_str().unwrap().to_string(),
    };
    let reset_err = prepare_with_snapshot(&registry, &reset_req, || Ok(false)).unwrap_err();
    drop(_probe);

    assert!(reset_err.has_code(errcode::CROSS_DEVICE), "{reset_err}");
    assert!(
        !steam.join("steamapps").join(TRASH_DIR_NAME).exists(),
        ".protium-trash darf beim preflight nicht angelegt werden"
    );
    let compat_names: Vec<String> = std::fs::read_dir(&compat_parent)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !compat_names
            .iter()
            .any(|name| name.starts_with(".protium-delete-claim-")),
        "claim-verzeichnis darf vor dem execute nicht angelegt werden: {compat_names:?}"
    );

    let _ = std::fs::remove_dir_all(root);
}

/// `st_dev` eines fixture-pfads. Die Probe muss davon abweichen, sonst belegt
/// der Pin nicht, welche Vergleichswurzel der Vorabcheck benutzt.
#[cfg(target_os = "linux")]
fn fixture_dev(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).unwrap().dev()
}

/// Pin: existiert `.protium-trash`, vergleicht der Vorabcheck das Ziel gegen den
/// Papierkorb. Die Probe gibt beiden Wurzeln verschiedene `st_dev`, damit eine
/// falsch gewählte Wurzel das Ergebnis dreht.
#[cfg(target_os = "linux")]
#[test]
fn preflight_vergleicht_gegen_protium_trash_wenn_es_existiert() {
    let (root, steam) = orphan_fixture("preflight-trash-root");
    let real_dev = fixture_dev(&steam.join("steamapps/compatdata/999999"));
    std::fs::create_dir_all(steam.join("steamapps").join(TRASH_DIR_NAME)).unwrap();
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);

    let _probe = set_trash_dev_probe(TrashDevProbeValues {
        trash: real_dev,
        steamapps: real_dev ^ 1,
    });
    prepare_with_snapshot(&registry, &req, || Ok(false))
        .expect("vorhandener papierkorb muss die vergleichswurzel sein");
    drop(_probe);

    // Umkehrung: nur die steamapps-probe kaeme durch, wenn gegen `steamapps`
    // verglichen würde.
    let _probe = set_trash_dev_probe(TrashDevProbeValues {
        trash: real_dev ^ 1,
        steamapps: real_dev,
    });
    let err = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap_err();
    drop(_probe);
    assert!(err.has_code(errcode::CROSS_DEVICE), "{err}");

    let _ = std::fs::remove_dir_all(root);
}

/// Pin: ohne `.protium-trash` ist `steamapps` die Vergleichswurzel; ein
/// passender Papierkorb-Wert allein darf den Vorabcheck nicht bestehen lassen.
#[cfg(target_os = "linux")]
#[test]
fn preflight_vergleicht_gegen_steamapps_ohne_protium_trash() {
    let (root, steam) = orphan_fixture("preflight-steamapps-root");
    let real_dev = fixture_dev(&steam.join("steamapps/compatdata/999999"));
    let registry = PendingDeleteRegistry::default();
    let req = orphan_request(&steam);

    let _probe = set_trash_dev_probe(TrashDevProbeValues {
        trash: real_dev ^ 1,
        steamapps: real_dev,
    });
    prepare_with_snapshot(&registry, &req, || Ok(false))
        .expect("fehlender papierkorb muss auf steamapps zurückfallen");
    drop(_probe);

    let _probe = set_trash_dev_probe(TrashDevProbeValues {
        trash: real_dev,
        steamapps: real_dev ^ 1,
    });
    let err = prepare_with_snapshot(&registry, &req, || Ok(false)).unwrap_err();
    drop(_probe);
    assert!(err.has_code(errcode::CROSS_DEVICE), "{err}");

    let _ = std::fs::remove_dir_all(root);
}

/// Der Papierkorb-Vorabcheck vergleicht in der Produktion den gemessenen
/// `st_dev`. Die Wurzelwahl gibt es nur für den Testhaken; sonst schleppte der
/// Produktionspfad einen Parameter mit, den er nie liest.
#[test]
fn vorabcheck_produktion_ohne_probe_wurzel() {
    let source = include_str!("delete_ops.rs");
    let signature = "fn probed_dev(actual: u64) -> u64 {";

    let at = source.find(signature).expect("produktions-signatur fehlt");
    assert!(
        source[..at]
            .trim_end()
            .ends_with("#[cfg(all(not(test), target_os = \"linux\"))]"),
        "die Produktions-signatur ist nicht auf not(test) gegated"
    );

    let production = crate::commands::test_util::funktion_body(source, signature);
    assert_eq!(production.trim(), "actual");
}
