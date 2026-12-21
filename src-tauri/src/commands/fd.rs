// Generische, plattformgebundene Dateideskriptor-Helfer der Rust-Schicht.
// Geteilt von Write-Gate (write_gate.rs), Delete-Inspektion (delete_inspect.rs,
// delete_usage.rs), Read-only-Environment (environment_io.rs) und Extract
// (extract.rs). steam.rs war die historische Heimat; die Trennung hält das
// Write-Gate-Modul fachlich schmal. Alle Helfer sind
// Linux-no-follow-Deskriptor-Ketten (Linux-only-Build).

use std::ffi::CString;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::commands::errcode;

// die o-flag-masken leben einmal je flag modulweit: open_dir_at,
// create_exclusive_at, open_absolute_dir und open_file_at setzten sie sonst
// je lokal an (n-07), jede änderung an einem flag müsste an vier stellen
// mitlaufen.
const O_RDONLY: i32 = libc::O_RDONLY;
const O_WRONLY: i32 = libc::O_WRONLY;
const O_CREAT: i32 = libc::O_CREAT;
const O_EXCL: i32 = libc::O_EXCL;
const O_DIRECTORY: i32 = libc::O_DIRECTORY;
const O_NOFOLLOW: i32 = libc::O_NOFOLLOW;
const O_CLOEXEC: i32 = libc::O_CLOEXEC;
const O_PATH: i32 = libc::O_PATH;
// renameat2-flag: kein überschreiben des ziels (RENAME_NOREPLACE).
pub(super) const RENAME_NOREPLACE_FLAG: u32 = 1;

pub(super) fn component_name(component: &OsStr) -> io::Result<CString> {
    CString::new(component.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path component contains NUL"))
}

pub(super) fn open_dir_at(parent_fd: RawFd, component: &OsStr) -> io::Result<OwnedFd> {
    let component = component_name(component)?;
    let fd = unsafe {
        libc::openat(
            parent_fd,
            component.as_ptr(),
            O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(super) fn open_delete_child_handle(
    parent: &fs::File,
    name: &OsStr,
) -> Result<fs::File, errcode::AppError> {
    // ein NUL ist in einem POSIX-namen unmöglich; der name kann dann keinen ort
    // bezeichnen. blocked-location statt invalid-value, weil letzteres einen
    // syntaktisch falschen eingabewert meint, nicht einen defekten bindungsnamen.
    let name = CString::new(name.as_bytes()).map_err(|_| {
        errcode::AppError::with_detail(errcode::BLOCKED_LOCATION, "delete target name contains NUL")
    })?;
    let raw = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW,
        )
    };
    if raw < 0 {
        return Err(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            std::io::Error::last_os_error(),
        ));
    }
    let handle = fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
    let _ = crate::commands::delete_ops::delete_handle_identity(&handle)?;
    Ok(handle)
}

/// fsync auf einem bereits geöffneten Deskriptor. Ein pfadbasiertes
/// Nachöffnen würde genau die Identität verlieren, die die Deskriptorkette
/// belegt (INV-1).
pub(super) fn sync_dir_fd(fd: RawFd) -> io::Result<()> {
    loop {
        let result = unsafe { libc::fsync(fd) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Öffnet oder erzeugt ein Unterverzeichnis relativ zu einem gebundenen
/// Parent-Deskriptor. Anlegen und Öffnen bleiben damit an derselben
/// Verzeichnisidentität; ein neu angelegtes Verzeichnis wird sofort
/// synchronisiert.
pub(super) fn open_or_create_dir_at(parent_fd: RawFd, component: &OsStr) -> io::Result<OwnedFd> {
    match open_dir_at(parent_fd, component) {
        Ok(dir) => Ok(dir),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            const MODE_700: u32 = 0o700;
            let component_name = component_name(component)?;
            let created = unsafe { libc::mkdirat(parent_fd, component_name.as_ptr(), MODE_700) };
            if created < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::AlreadyExists {
                    return Err(error);
                }
            } else {
                sync_dir_fd(parent_fd)?;
            }
            open_dir_at(parent_fd, component)
        }
        Err(error) => Err(error),
    }
}

/// Geprüfter regulärer Deskriptor: Identität und **belegter** Platz auf dem
/// Datenträger (`st_blocks * 512`). `ensure_regular_fd` liefert dagegen die
/// Dateilänge für Lesegrenzen; hier zählt der Verbrauch, nicht der Inhalt:
/// ein Hardlink belegt seinen Platz einmal, eine Sparse-Datei nur die
/// geschriebenen Blöcke.
pub(super) fn regular_file_usage(
    file: &std::fs::File,
    label: &str,
) -> Result<(FdIdentity, u64), errcode::AppError> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|error| {
        errcode::AppError::with_detail(errcode::UNREADABLE, format!("cannot stat {label}: {error}"))
    })?;
    if !metadata.is_file() {
        return Err(errcode::AppError::with_detail(
            errcode::NOT_A_DIRECTORY,
            format!("{label} is not a regular file"),
        ));
    }
    let used_bytes = metadata.blocks().checked_mul(512).ok_or_else(|| {
        errcode::AppError::with_detail(errcode::SIZE_LIMIT, format!("{label} block size overflows"))
    })?;
    Ok((FdIdentity::of(&metadata), used_bytes))
}

/// Der Modus, mit dem ein Steam-Config-Ziel nach dem atomaren Rename
/// erscheint: die Besitzerrechte des Originals, Gruppen- und Andere-Rechte
/// bleiben entfernt. Ein volles Kopieren von `0644` würde die Doktrin
/// "nur verengen, nie weiten" brechen (PROTIUM_STATUS.md, SECURITY.md).
pub(super) fn config_target_mode(original: u32) -> u32 {
    original & 0o700
}

/// Legt eine Datei exklusiv und symlinkfrei relativ zu einem gebundenen
/// Parent-Deskriptor an. `O_EXCL` verhindert das Truncaten einer vorbereiteten
/// Datei oder eines Symlinks, `O_NOFOLLOW` das Folgen eines solchen.
pub(super) fn create_exclusive_at(dir_fd: RawFd, name: &OsStr, mode: u32) -> io::Result<fs::File> {
    let name = component_name(name)?;
    let fd = unsafe {
        libc::openat(
            dir_fd,
            name.as_ptr(),
            O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC,
            mode,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { fs::File::from_raw_fd(fd) })
}

/// Benennt einen Eintrag relativ zu gebundenen Deskriptoren um. Beide Seiten
/// bleiben an der geprüften Verzeichnisidentität; das Ziel wird ersetzt, ihm
/// aber nicht gefolgt.
pub(super) fn rename_at(
    from_dir_fd: RawFd,
    from: &OsStr,
    to_dir_fd: RawFd,
    to: &OsStr,
) -> io::Result<()> {
    let from = component_name(from)?;
    let to = component_name(to)?;
    let result = unsafe { libc::renameat(from_dir_fd, from.as_ptr(), to_dir_fd, to.as_ptr()) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Entfernt einen Eintrag relativ zu einem gebundenen Deskriptor.
fn unlink_entry_at(dir_fd: RawFd, name: &OsStr, flags: i32) -> io::Result<()> {
    let name = component_name(name)?;
    let result = unsafe { libc::unlinkat(dir_fd, name.as_ptr(), flags) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Entfernt eine Datei oder einen Symlink relativ zu einem gebundenen Deskriptor.
pub(super) fn unlink_at(dir_fd: RawFd, name: &OsStr) -> io::Result<()> {
    unlink_entry_at(dir_fd, name, 0)
}

/// Entfernt ein leeres Unterverzeichnis relativ zu einem gebundenen Deskriptor.
pub(super) fn unlink_dir_at(dir_fd: RawFd, name: &OsStr) -> io::Result<()> {
    unlink_entry_at(dir_fd, name, libc::AT_REMOVEDIR)
}

pub(super) fn open_absolute_dir(path: &Path) -> io::Result<OwnedFd> {
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let fd = unsafe {
        libc::openat(
            libc::AT_FDCWD,
            path.as_ptr(),
            O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// S-13: Öffnet einen kanonisierten absoluten Verzeichnispfad komponentenweise
/// ab `/`, sodass weder Zwischen- noch Zielkomponenten über Symlinks laufen.
/// Zwischenkomponenten nutzen `O_PATH | O_DIRECTORY | O_NOFOLLOW` (`0711`/`0111`-kompatibel).
fn open_canonical_dir_no_symlinks(canonical: &Path) -> io::Result<OwnedFd> {
    use std::path::Component;

    let mut components = canonical.components();
    if !matches!(components.next(), Some(Component::RootDir)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "bound root path must be absolute",
        ));
    }
    let mut normals = Vec::new();
    for component in components {
        match component {
            Component::Normal(segment) => normals.push(segment),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "bound root path must be canonical",
                ))
            }
        }
    }
    if normals.is_empty() {
        return open_absolute_dir(Path::new("/"));
    }
    let raw_root = unsafe {
        libc::openat(
            libc::AT_FDCWD,
            c"/".as_ptr(),
            O_PATH | O_DIRECTORY | O_CLOEXEC,
            0,
        )
    };
    if raw_root < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut current = unsafe { OwnedFd::from_raw_fd(raw_root) };
    let last_idx = normals.len() - 1;
    for (idx, segment) in normals.into_iter().enumerate() {
        let flags = if idx == last_idx {
            O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC
        } else {
            O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC
        };
        let c_seg = component_name(segment)?;
        let raw_fd = unsafe { libc::openat(current.as_raw_fd(), c_seg.as_ptr(), flags, 0) };
        if raw_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        current = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    }
    Ok(current)
}

pub(super) fn open_bound_root_fd<F>(
    canonical: &Path,
    hook: &mut F,
) -> Result<OwnedFd, errcode::AppError>
where
    F: FnMut() + ?Sized,
{
    let metadata = fs::metadata(canonical).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("cannot stat directory before open: {error}"),
        )
    })?;
    if !metadata.is_dir() {
        return Err(errcode::AppError::with_detail(
            errcode::NOT_A_DIRECTORY,
            "target is not a directory",
        ));
    }
    let expected = FdIdentity::of(&metadata);
    hook();
    let fd = open_canonical_dir_no_symlinks(canonical).map_err(|error| {
        errcode::AppError::with_detail(errcode::UNREADABLE, format!("descriptor open: {error}"))
    })?;
    let actual = fd_identity(fd.as_raw_fd()).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::UNREADABLE,
            format!("cannot stat opened directory descriptor: {error}"),
        )
    })?;
    if actual != expected {
        return Err(errcode::AppError::with_detail(
            errcode::TARGET_CHANGED,
            "directory changed while opening descriptor",
        ));
    }
    Ok(fd)
}

pub(super) fn open_file_at(parent_fd: RawFd, name: &OsStr) -> io::Result<std::fs::File> {
    let name = component_name(name)?;
    let fd = unsafe {
        libc::openat(
            parent_fd,
            name.as_ptr(),
            // FIFOs dürfen nicht schon vor der regulären Dateiprüfung blockieren.
            O_RDONLY | O_NOFOLLOW | O_CLOEXEC | libc::O_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

pub(super) fn open_anonymous_at(directory: &fs::File) -> io::Result<fs::File> {
    let anonymous_raw = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            c".".as_ptr(),
            libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
            0o600,
        )
    };
    if anonymous_raw < 0 {
        return Err(io::Error::last_os_error());
    }
    let file = unsafe { fs::File::from(OwnedFd::from_raw_fd(anonymous_raw)) };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "anonymous download is not a regular file",
        ));
    }
    Ok(file)
}

/// Öffnet `steamapps` relativ zu einem gebundenen Library-Deskriptor. Der
/// Fehler geht unverändert zurück; die Aufrufer behalten ihr eigenes Mapping
/// (Anlege- und Lesepfad bewerten `ENOENT`/`ENOTDIR` verschieden).
pub(super) fn open_steamapps_fd(library_fd: RawFd) -> io::Result<OwnedFd> {
    open_dir_at(library_fd, OsStr::new("steamapps"))
}

/// Die drei Einordnungen, die ein Pfad vor dem Öffnen braucht: Verzeichnis
/// (öffnen), Symlink (ablehnen) und alles andere (kein Verzeichnis).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DirEntryKind {
    Directory,
    Symlink,
    Other,
}

/// Klassifikation eines Eintrags samt Identität, gebunden an den geöffneten
/// Parent. Der Aufrufer vergleicht die Identität nach dem Open: nur so ist ein
/// Verzeichnis-gegen-Verzeichnis-Tausch zwischen Klassifikation und Open
/// sichtbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EntrySnapshot {
    pub kind: DirEntryKind,
    pub identity: FdIdentity,
    pub is_regular_file: bool,
    pub modified_secs: Option<u64>,
}

/// Klassifiziert `name` unter `parent_fd` über
/// `fstatat(..., AT_SYMLINK_NOFOLLOW)`: kein Symlink wird verfolgt, nichts wird
/// geöffnet.
pub(super) fn entry_snapshot_at(parent_fd: RawFd, name: &OsStr) -> io::Result<EntrySnapshot> {
    let name = component_name(name)?;
    let mut stat = std::mem::MaybeUninit::<libc::stat>::zeroed();
    let result = unsafe {
        libc::fstatat(
            parent_fd,
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    let mode_type = stat.st_mode & libc::S_IFMT;
    let kind = match mode_type {
        libc::S_IFDIR => DirEntryKind::Directory,
        libc::S_IFLNK => DirEntryKind::Symlink,
        _ => DirEntryKind::Other,
    };
    let is_regular_file = mode_type == libc::S_IFREG;
    let modified_secs = (stat.st_mtime > 0).then_some(stat.st_mtime as u64);
    Ok(EntrySnapshot {
        kind,
        identity: FdIdentity::from_stat(&stat),
        is_regular_file,
        modified_secs,
    })
}

/// Reine Abbildung eines `readlink`-Fehlers auf einen kanonischen Code.
pub(super) fn fd_path_error(error: &io::Error) -> errcode::AppError {
    errcode::AppError::new(match error.kind() {
        io::ErrorKind::NotFound => errcode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => errcode::UNREADABLE,
        _ => errcode::BLOCKED,
    })
}

/// Prüft die rohen Bytes eines fd-Pfads. Diese Regel lebt allein hier: ein NUL
/// oder ein `" (deleted)"`-Suffix bedeutet, dass der Deskriptor keinen
/// benennbaren Ort mehr bezeichnet.
pub(super) fn validate_fd_path_bytes(bytes: &[u8]) -> Result<PathBuf, errcode::AppError> {
    if bytes.contains(&0) || bytes.ends_with(b" (deleted)") {
        return Err(errcode::AppError::new(errcode::BLOCKED));
    }
    Ok(PathBuf::from(OsStr::from_bytes(bytes)))
}

/// Pfad eines geöffneten Deskriptors über `/proc/self/fd/<fd>`. Der Pfad ist
/// nur eine Diagnose des Deskriptors, kein neuer Zugriffspfad: Aufrufer, die
/// gebunden lesen wollen, lesen über `/proc/self/fd/<fd>` selbst.
pub(super) fn read_fd_path(fd: &impl AsFd) -> Result<PathBuf, errcode::AppError> {
    let link = Path::new("/proc/self/fd").join(fd.as_fd().as_raw_fd().to_string());
    let target = fs::read_link(&link).map_err(|error| fd_path_error(&error))?;
    validate_fd_path_bytes(target.as_os_str().as_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FdIdentity {
    pub dev: u64,
    pub ino: u64,
}

impl FdIdentity {
    /// Identitaet aus bereits gelesenen Metadaten. Aufrufer, die vor dem Open
    /// ohnehin staten, bauen die Form so an genau einer Stelle (r-07).
    pub(super) fn of(metadata: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
        }
    }

    /// Dieselbe Paarung aus einem rohen `stat`. Genau eine stat-basierte
    /// Konstruktionsstelle neben `of`, damit `fd_identity` und
    /// `entry_snapshot_at` nie auseinanderlaufen.
    pub(super) fn from_stat(stat: &libc::stat) -> Self {
        Self {
            dev: stat.st_dev,
            ino: stat.st_ino,
        }
    }
}

pub(super) fn fd_identity(fd: RawFd) -> io::Result<FdIdentity> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::zeroed();
    let result = unsafe { libc::fstat(fd, stat.as_mut_ptr()) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    Ok(FdIdentity::from_stat(&stat))
}

pub(super) fn ensure_regular_fd(
    file: &std::fs::File,
    label: &str,
) -> Result<u64, errcode::AppError> {
    let metadata = file.metadata().map_err(|error| {
        errcode::AppError::with_detail(errcode::UNREADABLE, format!("cannot stat {label}: {error}"))
    })?;
    if !metadata.is_file() {
        return Err(errcode::AppError::with_detail(
            errcode::NOT_A_DIRECTORY,
            format!("{label} is not a regular file"),
        ));
    }
    Ok(metadata.len())
}

/// Gedeckelter Read über einen bereits geöffneten Deskriptor: Längenprüfung,
/// `before_read` unmittelbar vor dem Lesen, `take(max+1)` und Nachprüfung.
/// Die eine Stelle für alle Cap-Reads (Write-Gate, Delete-Inspektion,
/// Read-only-Environment, Library-Discovery).
pub(super) fn read_fd_bytes(
    file: &mut std::fs::File,
    label: &str,
    max_bytes: u64,
    before_read: &mut dyn FnMut(&mut std::fs::File),
) -> Result<Vec<u8>, errcode::AppError> {
    let length = ensure_regular_fd(file, label)?;
    if length > max_bytes {
        return Err(errcode::AppError::with_detail(errcode::SIZE_LIMIT, label));
    }
    // R-03 (Audit 2026-11-17): ein interner größenüberlauf ist ein size-limit,
    // kein syntaktisch falscher identifier.
    let read_limit = max_bytes.checked_add(1).ok_or_else(|| {
        errcode::AppError::with_detail(errcode::SIZE_LIMIT, format!("{label} read limit overflows"))
    })?;
    before_read(file);
    let mut bytes = Vec::new();
    file.take(read_limit)
        .read_to_end(&mut bytes)
        .map_err(|error| errcode::AppError::read_error(label, &error))?;
    if bytes.len() as u64 > max_bytes {
        return Err(errcode::AppError::with_detail(errcode::SIZE_LIMIT, label));
    }
    Ok(bytes)
}

pub(super) fn read_fd_text(
    file: &mut std::fs::File,
    label: &str,
    max_bytes: u64,
) -> Result<String, errcode::AppError> {
    let bytes = read_fd_bytes(file, label, max_bytes, &mut |_| {})?;
    String::from_utf8(bytes).map_err(|error| errcode::AppError::read_error(label, &error))
}

/// Bytes als kleingeschriebener Hex-String. Drei Stellen (Token-Generierung,
/// Stream-Hash, Diskhash) brauchten dieselbe Umwandlung.
pub(super) fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // schreiben in einen String kann nicht fehlschlagen
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

pub(super) fn renameat2_no_replace(
    source_dir: &fs::File,
    source_name: &OsStr,
    target_dir: &fs::File,
    target_name: &OsStr,
) -> Result<(), std::io::Error> {
    let source_name = component_name(source_name)?;
    let target_name = component_name(target_name)?;
    #[cfg(test)]
    if let Some(errno) = RENAME_PROBE.with(|slot| *slot.borrow()) {
        return Err(std::io::Error::from_raw_os_error(errno));
    }
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            source_dir.as_raw_fd(),
            source_name.as_ptr(),
            target_dir.as_raw_fd(),
            target_name.as_ptr(),
            RENAME_NOREPLACE_FLAG,
        )
    };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    static RENAME_PROBE: std::cell::RefCell<Option<i32>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct RenameProbeGuard;

#[cfg(test)]
impl Drop for RenameProbeGuard {
    fn drop(&mut self) {
        RENAME_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_rename_probe(errno: i32) -> RenameProbeGuard {
    RENAME_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(errno);
    });
    RenameProbeGuard
}

#[cfg(test)]
mod tests {
    // quelltext-statischer beleg fuer r-07/r-13: die stat-open-fstat-bindekette
    // lebt nur in dieser datei. Ein `open_absolute_dir(` und `fd_identity(` im
    // selben aufrufer wäre die alte duplizierung. Die testdateien liegen in
    // eigenen `*_tests.rs`, der hier gelesene text ist also produktion.
    const CALLER_SOURCES: [(&str, &str); 19] = [
        ("compat_auth.rs", include_str!("compat_auth.rs")),
        ("prefix.rs", include_str!("prefix.rs")),
        ("prefix_batch.rs", include_str!("prefix_batch.rs")),
        ("prefix_meta.rs", include_str!("prefix_meta.rs")),
        ("orphan_saves.rs", include_str!("orphan_saves.rs")),
        ("delete_ops.rs", include_str!("delete_ops.rs")),
        ("delete_claim.rs", include_str!("delete_claim.rs")),
        ("delete_inspect.rs", include_str!("delete_inspect.rs")),
        ("delete_usage.rs", include_str!("delete_usage.rs")),
        ("download.rs", include_str!("download.rs")),
        ("environment_io.rs", include_str!("environment_io.rs")),
        ("extract.rs", include_str!("extract.rs")),
        ("ge_install.rs", include_str!("ge_install.rs")),
        ("manifest.rs", include_str!("manifest.rs")),
        ("measure.rs", include_str!("measure.rs")),
        ("steam.rs", include_str!("steam.rs")),
        ("steam_backups.rs", include_str!("steam_backups.rs")),
        ("trash_restore.rs", include_str!("trash_restore.rs")),
        ("write_gate.rs", include_str!("write_gate.rs")),
    ];

    #[test]
    fn bindekette_existiert_nur_in_fd_rs() {
        for (name, source) in CALLER_SOURCES {
            let lines: Vec<&str> = source.lines().collect();
            for window in lines.windows(6) {
                let opens = window
                    .iter()
                    .any(|line| line.contains("open_absolute_dir("));
                let identity = window.iter().any(|line| line.contains("fd_identity("));
                assert!(
                    !(opens && identity),
                    "{name}: stat-open-fstat-bindekette dupliziert (open_absolute_dir + fd_identity im selben aufrufer)"
                );
            }
        }
    }

    #[test]
    fn ge_install_hat_kein_rohes_libc_open_mehr() {
        for (name, source) in [
            ("ge_install.rs", include_str!("ge_install.rs")),
            ("ge_confirm.rs", include_str!("ge_confirm.rs")),
        ] {
            assert!(
                !source.contains("libc::open("),
                "{name}: rohes libc::open statt fd::open_absolute_dir"
            );
        }
    }

    #[test]
    fn syscall_wrapper_leben_nur_in_fd_rs() {
        let commands_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
        let mut visited = 0usize;
        let mut offenders = Vec::new();
        for entry in std::fs::read_dir(&commands_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("rs") {
                continue;
            }
            let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
            if file_name == "fd.rs"
                || file_name.ends_with("_tests.rs")
                || file_name == "test_util.rs"
            {
                continue;
            }
            visited += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            let has_test_module = text.contains("\n#[cfg(test)]\n#[path =")
                || text.contains("\n#[cfg(test)]\nmod tests {");
            let production = if has_test_module {
                crate::commands::test_util::production_source(&text)
            } else {
                text.as_str()
            };
            for needle in ["libc::openat(", "libc::SYS_renameat2", "libc::open("] {
                if production.contains(needle) {
                    offenders.push((file_name.clone(), needle));
                }
            }
        }
        assert!(
            visited >= 30,
            "erwartet alle Command-Module, besucht: {visited}"
        );
        assert!(
            offenders.is_empty(),
            "rohe syscall-wrapper außerhalb von fd.rs gefunden: {offenders:?}"
        );
    }
}

#[cfg(test)]
#[path = "fd_tests.rs"]
mod fd_tests;
