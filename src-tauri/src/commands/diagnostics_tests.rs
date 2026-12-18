use super::*;
use crate::commands::scope::{EnvironmentSnapshot, LibraryUnavailable, LibraryUnavailableReason};
use crate::commands::test_util::wsg_fixture;
use std::path::PathBuf;

#[test]
fn test_append_log_entry() {
    let root = wsg_fixture("test_append_log");
    let log_dir = root.join("logs");

    append_log_entry(&log_dir, "info", "App gestartet").unwrap();
    append_log_entry(&log_dir, "error", "Fehler aufgetreten").unwrap();

    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();
    assert!(content.contains("[INFO] App gestartet"));
    assert!(content.contains("[ERROR] Fehler aufgetreten"));

    let _ = fs::remove_dir_all(&root);
}

/// Audit 2026-10-20, 6.1: Logdatei 0600, Logverzeichnis 0700; Bestand wird
/// beim Append nachgezogen.
#[cfg(unix)]
#[test]
fn logdatei_und_verzeichnis_sind_privat() {
    use std::os::unix::fs::PermissionsExt;
    let root = wsg_fixture("test_log_permissions");
    let log_dir = root.join("logs");
    let main_log = log_dir.join("protium.log");
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

    append_log_entry(&log_dir, "info", "erste").unwrap();
    assert_eq!(mode(&log_dir), 0o700);
    assert_eq!(mode(&main_log), 0o600);

    fs::set_permissions(&log_dir, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&main_log, fs::Permissions::from_mode(0o644)).unwrap();
    append_log_entry(&log_dir, "info", "zweite").unwrap();
    assert_eq!(mode(&log_dir), 0o700);
    assert_eq!(mode(&main_log), 0o600);
    let content = fs::read_to_string(&main_log).unwrap();
    assert!(content.contains("erste"));
    assert!(content.contains("zweite"));

    // nur verengen: ein bereits privater Modus bleibt unveraendert
    fs::set_permissions(&main_log, fs::Permissions::from_mode(0o700)).unwrap();
    append_log_entry(&log_dir, "info", "dritte").unwrap();
    assert_eq!(mode(&main_log), 0o700);

    let _ = fs::remove_dir_all(&root);
}

/// FR-2/R9: der log-helfer nutzt dieselbe modusregel. Geprueft wird direkt am
/// offenen Append-Handle: die setuid-Integration (04600/04644) deckt den
/// Helfer nicht ab, weil der Kernel setuid beim Schreiben loescht.
#[cfg(unix)]
#[test]
fn restrict_log_file_to_owner_entfernt_spezialbits() {
    use std::os::unix::fs::PermissionsExt;
    let root = wsg_fixture("test_log_helper_special");
    let log_dir = root.join("logs");
    fs::create_dir_all(&log_dir).unwrap();
    let main_log = log_dir.join("protium.log");
    fs::write(&main_log, b"").unwrap();
    fs::set_permissions(&main_log, fs::Permissions::from_mode(0o4600)).unwrap();
    let file = open_log_file(&main_log).unwrap();
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode(&main_log), 0o4600);

    restrict_log_file_to_owner(&file);

    assert_eq!(mode(&main_log), 0o600);
    let _ = fs::remove_dir_all(&root);
}

/// FR-2/R9: die Integration zieht einen Bestand mit Spezialbits auf `0600`.
#[cfg(unix)]
#[test]
fn logdatei_verliert_spezialbits_beim_append() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    for start in [0o1600, 0o2600] {
        let root = wsg_fixture(&format!("test_log_special-{start:o}"));
        let log_dir = root.join("logs");
        fs::create_dir_all(&log_dir).unwrap();
        let main_log = log_dir.join("protium.log");
        fs::write(&main_log, b"").unwrap();
        fs::set_permissions(&main_log, fs::Permissions::from_mode(start)).unwrap();

        append_log_entry(&log_dir, "info", "spezial").unwrap();

        assert_eq!(mode(&main_log), 0o600, "{start:o}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// Pin (am HEAD gruen): der Kernel loescht setuid beim Schreiben; der Pin haelt
/// den Endzustand der Integration, nicht die Wirkung des Helfers.
#[cfg(unix)]
#[test]
fn logdatei_mit_setuid_ist_nach_append_privat() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    for start in [0o4600, 0o4644] {
        let root = wsg_fixture(&format!("test_log_setuid-{start:o}"));
        let log_dir = root.join("logs");
        fs::create_dir_all(&log_dir).unwrap();
        let main_log = log_dir.join("protium.log");
        fs::write(&main_log, b"").unwrap();
        fs::set_permissions(&main_log, fs::Permissions::from_mode(start)).unwrap();

        append_log_entry(&log_dir, "info", "setuid").unwrap();

        assert_eq!(mode(&main_log), 0o600, "{start:o}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// R10-Pin: `write_log_line` legt `log_dir` ueber `ensure_private_dir` an; eine
/// Datei als `log_dir` scheitert deshalb beim Anlegen als `unavailable`.
#[test]
fn append_mit_datei_als_log_dir_ist_unavailable() {
    let root = wsg_fixture("test_log_dir_file_append");
    let blocker = root.join("blocker");
    fs::write(&blocker, b"x").unwrap();

    let error = append_log_entry(&blocker, "info", "x").unwrap_err();

    assert!(error.has_code(errcode::UNAVAILABLE), "{error}");
    let _ = fs::remove_dir_all(&root);
}

/// R10-Pin: `read_log_tail_from_dir` legt nichts an. Eine Datei als `log_dir`
/// bleibt deshalb `unreadable` (ENOTDIR beim stat), nicht `unavailable`.
#[test]
fn log_tail_mit_datei_als_log_dir_ist_unreadable() {
    let root = wsg_fixture("test_log_dir_file_tail");
    let blocker = root.join("blocker");
    fs::write(&blocker, b"x").unwrap();

    let error = read_log_tail_from_dir(&blocker).unwrap_err();

    assert!(error.has_code(errcode::UNREADABLE), "{error}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn test_rotate_logs() {
    let root = wsg_fixture("test_rotate_log");
    let log_dir = root.join("logs");
    fs::create_dir_all(&log_dir).unwrap();

    let main_log = log_dir.join("protium.log");
    // Erzeuge Datei ueber MAX_LOG_BYTES (z. B. Dummy)
    let large_data = vec![b'a'; (MAX_LOG_BYTES + 10) as usize];
    fs::write(&main_log, large_data).unwrap();

    rotate_logs_if_needed(&log_dir);
    assert!(!main_log.exists());
    assert!(log_dir.join("protium.log.1").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rotation_kaskadiert_ueber_zwei_generationen() {
    let root = wsg_fixture("test_rotate_chain");
    let log_dir = root.join("logs");
    fs::create_dir_all(&log_dir).unwrap();
    fs::write(log_dir.join("protium.log.1"), b"alt1").unwrap();
    fs::write(
        log_dir.join("protium.log"),
        vec![b'a'; (MAX_LOG_BYTES + 1) as usize],
    )
    .unwrap();

    rotate_logs_if_needed(&log_dir);
    assert!(log_dir.join("protium.log.1").exists());
    assert_eq!(fs::read(log_dir.join("protium.log.2")).unwrap(), b"alt1");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn log_tail_liest_den_schluss_und_ist_bei_fehlender_datei_leer() {
    let root = wsg_fixture("test_log_tail");
    let log_dir = root.join("logs");
    assert_eq!(read_log_tail_from_dir(&log_dir).unwrap(), "");

    fs::create_dir_all(&log_dir).unwrap();
    append_log_entry(&log_dir, "info", "erste zeile").unwrap();
    append_log_entry(&log_dir, "error", "zweite zeile").unwrap();

    let tail = read_log_tail_from_dir(&log_dir).unwrap();
    assert!(tail.contains("erste zeile"));
    assert!(tail.contains("zweite zeile"));

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn log_tail_lehnt_symlink_ab() {
    let root = wsg_fixture("test_log_tail_symlink");
    let log_dir = root.join("logs");
    fs::create_dir_all(&log_dir).unwrap();
    fs::write(root.join("echt.log"), b"x").unwrap();
    std::os::unix::fs::symlink(root.join("echt.log"), log_dir.join("protium.log")).unwrap();

    assert_eq!(
        read_log_tail_from_dir(&log_dir).unwrap_err(),
        errcode::AppError::new(errcode::BLOCKED)
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn log_tail_startet_nicht_mitten_in_einer_utf8_sequenz() {
    // Die tail-grenze liegt auf einer beliebigen byteposition. Beginnt sie
    // im zweiten byte eines mehrbytezeichens, darf der read nicht scheitern.
    let root = wsg_fixture("test_log_tail_utf8");
    let log_dir = root.join("logs");
    fs::create_dir_all(&log_dir).unwrap();
    let tail_bytes = usize::try_from(MAX_LOG_TAIL_BYTES).unwrap();
    let rest = format!("\n{}\n", "y".repeat(tail_bytes - 3));
    assert_eq!(rest.len(), tail_bytes - 1);
    let mut content = "x".repeat(10);
    content.push('ä');
    content.push_str(&rest);
    fs::write(log_dir.join("protium.log"), &content).unwrap();

    let start = content.len() - tail_bytes;
    assert_eq!(
        start, 11,
        "die grenze muss in der mitte des mehrbytezeichens liegen"
    );

    let tail = read_log_tail_from_dir(&log_dir).unwrap();
    assert!(tail.starts_with('y'), "tail beginnt mitten im zeichen");
    assert!(!tail.contains('\u{FFFD}'));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn append_hinterlaesst_auch_beim_wechselnden_aufrufer_genau_eine_zeile() {
    // Serialisierung: parallele Appends duerfen sich nicht verzahnen.
    let root = wsg_fixture("test_log_serialized");
    let log_dir = root.join("logs");
    let mut handles = Vec::new();
    for index in 0..4 {
        let dir = log_dir.clone();
        handles.push(std::thread::spawn(move || {
            append_log_entry(&dir, "info", &format!("zeile-{index}")).unwrap();
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }

    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();
    assert_eq!(content.lines().count(), 4);
    for index in 0..4 {
        assert!(content.contains(&format!("[INFO] zeile-{index}")));
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn panic_pfad_blockiert_nicht_wenn_die_sperre_gehalten_wird() {
    // Der Hook laeuft im panischen Thread; haelt der die Sperre, darf er
    // nicht darauf warten. try_lock schreibt die zeile trotzdem.
    let root = wsg_fixture("test_log_panic_lock");
    let log_dir = root.join("logs");
    let guard = lock_log();
    append_panic_entry(&log_dir, "panic: test");
    drop(guard);

    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();
    assert!(content.contains("panic: test"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn log_redigiert_home_pfade_und_laesst_den_rest_stehen() {
    let with_home = redact_log_text(
        "unreadable: /home/nutzer/.local/share/Steam/config/config.vdf: Permission denied",
        Some("/home/nutzer"),
        None,
        None,
        &[],
    );
    assert!(with_home.starts_with("unreadable: ~/.local/share/Steam"));
    assert!(with_home.ends_with("Permission denied"));
    assert!(!with_home.contains("/home/nutzer"));

    // ohne bekanntes home bleibt die zeile unverändert
    let without_home = redact_log_text("unreadable: /srv/steam/x", None, None, None, &[]);
    assert_eq!(without_home, "unreadable: /srv/steam/x");
}

#[test]
fn log_redigiert_account_id_kanonisches_home_und_medienpfad() {
    let account = "98765432109876543";
    let text = format!(
        "unreadable: /home/nutzer/.local/share/Steam/config.vdf and \
         /var/home/nutzer/.steam/steam/userdata/{account}/config and \
         /run/media/nutzer/SteamLibrary and /media/nutzer/games: Permission denied"
    );
    let redacted = redact_log_text(
        &text,
        Some("/home/nutzer"),
        Some("/var/home/nutzer"),
        Some("nutzer"),
        &[],
    );
    assert_eq!(
        redacted,
        "unreadable: ~/.local/share/Steam/config.vdf and \
         ~/.steam/steam/userdata/<redacted>/config and \
         /run/media/~/SteamLibrary and /media/~/games: Permission denied"
    );
    assert!(!redacted.contains(account));
    assert!(!redacted.contains("nutzer"));
}

#[test]
fn home_maske_trifft_nur_ganze_pfadsegmente() {
    let text = "/home/user /home/user/x /home/user2/x /home/useraccount /home/user.alt /home/userä";
    let expected = "~ ~/x /home/user2/x /home/useraccount /home/user.alt /home/userä";
    for home in ["/home/user", "/home/user/"] {
        assert_eq!(
            redact_log_text(text, Some(home), None, None, &[]),
            expected,
            "{home}"
        );
    }
}

#[test]
fn root_oder_leeres_home_maskiert_nichts() {
    let text = "/home/user/x /";
    for home in ["/", "//", "", "home/user"] {
        assert_eq!(
            redact_log_text(text, Some(home), Some(home), None, &[]),
            text
        );
    }
}

#[test]
fn kanonisches_home_folgt_denselben_segmentregeln() {
    let text = "/var/home/user/x /home/user /var/home/user2/x /var/home/useraccount";
    let redacted = redact_log_text(text, Some("/home/user"), Some("/var/home/user/"), None, &[]);
    assert_eq!(redacted, "~/x ~ /var/home/user2/x /var/home/useraccount");
}

#[test]
fn home_an_der_kuerzungsgrenze_wird_vor_dem_kuerzen_maskiert() {
    // vorher gekürzt endete die zeile auf `/home/us`; der name wäre halb sichtbar.
    let prefix = format!("{} ", "ä".repeat(MAX_LOG_MESSAGE_CHARS - 9));
    let message = format!("{prefix}/home/user/x");
    let cleaned = clean_log_message(&message, Some("/home/user"), None, None, &[]);
    assert_eq!(cleaned, format!("{prefix}~/x"));

    let long = format!("{}/home/user", "ä".repeat(MAX_LOG_MESSAGE_CHARS));
    let cleaned = clean_log_message(&long, Some("/home/user"), None, None, &[]);
    assert_eq!(cleaned, "ä".repeat(MAX_LOG_MESSAGE_CHARS));
}

#[test]
fn root_home_trifft_keinen_medienpfad_desselben_nutzers() {
    let text = "/root/.steam /run/media/root/lib /media/root/lib /srv/root/x";
    let redacted = redact_log_text(text, Some("/root"), Some("/root"), Some("root"), &[]);
    assert_eq!(
        redacted,
        "~/.steam /run/media/~/lib /media/~/lib /srv/root/x"
    );
}

#[test]
fn punkt_am_satzende_beendet_home_und_account_id() {
    let text = "liegt unter /home/user. Account userdata/123. Ende /home/user.alt";
    let redacted = redact_log_text(text, Some("/home/user"), None, None, &[]);
    assert_eq!(
        redacted,
        "liegt unter ~. Account userdata/<redacted>. Ende /home/user.alt"
    );
    assert_eq!(
        redact_log_text("/home/user...", Some("/home/user"), None, None, &[]),
        "~..."
    );
}

#[test]
fn sehr_lange_nachricht_wird_vorgekuerzt_und_vorne_maskiert() {
    let message = format!("/home/user/x {}", "a".repeat(100 * MAX_LOG_MESSAGE_CHARS));
    let cleaned = clean_log_message(&message, Some("/home/user"), None, None, &[]);
    assert_eq!(cleaned.chars().count(), MAX_LOG_MESSAGE_CHARS);
    assert!(cleaned.starts_with("~/x a"), "{}", &cleaned[..20]);
}

#[test]
fn log_laesst_nicht_numerische_userdata_und_laengere_namen_stehen() {
    let text = "userdata/not-an-id /run/media/nutzer2/x /media/nutzer2/y";
    let redacted = redact_log_text(text, None, None, Some("nutzer"), &[]);
    assert_eq!(redacted, text);
}

#[test]
fn log_fixture_zeigt_maske_statt_account_id() {
    let root = wsg_fixture("test_log_redact_account");
    let log_dir = root.join("logs");
    let account = "98765432109876543";
    let home = std::env::var("HOME").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    let canonical = canonical_home_path(Some(home.as_str())).unwrap_or_default();
    let mut message = format!("userdata/{account}/config: Permission denied");
    if home.starts_with('/') {
        message = format!("{home}/.steam/steam/{message}");
    }
    if canonical.starts_with('/') {
        message = format!("{canonical}/.steam {message}");
    }
    if maskable_user(&user) {
        message = format!("/run/media/{user}/lib /media/{user}/lib {message}");
    }

    append_log_entry(&log_dir, "warn", &message).unwrap();
    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();

    assert!(!content.contains(account), "{content}");
    assert!(content.contains("userdata/<redacted>"), "{content}");
    assert!(content.contains("Permission denied"), "{content}");
    if home.starts_with('/') {
        assert!(!content.contains(&home), "{content}");
    }
    if canonical.starts_with('/') {
        assert!(!content.contains(&canonical), "{content}");
    }
    if maskable_user(&user) {
        assert!(
            !content.contains(&format!("/run/media/{user}")),
            "{content}"
        );
        assert!(!content.contains(&format!("/media/{user}")), "{content}");
        assert!(content.contains("/run/media/~/lib"), "{content}");
        assert!(content.contains("/media/~/lib"), "{content}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unbekanntes_level_wird_info_und_nachricht_gekuerzt() {
    let root = wsg_fixture("test_log_level");
    let log_dir = root.join("logs");
    let lang = format!("{}\nzweite zeile", "x".repeat(MAX_LOG_MESSAGE_CHARS + 50));

    append_log_entry(&log_dir, "verbose", &lang).unwrap();

    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();
    assert!(content.contains("[INFO]"));
    assert_eq!(content.lines().count(), 1);
    assert!(content.chars().count() <= MAX_LOG_MESSAGE_CHARS + 40);

    let _ = fs::remove_dir_all(&root);
}

/// S-13: Alle C0-/DEL-/C1-Steuerzeichen werden einheitlich durch `' '` ersetzt,
/// damit Log-Injection (CR/ANSI/NEL) unterbleibt und `MAX_LOG_MESSAGE_CHARS` gilt.
#[test]
fn clean_log_message_ersetzt_alle_steuerzeichen_und_haelt_limit() {
    let message = "a\rb\nc\td\0e\x1b[31mf\x7fg\u{0085}h";
    let cleaned = clean_log_message(message, None, None, None, &[]);
    assert_eq!(cleaned, "a b c d e [31mf g h");
    assert!(!cleaned.chars().any(char::is_control), "{cleaned:?}");

    let long = format!("{}\r\n\x1b[31mrest", "x".repeat(MAX_LOG_MESSAGE_CHARS - 2));
    let bounded = clean_log_message(&long, None, None, None, &[]);
    assert_eq!(bounded.chars().count(), MAX_LOG_MESSAGE_CHARS);
    assert!(!bounded.chars().any(char::is_control), "{bounded:?}");
    assert_eq!(
        bounded,
        format!("{}  ", "x".repeat(MAX_LOG_MESSAGE_CHARS - 2))
    );
}

/// S-13: Externe Library-Wurzeln werden an Segmentgrenzen zu `<library>`
/// maskiert (längster Präfix zuerst); `$HOME`-Libraries bleiben `~/...`.
#[test]
fn redact_log_text_maskiert_externe_library_wurzeln_an_segmentgrenzen() {
    let roots = [
        "/mnt/games/SteamLibrary",
        "/data/alice/lib/",
        "/",
        "//",
        "",
        "relative/lib",
    ];
    let text = "a /mnt/games/SteamLibrary/steamapps b /mnt/games/SteamLibrary2/steamapps \
                c /data/alice/lib/compatdata d /etc/hosts e relative/lib/x \
                f /mnt/games/SteamLibrary/userdata/98765/config";
    let redacted = redact_log_text(text, None, None, None, &roots);
    assert_eq!(
        redacted,
        "a <library>/steamapps b /mnt/games/SteamLibrary2/steamapps \
         c <library>/compatdata d /etc/hosts e relative/lib/x \
         f <library>/userdata/<redacted>/config"
    );

    // Längster Präfix zuerst (mit Duplikat)
    let nested = redact_log_text(
        "/mnt/games/SteamLibrary/steamapps /mnt/games/other",
        None,
        None,
        None,
        &[
            "/mnt/games",
            "/mnt/games/SteamLibrary",
            "/mnt/games/SteamLibrary",
        ],
    );
    assert_eq!(nested, "<library>/steamapps <library>/other");

    // Library im `$HOME` bleibt `~/...`, weil Home-Maskierung zuerst läuft.
    let in_home = redact_log_text(
        "/home/alice/.local/share/Steam/steamapps",
        Some("/home/alice"),
        None,
        None,
        &["/home/alice/.local/share/Steam"],
    );
    assert_eq!(in_home, "~/.local/share/Steam/steamapps");

    // Ohne gesetztes `USER` maskiert `library_roots` den `/run/media`-Pfad trotzdem.
    let media_without_user = redact_log_text(
        "unreadable: /run/media/alice/SteamLibrary/steamapps/compatdata",
        None,
        None,
        None,
        &["/run/media/alice/SteamLibrary"],
    );
    assert_eq!(
        media_without_user,
        "unreadable: <library>/steamapps/compatdata"
    );
    assert!(!media_without_user.contains("alice"));
}

/// S-13: Integrationstest für `append_log_entry_with_roots` belegt einzeiligen
/// Log-Eintrag ohne CR/ESC und ohne externen Library-Pfad.
#[test]
fn append_log_entry_with_roots_schreibt_einzeilig_und_ohne_externe_library() {
    let root = wsg_fixture("test_log_roots_and_control");
    let log_dir = root.join("logs");

    append_log_entry_with_roots(
        &log_dir,
        "warn",
        "fail /mnt/games/SteamLibrary/steamapps\r\n\x1b[31mfake [INFO] line",
        &["/mnt/games/SteamLibrary"],
    )
    .unwrap();

    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 1, "{content}");
    let line = lines[0];
    assert!(!line.contains('\r'), "{line:?}");
    assert!(!line.contains('\x1b'), "{line:?}");
    assert!(!line.chars().any(char::is_control), "{line:?}");
    assert!(!line.contains("/mnt/games/SteamLibrary"), "{line}");
    assert!(line.contains("[WARN]"), "{line}");
    assert!(line.contains("<library>/steamapps"), "{line}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn snapshot_library_roots_sammelt_verfuegbare_und_unverfuegbare_libraries() {
    let empty = EnvironmentState::default();
    assert!(snapshot_library_roots(&empty).is_empty());

    let mut snapshot = EnvironmentSnapshot::for_test(
        PathBuf::from("/home/alice/.local/share/Steam"),
        vec![PathBuf::from("/mnt/games/SteamLibrary")],
        vec![],
        PathBuf::from("/tmp/cache"),
        PathBuf::from("/tmp/config"),
    );
    snapshot.unavailable_libraries.push(LibraryUnavailable {
        path: "/data/alice/lib".to_string(),
        reason: LibraryUnavailableReason::PathMissing,
    });
    let state = EnvironmentState::for_test(snapshot);

    assert_eq!(
        snapshot_library_roots(&state),
        vec![
            "/mnt/games/SteamLibrary".to_string(),
            "/data/alice/lib".to_string(),
        ]
    );
}

#[test]
fn s13_media_segment_ohne_user_und_panic_hook_maskiert_benutzernamen() {
    let redacted = redact_log_text(
        "err /run/media/alice/Stick/file /media/bob/disk unter /run/media/carol.",
        None,
        None,
        None,
        &[],
    );
    assert_eq!(
        redacted,
        "err /run/media/~/Stick/file /media/~/disk unter /run/media/~."
    );

    // Bekannte Library-Wurzeln greifen VOR generischer Medien-Maskierung (Reihenfolge).
    let with_root = redact_log_text(
        "unreadable: /run/media/alice/SteamLibrary/steamapps/compatdata /media/bob/other",
        None,
        None,
        None,
        &["/run/media/alice/SteamLibrary"],
    );
    assert_eq!(
        with_root,
        "unreadable: <library>/steamapps/compatdata /media/~/other"
    );

    // Nicht-Segmente, Relativsegmente und bereits maskiertes `~` bleiben unangetastet.
    let edge = redact_log_text(
        "/foo/media/alice/x /media/./x /media/../x /media/~/x /run/media/",
        None,
        None,
        None,
        &[],
    );
    assert_eq!(
        edge,
        "/foo/media/alice/x /media/./x /media/../x /media/~/x /run/media/"
    );

    // Unmaskierbares USER fällt ebenfalls auf den generischen Fallback zurück.
    let bad_user = redact_log_text("/run/media/alice/Stick", None, None, Some(".."), &[]);
    assert_eq!(bad_user, "/run/media/~/Stick");

    // Lockfreier Panic-Hook (`library_roots = &[]`): bei gesetztem `USER` maskiert
    // Option A genau diesen Namen, ohne `USER` greift der generische Fallback.
    let panic_no_user = clean_log_message(
        "panic at /run/media/alice/Stick/file",
        None,
        None,
        None,
        &[],
    );
    assert_eq!(panic_no_user, "panic at /run/media/~/Stick/file");

    let root = wsg_fixture("test_panic_media_redact");
    let log_dir = root.join("logs");
    let current_user = std::env::var("USER")
        .ok()
        .filter(|value| maskable_user(value));
    let sample_name = current_user.as_deref().unwrap_or("alice");
    append_panic_entry(
        &log_dir,
        &format!("panic at /run/media/{sample_name}/Stick/file"),
    );
    let content = fs::read_to_string(log_dir.join("protium.log")).unwrap();
    assert!(!content.contains(sample_name), "{content}");
    assert!(content.contains("/run/media/~/Stick/file"), "{content}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn run_chained_calls_first_then_second() {
    let order = std::cell::RefCell::new(Vec::new());
    run_chained(
        "boom",
        |info| order.borrow_mut().push(format!("first:{info}")),
        |info| order.borrow_mut().push(format!("second:{info}")),
    );
    assert_eq!(*order.borrow(), vec!["first:boom", "second:boom"]);
}

/// Der installierte Hook verkettet den vorherigen Hook. Der Pin liest
/// den Quelltext, weil `set_hook` prozessweit gilt und die Tests parallel
/// laufen. Er schlägt an, wenn `take_hook()` fehlt, die Argumente von
/// `run_chained` vertauscht sind oder der Aufruf des alten Hooks entfällt.
#[test]
fn install_panic_hook_verkettet_den_vorherigen_hook() {
    let body = crate::commands::test_util::funktion_body(
        include_str!("diagnostics.rs"),
        "pub fn install_panic_hook(",
    );

    let taken = body.find("take_hook()").expect("kein take_hook()");
    let installed = body.find("set_hook(").expect("kein set_hook(");
    assert!(
        taken < installed,
        "der vorherige Hook muss vor set_hook genommen werden"
    );

    let chained = body.find("run_chained(").expect("kein run_chained(");
    let logged = body
        .find("append_panic_entry(")
        .expect("kein append_panic_entry(");
    let previous_called = body
        .rfind("previous(panic_info)")
        .expect("der vorherige Hook wird nicht aufgerufen");
    assert!(
        chained < logged && logged < previous_called,
        "der vorherige Hook muss nach dem Log-Eintrag laufen: {body}"
    );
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
    assert!(
        !production.contains("let _ = root"),
        "der Produktionspfad trägt eine ungenutzte Probe-Wurzel"
    );
}
