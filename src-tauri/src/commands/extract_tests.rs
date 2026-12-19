use super::{
    check_unpack_fits, extract_archive_into_bound_parent,
    extract_archive_into_bound_parent_with_limits, extract_blocking_with_tag,
    extract_blocking_with_tag_with_hook, free_bytes_at, link_target, validate_archive_entries,
    validate_entry_type,
};
use crate::commands::download::CancelSignal;
use crate::commands::errcode;
use crate::commands::limits::MAX_ENTRIES;
use crate::commands::steam_layout::EXTRACT_PREFIX;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

fn fixture(
    tag: &str,
    build: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<&mut Vec<u8>>>),
) -> (PathBuf, PathBuf) {
    let mut bytes = Vec::new();
    {
        let encoder = flate2::write::GzEncoder::new(&mut bytes, flate2::Compression::default());
        let mut archive = tar::Builder::new(encoder);
        build(&mut archive);
        archive.finish().unwrap();
    }
    let root = std::env::temp_dir().join(format!("protium-extract-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let source = root.join("download");
    File::create(&source).unwrap().write_all(&bytes).unwrap();
    let destination = root.join("compatibilitytools.d");
    fs::create_dir(&destination).unwrap();
    (source, destination)
}

fn directory_header(path: &str) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_path(path).unwrap();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_size(0);
    header.set_cksum();
    header
}

#[test]
fn handle_extractor_installiert_exakten_top_level_ordner() {
    let (source, destination) = fixture("valid", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/version").unwrap();
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let result = extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel,
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        fs::read_to_string(destination.join("GE-Proton11-5-x86_64/version")).unwrap(),
        "ok\n"
    );
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_lehnt_flaches_archiv_ab() {
    let (source, destination) = fixture("flat", |archive| {
        let mut file = tar::Header::new_gnu();
        file.set_path("version").unwrap();
        file.set_size(2);
        file.set_cksum();
        archive.append(&file, &b"ok"[..]).unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    assert!(extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel
    )
    .is_err());
    assert!(!destination.join("GE-Proton11-5-x86_64").exists());
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_lehnt_fremden_top_level_ordner_ab() {
    let (source, destination) = fixture("wrong-root", |archive| {
        archive
            .append(&directory_header("Other"), std::io::empty())
            .unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    assert!(extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel
    )
    .is_err());
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_lehnt_top_level_symlink_ab() {
    let (source, destination) = fixture("top-symlink", |archive| {
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64").unwrap();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_link_name("/etc").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    assert!(extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel
    )
    .is_err());
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_lehnt_mehrere_top_level_ordner_ab() {
    let (source, destination) = fixture("multiple-roots", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        archive
            .append(&directory_header("Other"), std::io::empty())
            .unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    assert!(extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel
    )
    .is_err());
    assert!(!destination.join("GE-Proton11-5-x86_64").exists());
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_ueberschreibt_keinen_bestehenden_target_ordner() {
    let (source, destination) = fixture("existing", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
    });
    let target = destination.join("GE-Proton11-5-x86_64");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("sentinel"), b"keep").unwrap();
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    assert!(extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel
    )
    .is_err());
    assert_eq!(fs::read(target.join("sentinel")).unwrap(), b"keep");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_parent_tausch_vor_rename_installiert_in_gebundenen_parent() {
    use std::os::unix::fs::symlink;

    // compatibilitytools.d wird unmittelbar vor dem finalen rename durch
    // einen symlink auf einen fremden ordner ersetzt: die installation
    // landet im gebundenen alten parent, der fremde baum bleibt leer.
    let (source, destination) = fixture("swap-rename", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/version").unwrap();
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
    });
    let moved = destination.with_extension("moved");
    let evil = destination.with_extension("evil");
    let _ = fs::remove_dir_all(&evil);
    fs::create_dir_all(&evil).unwrap();
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let mut guard_rename = |rename: &mut dyn FnMut() -> Result<(), errcode::AppError>| {
        fs::rename(&destination, &moved).unwrap();
        symlink(&evil, &destination).unwrap();
        assert!(!moved.join("GE-Proton11-5-x86_64").exists());
        let renamed = rename();
        assert!(
            moved.join("GE-Proton11-5-x86_64").exists(),
            "rename im guard"
        );
        renamed
    };
    let result = extract_blocking_with_tag_with_hook(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        MAX_ENTRIES,
        &|_| true,
        &no_cancel,
        &mut || {},
        &mut guard_rename,
    );
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        fs::read_to_string(moved.join("GE-Proton11-5-x86_64/version")).unwrap(),
        "ok\n"
    );
    assert!(
        !evil.join("GE-Proton11-5-x86_64").exists(),
        "fremder baum darf nichts erhalten"
    );
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_parent_tausch_zwischen_stat_und_open_bricht_ab() {
    let (source, destination) = fixture("swap-bind", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
    });
    let moved = destination.with_extension("moved");
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let mut before_bind = || {
        fs::rename(&destination, &moved).unwrap();
        fs::create_dir_all(&destination).unwrap();
    };
    let result = extract_blocking_with_tag_with_hook(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        MAX_ENTRIES,
        &|_| true,
        &no_cancel,
        &mut before_bind,
        &mut |rename| rename(),
    );
    assert!(
        result.is_err(),
        "tausch zwischen stat und open muss abbrechen: {result:?}"
    );
    assert!(
        result.unwrap_err().detail.contains("changed while opening"),
        "meldung soll die bindung nennen"
    );
    assert!(!moved.join("GE-Proton11-5-x86_64").exists());
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_cancel_raeumt_temp_auf_und_laesst_kein_ziel() {
    let (source, destination) = fixture("cancel-extract", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/version").unwrap();
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let cancel = CancelSignal::new();
    // cancel wird erst im zweiten pass gesetzt (nach der validierung):
    // der erste entry-check bricht ab, das temp wird aufgeräumt.
    let mut before_bind = || cancel.cancel();
    let result = extract_blocking_with_tag_with_hook(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        MAX_ENTRIES,
        &|_| true,
        &cancel,
        &mut before_bind,
        &mut |rename| rename(),
    );
    assert_eq!(
        result.unwrap_err(),
        errcode::AppError::new(errcode::CANCELLED)
    );
    assert!(!destination.join("GE-Proton11-5-x86_64").exists());
    let leftovers: Vec<_> = fs::read_dir(&destination)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(EXTRACT_PREFIX)
        })
        .collect();
    assert!(leftovers.is_empty(), "cancel muss das temp aufräumen");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_vorpruefung_lehnt_bestehendes_ziel_und_haengenden_symlink_vor_validierung_ab() {
    use std::os::unix::fs::symlink;

    for (tag, is_symlink) in [
        ("precheck-existing-dir", false),
        ("precheck-dangling-symlink", true),
    ] {
        let root =
            std::env::temp_dir().join(format!("protium-extract-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let destination = root.join("compatibilitytools.d");
        fs::create_dir_all(&destination).unwrap();
        let source = root.join("download");
        // Ungültiges Archiv beweist, dass die Vorprüfung VOR `validate_archive_entries` greift.
        fs::write(&source, b"not-a-tar-gz").unwrap();

        let target = destination.join("GE-Proton11-5-x86_64");
        if is_symlink {
            symlink(destination.join("missing-target"), &target).unwrap();
        } else {
            fs::create_dir(&target).unwrap();
        }

        let mut handle = File::open(&source).unwrap();
        let no_cancel = CancelSignal::new();
        let err = extract_blocking_with_tag(
            &mut handle,
            destination.to_str().unwrap(),
            Some("GE-Proton11-5-x86_64"),
            1024,
            &|_| true,
            &no_cancel,
        )
        .unwrap_err();
        assert!(err.has_code(errcode::TOOL_EXISTS), "{tag}: {err}");
        assert!(
            err.detail.contains("extract target"),
            "{tag}: expected 'extract target' detail, got {err}"
        );
        assert_no_extract_leftovers(&destination);
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn handle_extractor_nachpruefung_lehnt_nachtraegliches_ziel_ohne_rename_ab() {
    let (source, destination) = fixture("postcheck-target-exists", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/version").unwrap();
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
    });
    let target = destination.join("GE-Proton11-5-x86_64");
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let mut rename_called = false;
    let mut before_bind = || {
        fs::create_dir(&target).unwrap();
    };
    let mut guard_rename = |rename: &mut dyn FnMut() -> Result<(), errcode::AppError>| {
        rename_called = true;
        rename()
    };
    let err = extract_blocking_with_tag_with_hook(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        MAX_ENTRIES,
        &|_| true,
        &no_cancel,
        &mut before_bind,
        &mut guard_rename,
    )
    .unwrap_err();
    assert!(err.has_code(errcode::TOOL_EXISTS), "{err}");
    assert!(
        !rename_called,
        "guard_rename darf bei Nachprüfung nicht aufgerufen werden"
    );
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn handle_extractor_toctou_vor_rename_meldet_tool_exists_und_schont_sentinel() {
    use std::os::unix::fs::symlink;

    for (tag, is_symlink) in [
        ("toctou-rename-exists", false),
        ("toctou-rename-symlink", true),
    ] {
        let (source, destination) = fixture(tag, |archive| {
            archive
                .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
                .unwrap();
            let mut file = tar::Header::new_gnu();
            file.set_path("GE-Proton11-5-x86_64/version").unwrap();
            file.set_size(3);
            file.set_cksum();
            archive.append(&file, &b"new"[..]).unwrap();
        });
        let target = destination.join("GE-Proton11-5-x86_64");
        let mut handle = File::open(&source).unwrap();
        let no_cancel = CancelSignal::new();
        let mut guard_rename = |rename: &mut dyn FnMut() -> Result<(), errcode::AppError>| {
            if is_symlink {
                symlink(destination.join("missing-target"), &target).unwrap();
            } else {
                fs::create_dir(&target).unwrap();
                fs::write(target.join("sentinel"), b"keep").unwrap();
            }
            rename()
        };
        let err = extract_blocking_with_tag_with_hook(
            &mut handle,
            destination.to_str().unwrap(),
            Some("GE-Proton11-5-x86_64"),
            1024,
            MAX_ENTRIES,
            &|_| true,
            &no_cancel,
            &mut || {},
            &mut guard_rename,
        )
        .unwrap_err();
        assert!(err.has_code(errcode::TOOL_EXISTS), "{tag}: {err}");
        if is_symlink {
            assert!(
                fs::symlink_metadata(&target)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "{tag}: vorhandener symlink darf nicht ersetzt werden"
            );
        } else {
            assert_eq!(fs::read(target.join("sentinel")).unwrap(), b"keep");
        }
        assert_no_extract_leftovers(&destination);
        let _ = fs::remove_dir_all(source.parent().unwrap());
    }
}

#[test]
fn installations_rename_synchronisiert_das_zielverzeichnis() {
    // r-08: der installations-rename braucht nach der mutation ein
    // verzeichnis-fsync auf dem ziel-dirent. der fsync-fehlerpfad ist ohne
    // injektionshaken nicht testbar (prüflücke); dieser statische beleg
    // fällt beim verlust des syncs auf.
    let production = crate::commands::test_util::production_source(include_str!("extract.rs"));
    let rename = production
        .find("renameat2_no_replace(")
        .expect("installations-rename muss vorhanden sein");
    assert!(
        production[rename..].contains("sync_dir_fd(dest_dir_file.as_raw_fd())"),
        "installations-rename braucht ein verzeichnis-fsync auf dem ziel"
    );
}

// ---- erster durchgang: link-ziele, pfadguard und der größen-cap ----

fn first_pass(source: &Path, tag: &str, cap: u64) -> Result<(), errcode::AppError> {
    let mut handle = File::open(source).unwrap();
    let no_cancel = CancelSignal::new();
    validate_archive_entries(&mut handle, tag, cap, MAX_ENTRIES, &no_cancel).map(|_total| ())
}

/// 6.9: die freier-platz-regel ist rein und braucht keinen syscall. Genau so
/// viel platz bleibt erlaubt, ein byte weniger bricht mit `size-limit-exceeded`.
#[test]
fn freier_platz_vergleich_lehnt_zu_wenig_platz_ab() {
    assert!(check_unpack_fits(1024, 1024).is_ok());
    assert!(check_unpack_fits(1025, 1024).is_ok());

    let error = check_unpack_fits(1023, 1024).unwrap_err();
    assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
    assert!(error.detail.contains("insufficient free space"), "{error}");
}

/// 6.9: geprüft wird nach der größenvalidierung (der bedarf ist die validierte
/// summe) und vor dem mutierenden zweiten durchgang. Der `statvfs`-syscall
/// selbst hängt am echten dateisystem und ist hier nicht injizierbar.
#[test]
fn entpack_prueft_freien_platz_nach_der_groessenvalidierung() {
    let production = crate::commands::test_util::production_source(include_str!("extract.rs"));
    let start = production
        .find("fn extract_blocking_with_tag_with_hook(")
        .expect("hook-funktion fehlt");
    let body = &production[start..];
    let validate = body
        .find("validate_archive_entries(")
        .expect("größenvalidierung fehlt");
    let free = body
        .find("require_free_space(")
        .expect("freier-platz-prüfung fehlt");
    assert!(
        validate < free,
        "freier platz wird erst nach der größenvalidierung geprüft"
    );
}

/// Baut ein gzip-tar mit einem oder zwei einträgen und erlaubt es, den
/// 512-byte-kopf des letzten eintrags VOR dem gzip zu verändern (name,
/// größenfeld, …). Nötig, weil der builder `..`-namen und unlesbare
/// größenfelder selbst ablehnt. `root_dir` legt einen gültigen
/// toplevel-ordner als ersten eintrag davor (dann liegt der gepatchte kopf
/// bei offset 512). Die prüfsumme wird über den gepatchten kopf neu gebildet.
fn tampered_archive(
    tag: &str,
    root_dir: Option<&str>,
    header: &tar::Header,
    data: &[u8],
    patch: impl FnOnce(&mut [u8]),
) -> PathBuf {
    let root = std::env::temp_dir().join(format!("protium-extract-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let source = root.join("download");

    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);
        if let Some(dir) = root_dir {
            builder
                .append(&directory_header(dir), std::io::empty())
                .unwrap();
        }
        builder.append(header, data).unwrap();
        builder.finish().unwrap();
    }
    let at = if root_dir.is_some() { 512 } else { 0 };
    patch(&mut tar_bytes[at..at + 512]);
    let mut sum: u32 = 0;
    for (index, byte) in tar_bytes[at..at + 512].iter().enumerate() {
        let value = if (148..156).contains(&index) {
            b' '
        } else {
            *byte
        };
        sum += u32::from(value);
    }
    let cksum = format!("{sum:06o}\0 ");
    tar_bytes[at + 148..at + 156].copy_from_slice(cksum.as_bytes());

    let file = File::create(&source).unwrap();
    let mut encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    encoder.write_all(&tar_bytes).unwrap();
    encoder.finish().unwrap();
    source
}

/// A-02: das ziel eines tar-`Link` ist archivwurzel-relativ. Mit
/// `path.parent()` als basis galt `../../etc/passwd` aus einem tiefen
/// link-pfad als „innerhalb" (tiefe 2 − 2 + 2 = 2 > 0); die vorfilterung war
/// für hardlinks damit wirkungslos.
#[test]
fn erster_durchgang_lehnt_hardlink_ausbruch_ab() {
    let (source, _destination) = fixture("hardlink-escape", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64/a/b.lnk").unwrap();
        link.set_entry_type(tar::EntryType::Link);
        link.set_link_name("../../etc/passwd").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
    });

    let error = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// Gegenprobe zu A-02: ein hardlink auf ein ziel innerhalb des archivs
/// bleibt erlaubt, auch aus einem unterordner.
#[test]
fn erster_durchgang_erlaubt_hardlink_auf_archivinternes_ziel() {
    let (source, _destination) = fixture("hardlink-inside", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/real.txt").unwrap();
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64/a/b.lnk").unwrap();
        link.set_entry_type(tar::EntryType::Link);
        link.set_link_name("GE-Proton11-5-x86_64/real.txt").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
    });

    let result = first_pass(&source, "GE-Proton11-5-x86_64", 1024);
    assert!(result.is_ok(), "{result:?}");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// a-p1-1-rest: leere einträge zählen gegen das eintrags-cap. genau an der
/// grenze installiert, ein eintrag darüber bricht im ersten durchgang ab,
/// ohne ziel und ohne temp-rest.
#[test]
fn eintrags_cap_stoppt_leere_eintraege_vor_dem_entpacken() {
    for (cap, allowed) in [(4usize, true), (3, false)] {
        let (source, destination) = fixture(&format!("entry-cap-{cap}"), |archive| {
            archive
                .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
                .unwrap();
            for index in 0..3 {
                let mut file = tar::Header::new_gnu();
                file.set_path(format!("GE-Proton11-5-x86_64/leer-{index}"))
                    .unwrap();
                file.set_size(0);
                file.set_cksum();
                archive.append(&file, std::io::empty()).unwrap();
            }
        });
        let mut handle = File::open(&source).unwrap();
        let result = extract_blocking_with_tag_with_hook(
            &mut handle,
            destination.to_str().unwrap(),
            Some("GE-Proton11-5-x86_64"),
            1024,
            cap,
            &|_| true,
            &CancelSignal::new(),
            &mut || {},
            &mut |rename| rename(),
        );
        if allowed {
            assert!(result.is_ok(), "{result:?}");
        } else {
            let error = result.unwrap_err();
            assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
            assert!(error.detail.contains("too many archive entries"), "{error}");
            assert!(!destination.join("GE-Proton11-5-x86_64").exists());
        }
        assert_no_extract_leftovers(&destination);
        let _ = fs::remove_dir_all(source.parent().unwrap());
    }
}

/// A-13: der cap gilt für die summe der angesagten größen. Genau an der
/// grenze bleibt erlaubt, ein byte darüber nicht.
#[test]
fn erster_durchgang_haelt_den_groessen_cap_exakt_ein() {
    for (size, allowed) in [(1024usize, true), (1025, false)] {
        let (source, _destination) = fixture(&format!("size-cap-{size}"), |archive| {
            archive
                .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
                .unwrap();
            let mut file = tar::Header::new_gnu();
            file.set_path("GE-Proton11-5-x86_64/payload.bin").unwrap();
            file.set_size(u64::try_from(size).unwrap());
            file.set_cksum();
            archive.append(&file, vec![0u8; size].as_slice()).unwrap();
        });

        let result = first_pass(&source, "GE-Proton11-5-x86_64", 1024);
        if allowed {
            assert!(result.is_ok(), "{result:?}");
        } else {
            let error = result.unwrap_err();
            assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
        }
        let _ = fs::remove_dir_all(source.parent().unwrap());
    }
}

/// Schreibt `name` samt NUL-terminator als namensfeld des ersten kopfs. Die
/// länge kommt aus der quelle, damit ein zählfehler nicht als fixture-panik
/// auftaucht statt als assertion.
fn patch_name(raw: &mut [u8], name: &[u8]) {
    raw[..name.len()].copy_from_slice(name);
    raw[name.len()] = 0;
}

/// A-13: ein pfad außerhalb der wurzel wird abgewiesen, bevor irgendetwas
/// geschrieben wird (erste schranke gegen zip-slip). Der name ist
/// verschachtelt (`<tag>/../escape`), damit genau die `ParentDir`-klausel in
/// `archive_entry_path` geprüft wird und nicht schon die wurzelprüfung
/// greift. `set_path` lehnt `..` ab, deshalb wird der name im rohstrom
/// gepatcht.
#[test]
fn erster_durchgang_lehnt_pfad_ausserhalb_der_wurzel_ab() {
    let mut header = tar::Header::new_gnu();
    header.set_path("GE-Proton11-5-x86_64/platzhalter").unwrap();
    header.set_size(3);
    header.set_cksum();
    let source = tampered_archive(
        "zip-slip",
        Some("GE-Proton11-5-x86_64"),
        &header,
        b"bad",
        |raw| {
            patch_name(raw, b"GE-Proton11-5-x86_64/../escape");
        },
    );

    let error = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// A-13: ein symlink, dessen ziel aus dem archiv herauszeigt, wird
/// abgewiesen (ziel relativ zum verzeichnis des links).
#[test]
fn erster_durchgang_lehnt_symlink_ausbruch_ab() {
    let (source, _destination) = fixture("symlink-escape", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64/a/link").unwrap();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_link_name("../../../outside").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
    });

    let error = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// Producer 8 (A-04): ein link-eintrag ohne ziel wird mit `incomplete`
/// abgewiesen, nicht mit einer rohmeldung.
#[test]
fn erster_durchgang_meldet_leeres_linkziel_mit_code() {
    for entry_type in [tar::EntryType::Link, tar::EntryType::Symlink] {
        let (source, _destination) = fixture("empty-link-target", |archive| {
            archive
                .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
                .unwrap();
            let mut link = tar::Header::new_gnu();
            link.set_path("GE-Proton11-5-x86_64/leer.lnk").unwrap();
            link.set_entry_type(entry_type);
            // kein set_link_name: das feld bleibt leer, `link_name()` liefert
            // damit `Ok(None)`.
            link.set_size(0);
            link.set_cksum();
            archive.append(&link, std::io::empty()).unwrap();
        });

        let error = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
        assert!(error.has_code(errcode::INCOMPLETE), "{error}");
        let _ = fs::remove_dir_all(source.parent().unwrap());
    }
}

// ---- helfer: link-ziel und eintragsart ----

/// Baut einen tar-strom mit genau einem eintrag und gibt ihn an `run`.
fn with_entry<R>(
    header: &tar::Header,
    run: impl FnOnce(&tar::Entry<'_, std::io::Cursor<&[u8]>>) -> R,
) -> R {
    let mut bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut bytes);
        builder.append(header, std::io::empty()).unwrap();
        builder.finish().unwrap();
    }
    let mut archive = tar::Archive::new(std::io::Cursor::new(bytes.as_slice()));
    let mut entries = archive.entries().unwrap();
    let entry = entries.next().unwrap().unwrap();
    run(&entry)
}

/// A-02/A-04: `link_target` liefert das ziel eines link-eintrags und meldet
/// ein fehlendes ziel mit `incomplete` statt mit einem rohfehler.
#[test]
fn link_target_liefert_ziel_und_meldet_fehlendes_ziel() {
    let mut link = tar::Header::new_gnu();
    link.set_path("GE-Proton11-5-x86_64/lib/libfoo.so").unwrap();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_link_name("libfoo.so.1").unwrap();
    link.set_size(0);
    link.set_cksum();
    let target = with_entry(&link, |entry| link_target(entry, "symlink").unwrap());
    assert_eq!(target, PathBuf::from("libfoo.so.1"));

    let mut ohne_ziel = tar::Header::new_gnu();
    ohne_ziel.set_path("GE-Proton11-5-x86_64/leer.lnk").unwrap();
    ohne_ziel.set_entry_type(tar::EntryType::Link);
    ohne_ziel.set_size(0);
    ohne_ziel.set_cksum();
    let error = with_entry(&ohne_ziel, |entry| {
        link_target(entry, "hardlink").unwrap_err()
    });
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    assert!(
        error.detail.contains("hardlink target is missing"),
        "{error}"
    );
}

/// Die vier prüfungen des ersten durchgangs liegen in `validate_entry_type`:
/// eintragsart, verzeichnis-modus und link-ziel; codes und reihenfolge bleiben.
#[test]
fn validate_entry_type_prueft_art_modus_und_link() {
    let mut regular = tar::Header::new_gnu();
    regular.set_path("GE-Proton11-5-x86_64/version").unwrap();
    regular.set_size(3);
    regular.set_cksum();
    assert!(with_entry(&regular, |entry| validate_entry_type(
        entry,
        tar::EntryType::Regular,
        Path::new("GE-Proton11-5-x86_64/version")
    ))
    .is_ok());

    // ein symlink innerhalb des baums bleibt erlaubt.
    let mut intern = tar::Header::new_gnu();
    intern.set_path("GE-Proton11-5-x86_64/bin/link").unwrap();
    intern.set_entry_type(tar::EntryType::Symlink);
    intern.set_link_name("../lib/libfoo.so").unwrap();
    intern.set_size(0);
    intern.set_cksum();
    assert!(with_entry(&intern, |entry| validate_entry_type(
        entry,
        tar::EntryType::Symlink,
        Path::new("GE-Proton11-5-x86_64/bin/link")
    ))
    .is_ok());

    let dir = directory_header_with_mode("GE-Proton11-5-x86_64/lib", 0o500);
    let error = with_entry(&dir, |entry| {
        validate_entry_type(
            entry,
            tar::EntryType::Directory,
            Path::new("GE-Proton11-5-x86_64/lib"),
        )
    })
    .unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    assert!(
        error.detail.contains("directory mode lacks 0o700"),
        "{error}"
    );

    let mut top = tar::Header::new_gnu();
    top.set_path("GE-Proton11-5-x86_64").unwrap();
    top.set_entry_type(tar::EntryType::Symlink);
    top.set_link_name("lib").unwrap();
    top.set_size(0);
    top.set_cksum();
    let error = with_entry(&top, |entry| {
        validate_entry_type(
            entry,
            tar::EntryType::Symlink,
            Path::new("GE-Proton11-5-x86_64"),
        )
    })
    .unwrap_err();
    assert!(error.has_code(errcode::SYMLINK_REJECTED), "{error}");

    // pin: das link-ziel wird vor der top-level-prüfung gelesen. derselbe
    // top-level-symlink ohne ziel meldet darum `incomplete` und nicht
    // `symlink-rejected`; eine reihenfolge mit der top-level-prüfung zuerst
    // fällt hier auf.
    let mut top_ohne_ziel = tar::Header::new_gnu();
    top_ohne_ziel.set_path("GE-Proton11-5-x86_64").unwrap();
    top_ohne_ziel.set_entry_type(tar::EntryType::Symlink);
    // kein set_link_name: das feld bleibt leer, `link_name()` liefert
    // damit `Ok(None)`.
    top_ohne_ziel.set_size(0);
    top_ohne_ziel.set_cksum();
    let error = with_entry(&top_ohne_ziel, |entry| {
        validate_entry_type(
            entry,
            tar::EntryType::Symlink,
            Path::new("GE-Proton11-5-x86_64"),
        )
    })
    .unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    assert!(!error.has_code(errcode::SYMLINK_REJECTED), "{error}");

    let mut fifo = tar::Header::new_gnu();
    fifo.set_path("GE-Proton11-5-x86_64/fifo").unwrap();
    fifo.set_entry_type(tar::EntryType::Fifo);
    fifo.set_size(0);
    fifo.set_cksum();
    let error = with_entry(&fifo, |entry| {
        validate_entry_type(
            entry,
            tar::EntryType::Fifo,
            Path::new("GE-Proton11-5-x86_64/fifo"),
        )
    })
    .unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    assert!(error.detail.contains("unsupported entry type"), "{error}");
}

/// A-04/8, pin: ein kaputter eintragskopf wird als codiertes `unreadable`
/// gemeldet. Gemessen kommt der fehler aus dem iterator
/// (`read archive entry: numeric field was not a number …`), weil die
/// `tar`-kiste das größenfeld schon beim header-lesen prüft. Die prüfsumme
/// des gepatchten kopfs wird neu gebildet, damit nicht schon sie den
/// eintrag verwirft.
#[test]
fn erster_durchgang_meldet_kaputten_eintragskopf_mit_code() {
    let mut header = tar::Header::new_gnu();
    header.set_path("GE-Proton11-5-x86_64/payload.bin").unwrap();
    header.set_size(3);
    header.set_cksum();
    let source = tampered_archive("bad-entry-size", None, &header, b"ok", |raw| {
        // das größenfeld sind die 12 byte ab offset 124.
        raw[124..135].copy_from_slice(b"xxxxxxxxxxx");
    });

    let error = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
    assert!(error.has_code(errcode::UNREADABLE), "{error}");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// header-größe 0, pax-`size` 4096, leerer body. der iterator springt um
/// die pax-größe weiter; ohne die nullen danach endet der strom vor dem
/// sprung und der durchgang scheitert an eof statt am cap.
fn pax_size_archive(tag: &str) -> (PathBuf, PathBuf) {
    fixture(tag, |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let pax: [(&str, &[u8]); 1] = [("size", b"4096")];
        archive.append_pax_extensions(pax).unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/payload.bin").unwrap();
        file.set_size(0);
        file.set_cksum();
        archive.append(&file, std::io::empty()).unwrap();
        archive.get_mut().write_all(&[0u8; 4096]).unwrap();
    })
}

fn assert_payload_header_zero_pax_4096(source: &Path) {
    use flate2::read::GzDecoder;
    use tar::Archive;

    let mut handle = File::open(source).unwrap();
    let decoder = GzDecoder::new(&mut handle);
    let mut archive = Archive::new(decoder);
    let mut saw_payload = false;
    for entry_result in archive.entries().unwrap() {
        let entry = entry_result.expect("fixture muss bis zum payload lesbar sein");
        if super::is_archive_metadata(entry.header().entry_type()) {
            continue;
        }
        if entry.path().unwrap().ends_with("payload.bin") {
            assert_eq!(entry.header().size().unwrap(), 0, "fixture: header-größe");
            assert_eq!(entry.size(), 4096, "fixture: pax-größe");
            saw_payload = true;
            break;
        }
    }
    assert!(saw_payload, "fixture ohne payload.bin");
}

/// A-P1-1: der cap sieht die pax-größe. verzeichnisgröße 0, datei 4096.
#[test]
fn erster_durchgang_zaehlt_pax_groesse_gegen_den_cap() {
    let (source, _destination) = pax_size_archive("pax-size-first");
    assert_payload_header_zero_pax_4096(&source);

    let limited = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
    assert!(limited.has_code(errcode::SIZE_LIMIT), "{limited}");

    let allowed = first_pass(&source, "GE-Proton11-5-x86_64", 4096);
    assert!(allowed.is_ok(), "{allowed:?}");
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// A-P1-1: der zweite durchgang zählt vor `unpack_in`. über dem cap kommt
/// `size-limit-exceeded`, nicht ein kurzer read, und die datei bleibt weg.
#[test]
fn zweiter_durchgang_lehnt_pax_groesse_vor_dem_entpacken_ab() {
    let (source, destination) = pax_size_archive("pax-size-second");
    assert_payload_header_zero_pax_4096(&source);
    let mut handle = File::open(&source).unwrap();
    let dest_canon = fs::canonicalize(&destination).unwrap();
    let no_cancel = CancelSignal::new();
    let error = extract_archive_into_bound_parent(
        &mut handle,
        &dest_canon,
        "GE-Proton11-5-x86_64",
        1024,
        &no_cancel,
        &mut || {},
        &mut |rename| rename(),
    )
    .unwrap_err();
    assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
    assert!(!error.has_code(errcode::UNREADABLE), "{error}");
    assert!(!destination
        .join("GE-Proton11-5-x86_64/payload.bin")
        .exists());
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

fn directory_header_with_mode(path: &str, mode: u32) -> tar::Header {
    let mut header = directory_header(path);
    header.set_mode(mode);
    header.set_cksum();
    header
}

fn assert_no_extract_leftovers(destination: &Path) {
    let leftovers: Vec<_> = fs::read_dir(destination)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(EXTRACT_PREFIX)
        })
        .collect();
    assert!(leftovers.is_empty(), "temp-rest muss weg sein");
}

/// a-08: `set_mask(0o022)` zieht gruppen- und weltschreibrechte ab.
/// 0o777 wird 0o755, das verzeichnis mit 0o755 bleibt installierbar.
#[test]
fn entpacken_maskiert_weltschreibbares_binary() {
    use std::os::unix::fs::PermissionsExt;

    let (source, destination) = fixture("mask-binary", |archive| {
        archive
            .append(
                &directory_header_with_mode("GE-Proton11-5-x86_64", 0o755),
                std::io::empty(),
            )
            .unwrap();
        let mut file = tar::Header::new_gnu();
        file.set_path("GE-Proton11-5-x86_64/proton").unwrap();
        file.set_mode(0o777);
        file.set_size(3);
        file.set_cksum();
        archive.append(&file, &b"ok\n"[..]).unwrap();
    });
    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let result = extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel,
    );
    assert!(result.is_ok(), "{result:?}");
    let mode = fs::metadata(destination.join("GE-Proton11-5-x86_64/proton"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(
        mode & 0o777,
        0o755,
        "0o777 darf nicht stehen bleiben: {mode:o}"
    );
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// a-08: verzeichnis ohne u+rwx wird im ersten durchgang abgewiesen.
/// nichts wird entpackt, kein `.protium-extract-*`-rest.
#[test]
fn erster_durchgang_lehnt_verzeichnis_ohne_0700_ab() {
    let (source, destination) = fixture("dir-mode-0500", |archive| {
        archive
            .append(
                &directory_header_with_mode("GE-Proton11-5-x86_64", 0o755),
                std::io::empty(),
            )
            .unwrap();
        archive
            .append(
                &directory_header_with_mode("GE-Proton11-5-x86_64/compat", 0o500),
                std::io::empty(),
            )
            .unwrap();
    });
    let error = first_pass(&source, "GE-Proton11-5-x86_64", 1024).unwrap_err();
    assert!(error.has_code(errcode::INCOMPLETE), "{error}");
    assert!(error.detail.contains("0o700"), "{error}");

    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let installed = extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel,
    );
    let installed = installed.unwrap_err();
    assert!(installed.has_code(errcode::INCOMPLETE), "{installed}");
    assert!(!destination.join("GE-Proton11-5-x86_64").exists());
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// Gegenprobe zu a-09: interne links, wie echte builds sie tragen
/// (datei-link, verzeichnis-link, `../x` im baum, `.`), installieren.
#[test]
fn entpacken_installiert_legitime_interne_symlinks() {
    fn link(path: &str, target: &str) -> tar::Header {
        let mut header = tar::Header::new_gnu();
        header.set_path(path).unwrap();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_link_name(target).unwrap();
        header.set_size(0);
        header.set_cksum();
        header
    }
    const TAG: &str = "GE-Proton11-5-x86_64";
    let (source, destination) = fixture("symlink-legit", |archive| {
        for dir in ["", "/files", "/files/lib"] {
            archive
                .append(&directory_header(&format!("{TAG}{dir}")), std::io::empty())
                .unwrap();
        }
        for (path, data) in [("version", &b"ok\n"[..]), ("files/lib/libfoo.so.1", b"lib")] {
            let mut file = tar::Header::new_gnu();
            file.set_path(format!("{TAG}/{path}")).unwrap();
            file.set_size(data.len() as u64);
            file.set_cksum();
            archive.append(&file, data).unwrap();
        }
        for (path, target) in [
            ("files/lib/libfoo.so", "libfoo.so.1"),
            ("files/lib64", "lib"),
            ("files/version", "../version"),
            ("self", "."),
        ] {
            archive
                .append(&link(&format!("{TAG}/{path}"), target), std::io::empty())
                .unwrap();
        }
    });

    let mut handle = File::open(&source).unwrap();
    let result = extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some(TAG),
        1024,
        &|_| true,
        &CancelSignal::new(),
    );
    assert!(result.is_ok(), "{result:?}");
    let tool = destination.join(TAG);
    let read = |path: &str| fs::read_to_string(tool.join(path)).unwrap();
    assert_eq!(
        fs::read_link(tool.join("files/lib/libfoo.so")).unwrap(),
        Path::new("libfoo.so.1")
    );
    assert_eq!(read("files/lib/libfoo.so"), "lib");
    assert_eq!(read("files/lib64/libfoo.so.1"), "lib");
    assert_eq!(read("files/version"), "ok\n");
    assert_eq!(
        fs::canonicalize(tool.join("self")).unwrap(),
        fs::canonicalize(&tool).unwrap()
    );
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// a-09: `a/l -> ..`, `m -> a/l/..` bleibt lexikalisch im baum und zeigt
/// aufgelöst auf das temp-verzeichnis über `<temp>/<tag>`.
#[test]
fn entpacken_lehnt_symlink_kette_aus_dem_baum_ab() {
    let (source, destination) = fixture("symlink-chain", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        archive
            .append(
                &directory_header("GE-Proton11-5-x86_64/a"),
                std::io::empty(),
            )
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64/a/l").unwrap();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_link_name("..").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
        let mut out = tar::Header::new_gnu();
        out.set_path("GE-Proton11-5-x86_64/m").unwrap();
        out.set_entry_type(tar::EntryType::Symlink);
        out.set_link_name("a/l/..").unwrap();
        out.set_size(0);
        out.set_cksum();
        archive.append(&out, std::io::empty()).unwrap();
    });

    let lexical = first_pass(&source, "GE-Proton11-5-x86_64", 1024);
    assert!(
        lexical.is_ok(),
        "kette muss lexikalisch im baum bleiben: {lexical:?}"
    );

    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let error = extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel,
    )
    .unwrap_err();
    assert!(error.has_code(errcode::SYMLINK_REJECTED), "{error}");
    assert!(
        error.detail.contains("symlink target leaves archive"),
        "{error}"
    );
    assert!(!destination.join("GE-Proton11-5-x86_64").exists());
    assert!(
        destination.exists(),
        "zielordner darf nicht mitgelöscht werden"
    );
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

/// a-09: ein dangling symlink bleibt lexikalisch im baum, lässt sich aber
/// nicht auflösen; derselbe code wie beim ausbruch, kein temp-rest.
#[test]
fn entpacken_lehnt_dangling_symlink_ab() {
    let (source, destination) = fixture("symlink-dangling", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64/l").unwrap();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_link_name("fehlt").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
    });

    let lexical = first_pass(&source, "GE-Proton11-5-x86_64", 1024);
    assert!(
        lexical.is_ok(),
        "ziel muss lexikalisch im baum bleiben: {lexical:?}"
    );

    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let error = extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel,
    )
    .unwrap_err();
    assert!(error.has_code(errcode::SYMLINK_REJECTED), "{error}");
    assert!(error.detail.contains("resolve symlink"), "{error}");
    assert!(!destination.join("GE-Proton11-5-x86_64").exists());
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn s13_fehlerdetails_enthalten_weder_temp_noch_zielpfad() {
    let (source, destination) = fixture("symlink-redacted", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        archive
            .append(
                &directory_header("GE-Proton11-5-x86_64/a"),
                std::io::empty(),
            )
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_path("GE-Proton11-5-x86_64/a/l").unwrap();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_link_name("..").unwrap();
        link.set_size(0);
        link.set_cksum();
        archive.append(&link, std::io::empty()).unwrap();
        let mut out = tar::Header::new_gnu();
        out.set_path("GE-Proton11-5-x86_64/m").unwrap();
        out.set_entry_type(tar::EntryType::Symlink);
        out.set_link_name("a/l/..").unwrap();
        out.set_size(0);
        out.set_cksum();
        archive.append(&out, std::io::empty()).unwrap();
    });

    let mut handle = File::open(&source).unwrap();
    let no_cancel = CancelSignal::new();
    let dest_str = destination.to_str().unwrap();
    let error = extract_blocking_with_tag(
        &mut handle,
        dest_str,
        Some("GE-Proton11-5-x86_64"),
        1024,
        &|_| true,
        &no_cancel,
    )
    .unwrap_err();
    assert!(error.has_code(errcode::SYMLINK_REJECTED), "{error}");
    assert!(
        error.detail.contains("symlink target leaves archive"),
        "{error}"
    );
    assert!(!error.detail.contains(dest_str), "{error}");
    assert!(!error.detail.contains(".protium-extract"), "{error}");

    let missing_stat = free_bytes_at(&destination.join("nicht-vorhanden")).unwrap_err();
    assert!(missing_stat.has_code(errcode::UNREADABLE), "{missing_stat}");
    assert!(!missing_stat.detail.contains(dest_str), "{missing_stat}");

    let _ = fs::remove_dir_all(source.parent().unwrap());
}

fn raw_tar_gz_fixture(tag: &str, raw_tar: &[u8]) -> (PathBuf, PathBuf) {
    use flate2::write::GzEncoder;
    use flate2::Compression;

    let root =
        std::env::temp_dir().join(format!("protium-extract-raw-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let destination = root.join("compatibilitytools.d");
    fs::create_dir_all(&destination).unwrap();
    let source = root.join("archive.tar.gz");
    let mut compressed = Vec::new();
    {
        let mut encoder = GzEncoder::new(&mut compressed, Compression::default());
        encoder.write_all(raw_tar).unwrap();
        encoder.finish().unwrap();
    }
    fs::write(&source, compressed).unwrap();
    (source, destination)
}

fn append_tar_record(out: &mut Vec<u8>, header: &tar::Header, payload: &[u8]) {
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(payload);
    let rem = payload.len() % 512;
    if rem != 0 {
        out.extend(std::iter::repeat_n(0u8, 512 - rem));
    }
}

#[test]
fn s13_uebergrosse_pax_und_gnu_metadaten_header_werden_mit_size_limit_abgelehnt() {
    let oversized_len = 64 * 1024 + 1;
    let payload = vec![b'a'; oversized_len];
    for (tag, entry_type) in [
        ("pax-xheader-oom", tar::EntryType::XHeader),
        ("pax-global-oom", tar::EntryType::XGlobalHeader),
        ("gnu-longname-oom", tar::EntryType::GNULongName),
        ("gnu-longlink-oom", tar::EntryType::GNULongLink),
    ] {
        let mut raw = Vec::new();
        let mut ext = tar::Header::new_gnu();
        ext.set_path("GE-Proton11-5-x86_64/meta").unwrap();
        ext.set_entry_type(entry_type);
        ext.set_size(oversized_len as u64);
        ext.set_cksum();
        append_tar_record(&mut raw, &ext, &payload);
        raw.extend(std::iter::repeat_n(0u8, 1024));

        let (source, _destination) = raw_tar_gz_fixture(tag, &raw);
        let err = first_pass(&source, "GE-Proton11-5-x86_64", 1024 * 1024).unwrap_err();
        assert!(
            err.has_code(errcode::SIZE_LIMIT) && err.detail.contains("metadata"),
            "{tag}: expected metadata size-limit-exceeded, got {err}"
        );
        let _ = fs::remove_dir_all(source.parent().unwrap());
    }
}

#[test]
fn s13_gnu_sparse_eintrag_wird_als_incomplete_abgelehnt() {
    let mut raw = Vec::new();
    append_tar_record(&mut raw, &directory_header("GE-Proton11-5-x86_64"), &[]);
    let mut sparse = tar::Header::new_gnu();
    sparse.set_path("GE-Proton11-5-x86_64/sparse.bin").unwrap();
    sparse.set_entry_type(tar::EntryType::GNUSparse);
    sparse.set_size(0);
    // isextended = 1 ohne Extension-Block: ohne BoundedTarStream meldet tar-rs UNREADABLE.
    sparse.as_mut_bytes()[482] = 1;
    sparse.set_cksum();
    append_tar_record(&mut raw, &sparse, &[]);
    raw.extend(std::iter::repeat_n(0u8, 1024));

    let (source, _destination) = raw_tar_gz_fixture("gnu-sparse", &raw);
    let err = first_pass(&source, "GE-Proton11-5-x86_64", 1024 * 1024).unwrap_err();
    assert!(
        err.has_code(errcode::INCOMPLETE) && err.detail.contains("GNUSparse"),
        "expected incomplete GNUSparse, got {err}"
    );
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn s13_gzip_zero_block_bombe_bricht_am_stream_cap_ab() {
    let mut raw = Vec::new();
    append_tar_record(&mut raw, &directory_header("GE-Proton11-5-x86_64"), &[]);
    // 4 * 48 KiB XGlobalHeader (jeweils <= 64 KiB) umgehen `entries` und `unpack_bytes`,
    // übersteigen aber zusammen `max_decompressed_stream_bytes(1024, 4)` (= 148480).
    let chunk = vec![0u8; 48 * 1024];
    for index in 0..4 {
        let mut global = tar::Header::new_gnu();
        global
            .set_path(format!("GE-Proton11-5-x86_64/global-{index}"))
            .unwrap();
        global.set_entry_type(tar::EntryType::XGlobalHeader);
        global.set_size(chunk.len() as u64);
        global.set_cksum();
        append_tar_record(&mut raw, &global, &chunk);
    }
    raw.extend(std::iter::repeat_n(0u8, 1024));

    let (source, destination) = raw_tar_gz_fixture("gzip-zero-bomb", &raw);
    let mut handle = File::open(&source).unwrap();
    let err = extract_blocking_with_tag_with_hook(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        1024,
        4,
        &|_| true,
        &CancelSignal::new(),
        &mut || {},
        &mut |rename| rename(),
    )
    .unwrap_err();
    assert!(
        err.has_code(errcode::SIZE_LIMIT) && err.detail.contains("stream"),
        "expected stream size-limit-exceeded, got {err}"
    );
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn s13_pax_size_override_haelt_stream_fuer_zweiten_eintrag_synchron() {
    let (source, destination) = fixture("pax-second-entry", |archive| {
        archive
            .append(&directory_header("GE-Proton11-5-x86_64"), std::io::empty())
            .unwrap();
        let pax: [(&str, &[u8]); 1] = [("size", b"4096")];
        archive.append_pax_extensions(pax).unwrap();
        let mut big = tar::Header::new_gnu();
        big.set_path("GE-Proton11-5-x86_64/payload.bin").unwrap();
        big.set_size(0);
        big.set_cksum();
        archive.append(&big, std::io::empty()).unwrap();
        archive.get_mut().write_all(&[0x41u8; 4096]).unwrap();

        let body = b"ok";
        let mut second = tar::Header::new_gnu();
        second.set_path("GE-Proton11-5-x86_64/second.txt").unwrap();
        second.set_size(body.len() as u64);
        second.set_cksum();
        archive.append(&second, &body[..]).unwrap();
    });

    let mut handle = File::open(&source).unwrap();
    extract_blocking_with_tag(
        &mut handle,
        destination.to_str().unwrap(),
        Some("GE-Proton11-5-x86_64"),
        8192,
        &|_| true,
        &CancelSignal::new(),
    )
    .unwrap();
    assert_eq!(
        fs::read(destination.join("GE-Proton11-5-x86_64/second.txt")).unwrap(),
        b"ok"
    );
    let _ = fs::remove_dir_all(source.parent().unwrap());
}

#[test]
fn s13_pax_desync_wird_fail_closed_verworfen() {
    for (tag, use_old_format) in [("xglobal-desync", false), ("old-ext-desync", true)] {
        let mut raw = Vec::new();
        append_tar_record(&mut raw, &directory_header("GE-Proton11-5-x86_64"), &[]);

        // 1. Gültiges PAX XHeader mit size=536870912 (exakt 18 Bytes: "18 size=536870912\n")
        let pax_payload = b"18 size=536870912\n";
        let mut pax = tar::Header::new_ustar();
        pax.set_path("PaxHeader/f").unwrap();
        pax.set_entry_type(tar::EntryType::XHeader);
        pax.set_size(pax_payload.len() as u64);
        pax.set_cksum();
        append_tar_record(&mut raw, &pax, pax_payload);

        // 2. Dazwischenliegender Header, bei dem tar-rs `pax_extensions` verwirft:
        // entweder XGlobalHeader (`g`) oder Old-Format `'L'`.
        if use_old_format {
            let mut old = tar::Header::new_old();
            old.set_path("GE-Proton11-5-x86_64/old-ext").unwrap();
            old.set_entry_type(tar::EntryType::GNULongName);
            old.set_size(0);
            old.set_cksum();
            append_tar_record(&mut raw, &old, &[]);
        } else {
            let mut global = tar::Header::new_ustar();
            global.set_path("GE-Proton11-5-x86_64/global").unwrap();
            global.set_entry_type(tar::EntryType::XGlobalHeader);
            global.set_size(0);
            global.set_cksum();
            append_tar_record(&mut raw, &global, &[]);
        }

        // 3. Regular File mit size=0 (tar-rs erwartet danach den nächsten Header!)
        let mut reg = tar::Header::new_gnu();
        reg.set_path("GE-Proton11-5-x86_64/a").unwrap();
        reg.set_size(0);
        reg.set_cksum();
        append_tar_record(&mut raw, &reg, &[]);

        // 4. Direkt danach: übergroßes GNULongName (> 64 KiB).
        let big_len = 64 * 1024 + 1;
        let mut big_long = tar::Header::new_gnu();
        big_long.set_path("GE-Proton11-5-x86_64/long").unwrap();
        big_long.set_entry_type(tar::EntryType::GNULongName);
        big_long.set_size(big_len as u64);
        big_long.set_cksum();
        append_tar_record(&mut raw, &big_long, &vec![b'a'; big_len]);
        raw.extend(std::iter::repeat_n(0u8, 1024));

        let (source, _destination) = raw_tar_gz_fixture(tag, &raw);
        let err = first_pass(&source, "GE-Proton11-5-x86_64", 1024 * 1024).unwrap_err();
        if use_old_format {
            assert!(
                err.has_code(errcode::SIZE_LIMIT) && err.detail.contains("metadata"),
                "{tag}: expected metadata size-limit-exceeded, got {err}"
            );
        } else {
            // tar lehnt den desync selbst fail-closed ab, bevor unser metadaten-cap
            // greift; beide ausgaenge sind fail-closed.
            assert!(
                err.has_code(errcode::UNREADABLE),
                "{tag}: expected fail-closed tar desync rejection, got {err}"
            );
        }
        let _ = fs::remove_dir_all(source.parent().unwrap());
    }
}

#[test]
fn s13_zweiter_durchgang_unwrapped_tar_error_bei_stream_limit() {
    // max_unpack_bytes = 512, max_entries = 1 => max_decompressed_stream_bytes = 135680.
    // Vor dem payload-Read stehen 135680 Bytes im Stream, sodass erst `unpack_in` das Limit reißt.
    let mut raw = Vec::new();
    append_tar_record(&mut raw, &directory_header("GE-Proton11-5-x86_64"), &[]);
    for (idx, len) in [(0usize, 65_536usize), (1, 65_536), (2, 2_048)] {
        let mut g = tar::Header::new_gnu();
        g.set_path(format!("GE-Proton11-5-x86_64/g-{idx}")).unwrap();
        g.set_entry_type(tar::EntryType::XGlobalHeader);
        g.set_size(len as u64);
        g.set_cksum();
        append_tar_record(&mut raw, &g, &vec![0u8; len]);
    }
    let body = vec![0x42u8; 400];
    let mut file = tar::Header::new_gnu();
    file.set_path("GE-Proton11-5-x86_64/file.bin").unwrap();
    file.set_size(body.len() as u64);
    file.set_cksum();
    append_tar_record(&mut raw, &file, &body);
    raw.extend(std::iter::repeat_n(0u8, 1024));

    let (source, destination) = raw_tar_gz_fixture("second-pass-tar-error", &raw);
    let mut handle = File::open(&source).unwrap();
    let dest_canon = fs::canonicalize(&destination).unwrap();
    let err = extract_archive_into_bound_parent_with_limits(
        &mut handle,
        &dest_canon,
        "GE-Proton11-5-x86_64",
        512,
        1,
        &CancelSignal::new(),
        &mut || {},
        &mut |rename| rename(),
    )
    .unwrap_err();
    assert!(
        err.has_code(errcode::SIZE_LIMIT) && err.detail.contains("stream"),
        "expected unwrapped stream size-limit-exceeded in second pass, got {err}"
    );
    assert_no_extract_leftovers(&destination);
    let _ = fs::remove_dir_all(source.parent().unwrap());
}
