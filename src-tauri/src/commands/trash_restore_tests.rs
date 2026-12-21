use super::*;
use crate::commands::test_util::{production_source, wsg_fixture};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn restore_fixture(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, EnvironmentSnapshot) {
    let root = wsg_fixture(tag);
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&steamapps).unwrap();

    let canonical_steam = std::fs::canonicalize(&steam).unwrap();
    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        canonical_steam.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), lf_vdf).unwrap();

    let snapshot = EnvironmentSnapshot::for_test(
        canonical_steam.clone(),
        vec![canonical_steam.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    );
    (root, canonical_steam, snapshot)
}

fn seed_trashed_compatdata(
    library: &Path,
    entry_name: &str,
    marker_file: &str,
    content: &[u8],
) -> std::path::PathBuf {
    let entry_dir = library
        .join("steamapps/.protium-trash")
        .join(entry_name)
        .join("pfx");
    std::fs::create_dir_all(&entry_dir).unwrap();
    std::fs::write(entry_dir.join(marker_file), content).unwrap();
    library.join("steamapps/.protium-trash").join(entry_name)
}

#[test]
fn trash_restore_verschiebt_compatdata_atomar_und_erhaelt_inhalt() {
    let (root, lib, snapshot) = restore_fixture("restore-happy");
    let entry_name = "compatdata_620_1700000000123";
    let src = seed_trashed_compatdata(&lib, entry_name, "save.dat", b"save-bytes");

    let compatdata_root = lib.join("steamapps/compatdata");
    assert!(
        !compatdata_root.exists(),
        "compatdata soll erst beim restore angelegt werden"
    );

    let result =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
            .expect("restore muss gelingen");

    let expected_target = compatdata_root.join("620");
    assert_eq!(result.app_id, 620);
    assert_eq!(result.restored_path, expected_target.to_string_lossy());
    assert!(!src.exists(), "quelle im papierkorb muss verschwunden sein");
    assert_eq!(
        std::fs::read(expected_target.join("pfx/save.dat")).unwrap(),
        b"save-bytes"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_lehnt_konflikt_mit_target_already_exists_ab() {
    let (root, lib, snapshot) = restore_fixture("restore-conflict");
    let entry_name = "compatdata_620_1700000000123";
    let src = seed_trashed_compatdata(&lib, entry_name, "old.txt", b"trashed");

    let existing_target = lib.join("steamapps/compatdata/620");
    std::fs::create_dir_all(&existing_target).unwrap();
    std::fs::write(existing_target.join("live.txt"), b"current").unwrap();

    let err = restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
        .unwrap_err();
    assert!(err.has_code(errcode::TARGET_EXISTS), "fehler: {err}");
    assert_eq!(err.code, "target-already-exists");
    assert!(
        src.exists(),
        "quelle darf bei konflikt nicht verschoben werden"
    );
    assert_eq!(std::fs::read(src.join("pfx/old.txt")).unwrap(), b"trashed");
    assert_eq!(
        std::fs::read(existing_target.join("live.txt")).unwrap(),
        b"current"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_sperrt_wenn_steam_laeuft_oder_check_ausfaellt() {
    let (root, lib, snapshot) = restore_fixture("restore-steam-checks");
    let entry_name = "compatdata_620_1700000000123";
    let src = seed_trashed_compatdata(&lib, entry_name, "save.dat", b"data");

    let err_running =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(true))
            .unwrap_err();
    assert!(
        err_running.has_code(errcode::STEAM_RUNNING),
        "{err_running}"
    );
    assert!(src.exists());

    let err_unavailable =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || {
            Err(errcode::AppError::new(errcode::STEAM_CHECK_UNAVAILABLE))
        })
        .unwrap_err();
    assert!(
        err_unavailable.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "{err_unavailable}"
    );
    assert!(src.exists());

    // Zweiter Steam-Check direkt vor renameat2 (D-1)
    let calls = AtomicUsize::new(0);
    let err_second_check = restore_trash_entry_inner_with_hooks(
        &snapshot,
        lib.to_str().unwrap(),
        entry_name,
        || {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(false)
            } else {
                Ok(true)
            }
        },
        &mut || {},
        &mut crate::commands::fd::sync_dir_fd,
    )
    .unwrap_err();
    assert!(
        err_second_check.has_code(errcode::STEAM_RUNNING),
        "{err_second_check}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(src.exists());

    // Zweiter Steam-Check mit Fehler -> STEAM_CHECK_UNAVAILABLE
    let unavail_calls = AtomicUsize::new(0);
    let err_second_unavail = restore_trash_entry_inner_with_hooks(
        &snapshot,
        lib.to_str().unwrap(),
        entry_name,
        || {
            if unavail_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(false)
            } else {
                Err(errcode::AppError::new(errcode::STEAM_CHECK_UNAVAILABLE))
            }
        },
        &mut || {},
        &mut crate::commands::fd::sync_dir_fd,
    )
    .unwrap_err();
    assert!(
        err_second_unavail.has_code(errcode::STEAM_CHECK_UNAVAILABLE),
        "{err_second_unavail}"
    );
    assert_eq!(unavail_calls.load(Ordering::SeqCst), 2);
    assert!(src.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_prueft_namen_streng_und_legt_kein_compatdata_an() {
    let (root, lib, snapshot) = restore_fixture("restore-name-validation");
    let trash_dir = lib.join("steamapps/.protium-trash");
    std::fs::create_dir_all(&trash_dir).unwrap();

    let cases = [
        ("", errcode::INVALID_VALUE),
        (".", errcode::INVALID_VALUE),
        ("..", errcode::INVALID_VALUE),
        ("../620", errcode::INVALID_VALUE),
        ("compatdata/620", errcode::INVALID_VALUE),
        ("compatdata\\620", errcode::INVALID_VALUE),
        ("shadercache_620_1", errcode::UNSUPPORTED_TARGET),
        ("compatdata_0_1", errcode::INVALID_VALUE),
        ("compatdata_0620_1", errcode::INVALID_VALUE),
        ("compatdata_620_0", errcode::INVALID_VALUE),
        ("compatdata_620_01", errcode::INVALID_VALUE),
        ("compatdata_abc_1", errcode::INVALID_VALUE),
        ("fremd", errcode::INVALID_VALUE),
        ("compatdata_620_1_extra", errcode::INVALID_VALUE),
        ("compatdata_4294967296_1", errcode::INVALID_VALUE),
        (
            "compatdata_620_18446744073709551616",
            errcode::INVALID_VALUE,
        ),
        ("compatdata_620\0_1", errcode::INVALID_VALUE),
    ];

    for (entry_name, expected_code) in cases {
        let err =
            restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
                .unwrap_err();
        assert!(
            err.has_code(expected_code),
            "fall {entry_name:?}: erwartet {expected_code}, bekam {err}"
        );
        assert!(
            !lib.join("steamapps/compatdata").exists(),
            "compatdata darf vor fehlgeschlagener quellpruefung nicht entstehen ({entry_name:?})"
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_legt_bei_fehlender_quelle_weder_trash_noch_compatdata_an() {
    let (root, lib, snapshot) = restore_fixture("restore-missing-source");
    let trash_dir = lib.join("steamapps/.protium-trash");
    let compatdata_dir = lib.join("steamapps/compatdata");

    // 1. Auch ohne .protium-trash -> not-found und keines der Verzeichnisse anlegen
    let err = restore_trash_entry_inner(
        &snapshot,
        lib.to_str().unwrap(),
        "compatdata_620_1700000000123",
        || Ok(false),
    )
    .unwrap_err();
    assert!(err.has_code(errcode::NOT_FOUND), "{err}");
    assert!(!trash_dir.exists());
    assert!(!compatdata_dir.exists());

    // 2. .protium-trash vorhanden, Eintrag fehlt -> not-found, kein compatdata anlegen (D-2)
    std::fs::create_dir_all(&trash_dir).unwrap();
    let err_missing_entry = restore_trash_entry_inner(
        &snapshot,
        lib.to_str().unwrap(),
        "compatdata_620_1700000000123",
        || Ok(false),
    )
    .unwrap_err();
    assert!(
        err_missing_entry.has_code(errcode::NOT_FOUND),
        "{err_missing_entry}"
    );
    assert!(!compatdata_dir.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nicht_lesbarer_papierkorb_traegt_den_lese_code_unreadable() {
    // chmod 000 auf `.protium-trash`: `fstatat` ohne symlink-folge bestätigt den
    // ordner noch, erst der gebundene open scheitert mit EACCES. Daraus macht der
    // lese-mapper `UNREADABLE`, der schreib-mapper desselben aufrufs dagegen
    // `permission-denied` - der pin hält die beiden auseinander. Als root
    // umgeht der kernel die rechteprüfung, dann ist der zweig unerreichbar.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let (root, lib, snapshot) = restore_fixture("restore-trash-unreadable");
    let entry_name = "compatdata_620_1700000000123";
    seed_trashed_compatdata(&lib, entry_name, "save.dat", b"data");
    let trash_dir = lib.join("steamapps/.protium-trash");
    std::fs::set_permissions(&trash_dir, std::fs::Permissions::from_mode(0o000)).unwrap();

    let err = restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
        .unwrap_err();

    std::fs::set_permissions(&trash_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(err.code, errcode::UNREADABLE, "{err}");
    // belegt, dass wirklich der EACCES-zweig und nicht ein anderer unreadable-fall greift.
    assert!(err.detail.contains("Permission denied"), "{err}");
    assert!(!lib.join("steamapps/compatdata").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_lehnt_symlinks_als_quelle_trash_und_compatdata_ab() {
    let (root, lib, snapshot) = restore_fixture("restore-symlinks");
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();

    // 1. Quelle im Trash ist ein Symlink
    let trash_dir = lib.join("steamapps/.protium-trash");
    std::fs::create_dir_all(&trash_dir).unwrap();
    let entry_name = "compatdata_620_1700000000123";
    symlink(&outside, trash_dir.join(entry_name)).unwrap();
    let err_src_sym =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
            .unwrap_err();
    assert!(
        err_src_sym.has_code(errcode::SYMLINK_REJECTED),
        "{err_src_sym}"
    );
    assert!(!lib.join("steamapps/compatdata").exists());

    // Aufräumen für Fall 2
    std::fs::remove_dir_all(&trash_dir).unwrap();

    // 2. .protium-trash selbst ist ein Symlink
    symlink(&outside, &trash_dir).unwrap();
    let err_trash_sym =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
            .unwrap_err();
    assert!(
        err_trash_sym.has_code(errcode::SYMLINK_REJECTED),
        "{err_trash_sym}"
    );
    assert!(!lib.join("steamapps/compatdata").exists());

    std::fs::remove_file(&trash_dir).unwrap();

    // 3. compatdata ist ein Symlink, Quelle ist gültiges Verzeichnis
    seed_trashed_compatdata(&lib, entry_name, "save.dat", b"ok");
    symlink(&outside, lib.join("steamapps/compatdata")).unwrap();
    let err_compat_sym =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
            .unwrap_err();
    assert!(
        err_compat_sym.has_code(errcode::SYMLINK_REJECTED),
        "{err_compat_sym}"
    );
    assert!(trash_dir.join(entry_name).exists());

    // 4. steamapps selbst ist ein Symlink -> wird fail-closed vor Restore abgewiesen
    std::fs::remove_dir_all(&lib).unwrap();
    std::fs::create_dir_all(lib.join("config")).unwrap();
    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        lib.display()
    );
    std::fs::write(lib.join("config/libraryfolders.vdf"), lf_vdf).unwrap();
    symlink(&outside, lib.join("steamapps")).unwrap();
    let err_steamapps_sym =
        restore_trash_entry_inner(&snapshot, lib.to_str().unwrap(), entry_name, || Ok(false))
            .unwrap_err();
    assert!(
        err_steamapps_sym.has_code(errcode::BLOCKED_LOCATION)
            || err_steamapps_sym.has_code(errcode::SYMLINK_REJECTED),
        "{err_steamapps_sym}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_externe_library_und_dateityp_sowie_dangling_ziel_konflikt() {
    let (root, lib, base_snapshot) = restore_fixture("restore-ext-and-types");
    let ext_lib = root.join("ext-lib");
    std::fs::create_dir_all(ext_lib.join("steamapps")).unwrap();
    let canonical_ext = std::fs::canonicalize(&ext_lib).unwrap();
    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        lib.display(),
        canonical_ext.display()
    );
    std::fs::write(lib.join("config/libraryfolders.vdf"), lf_vdf).unwrap();
    let snapshot = EnvironmentSnapshot::for_test(
        base_snapshot.steam_root.clone(),
        vec![base_snapshot.steam_root.clone(), canonical_ext.clone()],
        Vec::new(),
        base_snapshot.app_cache_dir.clone(),
        base_snapshot.app_config_dir.clone(),
    );

    // 1. Happy Path auf externer gelisteter Library
    let ok_name = "compatdata_620_1700000000123";
    seed_trashed_compatdata(&canonical_ext, ok_name, "ext.dat", b"ext-ok");
    let ok_res =
        restore_trash_entry_inner(&snapshot, canonical_ext.to_str().unwrap(), ok_name, || {
            Ok(false)
        })
        .expect("restore auf externer library muss gelingen");
    assert_eq!(ok_res.app_id, 620);
    assert_eq!(
        ok_res.restored_path,
        canonical_ext
            .join("steamapps/compatdata/620")
            .to_string_lossy()
    );
    assert_eq!(
        std::fs::read(canonical_ext.join("steamapps/compatdata/620/pfx/ext.dat")).unwrap(),
        b"ext-ok"
    );

    // 2. Reguläre Datei statt Verzeichnis im Trash -> NOT_A_DIRECTORY
    let file_entry = "compatdata_621_1700000000124";
    std::fs::write(
        canonical_ext
            .join("steamapps/.protium-trash")
            .join(file_entry),
        b"not-a-dir",
    )
    .unwrap();
    let err_file = restore_trash_entry_inner(
        &snapshot,
        canonical_ext.to_str().unwrap(),
        file_entry,
        || Ok(false),
    )
    .unwrap_err();
    assert!(err_file.has_code(errcode::NOT_A_DIRECTORY), "{err_file}");

    // 3. Dangling Symlink am Ziel compatdata/622 -> TARGET_EXISTS (renameat2 RENAME_NOREPLACE)
    let dangle_name = "compatdata_622_1700000000125";
    let src_dangle = seed_trashed_compatdata(&canonical_ext, dangle_name, "d.dat", b"stay");
    symlink(
        root.join("missing-target"),
        canonical_ext.join("steamapps/compatdata/622"),
    )
    .unwrap();
    let err_dangle = restore_trash_entry_inner(
        &snapshot,
        canonical_ext.to_str().unwrap(),
        dangle_name,
        || Ok(false),
    )
    .unwrap_err();
    assert!(err_dangle.has_code(errcode::TARGET_EXISTS), "{err_dangle}");
    assert!(src_dangle.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_prueft_snapshot_und_live_libraryfolders() {
    let (root, lib, base_snapshot) = restore_fixture("restore-lib-scope");
    let ext_lib = root.join("ext-lib");
    std::fs::create_dir_all(&ext_lib).unwrap();
    let canonical_ext = std::fs::canonicalize(&ext_lib).unwrap();
    let entry_name = "compatdata_620_1700000000123";
    seed_trashed_compatdata(&canonical_ext, entry_name, "save.dat", b"ok");

    let snapshot = EnvironmentSnapshot::for_test(
        base_snapshot.steam_root.clone(),
        vec![base_snapshot.steam_root.clone(), canonical_ext.clone()],
        Vec::new(),
        base_snapshot.app_cache_dir.clone(),
        base_snapshot.app_config_dir.clone(),
    );

    let foreign = root.join("foreign-lib");
    std::fs::create_dir_all(foreign.join("steamapps/.protium-trash").join(entry_name)).unwrap();
    let err_outside =
        restore_trash_entry_inner(&snapshot, foreign.to_str().unwrap(), entry_name, || {
            Ok(false)
        })
        .unwrap_err();
    assert!(
        err_outside.has_code(errcode::BLOCKED_LOCATION),
        "{err_outside}"
    );

    // ext_lib aus libraryfolders.vdf weglassen (Snapshot kennt sie noch, Live-Config nicht mehr -> S-07)
    let updated_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        lib.display()
    );
    std::fs::write(lib.join("config/libraryfolders.vdf"), updated_vdf).unwrap();

    let err_unlisted = restore_trash_entry_inner(
        &snapshot,
        canonical_ext.to_str().unwrap(),
        entry_name,
        || Ok(false),
    )
    .unwrap_err();
    assert!(
        err_unlisted.has_code(errcode::LIBRARY_NOT_LISTED),
        "{err_unlisted}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_meldet_write_uncertain_bei_fsync_fehler_nach_rename() {
    for fail_on_call in [1usize, 2usize] {
        let (root, lib, snapshot) = restore_fixture(&format!("restore-fsync-{fail_on_call}"));
        let entry_name = "compatdata_620_1700000000123";
        std::fs::create_dir_all(lib.join("steamapps/compatdata")).unwrap();
        let src = seed_trashed_compatdata(&lib, entry_name, "save.dat", b"moved");

        let sync_calls = AtomicUsize::new(0);
        let err = restore_trash_entry_inner_with_hooks(
            &snapshot,
            lib.to_str().unwrap(),
            entry_name,
            || Ok(false),
            &mut || {},
            &mut |fd| {
                let n = sync_calls.fetch_add(1, Ordering::SeqCst) + 1;
                if n == fail_on_call {
                    Err(std::io::Error::other("simulated fsync EIO"))
                } else {
                    crate::commands::fd::sync_dir_fd(fd)
                }
            },
        )
        .unwrap_err();

        assert!(
            err.has_code(errcode::WRITE_UNCERTAIN),
            "fall {fail_on_call}: {err}"
        );
        assert!(!src.exists(), "move muss vor sync bereits passiert sein");
        assert!(lib.join("steamapps/compatdata/620/pfx/save.dat").exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn trash_restore_verhaelt_sich_bei_parallelem_rescan_ohne_target_changed() {
    // D-1: Snapshot-Klon statt with_authorized_library -> nach Beginn ersetzt ein Rescan
    // den EnvironmentState nicht mit falscher post-op TARGET_CHANGED-Ablehnung.
    let (root, lib, snapshot) = restore_fixture("restore-parallel-rescan");
    let entry_name = "compatdata_620_1700000000123";
    seed_trashed_compatdata(&lib, entry_name, "save.dat", b"ok");
    let state = EnvironmentState::for_test(snapshot.clone());
    let cloned_state = state.clone();
    let replaced = AtomicBool::new(false);

    let current = state.current().unwrap();
    let result = restore_trash_entry_inner_with_hooks(
        &current,
        lib.to_str().unwrap(),
        entry_name,
        || Ok(false),
        &mut || {
            cloned_state.replace_for_test(snapshot.clone());
            replaced.store(true, Ordering::SeqCst);
        },
        &mut crate::commands::fd::sync_dir_fd,
    )
    .expect("paralleler rescan vor move darf erfolgten restore nicht in target-changed kippen");

    assert!(replaced.load(Ordering::SeqCst));
    assert_eq!(result.app_id, 620);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn trash_restore_lehnt_trailing_slash_symlink_library_mit_symlink_rejected_ab() {
    let root = wsg_fixture("restore-trailing-slash-symlink");
    let steam = root.join("steam");
    let config_dir = steam.join("config");
    let steamapps = steam.join("steamapps");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&steamapps).unwrap();
    let canonical_steam = std::fs::canonicalize(&steam).unwrap();

    let ext_lib = canonical_steam.join("ext-lib");
    let entry_name = "compatdata_620_1700000000123";
    seed_trashed_compatdata(&ext_lib, entry_name, "save.dat", b"data");

    let link = canonical_steam.join("ext-link");
    symlink(&ext_lib, &link).unwrap();

    let lf_vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
        canonical_steam.display(),
        ext_lib.display()
    );
    std::fs::write(config_dir.join("libraryfolders.vdf"), lf_vdf).unwrap();

    let snapshot = EnvironmentSnapshot::for_test(
        canonical_steam.clone(),
        vec![canonical_steam.clone(), ext_lib],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    );

    let trailing_slash = format!("{}/", link.display());
    let err = restore_trash_entry_inner(&snapshot, &trailing_slash, entry_name, || Ok(false))
        .unwrap_err();
    assert!(
        err.has_code(errcode::SYMLINK_REJECTED),
        "trailing slash symlink library erwartet symlink-rejected, bekam {err}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pin_restore_trash_entry_laeuft_im_blocking_pool_und_ohne_with_authorized_library() {
    let source = production_source(include_str!("trash_restore.rs"));
    let start = source
        .find("pub async fn restore_trash_entry(")
        .expect("restore_trash_entry fehlt");
    let body = &source[start..];
    let spawn = body
        .find("spawn_blocking_io(")
        .expect("spawn_blocking_io fehlt");
    let awaited = body[spawn..].find(".await").expect(".await fehlt");
    assert!(awaited > 0);
    assert!(
        !source.contains("with_authorized_library"),
        "D-1: restore_trash_entry darf nicht with_authorized_library verwenden"
    );
}
