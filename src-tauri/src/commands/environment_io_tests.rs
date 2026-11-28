use super::*;
use crate::commands::scope::{EnvironmentSnapshot, EnvironmentState};
#[cfg(target_os = "linux")]
use crate::commands::vdf_patch::tests::BEIDE_LAYOUTS;
use std::os::unix::fs as unixfs;

#[test]
fn environment_exists_not_found_is_false_only_inside_snapshot() {
    let root = std::env::temp_dir().join(format!("protium-env-exists-{}", std::process::id()));
    let library = root.join("library");
    std::fs::create_dir_all(&library).unwrap();
    let snapshot = EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    );
    let state = EnvironmentState::for_test(snapshot);
    assert!(!state
        .exists_for_test(&library.join("steamapps/missing.jpg"))
        .unwrap());
    assert!(state
        .exists_for_test(&root.join("Documents/missing.jpg"))
        .is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn environment_binary_read_requires_current_snapshot_root() {
    let root = std::env::temp_dir().join(format!("protium-env-read-{}", std::process::id()));
    let library = root.join("library");
    std::fs::create_dir_all(library.join("steamapps")).unwrap();
    let cover = library.join("steamapps/appmanifest_1.acf");
    std::fs::write(&cover, [1u8, 2, 3]).unwrap();
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    assert_eq!(
        read_environment_file(&state, cover.to_str().unwrap(), "test").unwrap(),
        [1, 2, 3]
    );
    assert!(read_environment_file(&state, "/tmp/protium-not-authorized.jpg", "test").is_err());

    let _ = std::fs::remove_dir_all(root);
}

// S-03: inhalte nur aus den dateien, die das frontend liest; config.vdf ohne
// login-tokens.
#[test]
fn environment_read_liefert_nur_freigegebene_inhalte() {
    let root = std::env::temp_dir().join(format!("protium-env-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let steam = root.join("steam");
    for dir in [
        "config/htmlcache",
        "logs",
        "userdata/7/config",
        "steamapps/common/g",
    ] {
        std::fs::create_dir_all(steam.join(dir)).unwrap();
    }
    std::fs::write(
        steam.join("config/config.vdf"),
        "\"InstallConfigStore\"\n{\n\"Software\"\n{\n\"Valve\"\n{\n\"Steam\"\n{\n\"ConnectCache\"\n{\n\"k\"\t\"geheim\"\n}\n\"CompatToolMapping\"\n{\n\"620\"\n{\n\"name\"\t\"GE-Proton9-1\"\n}\n}\n}\n}\n}\n}\n",
    )
    .unwrap();
    std::fs::write(
        steam.join("config/loginusers.vdf"),
        "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\"geheimer_login\"\n\t\t\"MostRecent\"\t\"1\"\n\t}\n}\n",
    )
    .unwrap();
    for file in [
        "userdata/7/config/localconfig.vdf",
        "config/htmlcache/Cookies",
        "config/local.vdf",
        "ssfn123",
        "logs/connection_log.txt",
        "userdata/7/config/other.vdf",
        "steamapps/common/g/game.cfg",
    ] {
        std::fs::write(steam.join(file), "x").unwrap();
    }
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        steam.clone(),
        vec![steam.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("app-config"),
    ));
    let read = |rel: &str| read_environment_file(&state, steam.join(rel).to_str().unwrap(), "test");

    let config = String::from_utf8(read("config/config.vdf").unwrap()).unwrap();
    assert!(!config.contains("geheim"), "{config}");
    assert!(config.contains("GE-Proton9-1"), "{config}");
    let loginusers = String::from_utf8(read("config/loginusers.vdf").unwrap()).unwrap();
    assert!(!loginusers.contains("AccountName"), "{loginusers}");
    assert!(!loginusers.contains("geheimer_login"), "{loginusers}");
    assert!(loginusers.contains("MostRecent"), "{loginusers}");
    assert_eq!(read("userdata/7/config/localconfig.vdf").unwrap(), b"x");
    for rel in [
        "config/htmlcache/Cookies",
        "config/local.vdf",
        "ssfn123",
        "logs/connection_log.txt",
        "userdata/7/config/other.vdf",
        "steamapps/common/g/game.cfg",
    ] {
        let error = read(rel).unwrap_err();
        assert!(error.has_code(errcode::BLOCKED_LOCATION), "{rel}: {error}");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn environment_read_file_erkennt_parent_tausch_vor_open() {
    let root = std::env::temp_dir().join(format!("protium-env-file-swap-{}", std::process::id()));
    let library = root.join("library");
    let old = library.with_extension("old");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&old);
    std::fs::create_dir_all(library.join("steamapps")).unwrap();
    let cover = library.join("steamapps/appmanifest_1.acf");
    std::fs::write(&cover, [1u8, 2, 3]).unwrap();
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    // parent wird zwischen stat und open ersetzt: die bindung bricht ab,
    // die datei wird nie über den fremden baum gelesen.
    let mut hook = || {
        std::fs::rename(&library, &old).unwrap();
        std::fs::create_dir_all(library.join("steamapps")).unwrap();
        std::fs::write(library.join("steamapps/appmanifest_1.acf"), [9u8, 9]).unwrap();
    };
    let result = read_environment_file_with_hook(
        &state,
        cover.to_str().unwrap(),
        "test",
        &mut hook,
        &mut |_| {},
    );
    assert!(result.is_err(), "parent-tausch muss abbrechen: {result:?}");
    assert!(result.unwrap_err().detail.contains("changed while opening"));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&old);
}

#[test]
fn environment_read_file_begrenzt_wachstum_des_geoeffneten_deskriptors() {
    let root = std::env::temp_dir().join(format!("protium-env-file-growth-{}", std::process::id()));
    let library = root.join("library");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(library.join("steamapps")).unwrap();
    let cover = library.join("steamapps/appmanifest_1.acf");
    std::fs::write(&cover, [1u8, 2, 3]).unwrap();
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    // datei wächst NACH dem open über das limit (über ein separates
    // write-handle auf demselben inode, das read-only-fd kann nicht
    // wachsen): das limit gilt für den geöffneten deskriptor, der
    // cap+1-read bricht ab.
    let write_handle = std::fs::OpenOptions::new()
        .write(true)
        .open(&cover)
        .unwrap();
    let mut hook = move |_file: &mut std::fs::File| {
        write_handle
            .set_len(super::MAX_ENVIRONMENT_READ_BYTES + 2)
            .unwrap();
    };
    let result = read_environment_file_with_hook(
        &state,
        cover.to_str().unwrap(),
        "test",
        &mut || {},
        &mut hook,
    );
    assert!(result.unwrap_err().has_code(errcode::SIZE_LIMIT));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn environment_read_dir_listet_typ_und_symlink_ueber_gebundenen_deskriptor() {
    let root = std::env::temp_dir().join(format!("protium-env-dir-list-{}", std::process::id()));
    let library = root.join("library");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(library.join("a.bin"), [1u8]).unwrap();
    std::fs::create_dir_all(library.join("sub")).unwrap();
    unixfs::symlink(library.join("a.bin"), library.join("link")).unwrap();
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    let entries =
        read_environment_dir_with_hook(&state, library.to_str().unwrap(), "test", &mut || {})
            .unwrap();
    let mut names: Vec<_> = entries.iter().map(|entry| entry.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["a.bin", "link", "sub"]);
    let file = entries.iter().find(|entry| entry.name == "a.bin").unwrap();
    assert!(!file.is_directory && !file.is_symlink);
    let dir = entries.iter().find(|entry| entry.name == "sub").unwrap();
    assert!(dir.is_directory);
    let link = entries.iter().find(|entry| entry.name == "link").unwrap();
    assert!(link.is_symlink);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn environment_read_dir_begrenzt_eintraege_auf_descriptor() {
    let root = std::env::temp_dir().join(format!("protium-env-dir-limit-{}", std::process::id()));
    let library = root.join("library");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&library).unwrap();
    for index in 0..=super::MAX_ENVIRONMENT_DIR_ENTRIES {
        std::fs::write(library.join(format!("f{index}")), []).unwrap();
    }
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    let result =
        read_environment_dir_with_hook(&state, library.to_str().unwrap(), "test", &mut || {});
    assert!(result.unwrap_err().has_code(errcode::SIZE_LIMIT));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn environment_read_dir_erkennt_verzeichnis_tausch_vor_open() {
    let root = std::env::temp_dir().join(format!("protium-env-dir-swap-{}", std::process::id()));
    let library = root.join("library");
    let old = library.with_extension("old");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&old);
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(library.join("a.bin"), [1u8]).unwrap();
    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library.clone()],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    let mut hook = || {
        std::fs::rename(&library, &old).unwrap();
        std::fs::create_dir_all(&library).unwrap();
        std::fs::write(library.join("b.bin"), [2u8]).unwrap();
    };
    let result =
        read_environment_dir_with_hook(&state, library.to_str().unwrap(), "test", &mut hook);
    assert!(
        result.is_err(),
        "verzeichnis-tausch muss abbrechen: {result:?}"
    );
    assert!(result.unwrap_err().detail.contains("changed while opening"));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&old);
}

// B1-Beleg: cover-bytes als serde-json-zahlen-array sind ein Wire-Engpass.
// 100 KB cover → ~330 KB json (3,3×) plus parse-kosten im webview; deshalb
// liefert environment_read_binary eine binäre ipc-response.
#[test]
fn binary_wire_form_als_json_array_ist_mehr_als_doppelt_so_gross() {
    let bytes: Vec<u8> = (0..100_000u32).map(|index| (index % 256) as u8).collect();
    let mut json_len = 0usize;
    for (index, byte) in bytes.iter().enumerate() {
        json_len += byte.to_string().len() + 1; // zahl + trenner
        if index + 1 == bytes.len() {
            json_len -= 1; // kein trenner nach dem letzten element
        }
    }
    assert!(
        json_len as u64 >= bytes.len() as u64 * 2,
        "json-array-wire ({json_len}) muss deutlich über den rohbytes (100000) liegen"
    );
}

// F5.4: der reduzierte config.vdf-inhalt trägt beide Mapping-layouts und
// nichts sonst. Der vertragstest für den TS-parser liegt in
// tests/core/compatTools.test.ts. Den eingabetext (`BEIDE_LAYOUTS`) teilt
// dieses modul mit `vdf_patch::tests`; er stand vorher wortgleich in beiden
// testdateien (Befund 12).
#[cfg(target_os = "linux")]
#[test]
fn reduce_compat_config_enthaelt_beide_layouts_und_keine_fremden_bloecke() {
    let reduced = reduce_compat_config(BEIDE_LAYOUTS).unwrap();

    // kein fremder teilbaum (login-tokens u. ä.) im reduzierten inhalt
    assert!(!reduced.contains("ConnectCache"), "{reduced}");
    assert!(!reduced.contains("geheim"), "{reduced}");

    // beide layouts sind enthalten, in fester reihenfolge
    assert_eq!(
        reduced.matches("\"CompatToolMapping\"").count(),
        2,
        "{reduced}"
    );
    let klassisch = reduced.find("\"InstallConfigStore\"").expect("layout 1");
    let flach = reduced.find("\"Software\"\n{").expect("layout 2");
    assert!(klassisch < flach, "reihenfolge: {reduced}");

    // der reduzierte inhalt ist über beide root-knoten lesbar
    assert_eq!(
        crate::commands::vdf_patch::get_vdf_value(
            &reduced,
            &[
                "InstallConfigStore",
                "Software",
                "Valve",
                "Steam",
                "CompatToolMapping",
                "620",
                "name",
            ],
        )
        .unwrap(),
        Some("GE-Proton9-1".to_string())
    );
    assert_eq!(
        crate::commands::vdf_patch::get_vdf_value(
            &reduced,
            &[
                "Software",
                "Valve",
                "Steam",
                "CompatToolMapping",
                "730",
                "name"
            ],
        )
        .unwrap(),
        Some("proton_experimental".to_string())
    );
}

// Cross-parser-vertrag für beide layouts: die fixture ist der byte-genaue
// output von `reduce_compat_config`, nicht handgeformt. Dieselbe datei liest
// tests/core/compatTools.test.ts über `parseCompatToolMapping` zurück.
#[cfg(target_os = "linux")]
#[test]
fn reduce_compat_config_beide_layouts_ist_byte_gleich_der_fixture() {
    let expected = include_str!("../../../tests/fixtures/cross-parser-mapping-both-layouts.vdf");
    assert_eq!(reduce_compat_config(BEIDE_LAYOUTS).unwrap(), expected);
}

// Gegenprobe: liegt nur das klassische layout vor, bleibt das flache als
// leeres gerüst der vorfahren-kette `Software`/`Valve`/`Steam` als zweiter
// root-knoten stehen. Der klassische teil ist byte-gleich der S-03-fixture
// (cross-parser-config-input.vdf trägt nur das klassische layout), sodass die
// erwartung nicht frei erfunden ist.
#[cfg(target_os = "linux")]
#[test]
fn reduce_compat_config_klassisch_ohne_flach_haelt_leeres_geruest() {
    let klassisch_only = include_str!("../../../tests/fixtures/cross-parser-config-input.vdf");
    let expected = format!(
        "{}\n\"Software\"\n{{\n\"Valve\"\n{{\n\"Steam\"\n{{\n\n}}\n}}\n}}",
        include_str!("../../../tests/fixtures/cross-parser-mapping-expected.vdf")
    );
    let reduced = reduce_compat_config(klassisch_only).unwrap();
    assert_eq!(reduced, expected);

    // das flache mapping fehlt, das gerüst ist trotzdem adressierbar
    assert_eq!(
        reduced.matches("\"CompatToolMapping\"").count(),
        1,
        "{reduced}"
    );
    assert_eq!(
        crate::commands::vdf_patch::get_vdf_value(
            &reduced,
            &["Software", "Valve", "Steam", "CompatToolMapping"],
        )
        .unwrap(),
        None
    );
}
