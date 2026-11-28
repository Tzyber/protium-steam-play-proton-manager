use super::*;
use crate::commands::scope::EnvironmentSnapshot;
use crate::commands::test_util::{fixture_dir, wire_unit_variant, WireSerializer, WireValue};
use serde::Serialize;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

struct Fixture {
    root: PathBuf,
    library: PathBuf,
    state: EnvironmentState,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = fixture_dir("prefix-meta", tag);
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

    fn write_meta(&self, app_id: u32, version: Option<&str>, config_info: Option<&str>) {
        let dir = self.app_dir(app_id);
        if let Some(content) = version {
            fs::write(dir.join("version"), content).unwrap();
        }
        if let Some(content) = config_info {
            fs::write(dir.join("config_info"), content).unwrap();
        }
    }

    fn request(&self, app_id: u32) -> PrefixVersionRequest {
        PrefixVersionRequest {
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
fn parse_config_info_extracts_ge_valve_pressure_vessel_files_and_dist() {
    let ge = "GE-Proton11-3\n/home/tester/.local/share/Steam/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n/home/tester/.local/share/Steam/compatibilitytools.d/GE-Proton11-3/files/lib/\n";
    assert_eq!(
        parse_config_info_tool_dir(ge),
        Ok(Some("GE-Proton11-3".to_string()))
    );

    let valve_dist = "11.0-100\n/home/tester/.local/share/Steam/steamapps/common/Proton - Experimental/dist/share/fonts/\n";
    assert_eq!(
        parse_config_info_tool_dir(valve_dist),
        Ok(Some("Proton - Experimental".to_string()))
    );

    let valve_files =
        "10.0-1\n/mnt/games/SteamLibrary/steamapps/common/Proton 10.0/files/share/fonts/\n";
    assert_eq!(
        parse_config_info_tool_dir(valve_files),
        Ok(Some("Proton 10.0".to_string()))
    );

    let pressure_vessel = "GE-Proton11-3\n/run/host/usr/share/steam/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n";
    assert_eq!(
        parse_config_info_tool_dir(pressure_vessel),
        Ok(Some("GE-Proton11-3".to_string()))
    );
}

#[test]
fn parse_config_info_rejects_conflicting_segments_and_traversal() {
    let conflicting = concat!(
        "GE-Proton11-3\n",
        "/home/u/.steam/root/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n",
        "/home/u/.steam/root/compatibilitytools.d/GE-Proton11-4/files/share/fonts/\n",
    );
    assert!(parse_config_info_tool_dir(conflicting).is_err());

    let cross_family = concat!(
        "11.0-100\n",
        "/home/u/.steam/root/steamapps/common/Proton - Experimental/files/share/fonts/\n",
        "/home/u/.steam/root/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n",
    );
    assert!(parse_config_info_tool_dir(cross_family).is_err());

    let dotdot = "/home/u/.steam/root/compatibilitytools.d/../files/share/fonts/\n";
    assert!(parse_config_info_tool_dir(dotdot).is_err());

    let nested_dotdot =
        "/home/u/.steam/root/compatibilitytools.d/GE-Proton11-3/files/../../etc/passwd\n";
    assert!(parse_config_info_tool_dir(nested_dotdot).is_err());

    let backslash = "/home/u/.steam/root/compatibilitytools.d/bad\\tool/files/bin\n";
    assert!(parse_config_info_tool_dir(backslash).is_err());

    let too_long = format!(
        "/home/u/.steam/root/compatibilitytools.d/{}/files/bin\n",
        "a".repeat(129)
    );
    assert!(parse_config_info_tool_dir(&too_long).is_err());
}

#[test]
fn parse_version_text_sanitizes_first_non_empty_line() {
    assert_eq!(
        parse_version_text("\n  GE-Proton11-3 \r\nsecond-line\n"),
        Some("GE-Proton11-3".to_string())
    );
    assert_eq!(parse_version_text("   \n\t\n"), None);
    assert_eq!(parse_version_text("/home/secretuser/GE-Proton11-3\n"), None);
    assert_eq!(parse_version_text("bad\\version\n"), None);
    assert_eq!(parse_version_text("has\u{0007}bell\n"), None);
    assert_eq!(parse_version_text(&"v".repeat(129)), None);
    assert_eq!(parse_version_text(&"v".repeat(128)), Some("v".repeat(128)));
}

#[test]
fn reads_valve_and_ge_fixtures_and_tool_switch() {
    let fixture = Fixture::new("fixtures");
    fixture.write_meta(
        620,
        Some("11.0-100\n"),
        Some(
            "11.0-100\n/home/anon/.local/share/Steam/steamapps/common/Proton - Experimental/dist/share/fonts/\n",
        ),
    );
    fixture.write_meta(
        440,
        Some("GE-Proton11-3\n"),
        Some(
            "GE-Proton11-3\n/run/host/usr/share/steam/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n",
        ),
    );
    fixture.write_meta(
        730,
        Some("GE-Proton11-7\n"),
        Some(
            "GE-Proton11-7\n/home/anon/.steam/root/compatibilitytools.d/GE-Proton11-7/files/share/fonts/\n",
        ),
    );

    let results = read_prefix_versions_with_state(
        &fixture.state,
        vec![
            fixture.request(620),
            fixture.request(440),
            fixture.request(730),
        ],
    )
    .unwrap();

    assert_eq!(
        results,
        vec![
            PrefixVersion {
                app_id: 620,
                library: fixture.library_str(),
                state: PrefixMetaState::Ok,
                version: Some("11.0-100".to_string()),
                tool_dir: Some("Proton - Experimental".to_string()),
            },
            PrefixVersion {
                app_id: 440,
                library: fixture.library_str(),
                state: PrefixMetaState::Ok,
                version: Some("GE-Proton11-3".to_string()),
                tool_dir: Some("GE-Proton11-3".to_string()),
            },
            PrefixVersion {
                app_id: 730,
                library: fixture.library_str(),
                state: PrefixMetaState::Ok,
                version: Some("GE-Proton11-7".to_string()),
                tool_dir: Some("GE-Proton11-7".to_string()),
            },
        ]
    );

    // Wechsel Valve <-> GE auf demselben Prefix aktualisiert das Ergebnis.
    fixture.write_meta(
        620,
        Some("GE-Proton11-3\n"),
        Some(
            "GE-Proton11-3\n/home/anon/.steam/root/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n",
        ),
    );
    let switched =
        read_prefix_versions_with_state(&fixture.state, vec![fixture.request(620)]).unwrap();
    assert_eq!(switched[0].state, PrefixMetaState::Ok);
    assert_eq!(switched[0].tool_dir.as_deref(), Some("GE-Proton11-3"));
}

#[test]
fn privacy_pin_never_leaks_secretuser_or_home_path_in_serialized_output() {
    let fixture = Fixture::new("privacy");
    fixture.write_meta(
        620,
        Some("GE-Proton11-3\n"),
        Some(
            "GE-Proton11-3\n/home/secretuser/.steam/root/compatibilitytools.d/GE-Proton11-3/files/bin/wine\n/home/secretuser/.steam/root/compatibilitytools.d/GE-Proton11-3/files/share/fonts/\n",
        ),
    );

    let results =
        read_prefix_versions_with_state(&fixture.state, vec![fixture.request(620)]).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].state, PrefixMetaState::Ok);
    assert_eq!(results[0].version.as_deref(), Some("GE-Proton11-3"));
    assert_eq!(results[0].tool_dir.as_deref(), Some("GE-Proton11-3"));

    let wire = results[0].serialize(WireSerializer).unwrap();
    let serialized = format!("{wire:?}");
    assert!(
        !serialized.contains("secretuser"),
        "username leaked in wire output: {serialized}"
    );
    assert!(
        !serialized.contains("/home/"),
        "raw home path leaked in wire output: {serialized}"
    );

    // Exakte JSON-Wire-Feldnamen pinnen (camelCase).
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
                    WireValue::String("ok".to_string())
                )]),
            ),
            (
                "version".to_string(),
                WireValue::String("GE-Proton11-3".to_string())
            ),
            (
                "toolDir".to_string(),
                WireValue::String("GE-Proton11-3".to_string())
            ),
        ])
    );
}

#[test]
fn symlinks_on_compatdata_app_or_meta_files_yield_unclear() {
    let fixture = Fixture::new("symlinks");
    let external = fixture.root.join("external");
    fs::create_dir_all(&external).unwrap();
    fs::write(external.join("version"), "GE-Proton11-3\n").unwrap();
    fs::write(
        external.join("config_info"),
        "GE-Proton11-3\n/home/u/.steam/root/compatibilitytools.d/GE-Proton11-3/files/bin\n",
    )
    .unwrap();

    // Symlink auf <appId>
    symlink(&external, fixture.library.join("steamapps/compatdata/100")).unwrap();

    // Symlink auf version
    let app_101 = fixture.app_dir(101);
    symlink(external.join("version"), app_101.join("version")).unwrap();
    fs::write(
        app_101.join("config_info"),
        "GE-Proton11-3\n/home/u/.steam/root/compatibilitytools.d/GE-Proton11-3/files/bin\n",
    )
    .unwrap();

    // Symlink auf config_info
    let app_102 = fixture.app_dir(102);
    fs::write(app_102.join("version"), "GE-Proton11-3\n").unwrap();
    symlink(external.join("config_info"), app_102.join("config_info")).unwrap();

    let results = read_prefix_versions_with_state(
        &fixture.state,
        vec![
            fixture.request(100),
            fixture.request(101),
            fixture.request(102),
        ],
    )
    .unwrap();

    for entry in results {
        assert_eq!(entry.state, PrefixMetaState::Unclear, "{entry:?}");
        assert_eq!(entry.version, None);
        assert_eq!(entry.tool_dir, None);
    }

    // Symlink auf compatdata selbst
    let sym_lib = fixture.root.join("sym_compat");
    fs::create_dir_all(sym_lib.join("steamapps")).unwrap();
    symlink(&external, sym_lib.join("steamapps/compatdata")).unwrap();
    let sym_state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        sym_lib.clone(),
        vec![sym_lib.clone()],
        vec![],
        fixture.root.join("cache2"),
        fixture.root.join("config2"),
    ));
    let sym_results = read_prefix_versions_with_state(
        &sym_state,
        vec![PrefixVersionRequest {
            app_id: 620,
            library: sym_lib.to_string_lossy().into_owned(),
        }],
    )
    .unwrap();
    assert_eq!(sym_results[0].state, PrefixMetaState::Unclear);
}

#[test]
fn missing_compatdata_app_or_both_files_yield_missing() {
    let fixture = Fixture::new("missing");
    // App-Ordner existiert, beide Dateien fehlen
    fixture.app_dir(200);

    let results = read_prefix_versions_with_state(
        &fixture.state,
        vec![fixture.request(200), fixture.request(201)],
    )
    .unwrap();
    for entry in &results {
        assert_eq!(entry.state, PrefixMetaState::Missing);
        assert_eq!(entry.version, None);
        assert_eq!(entry.tool_dir, None);
    }

    // Missing omits optional version/toolDir fields on wire
    let wire = results[0].serialize(WireSerializer).unwrap();
    assert_eq!(
        wire,
        WireValue::Object(vec![
            ("appId".to_string(), WireValue::Number(200)),
            (
                "library".to_string(),
                WireValue::String(fixture.library_str())
            ),
            (
                "state".to_string(),
                WireValue::Object(vec![(
                    "status".to_string(),
                    WireValue::String("missing".to_string())
                )]),
            ),
        ])
    );

    // Fehlendes compatdata-Verzeichnis
    let no_compat = fixture.root.join("no_compat");
    fs::create_dir_all(no_compat.join("steamapps")).unwrap();
    let no_compat_state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        no_compat.clone(),
        vec![no_compat.clone()],
        vec![],
        fixture.root.join("cache3"),
        fixture.root.join("config3"),
    ));
    let res = read_prefix_versions_with_state(
        &no_compat_state,
        vec![PrefixVersionRequest {
            app_id: 620,
            library: no_compat.to_string_lossy().into_owned(),
        }],
    )
    .unwrap();
    assert_eq!(res[0].state, PrefixMetaState::Missing);
}

#[test]
fn oversized_non_utf8_and_unreadable_files_yield_unreadable() {
    let fixture = Fixture::new("unreadable");
    // 4097 Bytes -> > 4 KiB
    fixture.write_meta(300, Some(&"a".repeat(4097)), None);

    // Ungueltiges UTF-8 in config_info
    let app_301 = fixture.app_dir(301);
    fs::write(app_301.join("version"), "GE-Proton11-3\n").unwrap();
    fs::write(app_301.join("config_info"), [0xffu8, 0xfe, 0xfd]).unwrap();

    // Nicht-regulaere Datei (Verzeichnis namens version)
    let app_302 = fixture.app_dir(302);
    fs::create_dir_all(app_302.join("version")).unwrap();

    // Unlesbare Datei (chmod 000)
    let app_303 = fixture.app_dir(303);
    let denied = app_303.join("version");
    fs::write(&denied, "GE-Proton11-3\n").unwrap();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();

    let results = read_prefix_versions_with_state(
        &fixture.state,
        vec![
            fixture.request(300),
            fixture.request(301),
            fixture.request(302),
            fixture.request(303),
        ],
    )
    .unwrap();

    // Rechte vor Drop wiederherstellen
    let _ = fs::set_permissions(&denied, fs::Permissions::from_mode(0o600));

    for entry in results {
        assert_eq!(entry.state, PrefixMetaState::Unreadable, "{entry:?}");
        assert_eq!(entry.version, None);
        assert_eq!(entry.tool_dir, None);
    }
}

#[test]
fn unauthorized_library_zero_app_id_and_conflicting_config_info_yield_unclear() {
    let fixture = Fixture::new("unclear-cases");
    fixture.write_meta(
        620,
        Some("GE-Proton11-3\n"),
        Some(
            "GE-Proton11-3\n/home/u/.steam/root/compatibilitytools.d/GE-Proton11-3/files/a\n/home/u/.steam/root/compatibilitytools.d/GE-Proton11-4/files/b\n",
        ),
    );
    let outside = fixture.root.join("outside");
    fs::create_dir_all(outside.join("steamapps/compatdata/620")).unwrap();
    fs::write(
        outside.join("steamapps/compatdata/620/version"),
        "GE-Proton11-3\n",
    )
    .unwrap();

    let results = read_prefix_versions_with_state(
        &fixture.state,
        vec![
            PrefixVersionRequest {
                app_id: 620,
                library: outside.to_string_lossy().into_owned(),
            },
            fixture.request(0),
            fixture.request(620),
        ],
    )
    .unwrap();

    assert_eq!(results.len(), 3);
    for entry in results {
        assert_eq!(entry.state, PrefixMetaState::Unclear, "{entry:?}");
        assert_eq!(entry.version, None);
        assert_eq!(entry.tool_dir, None);
    }
}

#[test]
fn batch_exceeding_cap_returns_size_limit_and_missing_snapshot_returns_unavailable() {
    let fixture = Fixture::new("caps");
    let too_many: Vec<PrefixVersionRequest> = (1..=(MAX_PREFIX_VERSION_ENTRIES as u32 + 1))
        .map(|id| fixture.request(id))
        .collect();
    let err = read_prefix_versions_with_state(&fixture.state, too_many).unwrap_err();
    assert!(err.has_code(errcode::SIZE_LIMIT), "{err}");

    let empty_state = EnvironmentState::default();
    let err =
        read_prefix_versions_with_state(&empty_state, vec![fixture.request(620)]).unwrap_err();
    assert!(err.has_code(errcode::UNAVAILABLE), "{err}");
}

#[test]
fn single_file_exact_4kib_boundary_empty_batch_and_state_wire_names() {
    let fixture = Fixture::new("edges");
    // Leerer Batch bei gueltigem Snapshot
    assert_eq!(
        read_prefix_versions_with_state(&fixture.state, vec![]).unwrap(),
        vec![]
    );

    // Nur version mit exakt 4096 Bytes (1. Zeile gueltig, Rest Leerzeichen) -> Ok
    let padded_4096 = format!(
        "GE-Proton11-3\n{}",
        " ".repeat(4096 - "GE-Proton11-3\n".len())
    );
    assert_eq!(padded_4096.len(), 4096);
    fixture.write_meta(401, Some(&padded_4096), None);

    // Nur config_info vorhanden -> Ok ohne version
    fixture.write_meta(
        402,
        None,
        Some("11.0-100\n/home/anon/.steam/root/steamapps/common/Proton 10.0/files/bin\n"),
    );

    // Beide Dateien leer/unparsebar -> Unclear
    fixture.write_meta(403, Some("   \n"), Some("no-tool-path-here\n"));

    let results = read_prefix_versions_with_state(
        &fixture.state,
        vec![
            fixture.request(401),
            fixture.request(402),
            fixture.request(403),
        ],
    )
    .unwrap();

    assert_eq!(results[0].state, PrefixMetaState::Ok);
    assert_eq!(results[0].version.as_deref(), Some("GE-Proton11-3"));
    assert_eq!(results[0].tool_dir, None);

    assert_eq!(results[1].state, PrefixMetaState::Ok);
    assert_eq!(results[1].version, None);
    assert_eq!(results[1].tool_dir.as_deref(), Some("Proton 10.0"));

    assert_eq!(results[2].state, PrefixMetaState::Unclear);
    assert_eq!(results[2].version, None);
    assert_eq!(results[2].tool_dir, None);

    for (variant, expected) in [
        (PrefixMetaState::Ok, "ok"),
        (PrefixMetaState::Missing, "missing"),
        (PrefixMetaState::Unreadable, "unreadable"),
        (PrefixMetaState::Unclear, "unclear"),
    ] {
        assert_eq!(
            wire_unit_variant(variant.serialize(WireSerializer).unwrap()).as_deref(),
            Some(expected)
        );
    }
}
