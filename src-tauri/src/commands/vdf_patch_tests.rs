use super::*;
use crate::commands::errcode;

const LOCALCONFIG: &str = r#""UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				// zuletzt gespielt
				"LastPlayed"		"620"
				"Apps"
				{
					"620"
					{
						"LaunchOptions"		"gamemoderun %command%"
					}
					"228980"
					{
					}
				}
			}
		}
	}
}
"#;

const COMPAT: &str = r#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"0"
					{
						"name"		"proton-cachyos-slr"
					}
					"620"
					{
						"name"		"GE-Proton9-27"
					}
					"730"
					{
						"name"		"proton-cachyos-slr"
					}
				}
			}
		}
	}
}
"#;

const LAUNCH_620: &[&str] = &[
    "UserLocalConfigStore",
    "Software",
    "Valve",
    "Steam",
    "Apps",
    "620",
];
const LAUNCH_228980: &[&str] = &[
    "UserLocalConfigStore",
    "Software",
    "Valve",
    "Steam",
    "Apps",
    "228980",
];

#[test]
fn get_vdf_value_liest_bestehenden_wert() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    assert_eq!(
        get_vdf_value(LOCALCONFIG, &p).unwrap(),
        Some("gamemoderun %command%".to_string())
    );
}

#[test]
fn get_vdf_value_unbekannter_pfad() {
    let mut p = LAUNCH_620.to_vec();
    p.push("NichtDa");
    assert_eq!(get_vdf_value(LOCALCONFIG, &p).unwrap(), None);
    assert_eq!(
        get_vdf_value(LOCALCONFIG, &["UserLocalConfigStore", "NichtDa", "x"]).unwrap(),
        None
    );
}

#[test]
fn get_vdf_value_block_liefert_none() {
    assert_eq!(get_vdf_value(LOCALCONFIG, LAUNCH_620).unwrap(), None);
}

#[test]
fn set_vdf_value_ersetzt_bytegenau() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    let patched = set_vdf_value(LOCALCONFIG, &p, "MANGOHUD=1 %command%").unwrap();
    let expected = LOCALCONFIG.replace("\"gamemoderun %command%\"", "\"MANGOHUD=1 %command%\"");
    assert_eq!(patched, expected);
    assert_eq!(
        get_vdf_value(&patched, &p).unwrap(),
        Some("MANGOHUD=1 %command%".to_string())
    );
}

#[test]
fn set_vdf_value_no_op_bleibt_identisch() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    let patched = set_vdf_value(LOCALCONFIG, &p, "gamemoderun %command%").unwrap();
    assert_eq!(patched, LOCALCONFIG);
}

#[test]
fn set_vdf_value_escaped_quotes_und_backslashes() {
    let evil = r#"MANGOHUD_CONFIG="fps,cpu" PROTON_LOG_DIR=C:\logs %command%"#;
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    let patched = set_vdf_value(LOCALCONFIG, &p, evil).unwrap();
    let expected = LOCALCONFIG.replace(
        "\"gamemoderun %command%\"",
        r#""MANGOHUD_CONFIG=\"fps,cpu\" PROTON_LOG_DIR=C:\\logs %command%""#,
    );
    assert_eq!(patched, expected);
    assert_eq!(get_vdf_value(&patched, &p).unwrap(), Some(evil.to_string()));
}

#[test]
fn set_vdf_value_legt_key_in_leerem_block_an() {
    let mut p = LAUNCH_228980.to_vec();
    p.push("LaunchOptions");
    let patched = set_vdf_value(LOCALCONFIG, &p, "-novid").unwrap();
    let expected = LOCALCONFIG.replace(
        "\t\t\t\t\t\"228980\"\n\t\t\t\t\t{\n\t\t\t\t\t}",
        "\t\t\t\t\t\"228980\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"-novid\"\n\t\t\t\t\t}",
    );
    assert_eq!(patched, expected);
    assert_eq!(
        get_vdf_value(&patched, &p).unwrap(),
        Some("-novid".to_string())
    );
}

#[test]
fn set_vdf_value_legt_teilbaum_an() {
    let minimal = "\"UserLocalConfigStore\"\n{\n}\n";
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    let patched = set_vdf_value(minimal, &p, "%command% -windowed").unwrap();
    let expected = r#""UserLocalConfigStore"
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
						"LaunchOptions"		"%command% -windowed"
					}
				}
			}
		}
	}
}
"#;
    assert_eq!(patched, expected);
}

#[test]
fn set_vdf_value_unbalancierte_klammern_wirft() {
    assert!(set_vdf_value("\"A\"\n{\n\t\"B\" \"1\"\n", &["A", "B"], "2").is_err());
}

#[test]
fn set_vdf_value_zeilenumbruch_im_wert_wirft() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    assert!(set_vdf_value(LOCALCONFIG, &p, "a\nb").is_err());
}

#[test]
fn set_vdf_value_nul_im_wert_wirft_ohne_patch() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    assert!(set_vdf_value(LOCALCONFIG, &p, "gamemoderun %command%\0evil").is_err());
    // auch ein führendes NUL darf nicht durchrutschen
    assert!(set_vdf_value(LOCALCONFIG, &p, "\0").is_err());
    assert!(set_vdf_value(LOCALCONFIG, &p, "a\0b").is_err());
}

#[test]
fn set_vdf_value_steuerzeichen_im_wert_wirft_ohne_patch() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    for evil in ["\u{7}", "\u{1}", "\u{9}"] {
        assert!(
            set_vdf_value(LOCALCONFIG, &p, evil).is_err(),
            "steuerzeichen {evil:?} muss abgelehnt werden"
        );
    }
    // auch DEL (0x7F) und C1 (0x80-0x9F) sind control characters
    assert!(set_vdf_value(LOCALCONFIG, &p, "a\u{7f}b").is_err());
    assert!(set_vdf_value(LOCALCONFIG, &p, "a\u{85}b").is_err());
}

#[test]
fn set_vdf_value_escaped_zeichen_bleiben_erlaubt() {
    // \" und \\ sind keine steuerzeichen und müssen weiterhin funktionieren
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    let evil = r#"MANGOHUD_CONFIG="fps,cpu" PROTON_LOG_DIR=C:\logs %command%"#;
    let patched = set_vdf_value(LOCALCONFIG, &p, evil).unwrap();
    assert_eq!(get_vdf_value(&patched, &p).unwrap(), Some(evil.to_string()));
}

#[test]
fn set_vdf_value_unterminierter_string_wirft() {
    let truncated =
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"name\"\t\t\"wert ohne schlussquote";
    let err =
        set_vdf_value(truncated, &["InstallConfigStore", "Software", "name"], "x").unwrap_err();
    assert_eq!(
        err,
        errcode::AppError::with_detail(errcode::UNREADABLE, "unterminated string")
    );
}

#[test]
fn scan_entries_meldet_key_ohne_wert_codiert() {
    // r-17: der alte if-let-zweig war nach dem matches!-waechter immer wahr,
    // also toter code; der zweig ist jetzt hart und codiert. Der vom audit
    // behauptete index-panic war nicht erreichbar (der waechter fing den
    // nicht-string-fall vorher ab); der test pinnt die meldung.
    let tokens = tokenize("\"Root\"").unwrap();
    let error = scan_entries(&tokens, 0, tokens.len()).unwrap_err();
    assert_eq!(
        error,
        errcode::AppError::with_detail(errcode::UNREADABLE, "key \"Root\" has no value")
    );
}

#[test]
fn scan_entries_meldet_key_vor_klammer_codiert() {
    // r-17: auch dieser zweig war toter code (der key ist an dieser stelle
    // bereits als String belegt) und returnt jetzt hart mit code, statt
    // stillschweigend durchzufallen.
    let tokens = tokenize("\"Root\" }").unwrap();
    let error = scan_entries(&tokens, 0, tokens.len()).unwrap_err();
    assert_eq!(
        error,
        errcode::AppError::with_detail(errcode::UNREADABLE, "key \"Root\" has no value")
    );
}

#[test]
fn scan_entries_meldet_klammer_an_key_position_codiert() {
    // r-17: ein klammer-token an key-position wird jetzt vom let-else hart
    // abgewiesen und codiert gemeldet; der alte matches!-waechter lieferte
    // hier schon denselben abbruch, nur ohne code.
    let tokens = tokenize("{ \"A\" \"1\" }").unwrap();
    let error = scan_entries(&tokens, 0, tokens.len()).unwrap_err();
    assert_eq!(
        error,
        errcode::AppError::with_detail(errcode::UNREADABLE, "unexpected token at offset 0")
    );
}

#[test]
fn set_vdf_value_codiert_zeilenumbruch_und_steuerzeichen() {
    let path = ["UserLocalConfigStore", "Key"];
    assert_eq!(
        set_vdf_value(
            "\"UserLocalConfigStore\"\n{\n\t\"Key\"\t\t\"a\"\n}\n",
            &path,
            "a\nb"
        )
        .unwrap_err(),
        errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "value must not contain line breaks"
        )
    );
    assert_eq!(
        set_vdf_value(
            "\"UserLocalConfigStore\"\n{\n\t\"Key\"\t\t\"a\"\n}\n",
            &path,
            "a\0b"
        )
        .unwrap_err(),
        errcode::AppError::with_detail(
            errcode::INVALID_VALUE,
            "value must not contain control characters"
        )
    );
    assert_eq!(
        set_vdf_value(
            "\"UserLocalConfigStore\"\n{\n\t\"Key\"\t\t\"a\"\n}\n",
            &[],
            "a"
        )
        .unwrap_err(),
        errcode::AppError::with_detail(errcode::INVALID_ID, "empty path")
    );
}

#[test]
fn remove_vdf_entry_entfernt_block() {
    let result = remove_vdf_entry(
        COMPAT,
        &[
            "InstallConfigStore",
            "Software",
            "Valve",
            "Steam",
            "CompatToolMapping",
            "620",
        ],
    )
    .unwrap();
    assert!(!result.contains("\"620\""));
    assert!(result.contains("\"0\""));
    assert!(result.contains("\"730\""));
}

#[test]
fn remove_vdf_entry_entfernt_scalar() {
    let mut p = LAUNCH_620.to_vec();
    p.push("LaunchOptions");
    let result = remove_vdf_entry(LOCALCONFIG, &p).unwrap();
    assert_eq!(get_vdf_value(&result, &p).unwrap(), None);
    assert!(!result.contains("\"LaunchOptions\""));
    assert!(result.contains("\"228980\""));
}

#[test]
fn remove_vdf_entry_no_op_bei_nichtexistent() {
    let result = remove_vdf_entry(
        COMPAT,
        &[
            "InstallConfigStore",
            "Software",
            "Valve",
            "Steam",
            "CompatToolMapping",
            "999",
        ],
    )
    .unwrap();
    assert_eq!(result, COMPAT);
}

#[test]
fn remove_vdf_entry_minifizierte_datei_wirft() {
    let minified = r#""InstallConfigStore"{"Software"{"Valve"{"Steam"{"CompatToolMapping"{"620"{"name" "x"}}}}}}"#;
    let res = remove_vdf_entry(
        minified,
        &[
            "InstallConfigStore",
            "Software",
            "Valve",
            "Steam",
            "CompatToolMapping",
            "620",
        ],
    );
    assert!(res.is_err());
}

#[test]
fn remove_vdf_entry_key_bei_offset_0() {
    let single = "\"620\"\n{\n\t\"name\"\t\t\"x\"\n}\n";
    let result = remove_vdf_entry(single, &["620"]).unwrap();
    assert_eq!(result, "");
}

#[test]
fn tokenize_multibyte_nach_backslash_ohne_panic() {
    let vdf =
        "\"Apps\"\n{\n\t\"620\"\n\t{\n\t\t\"LaunchOptions\"\t\t\"\\über %command%\"\n\t}\n}\n";
    let res = get_vdf_value(vdf, &["Apps", "620", "LaunchOptions"]).unwrap();
    assert_eq!(res, Some("\\über %command%".to_string()));
}

#[test]
fn case_insensitive_navigation() {
    let lower = LOCALCONFIG.replace("\"Software\"", "\"software\"");
    let mut path = LAUNCH_620.to_vec();
    path.push("LaunchOptions");
    let patched = set_vdf_value(&lower, &path, "new").unwrap();
    assert_eq!(
        get_vdf_value(&patched, &path).unwrap(),
        Some("new".to_string())
    );
}

#[test]
fn crlf_zeilenenden_bleiben_beim_patch_erhalten() {
    let crlf = "\"Root\"\r\n{\r\n\t\"Key\"\t\t\"old\"\r\n}\r\n";
    assert_eq!(
        get_vdf_value(crlf, &["Root", "Key"]).unwrap(),
        Some("old".to_string())
    );
    let patched = set_vdf_value(crlf, &["Root", "Key"], "new").unwrap();
    assert_eq!(patched, crlf.replace("\"old\"", "\"new\""));
}

#[test]
fn block_kommentar_wird_uebersprungen() {
    let with_block_comment =
        "\"Root\"\n{\n\t/* dieser kommentar wird ignoriert */\n\t\"Key\"\t\t\"val\"\n}\n";
    assert_eq!(
        get_vdf_value(with_block_comment, &["Root", "Key"]).unwrap(),
        Some("val".to_string())
    );
    let patched = set_vdf_value(with_block_comment, &["Root", "Key"], "new").unwrap();
    assert_eq!(
        get_vdf_value(&patched, &["Root", "Key"]).unwrap(),
        Some("new".to_string())
    );
    assert_eq!(patched, with_block_comment.replace("\"val\"", "\"new\""));
}

#[test]
fn conditional_marker_wird_uebersprungen() {
    let with_conditional =
        "\"AppState\"\n{\n\t\"Key\"\t\t\"val\"\t[linux]\n\t\"Other\"\t\t\"other\"\n}\n";
    assert_eq!(
        get_vdf_value(with_conditional, &["AppState", "Key"]).unwrap(),
        Some("val".to_string())
    );
    assert_eq!(
        get_vdf_value(with_conditional, &["AppState", "Other"]).unwrap(),
        Some("other".to_string())
    );
    let patched = set_vdf_value(with_conditional, &["AppState", "Key"], "new").unwrap();
    assert_eq!(
        get_vdf_value(&patched, &["AppState", "Key"]).unwrap(),
        Some("new".to_string())
    );
}

#[test]
fn leere_datei_legt_wert_an() {
    let patched = set_vdf_value("", &["Key"], "val").unwrap();
    assert_eq!(
        get_vdf_value(&patched, &["Key"]).unwrap(),
        Some("val".to_string())
    );
}

#[test]
fn bare_tokens_werden_wie_strings_behandelt() {
    // unquoted keys (bare tokens) kommen in steam-vdfs vor; navigation und
    // patch müssen sie wie quoted keys behandeln.
    let bare = "\"Root\"\n{\n\tKey\t\t\"val\"\n}\n";
    assert_eq!(
        get_vdf_value(bare, &["Root", "Key"]).unwrap(),
        Some("val".to_string())
    );
    let patched = set_vdf_value(bare, &["Root", "Key"], "neu").unwrap();
    assert_eq!(
        get_vdf_value(&patched, &["Root", "Key"]).unwrap(),
        Some("neu".to_string())
    );
}

#[test]
fn escaping_roundtrip_quotes_und_backslashes() {
    // valve escapet nur \" und \\; der roundtrip muss den originalwert
    // liefern, nicht den escaped-text.
    let input = "\"Root\"\n{\n\t\"Key\"\t\t\"alt\"\n}\n";
    let patched = set_vdf_value(input, &["Root", "Key"], "mit \"quotes\" und \\backslash").unwrap();
    assert_eq!(
        get_vdf_value(&patched, &["Root", "Key"]).unwrap(),
        Some("mit \"quotes\" und \\backslash".to_string())
    );
    let again =
        set_vdf_value(&patched, &["Root", "Key"], "mit \"quotes\" und \\backslash").unwrap();
    assert_eq!(
        again, patched,
        "no-op auf bereits escapedem wert bleibt byte-identisch"
    );
}

#[test]
fn text_vdf_golden_fixture_bindet_gleiche_erwartungen_wie_typescript() {
    // gemeinsame datei tests/fixtures/text-vdf-golden.vdf; get-erwartungen
    // wie tests/core/vdfRead.test.ts (spiegel zu shortcuts-golden.vdf);
    // schreiben und entfernen bleiben ausschließlich Rust-Funktionalität.
    let golden = include_str!("../../../tests/fixtures/text-vdf-golden.vdf");
    let launch_570: Vec<&str> = vec![
        "UserLocalConfigStore",
        "Software",
        "Valve",
        "Steam",
        "Apps",
        "570",
    ];
    let mut launch_620 = LAUNCH_620.to_vec();
    launch_620.push("LaunchOptions");

    // get: escaped launch-options, kommentare, [conditional]-marker, bare tokens
    assert_eq!(
        get_vdf_value(golden, &launch_620).unwrap(),
        Some(r#"MANGOHUD_CONFIG="fps,cpu" PROTON_LOG_DIR=C:\logs %command%"#.to_string())
    );
    let mut p570_lo = launch_570.clone();
    p570_lo.push("LaunchOptions");
    assert_eq!(
        get_vdf_value(golden, &p570_lo).unwrap(),
        Some("-windowed".to_string())
    );
    let mut p570_lp = launch_570.clone();
    p570_lp.push("LastPlayed");
    assert_eq!(
        get_vdf_value(golden, &p570_lp).unwrap(),
        Some("570".to_string())
    );
    assert_eq!(
        get_vdf_value(golden, &["UserLocalConfigStore", "BareKey"]).unwrap(),
        Some("bare-value".to_string())
    );
    assert_eq!(
        get_vdf_value(golden, &["UserLocalConfigStore", "BareTokenKey"]).unwrap(),
        Some("token-value".to_string())
    );

    // set: byte-identische value-span-ersetzung wie im TS-pfad
    let patched = set_vdf_value(golden, &launch_620, "neu").unwrap();
    let expected = golden.replace(
        r#""MANGOHUD_CONFIG=\"fps,cpu\" PROTON_LOG_DIR=C:\\logs %command%""#,
        "\"neu\"",
    );
    assert_eq!(patched, expected);
    assert_eq!(
        get_vdf_value(&patched, &launch_620).unwrap(),
        Some("neu".to_string())
    );

    // set: no-op bleibt byte-identisch
    let noop = set_vdf_value(
        golden,
        &launch_620,
        r#"MANGOHUD_CONFIG="fps,cpu" PROTON_LOG_DIR=C:\logs %command%"#,
    )
    .unwrap();
    assert_eq!(noop, golden);

    // remove: 570-block wird exakt entfernt (inkl. [conditional]-zeile)
    let removed = remove_vdf_entry(golden, &launch_570).unwrap();
    let block570 = "\t\t\t\t\t\"570\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"-windowed\"\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"570\"\t[linux]\n\t\t\t\t\t}\n";
    assert_eq!(removed, golden.replace(block570, ""));
    assert!(removed.contains("\"620\""));
    assert!(!removed.contains("\"570\""));
}

const COMPAT_GESCHWISTER: &str = r#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"620"
					{
						"name"		"GE-Proton9-27"
						"config"		"noesync"
					}
					"730"
					{
						"name"		"proton_experimental"
						"config"		""
					}
				}
			}
		}
	}
}
"#;

#[test]
fn set_vdf_value_legt_neuen_appid_block_neben_geschwistern_an() {
    // häufigster realer schreibfall: erstes compat-tool für ein spiel, das
    // noch keinen eigenen block hat, während nachbarblöcke schon existieren.
    let path = &[
        "InstallConfigStore",
        "Software",
        "Valve",
        "Steam",
        "CompatToolMapping",
        "1091500",
        "name",
    ];
    let patched = set_vdf_value(COMPAT_GESCHWISTER, path, "proton-cachyos-slr").unwrap();

    // der neue block landet als letztes geschwister vor der schließenden
    // klammer von CompatToolMapping, der rest bleibt byte-identisch.
    let expected = COMPAT_GESCHWISTER.replace(
        "\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t}\n\t\t\t\t}\n",
        "\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t}\n\t\t\t\t\t\"1091500\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton-cachyos-slr\"\n\t\t\t\t\t}\n\t\t\t\t}\n",
    );
    assert_ne!(expected, COMPAT_GESCHWISTER, "replace-anker muss greifen");
    assert_eq!(patched, expected);

    let block_620 = "\t\t\t\t\t\"620\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"GE-Proton9-27\"\n\t\t\t\t\t\t\"config\"\t\t\"noesync\"\n\t\t\t\t\t}\n";
    let block_730 = "\t\t\t\t\t\"730\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton_experimental\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t}\n";
    let block_neu = "\t\t\t\t\t\"1091500\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton-cachyos-slr\"\n\t\t\t\t\t}\n";
    let pos_620 = patched.find(block_620).expect("620-block unverändert");
    let pos_730 = patched.find(block_730).expect("730-block unverändert");
    let pos_neu = patched.find(block_neu).expect("neuer block im nachbarstil");
    assert!(pos_620 < pos_730 && pos_730 < pos_neu, "reihenfolge stabil");
    assert_eq!(patched.matches(block_620).count(), 1);
    assert_eq!(patched.matches(block_730).count(), 1);

    // einrückung und quoting des neuen blocks entsprechen den geschwistern
    assert_eq!(
        patched[pos_neu..].lines().next().unwrap(),
        patched[pos_730..]
            .lines()
            .next()
            .unwrap()
            .replace("730", "1091500"),
    );

    let mut p_620 = path.to_vec();
    p_620[5] = "620";
    assert_eq!(
        get_vdf_value(&patched, &p_620).unwrap(),
        Some("GE-Proton9-27".to_string())
    );
    assert_eq!(
        get_vdf_value(&patched, path).unwrap(),
        Some("proton-cachyos-slr".to_string())
    );
}

const CROSS_APPS: &[&str] = &["UserLocalConfigStore", "Software", "Valve", "Steam", "Apps"];
const CROSS_620_LAUNCH: &str =
    r#"PROTON_LOG=1 MANGOHUD_CONFIG="fps,gpu,ram" %command% --skip-launcher"#;
const CROSS_NEU_LAUNCH: &str =
    r#"WINEDLLOVERRIDES="dinput8=n,b" PROTON_LOG_DIR=Z:\home\logs gamemoderun %command%"#;

fn cross_parser_pfad<'a>(app_id: &'a str, key: &'a str) -> Vec<&'a str> {
    let mut p: Vec<&'a str> = CROSS_APPS.to_vec();
    p.push(app_id);
    p.push(key);
    p
}

fn cross_parser_output(input: &str) -> String {
    let out = set_vdf_value(
        input,
        &cross_parser_pfad("620", "LaunchOptions"),
        CROSS_620_LAUNCH,
    )
    .unwrap();
    let out = remove_vdf_entry(&out, &cross_parser_pfad("620", "LastPlayed")).unwrap();
    set_vdf_value(
        &out,
        &cross_parser_pfad("1091500", "LaunchOptions"),
        CROSS_NEU_LAUNCH,
    )
    .unwrap()
}

#[test]
fn cross_parser_erwartungsdatei_ist_echter_rust_output() {
    // vertragstest Rust -> @node-steam/vdf: die erwartungsdatei ist der
    // byte-genaue Rust-output; tests/core/vdf.test.ts liest genau diese
    // datei mit dem parser zurück, mit dem die app real liest.
    let input = include_str!("../../../tests/fixtures/cross-parser-input.vdf");
    let expected = include_str!("../../../tests/fixtures/cross-parser-expected.vdf");
    let produced = cross_parser_output(input);
    assert_eq!(produced, expected);

    assert_eq!(
        get_vdf_value(expected, &cross_parser_pfad("620", "LaunchOptions")).unwrap(),
        Some(CROSS_620_LAUNCH.to_string())
    );
    assert_eq!(
        get_vdf_value(expected, &cross_parser_pfad("620", "LastPlayed")).unwrap(),
        None
    );
    assert_eq!(
        get_vdf_value(expected, &cross_parser_pfad("730", "LaunchOptions")).unwrap(),
        Some("-novid -high".to_string())
    );
    assert_eq!(
        get_vdf_value(expected, &cross_parser_pfad("1091500", "LaunchOptions")).unwrap(),
        Some(CROSS_NEU_LAUNCH.to_string())
    );
}

const MAPPING_PATH: [&str; 5] = [
    "InstallConfigStore",
    "Software",
    "Valve",
    "Steam",
    "CompatToolMapping",
];

#[test]
fn extract_vdf_block_behaelt_nur_das_mapping() {
    let text = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"ConnectCache\"\n\t\t\t\t{\n\t\t\t\t\t\"a1b2\"\t\t\"geheim\"\n\t\t\t\t}\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t\t\"620\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"GE-Proton9-1\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t\t\"Accounts\"\n\t\t\t\t{\n\t\t\t\t\t\"user\"\t\t\"x\"\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";
    let extracted = extract_vdf_block(text, &MAPPING_PATH).unwrap();
    assert!(!extracted.contains("geheim"), "{extracted}");
    assert!(!extracted.contains("Accounts"), "{extracted}");
    let mut name_path = MAPPING_PATH.to_vec();
    name_path.extend(["620", "name"]);
    assert_eq!(
        get_vdf_value(&extracted, &name_path).unwrap(),
        Some("GE-Proton9-1".to_string())
    );
}

#[test]
fn extract_vdf_block_ohne_mapping_liefert_leeres_geruest() {
    let text = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"ConnectCache\"\t\"geheim\"\n\t}\n}\n";
    let extracted = extract_vdf_block(text, &MAPPING_PATH).unwrap();
    assert!(!extracted.contains("geheim"), "{extracted}");
    assert_eq!(tokenize(&extracted).unwrap().len(), 12);
}

#[test]
fn extract_vdf_block_lehnt_kaputte_datei_ab() {
    assert!(extract_vdf_block("\"InstallConfigStore\"\n{\n\t\"a\"\t\"b\n", &MAPPING_PATH).is_err());
    // ein leerer pfad: der wrapper reicht den leeren pfad als ein-elementige
    // liste an `extract_vdf_blocks` weiter, das ihn codiert ablehnt
    // (Befund 13).
    assert_eq!(
        extract_vdf_block("x", &[]).unwrap_err(),
        errcode::AppError::with_detail(errcode::INVALID_ID, "empty path")
    );
}

#[test]
fn cross_parser_mapping_ist_echter_rust_output() {
    // vertragstest S-03: tests/core/compatTools.test.ts liest genau diese
    // datei mit parseCompatToolMapping zurück.
    let input = include_str!("../../../tests/fixtures/cross-parser-config-input.vdf");
    let expected = include_str!("../../../tests/fixtures/cross-parser-mapping-expected.vdf");
    assert_eq!(extract_vdf_block(input, &MAPPING_PATH).unwrap(), expected);
}

// F5.4: Steam legt die zuordnung in zwei layouts ab; beide werden in einem
// tokenize-lauf aus derselben datei gelesen. Das flache layout beginnt beim
// root-knoten `Software`, das klassische bei `InstallConfigStore`.
const MAPPING_PATH_FLACH: [&str; 4] = ["Software", "Valve", "Steam", "CompatToolMapping"];
const MAPPING_PATHS: [&[&str]; 2] = [&MAPPING_PATH, &MAPPING_PATH_FLACH];

// `pub(crate)`: `environment_io::tests` prüft mit demselben text den vertrag von
// `reduce_compat_config` gegen tests/fixtures/cross-parser-mapping-both-layouts.vdf.
// Der text stand vorher wortgleich in beiden testdateien (Befund 12).
pub(crate) const BEIDE_LAYOUTS: &str = r#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"ConnectCache"
				{
					"a1b2"		"geheim"
				}
				"CompatToolMapping"
				{
					"620"
					{
						"name"		"GE-Proton9-1"
					}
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
				"730"
				{
					"name"		"proton_experimental"
				}
			}
		}
	}
}
"#;

fn root_keys(text: &str) -> Vec<String> {
    let tokens = tokenize(text).unwrap();
    scan_entries(&tokens, 0, tokens.len())
        .unwrap()
        .iter()
        .map(|entry| match &entry.key.kind {
            TokenKind::String(key) => key.clone(),
            other => panic!("root-key ist kein string: {other:?}"),
        })
        .collect()
}

#[test]
fn extract_vdf_blocks_liest_beide_layouts_in_einem_text() {
    let extracted = extract_vdf_blocks(BEIDE_LAYOUTS, &MAPPING_PATHS).unwrap();

    // fremde teilbäume fallen weiter weg, beide mappings bleiben
    assert!(!extracted.contains("geheim"), "{extracted}");
    assert!(!extracted.contains("ConnectCache"), "{extracted}");
    assert_eq!(extracted.matches("\"CompatToolMapping\"").count(), 2);
    assert_eq!(extracted.matches("\"InstallConfigStore\"").count(), 1);
    assert_eq!(extracted.matches("\"Software\"").count(), 2);

    // das verbundene dokument ist mit beiden root-knoten parsebar: der
    // gemeinsame tokenizer liest genau diese zwei wurzeln in fester reihenfolge
    assert_eq!(
        root_keys(&extracted),
        vec!["InstallConfigStore".to_string(), "Software".to_string()]
    );

    // und jeder wert ist über seinen eigenen root-knoten erreichbar
    let mut klassisch = MAPPING_PATH.to_vec();
    klassisch.extend(["620", "name"]);
    assert_eq!(
        get_vdf_value(&extracted, &klassisch).unwrap(),
        Some("GE-Proton9-1".to_string())
    );
    let mut flach = MAPPING_PATH_FLACH.to_vec();
    flach.extend(["730", "name"]);
    assert_eq!(
        get_vdf_value(&extracted, &flach).unwrap(),
        Some("proton_experimental".to_string())
    );
}

#[test]
fn extract_vdf_blocks_fehlende_bloecke_bleiben_leere_gerueste() {
    let text = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"ConnectCache\"\t\"geheim\"\n\t}\n}\n";
    let extracted = extract_vdf_blocks(text, &MAPPING_PATHS).unwrap();
    assert!(!extracted.contains("geheim"), "{extracted}");
    assert!(!extracted.contains("CompatToolMapping"), "{extracted}");
    // beide layouts bleiben als gerüst ihrer vorfahren stehen: 4 vorfahren
    // (InstallConfigStore) und 3 vorfahren (Software) ergeben je String/Open/
    // Close 12 + 9 tokens.
    assert_eq!(tokenize(&extracted).unwrap().len(), 21);
    assert_eq!(
        root_keys(&extracted),
        vec!["InstallConfigStore".to_string(), "Software".to_string()]
    );
    assert_eq!(
        get_vdf_value(&extracted, &MAPPING_PATH_FLACH).unwrap(),
        None
    );
}

#[test]
fn extract_vdf_blocks_mit_einem_pfad_gleicht_dem_wrapper() {
    let einzel = extract_vdf_block(BEIDE_LAYOUTS, &MAPPING_PATH).unwrap();
    assert_eq!(
        extract_vdf_blocks(BEIDE_LAYOUTS, &[&MAPPING_PATH]).unwrap(),
        einzel
    );
}

#[test]
fn extract_vdf_blocks_lehnt_kaputte_datei_ab() {
    // ein tokenize-lauf für alle pfade: ein kaputter text wirft, auch wenn der
    // erste pfad für sich genommen auffindbar wäre.
    assert!(extract_vdf_blocks("\"Software\"\n{\n\t\"a\"\t\"b\n", &MAPPING_PATHS).is_err());
    // ein leerer pfad in der liste ist ebenso ein aufruferfehler; der code
    // nennt den grund (Befund 13).
    assert_eq!(
        extract_vdf_blocks(BEIDE_LAYOUTS, &[&[] as &[&str]]).unwrap_err(),
        errcode::AppError::with_detail(errcode::INVALID_ID, "empty path")
    );
}

// P12a: token- und tiefen-cap. ein token braucht mindestens ein byte, deshalb
// liegt der token-cap bei der halben textlänge plus kopfraum für dateien, in
// denen trennzeichen und token gleich viele bytes belegen.
const GROESSTE_FIXTURE: &str = include_str!("../../../tests/fixtures/text-vdf-golden.vdf");

#[test]
fn tokenize_laesst_die_groesste_fixture_unter_dem_cap() {
    let tokens = tokenize(GROESSTE_FIXTURE).unwrap();
    assert_eq!(tokens.len(), 39);
}

#[test]
fn tokenize_deckelt_die_tokenmenge() {
    // "{}" liefert ein token je byte: 16 paare liegen exakt am cap, 17
    // überschreiten ihn.
    assert!(tokenize(&"{}".repeat(16)).is_ok());
    assert_eq!(
        tokenize(&"{}".repeat(17)).unwrap_err(),
        errcode::AppError::with_detail(errcode::SIZE_LIMIT, "vdf token limit")
    );
    // der dichteste legitime strom (zwei ein-byte-tokens je vier bytes) bleibt
    // durch den kopfraum unter dem cap.
    let dicht = "a b ".repeat(64);
    assert_eq!(tokenize(&dicht).unwrap().len(), 128);
}

/// `depth` verschachtelungsebenen als eine wurzelkette.
fn verschachtelt(depth: usize) -> String {
    let mut text = String::new();
    for level in 0..depth {
        text.push_str(&format!("\"L{level}\"\n{{\n"));
    }
    text.push_str("\t\"Blatt\"\t\t\"x\"\n");
    for _ in 0..depth {
        text.push_str("}\n");
    }
    text
}

#[test]
fn scan_entries_deckelt_die_tiefe() {
    let flach = verschachtelt(MAX_DEPTH);
    let tokens = tokenize(&flach).unwrap();
    assert!(
        scan_entries(&tokens, 0, tokens.len()).is_ok(),
        "MAX_DEPTH ebenen sind erlaubt"
    );

    let tief = verschachtelt(MAX_DEPTH + 1);
    let tokens = tokenize(&tief).unwrap();
    let limit = errcode::AppError::with_detail(errcode::SIZE_LIMIT, "vdf depth limit");
    assert_eq!(scan_entries(&tokens, 0, tokens.len()).unwrap_err(), limit);
    // der gemeinsame walker meldet denselben abbruch für find_entry
    assert_eq!(
        find_entry(&tokens, 0, tokens.len(), "NichtDa").unwrap_err(),
        limit
    );
}

#[test]
fn scan_und_find_brechen_bei_kaputten_eingaben_gleich_ab() {
    // ein walker für beide leser: derselbe strukturbruch ergibt dieselbe
    // meldung, egal ob gesammelt oder gesucht wird.
    for text in [
        "\"A\"\t\t\"1\"\n\"Kaputt\"\n",
        "\"A\"\n{\n\t\"B\"\t\t\"1\"\n",
        "{ \"A\"\t\t\"1\" }",
        "\"A\" }",
    ] {
        let tokens = tokenize(text).unwrap();
        let scan = scan_entries(&tokens, 0, tokens.len()).unwrap_err();
        let find = find_entry(&tokens, 0, tokens.len(), "NichtDa").unwrap_err();
        assert_eq!(find, scan, "kaputte eingabe {text:?}");
    }
}

#[test]
fn find_entry_bricht_beim_treffer_ab() {
    // der treffer steht vor dem defekt: wer sucht, hört beim treffer auf; wer
    // sammelt, läuft weiter und meldet.
    let text = "\"A\"\t\t\"1\"\n\"Kaputt\"\n";
    let tokens = tokenize(text).unwrap();
    assert_eq!(
        scan_entries(&tokens, 0, tokens.len()).unwrap_err(),
        errcode::AppError::with_detail(errcode::UNREADABLE, "key \"Kaputt\" has no value")
    );
    let entry = find_entry(&tokens, 0, tokens.len(), "a").unwrap().unwrap();
    assert_eq!(entry.value.kind, TokenKind::String("1".to_string()));
}

#[test]
fn extract_vdf_blocks_lehnt_leere_pfadliste_ab() {
    // Befund 13: eine leere pfadliste war vorher ein stiller erfolg (`""`) und
    // damit nicht von "kein Mapping in der Datei" zu unterscheiden.
    assert_eq!(
        extract_vdf_blocks(BEIDE_LAYOUTS, &[]).unwrap_err(),
        errcode::AppError::with_detail(errcode::INVALID_ID, "empty path list")
    );
    // die ablehnung greift vor dem tokenize-lauf: auch ein kaputter text
    // meldet den aufruferfehler, nicht einen lesefehler.
    assert_eq!(
        extract_vdf_blocks("\"Software\"\n{\n\t\"a\"\t\"b\n", &[]).unwrap_err(),
        errcode::AppError::with_detail(errcode::INVALID_ID, "empty path list")
    );
}

#[test]
fn extract_loginusers_most_recent_behaelt_nur_numerische_ids_und_most_recent() {
    let raw = r#""users"
{
	"76561198000000001"
	{
		"AccountName"		"geheimer_login"
		"PersonaName"		"Spieler"
		"MostRecent"		"1"
		"Timestamp"		"1700000000"
	}
	"nicht_numerisch"
	{
		"AccountName"		"fremder"
		"MostRecent"		"1"
	}
	"76561198000000002"
	{
		"AccountName"		"zweiter"
		"MostRecent"		"0"
	}
	"76561198000000003"
	{
		"AccountName"		"ohne_most_recent"
	}
}
"#;

    let reduced = extract_loginusers_most_recent(raw).unwrap();
    assert!(reduced.contains("\"76561198000000001\""), "{reduced}");
    assert!(reduced.contains("\"76561198000000002\""), "{reduced}");
    assert!(reduced.contains("\"76561198000000003\""), "{reduced}");
    assert!(reduced.contains("\"MostRecent\""), "{reduced}");
    assert!(!reduced.contains("AccountName"), "{reduced}");
    assert!(!reduced.contains("geheimer_login"), "{reduced}");
    assert!(!reduced.contains("PersonaName"), "{reduced}");
    assert!(!reduced.contains("Spieler"), "{reduced}");
    assert!(!reduced.contains("zweiter"), "{reduced}");
    assert!(!reduced.contains("nicht_numerisch"), "{reduced}");
    assert!(!reduced.contains("ohne_most_recent"), "{reduced}");
    assert_eq!(
        get_vdf_value(&reduced, &["users", "76561198000000001", "MostRecent"]).unwrap(),
        Some("1".to_string())
    );
    assert_eq!(
        get_vdf_value(&reduced, &["users", "76561198000000002", "MostRecent"]).unwrap(),
        Some("0".to_string())
    );
    assert_eq!(
        get_vdf_value(&reduced, &["users", "76561198000000003", "MostRecent"]).unwrap(),
        None
    );

    assert_eq!(
        extract_loginusers_most_recent("\"other\" { \"k\" \"v\" }").unwrap(),
        "\"users\"\n{\n}"
    );
}
