use super::*;
use crate::commands::test_util::fixture_dir;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

/// tempdir-fixture fuer die deskriptorhelfer. geprüft wird die fehlerklasse
/// (code + errno), nicht eine textzeile: die codes sind der vertrag.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = fixture_dir("fd", tag);
        Self { root }
    }

    fn bound_dir(&self) -> PathBuf {
        let dir = self.root.join("bound");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn absolute_fd(&self) -> OwnedFd {
        open_absolute_dir(&self.bound_dir()).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn hex_lower_ist_leer_fuer_leere_eingabe() {
    assert_eq!(hex_lower(&[]), "");
}

#[test]
fn hex_lower_schreibt_klein_und_immer_zweistellig() {
    // fuehrende nullen und werte ab 0x10 muessen erhalten bleiben, sonst
    // kollabieren hashes und token.
    assert_eq!(hex_lower(&[0x00, 0x0f, 0x10, 0xa5, 0xff]), "000f10a5ff");
    assert_eq!(hex_lower(&[0u8; 3]), "000000");
}

#[test]
fn component_name_lehnt_nul_im_namen_ab() {
    let error = component_name(OsStr::from_bytes(b"a\0b")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn open_dir_at_lehnt_nul_im_namen_ab() {
    let fixture = Fixture::new("nul-component");
    let root_fd = fixture.absolute_fd();
    let error = open_dir_at(root_fd.as_raw_fd(), OsStr::from_bytes(b"a\0b")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn open_absolute_dir_lehnt_nul_im_pfad_ab() {
    let error = open_absolute_dir(Path::new("/tmp/a\0b")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn open_absolute_dir_unterscheidet_fehlend_und_datei() {
    let fixture = Fixture::new("absolute");
    let missing = fixture.root.join("fehlt");
    assert_eq!(
        open_absolute_dir(&missing).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    let file = fixture.root.join("datei");
    fs::write(&file, "x").unwrap();
    assert_eq!(
        open_absolute_dir(&file).unwrap_err().raw_os_error(),
        Some(libc::ENOTDIR)
    );
}

#[test]
fn open_absolute_dir_folgt_keinem_symlink() {
    let fixture = Fixture::new("absolute-symlink");
    let target = fixture.root.join("ziel");
    fs::create_dir_all(&target).unwrap();
    let link = fixture.root.join("verweis");
    symlink(&target, &link).unwrap();

    // O_NOFOLLOW: der deskriptor darf nie ueber einen verweis laufen.
    assert!(open_absolute_dir(&link).is_err());
}

#[test]
fn sync_dir_fd_synchronisiert_und_meldet_einen_ungueltigen_deskriptor() {
    let fixture = Fixture::new("sync");
    let root_fd = fixture.absolute_fd();
    sync_dir_fd(root_fd.as_raw_fd()).unwrap();
    let error = sync_dir_fd(-1).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::EBADF));
}

#[test]
fn open_bound_root_fd_meldet_fehlenden_ordner_als_not_found() {
    let fixture = Fixture::new("bound-missing");
    let missing = fixture.root.join("fehlt");
    let error = open_bound_root_fd(&missing, &mut || {}).unwrap_err();
    assert!(error.has_code(errcode::NOT_FOUND), "{error}");
}

#[test]
fn open_bound_root_fd_meldet_eine_datei_als_not_a_directory() {
    let fixture = Fixture::new("bound-file");
    let file = fixture.root.join("datei");
    fs::write(&file, "x").unwrap();
    let error = open_bound_root_fd(&file, &mut || {}).unwrap_err();
    assert!(error.has_code(errcode::NOT_A_DIRECTORY), "{error}");
}

#[test]
fn open_bound_root_fd_lehnt_einen_symlink_als_wurzel_ab() {
    let fixture = Fixture::new("bound-symlink");
    let target = fixture.root.join("ziel");
    fs::create_dir_all(&target).unwrap();
    let link = fixture.root.join("wurzel");
    symlink(&target, &link).unwrap();

    // metadata folgt dem verweis, der O_NOFOLLOW-open nicht: der aufruf muss
    // fehlschlagen statt einen deskriptor mit fremder identitaet zu liefern.
    let error = open_bound_root_fd(&link, &mut || {}).unwrap_err();
    assert!(error.has_code(errcode::UNREADABLE), "{error}");
}

#[test]
fn open_bound_root_fd_belegt_die_identitaet_des_geoeffneten_deskriptors() {
    let fixture = Fixture::new("bound-identity");
    fs::create_dir_all(fixture.bound_dir()).unwrap();
    let expected = FdIdentity::of(&fs::metadata(fixture.bound_dir()).unwrap());

    let mut hooked = false;
    let fd = open_bound_root_fd(&fixture.bound_dir(), &mut || hooked = true).unwrap();

    // der hook laeuft zwischen stat und open; ohne ihn waere der
    // identitaetsvergleich nicht belegbar.
    assert!(hooked);
    assert_eq!(fd_identity(fd.as_raw_fd()).unwrap(), expected);
}

#[test]
fn open_bound_root_fd_bricht_bei_identitaetswechsel_ab() {
    let fixture = Fixture::new("bound-swap");
    let bound = fixture.bound_dir();
    let replacement = fixture.root.join("ersatz");
    fs::create_dir_all(&bound).unwrap();
    fs::create_dir_all(&replacement).unwrap();

    let mut swapped = false;
    let error = open_bound_root_fd(&bound, &mut || {
        if !swapped {
            // gleicher pfad, andere identitaet: nur der stat-open-fstat-vergleich
            // sieht den tausch, ein pfadbasierter read nicht.
            fs::rename(&bound, fixture.root.join("alt")).unwrap();
            fs::rename(&replacement, &bound).unwrap();
            swapped = true;
        }
    })
    .unwrap_err();

    assert!(error.has_code(errcode::TARGET_CHANGED), "{error}");
}

#[test]
fn read_fd_bytes_liest_bis_genau_max_bytes() {
    let fixture = Fixture::new("read-exact");
    let path = fixture.root.join("datei");
    let payload = vec![b'a'; 16];
    fs::write(&path, &payload).unwrap();

    let mut file = fs::File::open(&path).unwrap();
    let bytes = read_fd_bytes(&mut file, "fixture", 16, &mut |_| {}).unwrap();

    assert_eq!(bytes, payload);
}

#[test]
fn read_fd_bytes_lehnt_eine_datei_ueber_max_bytes_ab() {
    let fixture = Fixture::new("read-too-large");
    let path = fixture.root.join("datei");
    fs::write(&path, vec![b'a'; 17]).unwrap();

    let mut file = fs::File::open(&path).unwrap();
    let error = read_fd_bytes(&mut file, "fixture", 16, &mut |_| {}).unwrap_err();

    assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
    assert!(error.detail.contains("fixture"), "{error}");
}

#[test]
fn read_fd_bytes_meldet_einen_internen_overflow_als_size_limit() {
    let fixture = Fixture::new("read-overflow");
    let path = fixture.root.join("datei");
    fs::write(&path, b"abcd").unwrap();

    let mut file = fs::File::open(&path).unwrap();
    // R-03 (Audit 2026-11-17): `max_bytes + 1` ueberlaeuft nur bei u64::MAX;
    // produktionsaufrufer bleiben darunter, der zweig ist nur hier erreichbar.
    let error = read_fd_bytes(&mut file, "fixture", u64::MAX, &mut |_| {}).unwrap_err();

    assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
}

#[test]
fn read_fd_bytes_liest_erst_nach_dem_hook() {
    let fixture = Fixture::new("read-hook");
    let path = fixture.root.join("datei");
    fs::write(&path, "abcd").unwrap();

    let mut file = fs::File::open(&path).unwrap();
    let mut calls = 0;
    let bytes = read_fd_bytes(&mut file, "fixture", 16, &mut |_| calls += 1).unwrap();

    assert_eq!(calls, 1);
    assert_eq!(bytes.as_slice(), b"abcd");
}

#[test]
fn read_fd_bytes_prueft_die_groesse_nach_dem_lesen_erneut() {
    let fixture = Fixture::new("read-growth");
    let path = fixture.root.join("datei");
    fs::write(&path, vec![b'a'; 16]).unwrap();

    let mut file = fs::File::open(&path).unwrap();
    // zwischen stat und read waechst die datei. Der take(max+1)-read liefert
    // dann ein byte zu viel; ohne die nachpruefung ginge der cap durch.
    let error = read_fd_bytes(&mut file, "fixture", 16, &mut |_| {
        let mut appended = fs::OpenOptions::new().append(true).open(&path).unwrap();
        appended.write_all(b"x").unwrap();
    })
    .unwrap_err();

    assert!(error.has_code(errcode::SIZE_LIMIT), "{error}");
}

#[test]
fn read_fd_bytes_lehnt_ein_verzeichnis_ab() {
    let fixture = Fixture::new("read-directory");
    let mut dir = fs::File::open(fixture.bound_dir()).unwrap();

    let error = read_fd_bytes(&mut dir, "fixture", 16, &mut |_| {}).unwrap_err();

    assert!(error.has_code(errcode::NOT_A_DIRECTORY), "{error}");
}

#[test]
fn open_or_create_dir_at_legt_fehlendes_verzeichnis_mit_700_an() {
    let fixture = Fixture::new("create-missing");
    let root_fd = fixture.absolute_fd();

    let created = open_or_create_dir_at(root_fd.as_raw_fd(), OsStr::new("neu")).unwrap();

    let target = fixture.bound_dir().join("neu");
    let metadata = fs::metadata(&target).unwrap();
    assert!(metadata.is_dir());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
    assert_eq!(
        fd_identity(created.as_raw_fd()).unwrap(),
        FdIdentity::of(&metadata)
    );
}

#[test]
fn open_or_create_dir_at_ist_idempotent() {
    let fixture = Fixture::new("create-existing");
    let root_fd = fixture.absolute_fd();

    let first = open_or_create_dir_at(root_fd.as_raw_fd(), OsStr::new("neu")).unwrap();
    let second = open_or_create_dir_at(root_fd.as_raw_fd(), OsStr::new("neu")).unwrap();

    // zweiter aufruf: kein mkdir, dieselbe verzeichnisidentitaet.
    assert_eq!(
        fd_identity(first.as_raw_fd()).unwrap(),
        fd_identity(second.as_raw_fd()).unwrap()
    );
}

#[test]
fn open_or_create_dir_at_lehnt_eine_vorhandene_datei_ab() {
    let fixture = Fixture::new("create-file");
    let root_fd = fixture.absolute_fd();
    fs::write(fixture.bound_dir().join("eintrag"), "x").unwrap();

    let error = open_or_create_dir_at(root_fd.as_raw_fd(), OsStr::new("eintrag")).unwrap_err();

    // ENOTDIR ist kein NotFound: der AlreadyExists-zweig darf hier nicht greifen.
    assert_eq!(error.raw_os_error(), Some(libc::ENOTDIR));
}

#[test]
fn open_steamapps_fd_unterscheidet_fehlend_datei_und_symlink() {
    let fixture = Fixture::new("steamapps-open");
    let root_fd = fixture.absolute_fd();
    let steamapps = fixture.bound_dir().join("steamapps");

    assert_eq!(
        open_steamapps_fd(root_fd.as_raw_fd()).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    fs::write(&steamapps, "x").unwrap();
    assert_eq!(
        open_steamapps_fd(root_fd.as_raw_fd())
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ENOTDIR)
    );

    fs::remove_file(&steamapps).unwrap();
    let target = fixture.root.join("ziel");
    fs::create_dir_all(&target).unwrap();
    symlink(&target, &steamapps).unwrap();
    // O_DIRECTORY|O_NOFOLLOW: der verweis liefert ENOTDIR, nicht ELOOP.
    assert_eq!(
        open_steamapps_fd(root_fd.as_raw_fd())
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ENOTDIR)
    );

    fs::remove_file(&steamapps).unwrap();
    fs::create_dir(&steamapps).unwrap();
    let fd = open_steamapps_fd(root_fd.as_raw_fd()).unwrap();
    assert_eq!(
        fd_identity(fd.as_raw_fd()).unwrap(),
        FdIdentity::of(&fs::metadata(&steamapps).unwrap())
    );
}

#[test]
fn entry_snapshot_at_klassifiziert_und_folgt_keinem_symlink() {
    let fixture = Fixture::new("entry-snapshot");
    let root_fd = fixture.absolute_fd();
    let dir = fixture.bound_dir();
    fs::create_dir(dir.join("verzeichnis")).unwrap();
    fs::write(dir.join("datei"), "x").unwrap();
    let target = fixture.root.join("ziel");
    fs::create_dir_all(&target).unwrap();
    symlink(&target, dir.join("verweis")).unwrap();

    let directory = entry_snapshot_at(root_fd.as_raw_fd(), OsStr::new("verzeichnis")).unwrap();
    let file = entry_snapshot_at(root_fd.as_raw_fd(), OsStr::new("datei")).unwrap();
    let link = entry_snapshot_at(root_fd.as_raw_fd(), OsStr::new("verweis")).unwrap();
    let missing = entry_snapshot_at(root_fd.as_raw_fd(), OsStr::new("fehlt")).unwrap_err();

    assert_eq!(directory.kind, DirEntryKind::Directory);
    assert!(!directory.is_regular_file);
    assert_eq!(file.kind, DirEntryKind::Other);
    assert!(file.is_regular_file);
    assert!(file.modified_secs.is_some());
    // der verweis wird nicht verfolgt: sonst stuende hier Directory.
    assert_eq!(link.kind, DirEntryKind::Symlink);
    assert!(!link.is_regular_file);
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    // die identitaet ist die des klassifizierten, nicht die des ziels.
    let opened = open_dir_at(root_fd.as_raw_fd(), OsStr::new("verzeichnis")).unwrap();
    assert_eq!(directory.identity, fd_identity(opened.as_raw_fd()).unwrap());
}

#[test]
fn fd_identity_paart_wie_from_stat_und_of() {
    let fixture = Fixture::new("from-stat");
    let dir = fixture.bound_dir();
    let metadata = fs::metadata(&dir).unwrap();
    let fd = open_absolute_dir(&dir).unwrap();

    assert_eq!(
        FdIdentity::of(&metadata),
        fd_identity(fd.as_raw_fd()).unwrap()
    );
}

#[test]
fn fd_identity_konstruiert_ueber_from_stat() {
    // quelltext-pin: genau eine stat-basierte konstruktionsstelle fuer das paar.
    let source = include_str!("fd.rs");
    let start = source
        .find("fn fd_identity")
        .expect("fd_identity muss existieren");
    let rest = &source[start..];
    let end = rest.find("\n}\n").expect("ende von fd_identity fehlt");
    assert!(
        rest[..end].contains("FdIdentity::from_stat(&stat)"),
        "fd_identity muss ueber FdIdentity::from_stat bauen"
    );
}

#[test]
fn read_fd_path_liefert_den_pfad_auch_nach_einem_rename() {
    let fixture = Fixture::new("fd-path");
    let dir = fixture.bound_dir();
    let fd = open_absolute_dir(&dir).unwrap();
    assert_eq!(read_fd_path(&fd).unwrap(), fs::canonicalize(&dir).unwrap());

    let renamed = fixture.root.join("umbenannt");
    fs::rename(&dir, &renamed).unwrap();
    assert_eq!(
        read_fd_path(&fd).unwrap(),
        fs::canonicalize(&renamed).unwrap()
    );
}

#[test]
fn read_fd_path_meldet_ein_geloeschtes_verzeichnis_als_blocked() {
    let fixture = Fixture::new("fd-path-deleted");
    let dir = fixture.bound_dir();
    let fd = open_absolute_dir(&dir).unwrap();
    fs::remove_dir(&dir).unwrap();

    assert_eq!(
        read_fd_path(&fd).unwrap_err(),
        errcode::AppError::new(errcode::BLOCKED)
    );
}

#[test]
fn validate_fd_path_bytes_lehnt_nul_und_deleted_ab() {
    assert_eq!(
        validate_fd_path_bytes(b"/a\0b").unwrap_err(),
        errcode::AppError::new(errcode::BLOCKED)
    );
    assert_eq!(
        validate_fd_path_bytes(b"/a (deleted)").unwrap_err(),
        errcode::AppError::new(errcode::BLOCKED)
    );
    assert_eq!(validate_fd_path_bytes(b"/a").unwrap(), Path::new("/a"));
}

#[test]
fn fd_path_error_mappt_not_found_permission_und_sonstige() {
    for (kind, expected) in [
        (io::ErrorKind::NotFound, errcode::NOT_FOUND),
        (io::ErrorKind::PermissionDenied, errcode::UNREADABLE),
        (io::ErrorKind::BrokenPipe, errcode::BLOCKED),
    ] {
        assert_eq!(
            fd_path_error(&io::Error::from(kind)),
            errcode::AppError::new(expected),
            "{kind:?}"
        );
    }
}

#[test]
fn open_or_create_dir_at_folgt_keinem_symlink() {
    let fixture = Fixture::new("create-symlink");
    let root_fd = fixture.absolute_fd();
    let target = fixture.root.join("ziel");
    fs::create_dir_all(&target).unwrap();
    symlink(&target, fixture.bound_dir().join("verweis")).unwrap();

    assert!(open_or_create_dir_at(root_fd.as_raw_fd(), OsStr::new("verweis")).is_err());
    assert!(fs::symlink_metadata(fixture.bound_dir().join("verweis"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn o_flags_kommen_aus_libc_und_open_helpers_lehnen_symlinks_ab() {
    assert_eq!(O_RDONLY, libc::O_RDONLY);
    assert_eq!(O_WRONLY, libc::O_WRONLY);
    assert_eq!(O_CREAT, libc::O_CREAT);
    assert_eq!(O_EXCL, libc::O_EXCL);
    assert_eq!(O_DIRECTORY, libc::O_DIRECTORY);
    assert_eq!(O_NOFOLLOW, libc::O_NOFOLLOW);
    assert_eq!(O_CLOEXEC, libc::O_CLOEXEC);

    let production = crate::commands::test_util::production_source(include_str!("fd.rs"));
    for libc_name in [
        "libc::O_RDONLY",
        "libc::O_WRONLY",
        "libc::O_CREAT",
        "libc::O_EXCL",
        "libc::O_DIRECTORY",
        "libc::O_NOFOLLOW",
        "libc::O_CLOEXEC",
    ] {
        assert!(
            production.contains(libc_name),
            "fd.rs muss {libc_name} aus libc beziehen"
        );
    }

    let fixture = Fixture::new("open-symlink");
    let root_fd = fixture.absolute_fd();
    let target_dir = fixture.root.join("ziel-dir");
    let target_file = fixture.root.join("ziel-file");
    fs::create_dir_all(&target_dir).unwrap();
    fs::write(&target_file, b"ok").unwrap();
    symlink(&target_dir, fixture.bound_dir().join("dir-link")).unwrap();
    symlink(&target_file, fixture.bound_dir().join("file-link")).unwrap();

    let dir_err = open_dir_at(root_fd.as_raw_fd(), OsStr::new("dir-link")).unwrap_err();
    assert!(matches!(
        dir_err.raw_os_error(),
        Some(libc::ELOOP) | Some(libc::ENOTDIR)
    ));
    let file_err = open_file_at(root_fd.as_raw_fd(), OsStr::new("file-link")).unwrap_err();
    assert_eq!(file_err.raw_os_error(), Some(libc::ELOOP));
}

fn current_process_umask() -> u32 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("Umask:"))
        .expect("Umask-Zeile in /proc/self/status fehlt");
    u32::from_str_radix(line.trim_start_matches("Umask:").trim(), 8).unwrap()
}

#[test]
fn create_exclusive_at_setzt_expliziten_modus_umask_bewusst() {
    let fixture = Fixture::new("create-exclusive-mode");
    let root_fd = fixture.absolute_fd();
    let umask = current_process_umask();

    for (name, requested) in [("rw.tmp", 0o600u32), ("ro.tmp", 0o400u32)] {
        let file = create_exclusive_at(root_fd.as_raw_fd(), OsStr::new(name), requested).unwrap();
        let actual = file.metadata().unwrap().permissions().mode() & 0o7777;
        assert_eq!(
            actual,
            requested & !umask,
            "create_exclusive_at({requested:o}) mit umask {umask:04o}"
        );
        assert_eq!(
            actual & 0o077,
            0,
            "keine Gruppen-/Andere-Rechte: {actual:o}"
        );
    }

    // Zweiter Aufruf auf denselben Namen muss wegen O_EXCL fehlschlagen.
    let dup = create_exclusive_at(root_fd.as_raw_fd(), OsStr::new("rw.tmp"), 0o600).unwrap_err();
    assert_eq!(dup.kind(), io::ErrorKind::AlreadyExists);
}

#[test]
fn config_target_mode_behaelt_nur_besitzerrechte_und_strippt_spezialbits() {
    for (original, expected) in [
        (0o4755u32, 0o700u32),
        (0o6755, 0o700),
        (0o1755, 0o700),
        (0o7777, 0o700),
        (0o644, 0o600),
        (0o400, 0o400),
        (0o700, 0o700),
        (0o000, 0o000),
    ] {
        assert_eq!(
            config_target_mode(original),
            expected,
            "original {original:o} muss {expected:o} ergeben"
        );
    }
}

#[test]
fn regular_file_usage_liefert_identitaet_und_bloecke_und_weist_nicht_regulaere_ab() {
    use std::os::unix::fs::MetadataExt;

    let fixture = Fixture::new("regular-file-usage");
    let dir = fixture.bound_dir();
    let file_path = dir.join("daten.bin");
    fs::write(&file_path, vec![0x5Au8; 8192]).unwrap();

    let file = fs::File::open(&file_path).unwrap();
    let expected_meta = file.metadata().unwrap();
    let (identity, used_bytes) = regular_file_usage(&file, "daten.bin").unwrap();
    assert_eq!(identity, FdIdentity::of(&expected_meta));
    assert_eq!(used_bytes, expected_meta.blocks() * 512);

    // Verzeichnis wird abgewiesen.
    let dir_handle = fs::File::open(&dir).unwrap();
    let dir_err = regular_file_usage(&dir_handle, "verzeichnis").unwrap_err();
    assert!(dir_err.has_code(errcode::NOT_A_DIRECTORY), "{dir_err}");

    // Symlink-Deskriptor (O_PATH | O_NOFOLLOW) wird ebenfalls abgewiesen.
    let link_path = dir.join("verweis");
    symlink(&file_path, &link_path).unwrap();
    let dir_fd = fixture.absolute_fd();
    let link_name = component_name(OsStr::new("verweis")).unwrap();
    let raw_link_fd = unsafe {
        libc::openat(
            dir_fd.as_raw_fd(),
            link_name.as_ptr(),
            libc::O_PATH | O_NOFOLLOW | O_CLOEXEC,
            0,
        )
    };
    assert!(raw_link_fd >= 0, "O_PATH-Open auf Symlink muss gelingen");
    let link_file = unsafe { fs::File::from_raw_fd(raw_link_fd) };
    let link_err = regular_file_usage(&link_file, "verweis").unwrap_err();
    assert!(link_err.has_code(errcode::NOT_A_DIRECTORY), "{link_err}");
}

#[test]
fn open_bound_root_fd_fehler_enthalten_keinen_pfad() {
    let fixture = Fixture::new("bound-redacted-errors");
    let root_str = fixture.root.to_string_lossy().into_owned();

    let missing = fixture.root.join("fehlt-fuer-stat");
    let missing_err = open_bound_root_fd(&missing, &mut || {}).unwrap_err();
    assert!(!missing_err.detail.contains(&root_str), "{missing_err}");

    let file = fixture.root.join("keine-dir");
    fs::write(&file, "x").unwrap();
    let file_err = open_bound_root_fd(&file, &mut || {}).unwrap_err();
    assert!(file_err.has_code(errcode::NOT_A_DIRECTORY), "{file_err}");
    assert!(!file_err.detail.contains(&root_str), "{file_err}");

    let target = fixture.root.join("ziel");
    fs::create_dir_all(&target).unwrap();
    let link = fixture.root.join("link");
    symlink(&target, &link).unwrap();
    let link_err = open_bound_root_fd(&link, &mut || {}).unwrap_err();
    assert!(link_err.has_code(errcode::UNREADABLE), "{link_err}");
    assert!(link_err.detail.contains("descriptor open"), "{link_err}");
    assert!(!link_err.detail.contains(&root_str), "{link_err}");

    let bound = fixture.bound_dir();
    let replacement = fixture.root.join("ersatz-redacted");
    fs::create_dir_all(&bound).unwrap();
    fs::create_dir_all(&replacement).unwrap();
    let mut swapped = false;
    let swap_err = open_bound_root_fd(&bound, &mut || {
        if !swapped {
            swapped = true;
            fs::remove_dir_all(&bound).unwrap();
            fs::rename(&replacement, &bound).unwrap();
        }
    })
    .unwrap_err();
    assert!(swap_err.has_code(errcode::TARGET_CHANGED), "{swap_err}");
    assert!(
        swap_err.detail.contains("changed while opening descriptor"),
        "{swap_err}"
    );
    assert!(!swap_err.detail.contains(&root_str), "{swap_err}");
}

#[test]
fn s13_open_bound_root_fd_lehnt_zwischenkomponenten_symlink_swap_im_hook_ab() {
    let fixture = Fixture::new("bound-mid-symlink-swap");
    let mid = fixture.root.join("a");
    let target = mid.join("b/ziel");
    let foreign = fixture.root.join("fremd");
    let foreign_target = foreign.join("b/ziel");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(&foreign_target).unwrap();

    let mut swapped = false;
    let err = open_bound_root_fd(&target, &mut || {
        if !swapped {
            swapped = true;
            fs::remove_dir_all(&mid).unwrap();
            symlink(&foreign, &mid).unwrap();
        }
    })
    .unwrap_err();
    assert!(err.has_code(errcode::UNREADABLE), "{err}");
    assert!(err.detail.contains("descriptor open"), "{err}");
}

#[test]
fn s13_open_bound_root_fd_lehnt_relativen_und_dotdot_pfad_ab() {
    let err_rel = open_bound_root_fd(Path::new("."), &mut || {}).unwrap_err();
    assert!(err_rel.has_code(errcode::UNREADABLE), "{err_rel}");
    assert!(err_rel.detail.contains("descriptor open"), "{err_rel}");

    let fixture = Fixture::new("bound-dotdot");
    fs::create_dir_all(fixture.root.join("sub/ziel")).unwrap();
    let with_dotdot = fixture.root.join("sub/../sub/ziel");
    let err_dotdot = open_bound_root_fd(&with_dotdot, &mut || {}).unwrap_err();
    assert!(err_dotdot.has_code(errcode::UNREADABLE), "{err_dotdot}");
    assert!(
        err_dotdot.detail.contains("descriptor open"),
        "{err_dotdot}"
    );

    let root_fd = open_bound_root_fd(Path::new("/"), &mut || {}).unwrap();
    assert_eq!(
        fd_identity(root_fd.as_raw_fd()).unwrap(),
        FdIdentity::of(&fs::metadata("/").unwrap())
    );
}

#[test]
fn s13_open_bound_root_fd_lehnt_same_inode_zwischenkomponenten_symlink_ab() {
    let fixture = Fixture::new("bound-mid-same-inode-swap");
    let mid = fixture.root.join("a");
    let real_mid = fixture.root.join("real_a");
    let target = mid.join("b/ziel");
    fs::create_dir_all(&target).unwrap();

    let mut swapped = false;
    let err = open_bound_root_fd(&target, &mut || {
        if !swapped {
            swapped = true;
            fs::rename(&mid, &real_mid).unwrap();
            symlink(&real_mid, &mid).unwrap();
        }
    })
    .unwrap_err();
    // Ziel-Inode bleibt identisch (expected == actual), nur O_NOFOLLOW auf `a` schützt.
    assert!(err.has_code(errcode::UNREADABLE), "{err}");
    assert!(err.detail.contains("descriptor open"), "{err}");
}

#[test]
fn s13_open_bound_root_fd_oeffnet_mit_execute_only_zwischenverzeichnis() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new("bound-exec-only");
    let mid = fixture.root.join("exec_only");
    let target = mid.join("sub/ziel");
    fs::create_dir_all(&target).unwrap();

    struct RestorePerms(PathBuf);
    impl Drop for RestorePerms {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }
    let _guard = RestorePerms(mid.clone());
    fs::set_permissions(&mid, fs::Permissions::from_mode(0o111)).unwrap();

    let fd = open_bound_root_fd(&target, &mut || {}).unwrap();
    let expected = FdIdentity::of(&fs::metadata(&target).unwrap());
    assert_eq!(fd_identity(fd.as_raw_fd()).unwrap(), expected);
}
