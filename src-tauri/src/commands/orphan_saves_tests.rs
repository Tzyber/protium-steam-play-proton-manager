use super::*;
use crate::commands::scope::EnvironmentSnapshot;
use crate::commands::test_util::{fixture_dir, wire_unit_variant, WireSerializer, WireValue};
use serde::Serialize;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

struct Fixture {
    root: PathBuf,
    library: PathBuf,
    state: EnvironmentState,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = fixture_dir("orphan-saves", tag);
        let library = root.join("library");
        fs::create_dir_all(library.join("steamapps/compatdata")).unwrap();
        let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
            library.clone(),
            vec![library.clone()],
            vec![],
            root.join("cache"),
            root.join("config"),
        ));
        Self {
            root,
            library,
            state,
        }
    }

    fn library_str(&self) -> String {
        self.library.to_string_lossy().into_owned()
    }

    fn app_dir(&self, app_id: u32) -> PathBuf {
        let dir = self.library.join(format!("steamapps/compatdata/{app_id}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn steamuser_dir(&self, app_id: u32) -> PathBuf {
        let dir = self.app_dir(app_id).join("pfx/drive_c/users/steamuser");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file_with_mtime(path: &Path, content: &[u8], unix_secs: u64) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let file = fs::File::create(path).unwrap();
        fs::write(path, content).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(unix_secs))
            .unwrap();
    }

    fn request(&self, app_id: u32) -> OrphanSaveRequest {
        OrphanSaveRequest {
            app_id,
            library: self.library_str(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn counts_files_across_all_save_subtrees_and_tracks_latest_mtime() {
    let fixture = Fixture::new("found-all-five");
    let user = fixture.steamuser_dir(620);
    Fixture::write_file_with_mtime(&user.join("Documents/GameA/slot1.sav"), b"a", 1_700_000_100);
    Fixture::write_file_with_mtime(
        &user.join("AppData/Roaming/GameA/profile.dat"),
        b"b",
        1_700_000_500,
    );
    Fixture::write_file_with_mtime(
        &user.join("AppData/Local/GameA/save.bin"),
        b"c",
        1_700_000_300,
    );
    Fixture::write_file_with_mtime(
        &user.join("AppData/LocalLow/GameA/player.log"),
        b"e",
        1_700_000_700,
    );
    Fixture::write_file_with_mtime(
        &user.join("Saved Games/GameA/auto.sav"),
        b"d",
        1_700_000_900,
    );
    // Datei ausserhalb der Standardordner darf nicht mitgezaehlt werden.
    Fixture::write_file_with_mtime(&user.join("Desktop/ignored.txt"), b"x", 1_800_000_000);

    let results =
        inspect_orphan_saves_with_state(&fixture.state, vec![fixture.request(620)]).unwrap();
    assert_eq!(
        results,
        vec![OrphanSaveHint {
            app_id: 620,
            library: fixture.library_str(),
            state: OrphanSaveState::Found,
            file_count: 5,
            latest_modified_secs: Some(1_700_000_900),
        }]
    );

    // Exakte JSON-Wire-Feldnamen pinnen (camelCase).
    let wire = results[0].serialize(WireSerializer).unwrap();
    assert_eq!(
        wire,
        WireValue::Object(vec![
            ("appId".to_string(), WireValue::Number(620)),
            (
                "library".to_string(),
                WireValue::String(fixture.library_str())
            ),
            (
                "state".to_string(),
                WireValue::Object(vec![(
                    "status".to_string(),
                    WireValue::String("found".to_string())
                )]),
            ),
            ("fileCount".to_string(), WireValue::Number(5)),
            (
                "latestModifiedSecs".to_string(),
                WireValue::Number(1_700_000_900)
            ),
        ])
    );
}

#[test]
fn empty_when_pfx_or_save_dirs_missing_or_contain_no_files() {
    let fixture = Fixture::new("empty");
    // 100: compatdata/100 existiert, pfx fehlt
    fixture.app_dir(100);
    // 101: steamuser existiert, alle 5 Save-Ordner fehlen
    fixture.steamuser_dir(101);
    // 102: Save-Ordner existieren, enthalten nur leere Unterordner
    let user_102 = fixture.steamuser_dir(102);
    fs::create_dir_all(user_102.join("Documents/empty_sub")).unwrap();
    fs::create_dir_all(user_102.join("AppData/Roaming")).unwrap();
    fs::create_dir_all(user_102.join("AppData/Local")).unwrap();
    fs::create_dir_all(user_102.join("Saved Games")).unwrap();

    let results = inspect_orphan_saves_with_state(
        &fixture.state,
        vec![
            fixture.request(100),
            fixture.request(101),
            fixture.request(102),
        ],
    )
    .unwrap();

    for entry in &results {
        assert_eq!(entry.state, OrphanSaveState::Empty, "{entry:?}");
        assert_eq!(entry.file_count, 0);
        assert_eq!(entry.latest_modified_secs, None);
    }

    // Optionales Feld latestModifiedSecs wird bei None weggelassen.
    let wire = results[0].serialize(WireSerializer).unwrap();
    assert_eq!(
        wire,
        WireValue::Object(vec![
            ("appId".to_string(), WireValue::Number(100)),
            (
                "library".to_string(),
                WireValue::String(fixture.library_str())
            ),
            (
                "state".to_string(),
                WireValue::Object(vec![(
                    "status".to_string(),
                    WireValue::String("empty".to_string())
                )]),
            ),
            ("fileCount".to_string(), WireValue::Number(0)),
        ])
    );
}

#[test]
fn symlinks_anywhere_in_chain_or_walk_yield_unknown_never_empty() {
    let fixture = Fixture::new("symlinks");
    let external = fixture.root.join("external");
    fs::create_dir_all(&external).unwrap();
    let external_file = external.join("ext.sav");
    fs::write(&external_file, b"secret").unwrap();

    // 200: Symlink auf pfx
    let app_200 = fixture.app_dir(200);
    symlink(&external, app_200.join("pfx")).unwrap();

    // 201: Symlink auf steamuser
    let users_201 = fixture.app_dir(201).join("pfx/drive_c/users");
    fs::create_dir_all(&users_201).unwrap();
    symlink(&external, users_201.join("steamuser")).unwrap();

    // 202: Symlink auf Documents
    let user_202 = fixture.steamuser_dir(202);
    symlink(&external, user_202.join("Documents")).unwrap();

    // 203: Symlink auf Datei innerhalb von Documents (auch neben einer echten Datei!)
    let user_203 = fixture.steamuser_dir(203);
    fs::create_dir_all(user_203.join("Documents")).unwrap();
    fs::write(user_203.join("Documents/real.sav"), b"ok").unwrap();
    symlink(&external_file, user_203.join("Documents/link.sav")).unwrap();

    let results = inspect_orphan_saves_with_state(
        &fixture.state,
        vec![
            fixture.request(200),
            fixture.request(201),
            fixture.request(202),
            fixture.request(203),
        ],
    )
    .unwrap();

    for entry in results {
        assert_eq!(entry.state, OrphanSaveState::Unknown, "{entry:?}");
        assert_eq!(entry.file_count, 0);
        assert_eq!(entry.latest_modified_secs, None);
    }
}

#[test]
fn exceeding_entry_cap_or_depth_cap_yields_unknown_never_empty() {
    let fixture = Fixture::new("caps");

    // Eintrags-Cap: 4 Dateien, Limit = 3 -> Unknown
    let user_300 = fixture.steamuser_dir(300);
    for i in 0..4 {
        fs::create_dir_all(user_300.join("Documents")).unwrap();
        fs::write(user_300.join(format!("Documents/f{i}.sav")), b"x").unwrap();
    }
    let res_cap =
        inspect_orphan_saves_with_limits(&fixture.state, vec![fixture.request(300)], 3, 8).unwrap();
    assert_eq!(res_cap[0].state, OrphanSaveState::Unknown);
    assert_eq!(res_cap[0].file_count, 0);
    assert_eq!(res_cap[0].latest_modified_secs, None);

    // Tiefe == 8 erlaubt, Tiefe == 9 (> 8) -> Unknown
    let user_301 = fixture.steamuser_dir(301);
    let mut deep_ok = user_301.join("Documents");
    for level in 1..=8 {
        deep_ok = deep_ok.join(format!("d{level}"));
    }
    fs::create_dir_all(&deep_ok).unwrap();
    fs::write(deep_ok.join("ok.sav"), b"x").unwrap();

    let user_302 = fixture.steamuser_dir(302);
    let mut deep_too_far = user_302.join("Documents");
    for level in 1..=9 {
        deep_too_far = deep_too_far.join(format!("d{level}"));
    }
    fs::create_dir_all(&deep_too_far).unwrap();

    let res_depth = inspect_orphan_saves_with_state(
        &fixture.state,
        vec![fixture.request(301), fixture.request(302)],
    )
    .unwrap();
    assert_eq!(res_depth[0].state, OrphanSaveState::Found);
    assert_eq!(res_depth[0].file_count, 1);
    assert_eq!(res_depth[1].state, OrphanSaveState::Unknown);
    assert_eq!(res_depth[1].file_count, 0);
    assert_eq!(res_depth[1].latest_modified_secs, None);
}

#[test]
fn unreadable_subdir_yields_unknown_never_empty() {
    let fixture = Fixture::new("chmod000");
    let user = fixture.steamuser_dir(400);
    let locked = user.join("Documents/locked");
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("hidden.sav"), b"x").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let results =
        inspect_orphan_saves_with_state(&fixture.state, vec![fixture.request(400)]).unwrap();
    let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o700));

    assert_eq!(results[0].state, OrphanSaveState::Unknown);
    assert_eq!(results[0].file_count, 0);
    assert_eq!(results[0].latest_modified_secs, None);
}

#[test]
fn unauthorized_library_zero_app_id_and_batch_cap_enforced() {
    let fixture = Fixture::new("auth-and-batch");
    let outside = fixture.root.join("outside");
    let outside_user =
        outside.join("steamapps/compatdata/620/pfx/drive_c/users/steamuser/Documents");
    fs::create_dir_all(&outside_user).unwrap();
    fs::write(outside_user.join("save.sav"), b"x").unwrap();

    let results = inspect_orphan_saves_with_state(
        &fixture.state,
        vec![
            OrphanSaveRequest {
                app_id: 620,
                library: outside.to_string_lossy().into_owned(),
            },
            fixture.request(0),
        ],
    )
    .unwrap();
    for entry in results {
        assert_eq!(entry.state, OrphanSaveState::Unknown);
        assert_eq!(entry.file_count, 0);
        assert_eq!(entry.latest_modified_secs, None);
    }

    let too_many: Vec<OrphanSaveRequest> = (1..=(MAX_ORPHAN_SAVE_BATCH as u32 + 1))
        .map(|id| fixture.request(id))
        .collect();
    let err = inspect_orphan_saves_with_state(&fixture.state, too_many).unwrap_err();
    assert!(err.has_code(errcode::SIZE_LIMIT), "{err}");

    let empty_state = EnvironmentState::default();
    let err =
        inspect_orphan_saves_with_state(&empty_state, vec![fixture.request(620)]).unwrap_err();
    assert!(err.has_code(errcode::UNAVAILABLE), "{err}");
}

#[test]
fn privacy_pin_never_leaks_save_filename_in_serialized_output() {
    let fixture = Fixture::new("privacy");
    let user = fixture.steamuser_dir(500);
    Fixture::write_file_with_mtime(
        &user.join("Documents/secret_save_file_xyz.sav"),
        b"super secret save payload",
        1_700_001_234,
    );

    let results =
        inspect_orphan_saves_with_state(&fixture.state, vec![fixture.request(500)]).unwrap();
    assert_eq!(results[0].state, OrphanSaveState::Found);
    assert_eq!(results[0].file_count, 1);

    let wire = results[0].serialize(WireSerializer).unwrap();
    let serialized = format!("{wire:?}");
    assert!(
        !serialized.contains("secret_save_file_xyz.sav"),
        "filename leaked in wire output: {serialized}"
    );
    assert!(
        !serialized.contains("Documents"),
        "subtree name leaked in wire output: {serialized}"
    );
}

#[test]
fn missing_app_non_dir_pfx_appdata_symlink_empty_batch_and_wire_variants() {
    let fixture = Fixture::new("extra-edges");
    assert_eq!(
        inspect_orphan_saves_with_state(&fixture.state, vec![]).unwrap(),
        vec![]
    );

    // 600: <appId> existiert nicht -> Unknown (nie Empty)
    // 601: pfx ist regulaere Datei -> Unknown
    let app_601 = fixture.app_dir(601);
    fs::write(app_601.join("pfx"), b"not a dir").unwrap();

    // 602: AppData ist Symlink -> Unknown
    let user_602 = fixture.steamuser_dir(602);
    let external = fixture.root.join("ext_appdata");
    fs::create_dir_all(&external).unwrap();
    symlink(&external, user_602.join("AppData")).unwrap();

    let results = inspect_orphan_saves_with_state(
        &fixture.state,
        vec![
            fixture.request(600),
            fixture.request(601),
            fixture.request(602),
        ],
    )
    .unwrap();
    for entry in results {
        assert_eq!(entry.state, OrphanSaveState::Unknown, "{entry:?}");
        assert_eq!(entry.file_count, 0);
        assert_eq!(entry.latest_modified_secs, None);
    }

    for (variant, expected) in [
        (OrphanSaveState::Found, "found"),
        (OrphanSaveState::Empty, "empty"),
        (OrphanSaveState::Unknown, "unknown"),
    ] {
        assert_eq!(
            wire_unit_variant(variant.serialize(WireSerializer).unwrap()).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn locallow_files_count_as_possible_saves() {
    let fixture = Fixture::new("locallow-saves");
    let locallow_dir = fixture.steamuser_dir(700).join("AppData/LocalLow/Co/Game");
    Fixture::write_file_with_mtime(&locallow_dir.join("save.dat"), b"save-bytes", 1_750_000_000);

    let results =
        inspect_orphan_saves_with_state(&fixture.state, vec![fixture.request(700)]).unwrap();
    assert_eq!(results.len(), 1);
    assert_ne!(results[0].state, OrphanSaveState::Empty, "{results:?}");
    assert_eq!(results[0].state, OrphanSaveState::Found);
    assert_eq!(results[0].file_count, 1);
}
