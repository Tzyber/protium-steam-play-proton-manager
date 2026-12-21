use super::*;
use crate::commands::test_util::{
    production_source, wire_unit_variant, wsg_fixture, WireSerializer, WireValue,
};
use crate::commands::write_gate::MAX_CONFIG_VDF_BYTES;
use serde::ser::Serialize;

#[test]
fn test_parse_backup_file_name() {
    assert_eq!(
        parse_backup_file_name("localconfig-12345-1700000000.vdf"),
        Some((
            ConfigBackupKind::Localconfig,
            "12345".to_string(),
            1700000000
        ))
    );
    assert_eq!(
        parse_backup_file_name("config-570-1700000001.vdf"),
        Some((ConfigBackupKind::Config, "570".to_string(), 1700000001))
    );
    assert_eq!(parse_backup_file_name("invalid-name.vdf"), None);
    assert_eq!(parse_backup_file_name("localconfig-abc-17000.vdf"), None);
    assert_eq!(parse_backup_file_name("other-123-17000.vdf"), None);
    assert_eq!(
        parse_backup_file_name("localconfig-123-notanumber.vdf"),
        None
    );
    assert_eq!(parse_backup_file_name("localconfig-123-17000.txt"), None);
}

/// FR-3: der wire-name des backup-typs bleibt der bisherige string; er kommt
/// aus dem serde-Rename, nicht aus einem `as_str`.
#[test]
fn config_backup_kind_traegt_die_bisherigen_wire_namen() {
    for (kind, wire) in [
        (ConfigBackupKind::Localconfig, "localconfig"),
        (ConfigBackupKind::Config, "config"),
    ] {
        let entry = ConfigBackupEntry {
            file_name: format!("{wire}-123-1700000000.vdf"),
            kind,
            target_id: "123".to_string(),
            timestamp_ms: 1700000000,
            size_bytes: 11,
        };
        let value = match entry.serialize(WireSerializer).unwrap() {
            WireValue::Object(fields) => fields
                .into_iter()
                .find(|(field, _)| field == "kind")
                .map(|(_, value)| value),
            other => panic!("keine struktur: {other:?}"),
        }
        .expect("kind muss serialisiert werden");
        assert_eq!(
            wire_unit_variant(value),
            Some(wire.to_string()),
            "kind fuer {kind:?}"
        );
    }
}

#[test]
fn test_list_config_backups_in_dir() {
    let root = wsg_fixture("test_backups_listing");
    let backup_dir = root.join("backups");
    std::fs::create_dir_all(&backup_dir).unwrap();

    let file1 = backup_dir.join("localconfig-100-1000.vdf");
    let file2 = backup_dir.join("config-200-2000.vdf");
    let invalid = backup_dir.join("ignored.txt");

    std::fs::write(&file1, b"localconfig data").unwrap();
    std::fs::write(&file2, b"config data").unwrap();
    std::fs::write(&invalid, b"random data").unwrap();

    let list = list_config_backups_in_dir(&backup_dir).unwrap();
    assert_eq!(list.len(), 2);
    // Sortiert nach timestamp absteigend (2000 vor 1000)
    assert_eq!(list[0].file_name, "config-200-2000.vdf");
    assert_eq!(list[0].kind, ConfigBackupKind::Config);
    assert_eq!(list[0].target_id, "200");
    assert_eq!(list[0].timestamp_ms, 2000);
    assert_eq!(list[0].size_bytes, 11);

    assert_eq!(list[1].file_name, "localconfig-100-1000.vdf");
    assert_eq!(list[1].kind, ConfigBackupKind::Localconfig);
    assert_eq!(list[1].target_id, "100");
    assert_eq!(list[1].timestamp_ms, 1000);
    assert_eq!(list[1].size_bytes, 16);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn list_config_backups_meldet_fehlenden_ordner_als_leer() {
    let root = wsg_fixture("test_backups_missing");
    let list = list_config_backups_in_dir(&root.join("backups")).unwrap();
    assert!(list.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// Ein defekter Eintrag (Verzeichnis, baumelnder Symlink) darf die Liste nicht
/// als Ganzes verhindern (INV-2).
#[test]
fn list_config_backups_ueberspringt_defekte_eintraege() {
    let root = wsg_fixture("test_backups_defekt");
    let backup_dir = root.join("backups");
    std::fs::create_dir_all(backup_dir.join("localconfig-9-9.vdf")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        backup_dir.join("fehlt.vdf"),
        backup_dir.join("config-7-7.vdf"),
    )
    .unwrap();
    std::fs::write(backup_dir.join("config-200-2000.vdf"), b"x").unwrap();

    let list = list_config_backups_in_dir(&backup_dir).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].file_name, "config-200-2000.vdf");
    let _ = std::fs::remove_dir_all(&root);
}

/// 6.11: ein symlink auf eine fremde datei mit backup-namen darf nicht als
/// backup erscheinen. Die prämisse ist nicht, dass `entry.metadata()` dem
/// verweis folgt: auf Unix ist es selbst lstat-basiert. Der pin hält trotzdem
/// den expliziten no-follow-vertrag, weil die größe aus einem ausdrücklichen
/// `symlink_metadata` kommen muss und nicht aus der zufällig gleichen semantik
/// einer fremden methode.
#[cfg(unix)]
#[test]
fn list_config_backups_ueberspringt_symlink_auf_fremde_datei() {
    let root = wsg_fixture("test_backups_symlink_datei");
    let backup_dir = root.join("backups");
    std::fs::create_dir_all(&backup_dir).unwrap();
    let foreign = root.join("fremd.vdf");
    std::fs::write(&foreign, b"fremder inhalt").unwrap();
    std::os::unix::fs::symlink(&foreign, backup_dir.join("config-9-999.vdf")).unwrap();
    std::fs::write(backup_dir.join("config-200-2000.vdf"), b"x").unwrap();

    let list = list_config_backups_in_dir(&backup_dir).unwrap();
    assert_eq!(
        list.len(),
        1,
        "symlink darf nicht als backup gelten: {list:?}"
    );
    assert_eq!(list[0].file_name, "config-200-2000.vdf");
    let _ = std::fs::remove_dir_all(&root);
}

/// 6.11: das listing klassifiziert über `entry.file_type()` und liest die
/// größe ohne folgen. `entry.metadata()` ist im listing verboten: es ist auf
/// Unix zwar lstat-basiert, der vertrag soll aber am expliziten no-follow
/// hängen und nicht an der semantik einer fremden methode. Der anker ist der
/// volle aufruf `fs::symlink_metadata(entry.path())`; die root-prüfung des
/// ordners enthält nur `symlink_metadata` und belegt den stat des eintrags
/// damit nicht.
#[test]
fn backup_listing_klassifiziert_ohne_metadaten_des_verweises() {
    let production = production_source(include_str!("steam_backups.rs"));
    let start = production
        .find("fn list_config_backups_in_dir(")
        .expect("backup-listing fehlt");
    let body = &production[start..];
    let end = body.find("\n}\n").expect("ende des listings fehlt");
    let body = &body[..end];
    // Kommentare nennen den verbotenen Aufruf; geprüft wird der Code.
    let body = body
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");

    assert!(body.contains("entry.file_type()"), "{body}");
    // Der volle aufruf, nicht das wort: `symlink_metadata` steht auch in der
    // root-prüfung des ordners (`fs::symlink_metadata(backup_dir)`), ein
    // ersatz des eintrags-stat durch `fs::metadata` bliebe dort sonst grün.
    assert!(
        body.contains("fs::symlink_metadata(entry.path())"),
        "{body}"
    );
    assert!(
        !body.contains("entry.metadata()"),
        "entry.metadata() ist im listing verboten: {body}"
    );
}

/// Ein symlinkter Backup-Ordner ist eine Blockade, keine leere Liste.
#[cfg(unix)]
#[test]
fn list_config_backups_lehnt_symlinkten_ordner_ab() {
    let root = wsg_fixture("test_backups_symlink");
    let real = root.join("echt");
    std::fs::create_dir_all(&real).unwrap();
    let link = root.join("backups");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    assert_eq!(
        list_config_backups_in_dir(&link).unwrap_err(),
        errcode::AppError::new(errcode::BLOCKED)
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Auflage A-2: `parse_backup_file_name` erlaubt Einzel- und Bulk-Form und
/// lehnt `config-0`, `+`-Präfixe, führende Nullen, Timestamp `0`, Traversal
/// sowie noch nicht freigegebene Formen ab.
#[test]
fn parse_backup_file_name_unterstuetzt_einzel_und_bulk_und_lehnt_ungueltige_ab() {
    assert_eq!(
        parse_backup_file_name("config-570-1700000001.vdf"),
        Some((ConfigBackupKind::Config, "570".to_string(), 1700000001))
    );
    assert_eq!(
        parse_backup_file_name("config-bulk-1700000001.vdf"),
        Some((ConfigBackupKind::Config, "bulk".to_string(), 1700000001))
    );
    assert_eq!(
        parse_backup_file_name("config-default-1700000001.vdf"),
        Some((ConfigBackupKind::Config, "default".to_string(), 1700000001))
    );
    assert_eq!(
        parse_backup_file_name("localconfig-12345-1700000000.vdf"),
        Some((
            ConfigBackupKind::Localconfig,
            "12345".to_string(),
            1700000000
        ))
    );
    assert_eq!(
        parse_backup_file_name("localconfig-12345-bulk-1700000000.vdf"),
        Some((
            ConfigBackupKind::Localconfig,
            "12345-bulk".to_string(),
            1700000000
        ))
    );

    for invalid in [
        "config-0-1700000001.vdf",
        "config-0570-1700000001.vdf",
        "config-4294967296-1700000001.vdf",
        "config-570-+1700000001.vdf",
        "config-570-0.vdf",
        "config-570-0100.vdf",
        "config-bulk-0.vdf",
        "config-bulk-+100.vdf",
        "config-default-0.vdf",
        "config-default-+100.vdf",
        "localconfig-0-1700000000.vdf",
        "localconfig-0123-1700000000.vdf",
        "localconfig-+123-1700000000.vdf",
        "localconfig-0-bulk-1700000000.vdf",
        "localconfig-0123-bulk-1700000000.vdf",
        "localconfig-+123-bulk-1700000000.vdf",
        "localconfig-bulk-1700000000.vdf",
        "../config-570-1700000001.vdf",
    ] {
        assert_eq!(
            parse_backup_file_name(invalid),
            None,
            "{invalid} muss abgelehnt werden"
        );
    }
}

#[test]
fn list_config_backups_listet_bulk_backups_mit_erwarteter_target_id() {
    let root = wsg_fixture("test_backups_listing_bulk");
    let backup_dir = root.join("backups");
    std::fs::create_dir_all(&backup_dir).unwrap();

    std::fs::write(backup_dir.join("config-bulk-3000.vdf"), b"config bulk").unwrap();
    std::fs::write(
        backup_dir.join("localconfig-100-bulk-2500.vdf"),
        b"local bulk",
    )
    .unwrap();
    std::fs::write(backup_dir.join("config-0-4000.vdf"), b"ignored").unwrap();

    let list = list_config_backups_in_dir(&backup_dir).unwrap();
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!(list[0].file_name, "config-bulk-3000.vdf");
    assert_eq!(list[0].kind, ConfigBackupKind::Config);
    assert_eq!(list[0].target_id, "bulk");
    assert_eq!(list[1].file_name, "localconfig-100-bulk-2500.vdf");
    assert_eq!(list[1].kind, ConfigBackupKind::Localconfig);
    assert_eq!(list[1].target_id, "100-bulk");

    let _ = std::fs::remove_dir_all(&root);
}

// ---- F2: read_config_backup_values (selektives Zurückspielen, INV-T) ----

/// config.vdf-Backup mit Token-Blöcken: nur `CompatToolMapping` (AppIDs und
/// `"0"`) darf die Rust-Grenze verlassen, `ConnectCache` und Pfade nie.
const F2_CONFIG_BACKUP: &str = r#"
"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"ConnectCache"
				{
					"7a3f1c2e"		"02000000geheim"
				}
				"Accounts"
				{
					"testkonto"
					{
						"SteamID"		"76561198000000000"
					}
				}
				"CompatToolMapping"
				{
					"0"
					{
						"name"		"proton_experimental"
						"priority"		"75"
					}
					"620"
					{
						"name"		"GE-Proton9-27"
						"priority"		"250"
					}
					"730"
					{
						"name"		"GE-Proton9-27"
						"priority"		"250"
					}
				}
				"SentryFile"		"/home/u/.local/share/Steam/ssfn123"
			}
		}
	}
}
"#;

/// localconfig.vdf-Backup: nur `Apps/<appId>/LaunchOptions` wird gelesen.
const F2_LOCALCONFIG_BACKUP: &str = r#"
"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"Apps"
				{
					"620"
					{
						"LastPlayed"		"1789000000"
						"LaunchOptions"		"%command% -vulkan"
					}
					"730"
					{
						"LaunchOptions"		"-novid"
					}
					"892"
					{
						"LastPlayed"		"1"
					}
				}
				"cl_rate"		"50000"
			}
		}
	}
}
"#;

fn f2_backup_dir(tag: &str) -> std::path::PathBuf {
    // C-2: die innere Funktion bekommt das App-Cache-Verzeichnis und öffnet
    // "backups" selbst, genau wie das Write-Gate.
    let cache = wsg_fixture(tag);
    std::fs::create_dir_all(cache.join("backups")).unwrap();
    cache
}

#[test]
fn read_config_backup_values_liefert_typisierte_compat_werte() {
    let cache = f2_backup_dir("f2_config_ok");
    std::fs::write(
        cache.join("backups/config-620-1700000000.vdf"),
        F2_CONFIG_BACKUP,
    )
    .unwrap();

    let values = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap();
    match values {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default.as_deref(), Some("proton_experimental"));
            assert_eq!(
                compat_mappings,
                [
                    (620u32, "GE-Proton9-27".to_string()),
                    (730, "GE-Proton9-27".to_string())
                ]
                .into_iter()
                .collect()
            );
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// INV-T: die Struktur trägt ausschließlich Tool-Namen; die verbotenen
/// Token, Account-Namen und Pfade tauchen in keinem Wert auf.
#[test]
fn read_config_backup_values_laesst_keine_tokens_aus_rust() {
    let cache = f2_backup_dir("f2_config_invt");
    std::fs::write(
        cache.join("backups/config-default-1700000000.vdf"),
        F2_CONFIG_BACKUP,
    )
    .unwrap();

    let values = read_config_backup_values_in_dir(&cache, "config-default-1700000000.vdf").unwrap();
    match values {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            let mut strings: Vec<&str> = global_default.iter().map(String::as_str).collect();
            strings.extend(compat_mappings.values().map(String::as_str));
            assert_eq!(
                strings,
                ["proton_experimental", "GE-Proton9-27", "GE-Proton9-27"]
            );
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// Wire-Vertrag von `ConfigBackupValues`: intern getaggte Variante `kind`,
/// camelCase-Feldnamen, Mappings mit Dezimal-String-Schlüsseln, `None` als
/// `Null`. Feldreihenfolge ist kein Vertrag, deshalb sortiert.
#[test]
fn config_backup_values_traegt_den_f2_wire_vertrag() {
    let mut compat_mappings = std::collections::BTreeMap::new();
    compat_mappings.insert(620u32, "GE-Proton9-27".to_string());
    let wire = (ConfigBackupValues::Config {
        global_default: None,
        compat_mappings,
    })
    .serialize(WireSerializer)
    .unwrap();
    let WireValue::Object(mut fields) = wire else {
        panic!("keine struktur");
    };
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        fields,
        [
            (
                "compatMappings".to_string(),
                WireValue::Object(vec![(
                    "620".to_string(),
                    WireValue::String("GE-Proton9-27".to_string())
                )])
            ),
            ("globalDefault".to_string(), WireValue::Null),
            ("kind".to_string(), WireValue::String("config".to_string())),
        ]
    );

    let mut launch_options = std::collections::BTreeMap::new();
    launch_options.insert(620u32, "%command% -vulkan".to_string());
    let wire = (ConfigBackupValues::Localconfig {
        account_id: "12345".to_string(),
        launch_options,
    })
    .serialize(WireSerializer)
    .unwrap();
    let WireValue::Object(mut fields) = wire else {
        panic!("keine struktur");
    };
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        fields,
        [
            (
                "accountId".to_string(),
                WireValue::String("12345".to_string())
            ),
            (
                "kind".to_string(),
                WireValue::String("localconfig".to_string())
            ),
            (
                "launchOptions".to_string(),
                WireValue::Object(vec![(
                    "620".to_string(),
                    WireValue::String("%command% -vulkan".to_string())
                )])
            ),
        ]
    );
}

/// C-1: bei `localconfig-<acc>-bulk-<ts>.vdf` liefert der Wire die reine
/// numerische Account-ID, nicht das Retention-Detail `<acc>-bulk`.
#[test]
fn read_config_backup_values_liefert_reine_account_id_und_launch_options() {
    let cache = f2_backup_dir("f2_localconfig_bulk");
    std::fs::write(
        cache.join("backups/localconfig-12345-bulk-1700000000.vdf"),
        F2_LOCALCONFIG_BACKUP,
    )
    .unwrap();

    let values =
        read_config_backup_values_in_dir(&cache, "localconfig-12345-bulk-1700000000.vdf").unwrap();
    match values {
        ConfigBackupValues::Localconfig {
            account_id,
            launch_options,
        } => {
            assert_eq!(account_id, "12345");
            assert_eq!(
                launch_options,
                [
                    (620u32, "%command% -vulkan".to_string()),
                    (730, "-novid".to_string())
                ]
                .into_iter()
                .collect()
            );
        }
        other => panic!("localconfig-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_lehnt_traversal_und_fremde_namen_ab() {
    let cache = f2_backup_dir("f2_namen");
    for name in [
        "../config-620-1.vdf",
        "config-620-1.vdf/evil",
        "config-620-1.vdf\\evil",
        "config-abc-1.vdf",
        "config-0-1.vdf",
        "config-620-01.vdf",
        "notes.txt",
        "config.vdf",
        "",
    ] {
        let err = read_config_backup_values_in_dir(&cache, name).unwrap_err();
        assert!(err.has_code(errcode::BLOCKED_LOCATION), "{name}: {err}");
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_meldet_fehlende_datei() {
    let cache = f2_backup_dir("f2_fehlend");
    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::NOT_FOUND), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_lehnt_symlink_ab() {
    let cache = f2_backup_dir("f2_symlink");
    let target = cache.join("ausserhalb.vdf");
    std::fs::write(&target, "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, cache.join("backups/config-620-1700000000.vdf")).unwrap();

    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::SYMLINK_REJECTED), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

/// Ein symlinktes backups-Verzeichnis ist eine Blockade (SYMLINK_REJECTED),
/// kein reguläres Fehlen (NOT_FOUND).
#[test]
fn read_config_backup_values_lehnt_symlinkten_ordner_ab() {
    let cache = f2_backup_dir("f2_symlink_ordner");
    std::fs::remove_dir(cache.join("backups")).unwrap();
    let elsewhere = cache.join("woanders");
    std::fs::create_dir(&elsewhere).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, cache.join("backups")).unwrap();

    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::SYMLINK_REJECTED), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_meldet_kaputte_vdf_als_unlesbar() {
    let cache = f2_backup_dir("f2_kaputt");
    std::fs::write(
        cache.join("backups/config-620-1700000000.vdf"),
        "\"InstallConfigStore\" { \"Software\"",
    )
    .unwrap();

    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::UNREADABLE), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

/// Fehlende Blöcke sind kein Fehler: ein Backup ohne Mapping bzw. ohne
/// Apps-Block liefert die leere Sammlung, nicht eine Erfindung.
#[test]
fn read_config_backup_values_akzeptiert_leere_bloecke() {
    let cache = f2_backup_dir("f2_leer");
    std::fs::write(
        cache.join("backups/config-620-1700000000.vdf"),
        "\"InstallConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"SentryFile\" \"x\" } } } }",
    )
    .unwrap();
    std::fs::write(
        cache.join("backups/localconfig-12345-1700000001.vdf"),
        "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"cl_rate\" \"50000\" } } } }",
    )
    .unwrap();

    match read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default, None);
            assert!(compat_mappings.is_empty());
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    match read_config_backup_values_in_dir(&cache, "localconfig-12345-1700000001.vdf").unwrap() {
        ConfigBackupValues::Localconfig {
            account_id,
            launch_options,
        } => {
            assert_eq!(account_id, "12345");
            assert!(launch_options.is_empty());
        }
        other => panic!("localconfig-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// Beide Steam-Layouts des Mappings werden gelesen; bei doppelten AppIDs
/// gewinnt das erste (`InstallConfigStore`), wie im TS-Lesepfad.
#[test]
fn read_config_backup_values_liest_beide_layouts_und_erstes_gewinnt() {
    let cache = f2_backup_dir("f2_layouts");
    let text = r#"
"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"0" { "name" "klassisch-default" }
					"620" { "name" "klassisch" }
				}
			}
		}
	}
}
"Software"
{
	"Valve"
	{
		"Steam"
		{
			"CompatToolMapping"
			{
				"0" { "name" "flach-default" }
				"620" { "name" "flach" }
				"730" { "name" "flach730" }
			}
		}
	}
}
"#;
    std::fs::write(cache.join("backups/config-bulk-1700000000.vdf"), text).unwrap();

    match read_config_backup_values_in_dir(&cache, "config-bulk-1700000000.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default.as_deref(), Some("klassisch-default"));
            assert_eq!(
                compat_mappings,
                [
                    (620u32, "klassisch".to_string()),
                    (730, "flach730".to_string())
                ]
                .into_iter()
                .collect()
            );
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);

    let flat_cache = f2_backup_dir("f2_flat_default");
    let flat_only = r#"
"Software"
{
	"Valve"
	{
		"Steam"
		{
			"CompatToolMapping"
			{
				"0" { "name" "flach-nur-default" }
			}
		}
	}
}
"#;
    std::fs::write(
        flat_cache.join("backups/config-default-1700000001.vdf"),
        flat_only,
    )
    .unwrap();
    match read_config_backup_values_in_dir(&flat_cache, "config-default-1700000001.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default.as_deref(), Some("flach-nur-default"));
            assert!(compat_mappings.is_empty());
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&flat_cache);
}

#[test]
fn read_config_backup_values_ignoriert_leere_und_whitespace_toolnamen() {
    let cache = f2_backup_dir("f2_empty_names");
    let text = r#"
"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"0" { "name" "" "config" "" "priority" "75" }
					"620" { "name" "   " "config" "" "priority" "250" }
					"730" { "name" "GE-Proton9-27" }
				}
			}
		}
	}
}
"#;
    std::fs::write(cache.join("backups/config-620-1700000000.vdf"), text).unwrap();

    match read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default, None);
            assert_eq!(
                compat_mappings,
                [(730u32, "GE-Proton9-27".to_string())]
                    .into_iter()
                    .collect()
            );
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_haelt_first_wins_bei_doppelten_bloecken_im_selben_block() {
    let cache = f2_backup_dir("f2_dup_first_wins");
    let config_text = r#"
"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"0" { "priority" "75" }
					"0" { "name" "proton_experimental" }
					"620" "skalar"
					"620" { "name" "GE-Proton9-27" }
					"730" { "priority" "250" }
					"730" { "name" "GE-Proton9-28" }
				}
			}
		}
	}
}
"#;
    let local_text = r#"
"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"Apps"
				{
					"620" { "LastPlayed" "1" }
					"620" { "LaunchOptions" "-novid" }
					"730" "skalar"
					"730" { "LaunchOptions" "-vulkan" }
				}
			}
		}
	}
}
"#;
    std::fs::write(
        cache.join("backups/config-bulk-1700000000.vdf"),
        config_text,
    )
    .unwrap();
    std::fs::write(
        cache.join("backups/localconfig-12345-1700000000.vdf"),
        local_text,
    )
    .unwrap();

    match read_config_backup_values_in_dir(&cache, "config-bulk-1700000000.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default, None);
            assert!(compat_mappings.is_empty(), "{compat_mappings:?}");
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    match read_config_backup_values_in_dir(&cache, "localconfig-12345-1700000000.vdf").unwrap() {
        ConfigBackupValues::Localconfig { launch_options, .. } => {
            assert!(launch_options.is_empty(), "{launch_options:?}");
        }
        other => panic!("localconfig-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_lehnt_uebergrosse_datei_ab() {
    let cache = f2_backup_dir("f2_size_limit");
    let oversized = vec![b'a'; usize::try_from(MAX_CONFIG_VDF_BYTES).unwrap() + 1];
    std::fs::write(cache.join("backups/config-620-1700000000.vdf"), oversized).unwrap();

    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::SIZE_LIMIT), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_lehnt_verzeichnis_als_zieldatei_ab() {
    let cache = f2_backup_dir("f2_dir_target");
    std::fs::create_dir(cache.join("backups/config-620-1700000000.vdf")).unwrap();

    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::NOT_A_DIRECTORY), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_lehnt_ungueltiges_utf8_ab() {
    let cache = f2_backup_dir("f2_invalid_utf8");
    std::fs::write(
        cache.join("backups/config-620-1700000000.vdf"),
        [0xffu8, 0xfeu8, 0x00u8],
    )
    .unwrap();

    let err = read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::UNREADABLE), "{err}");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn read_config_backup_values_ignoriert_unterbloecke_und_blockwerte() {
    let cache = f2_backup_dir("f2_nested_blocks");
    let config_text = r#"
"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"620" { "Sub" { "name" "GE-Proton9-27" } }
					"730" { "name" { "nested" "GE-Proton9-27" } }
				}
			}
		}
	}
}
"#;
    let local_text = r#"
"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"Apps"
				{
					"620" { "Sub" { "LaunchOptions" "-novid" } }
					"730" { "LaunchOptions" { "nested" "-vulkan" } }
				}
			}
		}
	}
}
"#;
    std::fs::write(cache.join("backups/config-620-1700000000.vdf"), config_text).unwrap();
    std::fs::write(
        cache.join("backups/localconfig-12345-1700000000.vdf"),
        local_text,
    )
    .unwrap();

    match read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default, None);
            assert!(compat_mappings.is_empty());
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    match read_config_backup_values_in_dir(&cache, "localconfig-12345-1700000000.vdf").unwrap() {
        ConfigBackupValues::Localconfig { launch_options, .. } => {
            assert!(launch_options.is_empty());
        }
        other => panic!("localconfig-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[cfg(unix)]
#[test]
fn read_config_backup_values_lehnt_symlink_cache_dir_ab() {
    let root = wsg_fixture("f2_symlink_cache");
    let real_cache = root.join("real_cache");
    std::fs::create_dir_all(real_cache.join("backups")).unwrap();
    std::fs::write(
        real_cache.join("backups/config-620-1700000000.vdf"),
        F2_CONFIG_BACKUP,
    )
    .unwrap();
    let link_cache = root.join("link_cache");
    std::os::unix::fs::symlink(&real_cache, &link_cache).unwrap();

    let err =
        read_config_backup_values_in_dir(&link_cache, "config-620-1700000000.vdf").unwrap_err();
    assert!(err.has_code(errcode::SYMLINK_REJECTED), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn read_config_backup_values_liest_case_insensitive_und_filtert_ungueltige_appids() {
    let cache = f2_backup_dir("f2_case_and_keys");
    let config_text = r#"
"installconfigstore"
{
	"software"
	{
		"valve"
		{
			"steam"
			{
				"compattoolmapping"
				{
					"0" { "NAME" "proton_experimental" }
					"620" { "NAME" "GE-Proton9-27" }
					"0620" { "name" "ignored-leading-zero" }
					"abc" { "name" "ignored-alpha" }
					"4294967296" { "name" "ignored-overflow" }
				}
			}
		}
	}
}
"#;
    let local_text = r#"
"userlocalconfigstore"
{
	"software"
	{
		"valve"
		{
			"steam"
			{
				"apps"
				{
					"0" { "LaunchOptions" "-zero" }
					"0620" { "LaunchOptions" "-leading-zero" }
					"abc" { "LaunchOptions" "-alpha" }
					"4294967296" { "LaunchOptions" "-overflow" }
					"620" { "launchoptions" "-novid" }
				}
			}
		}
	}
}
"#;
    std::fs::write(cache.join("backups/config-620-1700000000.vdf"), config_text).unwrap();
    std::fs::write(
        cache.join("backups/localconfig-12345-1700000000.vdf"),
        local_text,
    )
    .unwrap();

    match read_config_backup_values_in_dir(&cache, "config-620-1700000000.vdf").unwrap() {
        ConfigBackupValues::Config {
            global_default,
            compat_mappings,
        } => {
            assert_eq!(global_default.as_deref(), Some("proton_experimental"));
            assert_eq!(
                compat_mappings,
                [(620u32, "GE-Proton9-27".to_string())]
                    .into_iter()
                    .collect()
            );
        }
        other => panic!("config-variante erwartet: {other:?}"),
    }
    match read_config_backup_values_in_dir(&cache, "localconfig-12345-1700000000.vdf").unwrap() {
        ConfigBackupValues::Localconfig { launch_options, .. } => {
            assert_eq!(
                launch_options,
                [(620u32, "-novid".to_string())].into_iter().collect()
            );
        }
        other => panic!("localconfig-variante erwartet: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&cache);
}
