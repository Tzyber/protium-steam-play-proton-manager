use super::*;
use crate::commands::test_util::{production_source, wsg_env, wsg_fixture};

#[test]
fn write_gate_bleibt_crash_durable_gesichert() {
    // statischer schutz: die dokumentierte write-gate-garantie (atomarer
    // rename PLUS durable inhalte) darf nicht still auf temp+rename
    // ohne fsync zurückfallen. seit N1 muss die sequenz zusätzlich
    // descriptorgebunden sein: keine pfadbasierten operationen mehr.
    // das gate lebt in write_gate.rs, die aufrufer in steam.rs; die
    // einmaligkeitsprüfungen laufen über beide, damit eine kopie in einem
    // aufrufer nicht unbemerkt bleibt.
    let production = [
        production_source(include_str!("write_gate.rs")),
        production_source(include_str!("steam.rs")),
    ]
    .concat();
    let persist_body = production
        .split("fn persist_atomic_with_ops")
        .nth(1)
        .expect("persist_atomic_with_ops must exist in production source")
        .split("fn persist_atomic<")
        .next()
        .expect("persist_atomic_with_ops must be defined before persist_atomic");

    let tmp_sync = persist_body.find("(ops.sync_file)(&mut file)");
    let check = persist_body.find("(ops.before_rename)()");
    let rename = persist_body.find("(ops.rename)(dir_fd, tmp_name, dir_fd, target_name)");
    assert!(
        tmp_sync.is_some() && check.is_some() && rename.is_some(),
        "temp-sync, letzte prüfung und rename müssen vorhanden sein"
    );
    assert!(
        tmp_sync.unwrap() < rename.unwrap(),
        "temp-sync muss vor dem rename laufen"
    );
    assert!(
        tmp_sync.unwrap() < check.unwrap(),
        "temp-sync muss vor der letzten prüfung laufen"
    );
    assert!(
        check.unwrap() < rename.unwrap(),
        "die letzte prüfung muss unmittelbar vor dem rename laufen"
    );
    assert!(
        persist_body.contains("(ops.sync_parent)(dir_fd)"),
        "parent-fsync muss über den gebundenen deskriptor laufen"
    );
    assert!(
        persist_body.contains("fd::create_exclusive_at") && persist_body.contains("fd::unlink_at"),
        "temp-anlage und aufräumen müssen über die deskriptor-helfer laufen"
    );
    for verboten in ["fs::File::create", "fs::rename", "fs::remove_file"] {
        assert!(
            !persist_body.contains(verboten),
            "pfadbasierte operation im persist-pfad: {verboten}"
        );
    }
    // beide write-pfade laufen durch die gemeinsame pipeline (R-04), die die
    // persist-sequenz genau einmal enthält
    assert_eq!(
        production
            .matches("let write_result = persist_atomic(")
            .count(),
        1,
        "die persist-sequenz darf nur einmal im quelltext stehen"
    );
    // backup ist ebenfalls sync_alled (darf den stromausfall nicht als leere kopie überleben)
    assert!(
        production.contains("and_then(|()| file.sync_all())"),
        "backup-write muss sync_all enthalten"
    );
    assert!(
        production.contains("sync_directory(dir_fd.as_raw_fd())"),
        "backup-directory-entry muss über den gebundenen descriptor synchronisiert werden"
    );
    assert!(
        production.contains("let mut sync_directory = sync_dir_fd"),
        "produktiver backup-pfad muss den echten descriptor-fsync verwenden"
    );
    // die deskriptor-helfer selbst liegen in fd.rs; neu angelegte verzeichnisse
    // syncen ihren parent, und der directory-fsync ist kein follow-open
    let fd_source = include_str!("fd.rs");
    assert!(
        fd_source.contains("sync_dir_fd(parent_fd)"),
        "neu angelegte verzeichnisse müssen ihren parent synchronisieren"
    );
    assert!(
        fd_source.contains("libc::fsync(fd)"),
        "directory-fsync darf nicht auf einem pfad-basierten follow-open beruhen"
    );
    let backup_call = production
        .find("write_backup_no_follow(&backup_rel, backup_dir, &original)?;")
        .expect("backup muss vor dem target-write abgeschlossen werden");
    let target_call = production
        .find("let write_result = persist_atomic(")
        .expect("target-write muss im write-gate vorhanden sein");
    assert!(
        backup_call < target_call,
        "ein backup-fehler darf keinen nachfolgenden target-write erreichen"
    );
    // Der Zielmodus kommt aus dem Original, nicht aus einer festen Zahl: sonst
    // fiele eine 0400-Config beim naechsten Write auf den Temp-Modus zurueck.
    assert!(
        production.contains("fd::config_target_mode(original_mode)"),
        "der target-write muss den modus aus dem original ableiten"
    );
    // Die Modus-Aenderung liegt zwischen Daten-fsync und Rename: davor waere
    // sie beim Aufraeumen verloren, danach zu spaet fuer den Zielmodus.
    let set_mode = persist_body
        .find("(ops.set_mode)(&mut file, target_mode)")
        .expect("set_mode muss in der persist-sequenz stehen");
    assert!(
        tmp_sync.unwrap() < set_mode && set_mode < rename.unwrap(),
        "set_mode muss nach dem daten-fsync und vor dem rename laufen"
    );
    // Metadaten brauchen einen eigenen fsync, sonst ueberlebt der Modus keinen
    // Stromausfall.
    let mode_sync = persist_body
        .rfind("(ops.sync_file)(&mut file)")
        .expect("fsync nach set_mode fehlt");
    assert!(
        set_mode < mode_sync,
        "der modus muss nach set_mode gefsynct werden"
    );
    assert!(
        mode_sync < check.unwrap(),
        "der modus-fsync muss vor der letzten prüfung laufen"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn persist_atomic_set_mode_fehler_laesst_ziel_unveraendert_und_raeumt_temp() {
    let root = wsg_fixture("persist-set-mode-error");
    let target = root.join("config.vdf");
    let tmp_name = OsStr::new(".config.vdf.tmp");
    std::fs::write(&target, "alt").unwrap();
    let dir = open_absolute_dir(&root).unwrap();

    let mut sync_calls = 0usize;
    let mut sync_file = |file: &mut std::fs::File| {
        sync_calls += 1;
        assert_eq!(
            sync_calls, 1,
            "mode-sync darf nach fehlgeschlagenem set_mode nicht erreicht werden"
        );
        file.sync_all()
    };
    let mut set_mode = |_file: &mut std::fs::File, _mode: u32| {
        Err(std::io::Error::other("injected set_mode failure"))
    };
    let mut before_rename = || -> Result<(), errcode::AppError> {
        panic!("prüfung darf nach set_mode-fehler nicht erreicht werden")
    };
    let mut rename = |_from_dir: RawFd, _from: &OsStr, _to_dir: RawFd, _to: &OsStr| {
        panic!("rename darf nach set_mode-fehler nicht erreicht werden")
    };
    let mut sync_parent =
        |_fd: RawFd| panic!("parent-sync darf nach set_mode-fehler nicht erreicht werden");

    let error = persist_atomic_with_ops(
        dir.as_raw_fd(),
        tmp_name,
        OsStr::new("config.vdf"),
        b"neu",
        0o400,
        &mut PersistOps {
            sync_file: &mut sync_file,
            set_mode: &mut set_mode,
            before_rename: &mut before_rename,
            rename: &mut rename,
            sync_parent: &mut sync_parent,
        },
    )
    .unwrap_err();

    assert_eq!(sync_calls, 1);
    assert!(matches!(error, PersistAtomicError::BeforeRename(_)));
    let app_error = error.into_app_error();
    assert!(
        app_error.has_code(errcode::UNREADABLE),
        "unexpected error: {app_error}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
    assert!(!root.join(tmp_name).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn persist_atomic_mode_sync_fehler_laesst_ziel_unveraendert_und_raeumt_temp() {
    let root = wsg_fixture("persist-mode-sync-error");
    let target = root.join("config.vdf");
    let tmp_name = OsStr::new(".config.vdf.tmp");
    std::fs::write(&target, "alt").unwrap();
    let dir = open_absolute_dir(&root).unwrap();

    let mut sync_calls = 0usize;
    let mut sync_file = |file: &mut std::fs::File| {
        sync_calls += 1;
        if sync_calls == 1 {
            file.sync_all()
        } else {
            Err(std::io::Error::other("injected mode sync failure"))
        }
    };
    let mut observed_mode = None;
    let mut set_mode = |_file: &mut std::fs::File, mode: u32| {
        observed_mode = Some(mode);
        Ok(())
    };
    let mut before_rename = || -> Result<(), errcode::AppError> {
        panic!("prüfung darf nach mode-sync-fehler nicht erreicht werden")
    };
    let mut rename = |_from_dir: RawFd, _from: &OsStr, _to_dir: RawFd, _to: &OsStr| {
        panic!("rename darf nach mode-sync-fehler nicht erreicht werden")
    };
    let mut sync_parent =
        |_fd: RawFd| panic!("parent-sync darf nach mode-sync-fehler nicht erreicht werden");

    let error = persist_atomic_with_ops(
        dir.as_raw_fd(),
        tmp_name,
        OsStr::new("config.vdf"),
        b"neu",
        0o400,
        &mut PersistOps {
            sync_file: &mut sync_file,
            set_mode: &mut set_mode,
            before_rename: &mut before_rename,
            rename: &mut rename,
            sync_parent: &mut sync_parent,
        },
    )
    .unwrap_err();

    assert_eq!(sync_calls, 2);
    assert_eq!(observed_mode, Some(0o400));
    assert!(matches!(error, PersistAtomicError::BeforeRename(_)));
    let app_error = error.into_app_error();
    assert!(
        app_error.has_code(errcode::UNREADABLE),
        "unexpected error: {app_error}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
    assert!(!root.join(tmp_name).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn persist_atomic_temp_sync_fehler_laesst_ziel_unveraendert_und_raeumt_temp() {
    let root = wsg_fixture("persist-temp-sync-error");
    let target = root.join("config.vdf");
    let tmp_name = OsStr::new(".config.vdf.tmp");
    std::fs::write(&target, "alt").unwrap();
    let dir = open_absolute_dir(&root).unwrap();

    let mut sync_file =
        |_file: &mut std::fs::File| Err(std::io::Error::other("injected temp sync failure"));
    let mut before_rename = || -> Result<(), errcode::AppError> {
        panic!("prüfung darf vor temp-sync nicht erreicht werden")
    };
    let mut rename = |_from_dir: RawFd, _from: &OsStr, _to_dir: RawFd, _to: &OsStr| {
        panic!("rename darf vor temp-sync nicht erreicht werden")
    };
    let mut sync_parent = |_fd: RawFd| panic!("parent-sync darf vor rename nicht erreicht werden");

    let error = persist_atomic_with_ops(
        dir.as_raw_fd(),
        tmp_name,
        OsStr::new("config.vdf"),
        b"neu",
        0o600,
        &mut PersistOps {
            sync_file: &mut sync_file,
            set_mode: &mut |_file, _mode| Ok(()),
            before_rename: &mut before_rename,
            rename: &mut rename,
            sync_parent: &mut sync_parent,
        },
    )
    .unwrap_err();

    assert!(matches!(error, PersistAtomicError::BeforeRename(_)));
    let app_error = error.into_app_error();
    assert!(
        app_error.has_code(errcode::UNREADABLE),
        "unexpected error: {app_error}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
    assert!(!root.join(tmp_name).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn persist_atomic_rename_fehler_laesst_ziel_unveraendert_und_raeumt_temp() {
    let root = wsg_fixture("persist-rename-error");
    let target = root.join("config.vdf");
    let tmp_name = OsStr::new(".config.vdf.tmp");
    std::fs::write(&target, "alt").unwrap();
    let dir = open_absolute_dir(&root).unwrap();

    let mut sync_file = |file: &mut std::fs::File| file.sync_all();
    let mut before_rename = || -> Result<(), errcode::AppError> { Ok(()) };
    let mut rename = |_from_dir: RawFd, _from: &OsStr, _to_dir: RawFd, _to: &OsStr| {
        Err(std::io::Error::other("injected rename failure"))
    };
    let mut sync_parent =
        |_fd: RawFd| panic!("parent-sync darf nach fehlgeschlagenem rename nicht erreicht werden");

    let error = persist_atomic_with_ops(
        dir.as_raw_fd(),
        tmp_name,
        OsStr::new("config.vdf"),
        b"neu",
        0o600,
        &mut PersistOps {
            sync_file: &mut sync_file,
            set_mode: &mut |_file, _mode| Ok(()),
            before_rename: &mut before_rename,
            rename: &mut rename,
            sync_parent: &mut sync_parent,
        },
    )
    .unwrap_err();

    assert!(matches!(error, PersistAtomicError::BeforeRename(_)));
    let app_error = error.into_app_error();
    assert!(
        app_error.has_code(errcode::UNREADABLE),
        "unexpected error: {app_error}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
    assert!(!root.join(tmp_name).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn persist_atomic_parent_sync_fehler_signalisiert_moegliche_mutation() {
    let root = wsg_fixture("persist-parent-sync-error");
    let target = root.join("config.vdf");
    let tmp_name = OsStr::new(".config.vdf.tmp");
    std::fs::write(&target, "alt").unwrap();
    let dir = open_absolute_dir(&root).unwrap();

    let mut sync_file = |file: &mut std::fs::File| file.sync_all();
    let mut before_rename = || -> Result<(), errcode::AppError> { Ok(()) };
    let mut rename = |from_dir: RawFd, from: &OsStr, to_dir: RawFd, to: &OsStr| {
        fd::rename_at(from_dir, from, to_dir, to)
    };
    let mut sync_parent = |_fd: RawFd| Err(std::io::Error::other("injected parent sync failure"));

    let error = persist_atomic_with_ops(
        dir.as_raw_fd(),
        tmp_name,
        OsStr::new("config.vdf"),
        b"neu",
        0o600,
        &mut PersistOps {
            sync_file: &mut sync_file,
            set_mode: &mut |_file, _mode| Ok(()),
            before_rename: &mut before_rename,
            rename: &mut rename,
            sync_parent: &mut sync_parent,
        },
    )
    .unwrap_err();

    assert!(matches!(error, PersistAtomicError::AfterRename(_)));
    // Der Code muss durchkommen, sonst zeigt die Oberflaeche "nichts veraendert".
    assert!(
        error.to_string().starts_with("write-may-have-applied"),
        "unexpected error: {error}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "neu");
    assert!(!root.join(tmp_name).exists());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_gate_folgt_keinem_vorbereiteten_temp_symlink() {
    // N1: der Temp-pfad ist vorhersagbar genug, um ihn vorzubereiten. O_EXCL
    // verhindert das folgen und damit das truncaten einer fremddatei.
    let root = wsg_fixture("persist-temp-symlink");
    let target = root.join("config.vdf");
    let victim = root.join("opfer.vdf");
    std::fs::write(&target, "alt").unwrap();
    std::fs::write(&victim, "opfer").unwrap();
    let link_parent = root.clone();
    PERSIST_TEMP_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move |tmp_name: &OsStr| {
            std::os::unix::fs::symlink("opfer.vdf", link_parent.join(tmp_name)).unwrap();
        }));
    });
    let mut reader = || Ok(false);
    let error = persist_atomic(&target, b"neu", 0o600, &mut reader).unwrap_err();
    PERSIST_TEMP_PROBE.with(|slot| *slot.borrow_mut() = None);

    assert!(matches!(error, PersistAtomicError::BeforeRename(_)));
    let app_error = error.into_app_error();
    assert!(
        app_error.has_code(errcode::UNREADABLE),
        "unexpected error: {app_error}"
    );
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "opfer");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
    // ziel, opferdatei und der fremde symlink bleiben liegen: einen eintrag,
    // den dieser vorgang nicht angelegt hat, räumt er auch nicht weg
    let entries: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.file_type().unwrap().is_symlink())
            .count(),
        1,
        "der vorbereitete symlink bleibt unangetastet liegen"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_gate_meldet_parent_tausch_ohne_fremdmutation() {
    // N1: der Parent wird im Bindefenster zwischen Stat und Open getauscht.
    // Die Identitätsprüfung plus O_NOFOLLOW muss fail-closed enden.
    let root = wsg_fixture("persist-parent-swap");
    let parent = root.join("steamdata");
    std::fs::create_dir_all(&parent).unwrap();
    let target = parent.join("config.vdf");
    std::fs::write(&target, "alt").unwrap();
    let moved = root.join("echt");
    let fremd = root.join("fremd");
    std::fs::create_dir_all(&fremd).unwrap();
    std::fs::write(fremd.join("config.vdf"), "fremd").unwrap();

    let (swap_parent, swap_moved, swap_fremd) = (parent.clone(), moved.clone(), fremd.clone());
    PERSIST_BIND_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::rename(&swap_parent, &swap_moved).unwrap();
            std::os::unix::fs::symlink(&swap_fremd, &swap_parent).unwrap();
        }));
    });
    let mut reader = || Ok(false);
    let error = persist_atomic(&target, b"neu", 0o600, &mut reader).unwrap_err();
    PERSIST_BIND_PROBE.with(|slot| *slot.borrow_mut() = None);

    assert!(matches!(error, PersistAtomicError::BeforeRename(_)));
    assert_eq!(
        std::fs::read_to_string(fremd.join("config.vdf")).unwrap(),
        "fremd",
        "das fremde verzeichnis darf nicht beschrieben werden"
    );
    assert_eq!(
        std::fs::read_to_string(moved.join("config.vdf")).unwrap(),
        "alt"
    );
    assert_eq!(
        std::fs::read_dir(&moved).unwrap().count(),
        1,
        "im echten verzeichnis darf kein temp-rest liegen bleiben"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_gate_meldet_einen_parent_tausch_gegen_ein_echtes_verzeichnis() {
    // Der Symlink-Fall wird schon von O_NOFOLLOW abgewiesen. Hier wird der
    // Parent gegen ein ECHTES anderes Verzeichnis getauscht, damit die
    // dev/ino-Prüfung selbst greift (nur so ist sie gedeckt).
    let root = wsg_fixture("persist-parent-swap-real");
    let parent = root.join("steamdata");
    std::fs::create_dir_all(&parent).unwrap();
    let target = parent.join("config.vdf");
    std::fs::write(&target, "alt").unwrap();
    let moved = root.join("echt");
    let fremd = root.join("fremd");
    std::fs::create_dir_all(&fremd).unwrap();
    std::fs::write(fremd.join("config.vdf"), "fremd").unwrap();

    let (swap_parent, swap_moved, swap_fremd) = (parent.clone(), moved.clone(), fremd.clone());
    PERSIST_BIND_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::rename(&swap_parent, &swap_moved).unwrap();
            std::fs::rename(&swap_fremd, &swap_parent).unwrap();
        }));
    });
    let mut reader = || Ok(false);
    let error = persist_atomic(&target, b"neu", 0o600, &mut reader).unwrap_err();
    PERSIST_BIND_PROBE.with(|slot| *slot.borrow_mut() = None);

    assert!(
        error
            .to_string()
            .contains("changed while opening descriptor"),
        "unexpected error: {error}"
    );
    // nach dem tausch liegt das untergeschobene verzeichnis unter dem
    // originalnamen des parents; es darf nicht beschrieben worden sein
    assert_eq!(
        std::fs::read_to_string(parent.join("config.vdf")).unwrap(),
        "fremd",
        "das untergeschobene verzeichnis darf nicht beschrieben werden"
    );
    assert_eq!(
        std::fs::read_to_string(moved.join("config.vdf")).unwrap(),
        "alt"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_gate_ersetzt_einen_zwischendurch_gesetzten_ziel_symlink_ohne_zu_folgen() {
    // N1: das Ziel wird unmittelbar vor dem Rename durch einen Symlink auf eine
    // fremddatei ersetzt. rename ersetzt den link selbst und folgt ihm nicht.
    let root = wsg_fixture("persist-target-symlink");
    let target = root.join("config.vdf");
    let victim = root.join("opfer.vdf");
    std::fs::write(&target, "alt").unwrap();
    std::fs::write(&victim, "opfer").unwrap();
    let (link_parent, link_target) = (root.clone(), target.clone());
    PERSIST_RENAME_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            std::fs::remove_file(&link_target).unwrap();
            std::os::unix::fs::symlink("opfer.vdf", link_parent.join("config.vdf")).unwrap();
        }));
    });
    let mut reader = || Ok(false);
    let result = persist_atomic(&target, b"neu", 0o600, &mut reader);
    PERSIST_RENAME_PROBE.with(|slot| *slot.borrow_mut() = None);

    assert!(result.is_ok(), "rename muss den link selbst ersetzen");
    assert_eq!(
        std::fs::read_to_string(&victim).unwrap(),
        "opfer",
        "die verlinkte fremddatei darf unberührt bleiben"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "neu");
    assert!(!std::fs::symlink_metadata(&target).unwrap().is_symlink());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_gate_bricht_vor_dem_rename_ab_wenn_steam_startet() {
    // N2: der letzte check liegt unmittelbar vor der irreversiblen mutation.
    let root = wsg_fixture("persist-steam-start");
    let target = root.join("config.vdf");
    std::fs::write(&target, "alt").unwrap();

    let mut reader = || Ok(true);
    let error = persist_atomic(&target, b"neu", 0o600, &mut reader).unwrap_err();

    assert_eq!(error.to_string(), "steam-running");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
    assert_eq!(
        std::fs::read_dir(&root).unwrap().count(),
        1,
        "nach dem abbruch darf kein temp-rest liegen bleiben"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_backup_directory_sync_fehler_raeumt_backup_auf() {
    let root = wsg_fixture("backup-directory-sync-error");
    let backup_dir = root.join("cache");
    let backup_path = backup_dir.join("backups/original.vdf");
    let target = root.join("steam-config.vdf");
    std::fs::create_dir_all(&backup_dir).unwrap();
    std::fs::write(&target, "ziel-unveraendert").unwrap();

    let mut sync_calls = 0;
    let mut sync_directory = |_fd: RawFd| {
        sync_calls += 1;
        if sync_calls == 1 {
            Err(std::io::Error::other(
                "injected backup directory sync failure",
            ))
        } else {
            Ok(())
        }
    };
    let error = write_backup_no_follow_with_sync(
        Path::new("backups/original.vdf"),
        &backup_dir,
        "backup-inhalt",
        &mut sync_directory,
    )
    .unwrap_err();

    assert!(error.detail.contains("backup directory sync"));
    assert_eq!(
        sync_calls, 2,
        "cleanup muss den directory-entry erneut syncen"
    );
    assert!(!backup_path.exists());
    assert!(
        std::fs::read_dir(backup_path.parent().unwrap())
            .unwrap()
            .next()
            .is_none(),
        "nach einem backup-fsync-fehler darf kein backup-rest liegenbleiben"
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "ziel-unveraendert"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn write_gate_backup_zwischenpfad_symlink_abgelehnt_ohne_zielveraenderung() {
    let (home, cache, steam) = wsg_env("backup-intermediate-symlink");
    let target = steam.join("config/config.vdf");
    let external_dir = home.parent().unwrap().join("externes-backup-dir");
    let external_file = external_dir.join("1.vdf");
    std::fs::create_dir_all(&external_dir).unwrap();
    std::fs::write(&external_file, "extern-unveraendert").unwrap();

    let backup_parent = cache.join("backups");
    let backup = backup_parent.join("1.vdf");
    std::fs::create_dir_all(&backup_parent).unwrap();
    std::fs::remove_dir(&backup_parent).unwrap();
    std::os::unix::fs::symlink(&external_dir, &backup_parent).unwrap();

    let relative = backup.strip_prefix(&cache).unwrap();
    let res = write_backup_no_follow(relative, &cache, "neu");

    assert!(
        res.is_err(),
        "zwischenpfad-symlink muss abgelehnt werden: {res:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&external_file).unwrap(),
        "extern-unveraendert"
    );
    assert!(std::fs::read_to_string(&target)
        .unwrap()
        .contains("GE-Proton9-27"));
    let _ = std::fs::remove_dir_all(home.parent().unwrap());
}

#[test]
fn write_gate_backup_root_swap_auf_symlink_abgelehnt_ohne_zielveraenderung() {
    let (home, cache, steam) = wsg_env("backup-root-swap");
    let target = steam.join("config/config.vdf");
    let external_dir = home.parent().unwrap().join("externes-backup-root");
    let external_file = external_dir.join("1.vdf");
    std::fs::create_dir_all(&external_dir).unwrap();
    std::fs::write(&external_file, "extern-unveraendert").unwrap();

    let backup_parent = cache.join("backups");
    let backup = backup_parent.join("1.vdf");
    std::fs::create_dir_all(&backup_parent).unwrap();
    std::fs::remove_dir_all(&cache).unwrap();
    std::os::unix::fs::symlink(&external_dir, &cache).unwrap();

    let relative = backup.strip_prefix(&cache).unwrap();
    let res = write_backup_no_follow(relative, &cache, "neu");

    assert!(
        res.is_err(),
        "geswapte backup-root symlink muss abgelehnt werden: {res:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&external_file).unwrap(),
        "extern-unveraendert"
    );
    assert!(std::fs::read_to_string(&target)
        .unwrap()
        .contains("GE-Proton9-27"));
    let _ = std::fs::remove_file(&cache);
    let _ = std::fs::remove_dir_all(home.parent().unwrap());
}

#[test]
fn write_gate_erkennt_nur_config_dateien_unter_dem_root() {
    let root = wsg_fixture("muster");
    let steam = root.join("Steam");
    let flatpak = root.join("flatpak-steam");
    assert!(is_steam_config_path(
        &steam.join("config/config.vdf"),
        &steam,
        ExpectedConfigTarget::Config,
    ));
    assert!(is_steam_config_path(
        &steam.join("userdata/123/config/localconfig.vdf"),
        &steam,
        ExpectedConfigTarget::Localconfig { account_id: "123" },
    ));
    assert!(is_steam_config_path(
        &flatpak.join("config/config.vdf"),
        &flatpak,
        ExpectedConfigTarget::Config,
    ));
    assert!(!is_steam_config_path(
        &flatpak.join("config/config.vdf"),
        &steam,
        ExpectedConfigTarget::Config,
    ));
    assert!(!is_steam_config_path(
        &steam.join("etc/evil"),
        &steam,
        ExpectedConfigTarget::Config,
    ));
    assert!(!is_steam_config_path(
        &steam.join("userdata/abc/config/localconfig.vdf"),
        &steam,
        ExpectedConfigTarget::Localconfig { account_id: "abc" },
    ));
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(target_os = "linux")]
#[test]
fn write_gate_akzeptiert_kanonisierten_steam_symlink_alias() {
    use std::os::unix::fs::symlink;

    let root = wsg_fixture("symlink-alias");
    let home = root.join("fakehome");
    let native_root = home.join(".local/share/Steam");
    let config = native_root.join("config/config.vdf");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "\"InstallConfigStore\" {}\n").unwrap();
    std::fs::create_dir_all(home.join(".steam")).unwrap();
    let alias = home.join(".steam/steam");
    symlink(&native_root, &alias).unwrap();

    let canonical = std::fs::canonicalize(alias.join("config/config.vdf")).unwrap();
    let allowed = std::fs::canonicalize(&native_root).unwrap();
    assert!(is_steam_config_path(
        &canonical,
        &allowed,
        ExpectedConfigTarget::Config
    ));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn write_lock_for_target_teilt_pro_pfad_und_trennt_pfade() {
    let root = wsg_fixture("write-lock-registry");
    let first = write_lock_for_target(&root.join("a.vdf"));
    let second = write_lock_for_target(&root.join("a.vdf"));
    let other = write_lock_for_target(&root.join("b.vdf"));

    assert!(
        std::ptr::eq(first, second),
        "gleicher pfad muss dieselbe sperre treffen"
    );
    assert!(
        !std::ptr::eq(first, other),
        "verschiedene pfade brauchen getrennte sperren"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn write_lock_blockiert_bis_der_guard_faellt() {
    let root = wsg_fixture("write-lock-guard");
    let canon = root.join("config.vdf");
    let entered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

    let guard = lock_write_target(&canon);
    let waiter_canon = canon.clone();
    let waiter_entered = entered.clone();
    // handshake statt sleep: der waiter meldet, dass er den lock anfordert,
    // erst danach ist `!entered` aussagekräftig.
    let (asking_tx, asking_rx) = std::sync::mpsc::channel::<()>();
    let waiter = std::thread::spawn(move || {
        asking_tx.send(()).unwrap();
        let _guard = lock_write_target(&waiter_canon);
        waiter_entered.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    asking_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("der waiter muss den lock anfordern");
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        !entered.load(std::sync::atomic::Ordering::SeqCst),
        "der wartende thread darf erst nach dem drop weiterlaufen"
    );
    drop(guard);
    waiter.join().unwrap();
    assert!(
        entered.load(std::sync::atomic::Ordering::SeqCst),
        "nach dem drop muss die sperre frei sein"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn root_bindung_liegt_in_einem_helper_und_wird_von_beiden_pfaden_genutzt() {
    // FR-3: eine Bindung des angeforderten Roots an den Snapshot-Root. Der
    // Helper lebt im Write-Gate, der Delete-Pfad ruft ihn; nur die Abbildung
    // des canonicalize-fehlers bleibt aufrufer-spezifisch.
    let gate = production_source(include_str!("write_gate.rs"));
    let deletes = production_source(include_str!("delete_ops.rs"));
    let zusammen = [gate, deletes].concat();

    assert_eq!(
        gate.matches("fn bind_steam_root(").count(),
        1,
        "der Root-Bindungshelper muss genau einmal existieren"
    );
    assert_eq!(
        gate.matches("bind_steam_root(steam_root, allowed_steam_root")
            .count(),
        1,
        "canonical_allowed_steam_root muss den Helper nutzen"
    );
    assert_eq!(
        deletes.matches("bind_steam_root(").count(),
        1,
        "ensure_current_steam_root muss denselben Helper nutzen"
    );
    assert_eq!(
        zusammen.matches("fs::canonicalize(steam_root)").count(),
        1,
        "der angeforderte Root darf genau einmal aufgelöst werden"
    );
    assert_eq!(
        zusammen
            .matches("\"steam root is not the current environment root\"")
            .count(),
        1,
        "der Root-Vergleich darf nur einmal im Produktionscode stehen"
    );
    // caller-spezifischer io-code: pauschal `not-found` im Write-Gate, die
    // io-Regel (`code_for_io`) im Delete-Pfad.
    assert!(
        gate.contains("errcode::NOT_FOUND"),
        "das Write-Gate meldet einen nicht auflösbaren Root als not-found"
    );
    assert!(
        deletes.contains("errcode::code_for_io(&error)"),
        "der Delete-Pfad behält die io-Regel als Code"
    );
}

#[test]
fn canonical_allowed_steam_root_bindet_den_snapshot_root_und_lehnt_fremde_ab() {
    let root = wsg_fixture("root-bind-codes");
    std::fs::create_dir_all(root.join("steam")).unwrap();
    let allowed = std::fs::canonicalize(root.join("steam")).unwrap();

    // der Snapshot-Root selbst bindet (kanonische Rückgabe)
    assert_eq!(
        canonical_allowed_steam_root(allowed.to_str().unwrap(), &allowed).unwrap(),
        allowed
    );
    // ein fremder, existierender Root trägt genau den einen Vergleich
    let fremd = root.join("fremd");
    std::fs::create_dir_all(&fremd).unwrap();
    let error = canonical_allowed_steam_root(fremd.to_str().unwrap(), &allowed).unwrap_err();
    assert!(
        error.has_code(errcode::BLOCKED_LOCATION)
            && error.detail.contains("not the current environment root"),
        "unexpected error: {error}"
    );
    // ENOTDIR: das Write-Gate meldet pauschal not-found (Restrisiko, FR-3)
    let blocker = root.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let error =
        canonical_allowed_steam_root(blocker.join("sub").to_str().unwrap(), &allowed).unwrap_err();
    assert!(
        error.has_code(errcode::NOT_FOUND),
        "unexpected error: {error}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn backup_stempel_steigen_streng_auch_in_derselben_millisekunde() {
    let stamps: Vec<u128> = (0..64).map(|_| next_backup_timestamp()).collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] < pair[1]),
        "{stamps:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn config_read_folgt_keinem_vorbereiteten_symlink() {
    // r-01: im fenster zwischen pfadprüfung und read kann die config gegen
    // einen symlink getauscht werden. der read darf ihm nicht folgen: fremder
    // inhalt darf weder gelesen noch ins backup gelangen.
    let root = wsg_fixture("config-read-symlink");
    let dir = root.join("userdata/123/config");
    std::fs::create_dir_all(&dir).unwrap();
    let victim = root.join("opfer.vdf");
    std::fs::write(&victim, "fremder inhalt").unwrap();
    let link = dir.join("localconfig.vdf");
    std::os::unix::fs::symlink(&victim, &link).unwrap();

    let error = read_config_text_bounded(&link, "read target").unwrap_err();

    assert!(
        error.detail.contains("read target"),
        "unexpected error: {error}"
    );
    assert_eq!(
        std::fs::read_to_string(&victim).unwrap(),
        "fremder inhalt",
        "die verlinkte fremddatei darf nicht angetastet werden"
    );
    // gegenprobe: die echte datei bleibt über dieselbe funktion lesbar
    let real = dir.join("localconfig-echt.vdf");
    std::fs::write(&real, "\"UserLocalConfigStore\"").unwrap();
    let (text, _mode) = read_config_text_bounded(&real, "read target").unwrap();
    assert_eq!(text, "\"UserLocalConfigStore\"");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn config_read_ist_an_den_gebundenen_parent_angebunden() {
    // r-01: statischer beleg: der linux-config-read öffnet die datei per
    // O_NOFOLLOW aus einem gebundenen parent und nicht mehr pfadbasiert. der
    // genaue tauschzeitpunkt im fenster ist ohne injektionshaken nicht
    // belegbar (prüflücke), der direkte symlink-fall darüber deckt die
    // no-follow-kette ab.
    let production = production_source(include_str!("write_gate.rs"));
    let linux_read =
        crate::commands::test_util::funktion_body(production, "fn read_config_text_bounded(");
    assert!(
        linux_read.contains("open_file_at(parent_fd.as_raw_fd(), file_name)"),
        "config-read muss die datei aus dem gebundenen parent öffnen"
    );
    assert!(
        !linux_read.contains("std::fs::File::open"),
        "config-read darf nicht pfadbasiert öffnen"
    );
}

/// Ein `renameat` ersetzt die Ziel-Inode: ohne Nachziehen würde jede Config
/// mit `0600` erscheinen. Übernommen werden nur die Besitzerrechte des
/// Originals; Gruppen- und Andere-Rechte bleiben entfernt ("nur verengen,
/// nie weiten").
#[cfg(target_os = "linux")]
#[test]
fn config_write_uebernimmt_nur_die_besitzerrechte_des_originals() {
    use std::os::unix::fs::PermissionsExt;

    for (original_mode, expected) in [(0o644u32, 0o600u32), (0o400, 0o400), (0o700, 0o700)] {
        let (_home, cache, steam) = wsg_env(&format!("config-mode-{original_mode:o}"));
        let target = steam.join("config/config.vdf");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "\"InstallConfigStore\" { \"v\" \"0\" }").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(original_mode)).unwrap();

        let mut reader = || Ok(false);
        let result = apply_write_gate(
            &target,
            &steam,
            ExpectedConfigTarget::Config,
            &cache,
            |ts| format!("config-620-{ts}.vdf"),
            &mut reader,
            |_| Ok(Some("\"InstallConfigStore\" { \"v\" \"1\" }".to_string())),
        )
        .unwrap();
        assert_eq!(result, WriteResult::Written);

        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o7777;
        assert_eq!(
            mode, expected,
            "original {original_mode:o} muss als {expected:o} landen"
        );

        let _ = std::fs::remove_dir_all(steam.parent().unwrap());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn backup_retention_haelt_max_5_pro_ziel_und_behalt_das_gerade_geschriebene() {
    let (_home, cache, steam) = wsg_env("backup-retention-per-target");
    let target = steam.join("config/config.vdf");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "\"InstallConfigStore\" { \"v\" \"0\" }").unwrap();
    let backups_dir = cache.join("backups");
    std::fs::create_dir_all(&backups_dir).unwrap();
    for ts in 1..=6u64 {
        std::fs::write(backups_dir.join(format!("config-620-{ts}.vdf")), "old").unwrap();
    }

    let mut reader = || Ok(false);
    let result = apply_write_gate(
        &target,
        &steam,
        ExpectedConfigTarget::Config,
        &cache,
        |ts| format!("config-620-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("\"InstallConfigStore\" { \"v\" \"1\" }".to_string())),
    )
    .unwrap();
    assert_eq!(result, WriteResult::Written);

    let mut entries: Vec<String> = std::fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(entries.len(), 5, "genau 5 backups erwartet: {entries:?}");
    assert!(!entries.contains(&"config-620-1.vdf".to_string()));
    assert!(!entries.contains(&"config-620-2.vdf".to_string()));
    assert!(entries.contains(&"config-620-3.vdf".to_string()));
    assert!(entries.contains(&"config-620-6.vdf".to_string()));

    let _ = std::fs::remove_dir_all(steam.parent().unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn backup_retention_haelt_max_200_pro_kind_und_schont_fremde_dateien() {
    let (_home, cache, steam) = wsg_env("backup-retention-per-kind");
    let target = steam.join("config/config.vdf");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "\"InstallConfigStore\" { \"v\" \"0\" }").unwrap();
    let backups_dir = cache.join("backups");
    std::fs::create_dir_all(&backups_dir).unwrap();

    // 205 gueltige config-backups ueber verschiedene target_ids (max 5 je id)
    for index in 1..=205u64 {
        let app_id = 1000 + (index / 2);
        std::fs::write(
            backups_dir.join(format!("config-{app_id}-{index}.vdf")),
            "old",
        )
        .unwrap();
    }
    // anderer kind bleibt unangetastet
    std::fs::write(backups_dir.join("localconfig-111-1.vdf"), "lc1").unwrap();
    std::fs::write(backups_dir.join("localconfig-111-2.vdf"), "lc2").unwrap();
    // unparsbarer name bleibt unangetastet
    std::fs::write(backups_dir.join("not-a-backup.txt"), "keep").unwrap();
    // symlink mit gueltigem namen darf weder geloescht noch gefolgt werden
    let victim = cache.join("victim.txt");
    std::fs::write(&victim, "victim").unwrap();
    std::os::unix::fs::symlink(&victim, backups_dir.join("config-999-1.vdf")).unwrap();

    let mut reader = || Ok(false);
    let result = apply_write_gate(
        &target,
        &steam,
        ExpectedConfigTarget::Config,
        &cache,
        |ts| format!("config-888-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("\"InstallConfigStore\" { \"v\" \"1\" }".to_string())),
    )
    .unwrap();
    assert_eq!(result, WriteResult::Written);

    let names: Vec<String> = std::fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let config_count = names.iter().filter(|n| n.starts_with("config-")).count();
    let localconfig_count = names
        .iter()
        .filter(|n| n.starts_with("localconfig-"))
        .count();
    assert_eq!(config_count, 200, "genau 200 config-backups erwartet");
    assert_eq!(localconfig_count, 2, "localconfig bleibt unangetastet");
    assert!(names.contains(&"not-a-backup.txt".to_string()));
    assert!(!names.contains(&"config-1000-1.vdf".to_string()));
    assert!(!names.contains(&"config-1003-6.vdf".to_string()));
    assert!(names.contains(&"config-1003-7.vdf".to_string()));
    assert!(backups_dir
        .join("config-999-1.vdf")
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "victim");

    let _ = std::fs::remove_dir_all(steam.parent().unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn backup_prune_fehler_laesst_apply_write_gate_written_zurueckgeben() {
    let (_home, cache, steam) = wsg_env("backup-prune-error");
    let target = steam.join("config/config.vdf");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "\"InstallConfigStore\" { \"v\" \"0\" }").unwrap();

    let _guard = inject_backup_prune_error("simulated prune failure");
    let mut reader = || Ok(false);
    let result = apply_write_gate(
        &target,
        &steam,
        ExpectedConfigTarget::Config,
        &cache,
        |ts| format!("config-620-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("\"InstallConfigStore\" { \"v\" \"1\" }".to_string())),
    );
    assert_eq!(result.unwrap(), WriteResult::Written);
    assert!(std::fs::read_to_string(&target)
        .unwrap()
        .contains("\"v\" \"1\""));

    let _ = std::fs::remove_dir_all(steam.parent().unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn backup_retention_haelt_das_gerade_geschriebene_auch_bei_zukunftsstempeln() {
    let (_home, cache, steam) = wsg_env("backup-retention-clock-skew");
    let target = steam.join("config/config.vdf");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "\"InstallConfigStore\" { \"v\" \"0\" }").unwrap();
    let backups_dir = cache.join("backups");
    std::fs::create_dir_all(&backups_dir).unwrap();
    for ts in 9_000_000_000_001u64..=9_000_000_000_006u64 {
        std::fs::write(backups_dir.join(format!("config-620-{ts}.vdf")), "future").unwrap();
    }

    let mut reader = || Ok(false);
    let result = apply_write_gate(
        &target,
        &steam,
        ExpectedConfigTarget::Config,
        &cache,
        |ts| format!("config-620-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("\"InstallConfigStore\" { \"v\" \"1\" }".to_string())),
    )
    .unwrap();
    assert_eq!(result, WriteResult::Written);

    let entries: Vec<String> = std::fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries.len(), 5, "{entries:?}");
    // Das gerade geschriebene Backup hat einen kleineren Zeitstempel und muss trotzdem bleiben.
    assert!(entries
        .iter()
        .any(|name| name != "config-620-9000000000003.vdf"
            && !name.starts_with("config-620-9000000")));

    let _ = std::fs::remove_dir_all(steam.parent().unwrap());
}

/// S-13.3 / Auflage B-3: `is_steam_config_path` unterscheidet `config.vdf` von
/// `localconfig.vdf` und bindet an die erwartete Account-ID.
#[test]
fn write_gate_trennt_config_und_localconfig_sowie_fremde_accounts() {
    let root = wsg_fixture("expected-config-target");
    let steam = root.join("Steam");
    let config = steam.join("config/config.vdf");
    let local_123 = steam.join("userdata/123/config/localconfig.vdf");
    let local_456 = steam.join("userdata/456/config/localconfig.vdf");

    assert!(!is_steam_config_path(
        &local_123,
        &steam,
        ExpectedConfigTarget::Config,
    ));
    assert!(!is_steam_config_path(
        &config,
        &steam,
        ExpectedConfigTarget::Localconfig { account_id: "123" },
    ));
    assert!(!is_steam_config_path(
        &local_456,
        &steam,
        ExpectedConfigTarget::Localconfig { account_id: "123" },
    ));
    for invalid in ["0", "0123", "+123", "abc", ""] {
        assert!(
            !is_steam_config_path(
                &steam.join(format!("userdata/{invalid}/config/localconfig.vdf")),
                &steam,
                ExpectedConfigTarget::Localconfig {
                    account_id: invalid
                },
            ),
            "ungueltiger account {invalid} darf nicht akzeptiert werden"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// S-13.3 / Auflage B-3: Cross-File- und Cross-Account-Symlinks scheitern im
/// Write-Gate mit `NOT_A_STEAM_CONFIG`, ohne das verlinkte Ziel zu mutieren.
#[cfg(target_os = "linux")]
#[test]
fn write_gate_lehnt_cross_file_und_cross_account_symlinks_ab() {
    let (home, cache, steam) = wsg_env("cross-config-symlink");
    let config = steam.join("config/config.vdf");
    let local_123 = steam.join("userdata/123/config/localconfig.vdf");
    let local_456 = steam.join("userdata/456/config/localconfig.vdf");
    std::fs::create_dir_all(local_456.parent().unwrap()).unwrap();
    std::fs::write(
        &local_456,
        "\"UserLocalConfigStore\" { \"account\" \"456\" }\n",
    )
    .unwrap();

    let config_before = std::fs::read_to_string(&config).unwrap();
    let local_123_before = std::fs::read_to_string(&local_123).unwrap();
    let local_456_before = std::fs::read_to_string(&local_456).unwrap();

    let mut reader = || Ok(false);

    // 1. config/config.vdf -> userdata/123/config/localconfig.vdf
    let err = apply_write_gate(
        &local_123,
        &steam,
        ExpectedConfigTarget::Config,
        &cache,
        |ts| format!("config-620-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("mutated".to_string())),
    )
    .unwrap_err();
    assert_eq!(err, errcode::AppError::new(errcode::NOT_A_STEAM_CONFIG));
    assert_eq!(
        std::fs::read_to_string(&local_123).unwrap(),
        local_123_before
    );

    // 2. userdata/123/config/localconfig.vdf -> config/config.vdf
    let err = apply_write_gate(
        &config,
        &steam,
        ExpectedConfigTarget::Localconfig { account_id: "123" },
        &cache,
        |ts| format!("localconfig-123-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("mutated".to_string())),
    )
    .unwrap_err();
    assert_eq!(err, errcode::AppError::new(errcode::NOT_A_STEAM_CONFIG));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), config_before);

    // 3. userdata/123/config/localconfig.vdf -> userdata/456/config/localconfig.vdf
    let err = apply_write_gate(
        &local_456,
        &steam,
        ExpectedConfigTarget::Localconfig { account_id: "123" },
        &cache,
        |ts| format!("localconfig-123-{ts}.vdf"),
        &mut reader,
        |_| Ok(Some("mutated".to_string())),
    )
    .unwrap_err();
    assert_eq!(err, errcode::AppError::new(errcode::NOT_A_STEAM_CONFIG));
    assert_eq!(
        std::fs::read_to_string(&local_456).unwrap(),
        local_456_before
    );
    assert!(!cache.join("backups").exists());

    let _ = std::fs::remove_dir_all(home.parent().unwrap());
}

/// F3 / Auflage A-2: Bulk-Backups (`config-bulk-<ts>.vdf` und
/// `localconfig-<acc>-bulk-<ts>.vdf`) haben eigene Retention-Slots (max. 5)
/// und werden getrennt von Einzel-Backups bereinigt.
#[cfg(target_os = "linux")]
#[test]
fn backup_retention_bereinigt_bulk_backups_pro_ziel_getrennt() {
    let (home, cache, _steam) = wsg_env("backup-retention-bulk");
    let backups_dir = cache.join("backups");
    std::fs::create_dir_all(&backups_dir).unwrap();

    for ts in 1..=6u64 {
        std::fs::write(backups_dir.join(format!("config-bulk-{ts}.vdf")), "old").unwrap();
        std::fs::write(
            backups_dir.join(format!("localconfig-123-bulk-{ts}.vdf")),
            "old",
        )
        .unwrap();
    }
    for ts in 1..=2u64 {
        std::fs::write(backups_dir.join(format!("config-620-{ts}.vdf")), "single").unwrap();
        std::fs::write(
            backups_dir.join(format!("localconfig-123-{ts}.vdf")),
            "single",
        )
        .unwrap();
    }

    let mut unlink = fd::unlink_at;
    prune_backups_in_dir_with_unlink(&cache, "config-bulk-6.vdf", &mut unlink).unwrap();

    let mut entries: Vec<String> = std::fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();

    let config_bulk: Vec<_> = entries
        .iter()
        .filter(|name| name.starts_with("config-bulk-"))
        .collect();
    let local_bulk: Vec<_> = entries
        .iter()
        .filter(|name| name.starts_with("localconfig-123-bulk-"))
        .collect();
    assert_eq!(config_bulk.len(), 5, "{entries:?}");
    assert!(!entries.contains(&"config-bulk-1.vdf".to_string()));
    assert!(entries.contains(&"config-bulk-2.vdf".to_string()));
    assert!(entries.contains(&"config-bulk-6.vdf".to_string()));
    assert_eq!(local_bulk.len(), 5, "{entries:?}");
    assert!(!entries.contains(&"localconfig-123-bulk-1.vdf".to_string()));
    assert!(entries.contains(&"localconfig-123-bulk-2.vdf".to_string()));
    assert!(entries.contains(&"localconfig-123-bulk-6.vdf".to_string()));
    // Einzel-Backups bleiben in ihren eigenen Slots unangetastet.
    assert!(entries.contains(&"config-620-1.vdf".to_string()));
    assert!(entries.contains(&"config-620-2.vdf".to_string()));
    assert!(entries.contains(&"localconfig-123-1.vdf".to_string()));
    assert!(entries.contains(&"localconfig-123-2.vdf".to_string()));

    let _ = std::fs::remove_dir_all(home.parent().unwrap());
}

/// F3 Paket B: `config-default-<ts>.vdf` hat mit `target_id = "default"` einen
/// eigenen Retention-Slot und verdrängt keine App-Backups.
#[test]
fn backup_retention_bereinigt_default_backups_getrennt() {
    let (home, cache, _steam) = wsg_env("backup-retention-default");
    let backups_dir = cache.join("backups");
    std::fs::create_dir_all(&backups_dir).unwrap();

    for ts in 1..=6u64 {
        std::fs::write(backups_dir.join(format!("config-default-{ts}.vdf")), "old").unwrap();
    }
    for ts in 1..=2u64 {
        std::fs::write(backups_dir.join(format!("config-620-{ts}.vdf")), "single").unwrap();
    }

    let mut unlink = fd::unlink_at;
    prune_backups_in_dir_with_unlink(&cache, "config-default-6.vdf", &mut unlink).unwrap();

    let entries: Vec<String> = std::fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        entries
            .iter()
            .filter(|name| name.starts_with("config-default-"))
            .count(),
        5,
        "{entries:?}"
    );
    assert!(!entries.contains(&"config-default-1.vdf".to_string()));
    assert!(entries.contains(&"config-default-6.vdf".to_string()));
    assert_eq!(
        entries
            .iter()
            .filter(|name| name.starts_with("config-620-"))
            .count(),
        2,
        "{entries:?}"
    );

    let _ = std::fs::remove_dir_all(home.parent().unwrap());
}
