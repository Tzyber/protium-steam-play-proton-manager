use crate::commands::download::CancelSignal;
use crate::commands::errcode;
#[cfg(test)]
use crate::commands::limits::MAX_ENTRIES;
use crate::commands::path::{
    canonicalize_nearest_ancestor, exists_without_following, is_descendant_of, is_safe_path,
    link_target_stays_inside, random_suffix,
};
use std::fs;
use std::io::{Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

/// Freier-Platz-Regel (6.9): die validierten Entpack-Bytes müssen am Ziel frei
/// sein. Rein rechnerisch und damit ohne Syscall testbar; `free_bytes_at`
/// liefert nur die Zahl. Gleich viel Platz bleibt erlaubt.
fn check_unpack_fits(free_bytes: u64, needed_bytes: u64) -> Result<(), errcode::AppError> {
    if free_bytes >= needed_bytes {
        return Ok(());
    }
    Err(errcode::AppError::with_detail(
        errcode::SIZE_LIMIT,
        format!("insufficient free space: {free_bytes} < {needed_bytes}"),
    ))
}

/// Freier Platz am Ziel (Linux). Der Syscall hängt am echten Dateisystem und
/// ist nicht injizierbar: gepinnt ist ausschließlich `check_unpack_fits`, der
/// Wrapper selbst bleibt ungetestet.
fn free_bytes_at(path: &Path) -> Result<u64, errcode::AppError> {
    use std::os::unix::ffi::OsStrExt;

    let raw = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|error| {
        errcode::AppError::with_detail(errcode::UNREADABLE, format!("statvfs path: {error}"))
    })?;
    // SAFETY: `raw` ist ein gültiger NUL-terminierter Pfad und `stat` ein
    // vollständig initialisierter `statvfs`-Puffer; `statvfs` schreibt nur
    // hinein.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(raw.as_ptr(), &mut stat) } != 0 {
        return Err(errcode::AppError::with_detail(
            errcode::UNREADABLE,
            format!("statvfs: {}", std::io::Error::last_os_error()),
        ));
    }
    // `f_bavail` ist der Platz, der einem unprivilegierten Prozess noch zur
    // Verfügung steht; `f_frsize` die Blockgröße der Rechnung.
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Prüft den freien Platz am Entpackziel. Ein nicht belegbarer Platz ist ein
/// Fehler mit Detail, kein Freibrief.
fn require_free_space(dest: &Path, needed_bytes: u64) -> Result<(), errcode::AppError> {
    check_unpack_fits(free_bytes_at(dest)?, needed_bytes)
}

/// Bekommt den finalen Installations-Rename und führt ihn aus; der Aufrufer
/// legt die Sperre darum (A-10).
type RenameGuard<'a> = dyn FnMut(&mut dyn FnMut() -> Result<(), errcode::AppError>) -> Result<(), errcode::AppError>
    + 'a;

#[derive(Clone, Copy)]
pub(super) struct ExtractLimits {
    pub(super) max_unpack_bytes: u64,
    pub(super) max_entries: usize,
}

pub(super) struct ExtractTarget<'a> {
    pub(super) dest_dir: &'a str,
    pub(super) expected_tag: Option<&'a str>,
}

#[cfg(test)]
type ExtractBindProbe = Box<dyn FnMut()>;

#[cfg(test)]
thread_local! {
    static EXTRACT_BIND_PROBE: std::cell::RefCell<Option<ExtractBindProbe>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct ExtractBindProbeGuard;

#[cfg(test)]
impl Drop for ExtractBindProbeGuard {
    fn drop(&mut self) {
        EXTRACT_BIND_PROBE.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}

#[cfg(test)]
pub(super) fn set_extract_bind_probe(probe: impl FnMut() + 'static) -> ExtractBindProbeGuard {
    EXTRACT_BIND_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(probe));
    });
    ExtractBindProbeGuard
}

fn archive_entry_path<R: std::io::Read>(
    entry: &tar::Entry<'_, R>,
) -> Result<PathBuf, errcode::AppError> {
    let path = entry
        .path()
        .map_err(|error| {
            errcode::AppError::with_detail(
                errcode::UNREADABLE,
                format!("read archive path: {error}"),
            )
        })?
        .into_owned();
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(errcode::AppError::with_detail(
            errcode::INCOMPLETE,
            format!(
                "archive path is not relative and confined: {}",
                path.display()
            ),
        ));
    }
    Ok(path)
}

/// prüft ein link-ziel gegen die archivwurzel. `base` ist die bezugsbasis des
/// ziels und unterscheidet sich je eintragsart (A-02): das ziel eines
/// `Symlink` ist relativ zum verzeichnis des links, das eines tar-`Link`
/// (hardlink) dagegen archivwurzel-relativ. mit `path.parent()` für beide war
/// die vorfilterung für hardlinks wirkungslos.
fn validate_link_target(
    base: &Path,
    path: &Path,
    target: &Path,
    kind: &str,
) -> Result<(), errcode::AppError> {
    if target.as_os_str().is_empty() {
        return Err(errcode::AppError::with_detail(errcode::INCOMPLETE, kind));
    }
    if target.is_absolute() || !link_target_stays_inside(base, target) {
        return Err(errcode::AppError::with_detail(
            errcode::INCOMPLETE,
            format!(
                "{kind} target leaves archive: {} -> {}",
                path.display(),
                target.display()
            ),
        ));
    }
    Ok(())
}

fn is_archive_metadata(entry_type: tar::EntryType) -> bool {
    entry_type == tar::EntryType::XHeader
        || entry_type == tar::EntryType::XGlobalHeader
        || entry_type == tar::EntryType::GNULongName
        || entry_type == tar::EntryType::GNULongLink
}

/// Link-Ziel eines eintrags; der fehlende Block war für hardlink und symlink
/// doppelt, deshalb trägt `kind` die meldung.
fn link_target<R: std::io::Read>(
    entry: &tar::Entry<'_, R>,
    kind: &str,
) -> Result<PathBuf, errcode::AppError> {
    let target = entry
        .link_name()
        .map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("read {kind} target: {error}"),
            )
        })?
        .ok_or_else(|| {
            errcode::AppError::with_detail(errcode::INCOMPLETE, format!("{kind} target is missing"))
        })?;
    Ok(target.into_owned())
}

/// Prüft die eintragsart eines archiv-eintrags: regular, verzeichnis-modus
/// (a-08), link-ziel und die ablehnung fremder arten. Reihenfolge und codes
/// sind die des ersten durchgangs.
fn validate_entry_type<R: std::io::Read>(
    entry: &tar::Entry<'_, R>,
    entry_type: tar::EntryType,
    path: &Path,
) -> Result<(), errcode::AppError> {
    match entry_type {
        tar::EntryType::Regular => Ok(()),
        tar::EntryType::Directory => {
            // a-08: modus kommt per chmod, nicht über die umask. fehlt
            // u+rwx (z. b. 0o500), scheitern entpacken und aufräumen und
            // der `.protium-extract-*`-rest blockiert die nächste
            // installation. abweisen, die rechte nicht anheben. ein
            // leeres mode-feld lässt `mode()` scheitern; tar chmodet
            // dann nicht, mkdir behält u+rwx.
            match entry.header().mode() {
                Ok(mode) if mode & 0o700 != 0o700 => Err(errcode::AppError::with_detail(
                    errcode::INCOMPLETE,
                    format!("directory mode lacks 0o700: {}", path.display()),
                )),
                _ => Ok(()),
            }
        }
        tar::EntryType::Link => validate_link_target(
            Path::new(""),
            path,
            &link_target(entry, "hardlink")?,
            "hardlink",
        ),
        tar::EntryType::Symlink => {
            validate_link_target(
                path.parent().unwrap_or(Path::new("")),
                path,
                &link_target(entry, "symlink")?,
                "symlink",
            )?;
            if path.components().count() == 1 {
                return Err(errcode::AppError::new(errcode::SYMLINK_REJECTED));
            }
            Ok(())
        }
        _ => Err(errcode::AppError::with_detail(
            errcode::INCOMPLETE,
            format!("archive contains unsupported entry type: {entry_type:?}"),
        )),
    }
}

/// a-09: `link_target_stays_inside` ist lexikalisch und sieht die kette
/// `a/l -> ..`, `m -> a/l/..` nicht. nach dem entpacken muss jedes aufgelöste
/// ziel unter `root` (`<temp>/<tag>`) bleiben, sonst abbruch.
fn ensure_extracted_symlinks_stay_inside(root: &Path) -> Result<(), errcode::AppError> {
    let root_canon = fs::canonicalize(root).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("canonicalize extracted tool: {error}"),
        )
    })?;
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| {
            errcode::AppError::with_detail(
                errcode::code_for_io(&error),
                format!("read extracted tree: {error}"),
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                errcode::AppError::with_detail(
                    errcode::code_for_io(&error),
                    format!("read extracted entry: {error}"),
                )
            })?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).map_err(|error| {
                errcode::AppError::with_detail(
                    errcode::code_for_io(&error),
                    format!("inspect extracted entry: {error}"),
                )
            })?;
            if metadata.file_type().is_symlink() {
                // derselbe code wie die lexikalische ablehnung, sonst wirkt ein
                // ausbruch wie ein unvollständiges archiv.
                let resolved = fs::canonicalize(&path).map_err(|error| {
                    errcode::AppError::with_detail(
                        errcode::SYMLINK_REJECTED,
                        format!("resolve symlink: {error}"),
                    )
                })?;
                if !is_descendant_of(&resolved, &root_canon) {
                    return Err(errcode::AppError::with_detail(
                        errcode::SYMLINK_REJECTED,
                        "symlink target leaves archive",
                    ));
                }
            } else if metadata.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

/// validiert und entpackt genau den bereits geöffneten download-handle.
/// kein pfad wird zwischen download, hash und extraction erneut geöffnet.
#[cfg(test)]
pub(super) fn extract_blocking_with_tag(
    file: &mut fs::File,
    dest_dir: &str,
    expected_tag: Option<&str>,
    max_unpack_bytes: u64,
    scope_ok: &dyn Fn(&Path) -> bool,
    cancel: &CancelSignal,
) -> Result<(), errcode::AppError> {
    extract_blocking_with_tag_with_hook(
        file,
        ExtractTarget {
            dest_dir,
            expected_tag,
        },
        ExtractLimits {
            max_unpack_bytes,
            max_entries: MAX_ENTRIES,
        },
        scope_ok,
        cancel,
        &mut |rename| rename(),
    )
}

/// S-13: Obergrenze für PAX-/GNU-Metadaten-Payloads (`XHeader`, `XGlobalHeader`,
/// `GNULongName`, `GNULongLink`), bevor `tar-rs` sie unbeschränkt in den RAM lädt.
const MAX_ARCHIVE_METADATA_BYTES: u64 = 64 * 1024;
const TAR_BLOCK_BYTES: usize = 512;

fn max_decompressed_stream_bytes(max_unpack_bytes: u64, max_entries: usize) -> u64 {
    max_unpack_bytes
        .saturating_add((max_entries as u64).saturating_mul(4096))
        .saturating_add(128 * 1024)
}

fn round_up_512(bytes: u64) -> Option<u64> {
    bytes
        .checked_add((TAR_BLOCK_BYTES - 1) as u64)
        .map(|sum| sum & !((TAR_BLOCK_BYTES - 1) as u64))
}

fn parse_pax_size(data: &[u8]) -> Option<u64> {
    for extension in tar::PaxExtensions::new(data) {
        let Ok(current) = extension else {
            return None;
        };
        if current.key() != Ok("size") {
            continue;
        }
        let Ok(value) = current.value() else {
            return None;
        };
        return value.parse::<u64>().ok();
    }
    None
}

#[derive(Clone, Copy, Debug)]
enum TarStreamLimitError {
    MetadataLimit,
    StreamLimit,
    UnsupportedSparse,
}

impl std::fmt::Display for TarStreamLimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MetadataLimit => f.write_str("archive metadata header exceeds size limit"),
            Self::StreamLimit => f.write_str("decompressed archive stream exceeds size limit"),
            Self::UnsupportedSparse => {
                f.write_str("archive contains unsupported entry type: GNUSparse")
            }
        }
    }
}

impl std::error::Error for TarStreamLimitError {}

fn find_tar_limit_error(error: &std::io::Error) -> Option<TarStreamLimitError> {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(err) = current {
        if let Some(limit) = err.downcast_ref::<TarStreamLimitError>() {
            return Some(*limit);
        }
        current = err
            .downcast_ref::<std::io::Error>()
            .and_then(|io_err| io_err.get_ref())
            .map(|inner| inner as &(dyn std::error::Error + 'static))
            .or_else(|| err.source());
    }
    None
}

fn map_tar_error(
    error: &std::io::Error,
    context: &str,
    fallback: fn(&std::io::Error) -> &'static str,
) -> errcode::AppError {
    match find_tar_limit_error(error) {
        Some(TarStreamLimitError::MetadataLimit) => errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "archive metadata header exceeds size limit",
        ),
        Some(TarStreamLimitError::StreamLimit) => errcode::AppError::with_detail(
            errcode::SIZE_LIMIT,
            "decompressed archive stream exceeds size limit",
        ),
        Some(TarStreamLimitError::UnsupportedSparse) => errcode::AppError::with_detail(
            errcode::INCOMPLETE,
            "archive contains unsupported entry type: GNUSparse",
        ),
        None => errcode::AppError::with_detail(fallback(error), format!("{context}: {error}")),
    }
}

fn map_tar_io_error(error: &std::io::Error, context: &str) -> errcode::AppError {
    map_tar_error(error, context, errcode::code_for_io)
}

fn map_tar_write_io_error(error: &std::io::Error, context: &str) -> errcode::AppError {
    map_tar_error(error, context, errcode::code_for_write_io)
}

enum StreamPhase {
    NeedHeader,
    Payload {
        remaining: u64,
    },
    CapturePax {
        unpadded_remaining: usize,
        padding_remaining: usize,
        pax_buf: Vec<u8>,
    },
    Passthrough,
    Eof,
}

/// S-13: Deckelt sowohl übergroße PAX-/GNU-Metadaten-Header (vor der
/// RAM-Allokation durch `tar-rs`) als auch den gesamten dekomprimierten
/// Tar-Strom (gegen Gzip-Zero-Block-Bomben) und lehnt `GNUSparse` sofort ab.
struct BoundedTarStream<R> {
    inner: R,
    max_stream_bytes: u64,
    stream_bytes: u64,
    pending_pax_size: Option<u64>,
    header_buf: [u8; TAR_BLOCK_BYTES],
    header_offset: usize,
    header_len: usize,
    phase: StreamPhase,
}

impl<R: std::io::Read> BoundedTarStream<R> {
    fn new(inner: R, max_unpack_bytes: u64, max_entries: usize) -> Self {
        Self {
            inner,
            max_stream_bytes: max_decompressed_stream_bytes(max_unpack_bytes, max_entries),
            stream_bytes: 0,
            pending_pax_size: None,
            header_buf: [0u8; TAR_BLOCK_BYTES],
            header_offset: 0,
            header_len: 0,
            phase: StreamPhase::NeedHeader,
        }
    }

    fn count_read_bytes(&mut self, n: usize) -> std::io::Result<()> {
        self.stream_bytes = self
            .stream_bytes
            .checked_add(n as u64)
            .filter(|total| *total <= self.max_stream_bytes)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    TarStreamLimitError::StreamLimit,
                )
            })?;
        Ok(())
    }

    fn read_limited(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.count_read_bytes(n)?;
        }
        Ok(n)
    }

    fn load_next_header(&mut self) -> std::io::Result<()> {
        let mut fill = 0usize;
        while fill < TAR_BLOCK_BYTES {
            match self.inner.read(&mut self.header_buf[fill..]) {
                Ok(0) => break,
                Ok(n) => {
                    self.count_read_bytes(n)?;
                    fill += n;
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        if fill == 0 {
            self.phase = StreamPhase::Eof;
            return Ok(());
        }
        self.header_offset = 0;
        self.header_len = fill;
        if fill < TAR_BLOCK_BYTES {
            self.phase = StreamPhase::Eof;
            return Ok(());
        }
        if self.header_buf.iter().all(|byte| *byte == 0) {
            self.phase = StreamPhase::NeedHeader;
            return Ok(());
        }
        let header = tar::Header::from_byte_slice(&self.header_buf);
        let entry_type = header.entry_type();
        if entry_type.is_gnu_sparse() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                TarStreamLimitError::UnsupportedSparse,
            ));
        }
        let Ok(raw_size) = header.entry_size() else {
            self.phase = StreamPhase::Passthrough;
            return Ok(());
        };
        let is_recognized = header.as_gnu().is_some() || header.as_ustar().is_some();
        self.phase = if is_archive_metadata(entry_type) {
            if raw_size > MAX_ARCHIVE_METADATA_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    TarStreamLimitError::MetadataLimit,
                ));
            }
            let padded = round_up_512(raw_size).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    TarStreamLimitError::MetadataLimit,
                )
            })?;
            if is_recognized && entry_type.is_pax_local_extensions() {
                if raw_size > 0 {
                    let unpadded = raw_size as usize;
                    let padding = (padded - raw_size) as usize;
                    StreamPhase::CapturePax {
                        unpadded_remaining: unpadded,
                        padding_remaining: padding,
                        pax_buf: Vec::with_capacity(unpadded),
                    }
                } else {
                    self.pending_pax_size = None;
                    StreamPhase::NeedHeader
                }
            } else {
                // Wie tar-rs (`archive.rs`): nur erkannte GNU-`L`/`K`-Blöcke halten
                // eine vorherige PAX-`size`-Erweiterung; `g` und Old-Format-Extensions
                // lassen sie verfallen.
                if !(is_recognized
                    && (entry_type.is_gnu_longname() || entry_type.is_gnu_longlink()))
                {
                    self.pending_pax_size = None;
                }
                if padded == 0 {
                    StreamPhase::NeedHeader
                } else {
                    StreamPhase::Payload { remaining: padded }
                }
            }
        } else {
            let effective_size = self.pending_pax_size.take().unwrap_or(raw_size);
            let padded = round_up_512(effective_size).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    TarStreamLimitError::StreamLimit,
                )
            })?;
            if padded == 0 {
                StreamPhase::NeedHeader
            } else {
                StreamPhase::Payload { remaining: padded }
            }
        };
        Ok(())
    }
}

impl<R: std::io::Read> std::io::Read for BoundedTarStream<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.header_offset < self.header_len {
                let count = buf.len().min(self.header_len - self.header_offset);
                buf[..count].copy_from_slice(
                    &self.header_buf[self.header_offset..self.header_offset + count],
                );
                self.header_offset += count;
                return Ok(count);
            }
            let current = std::mem::replace(&mut self.phase, StreamPhase::Eof);
            match current {
                StreamPhase::Eof => return Ok(0),
                StreamPhase::Passthrough => {
                    self.phase = StreamPhase::Passthrough;
                    return self.read_limited(buf);
                }
                StreamPhase::NeedHeader => {
                    self.load_next_header()?;
                }
                StreamPhase::Payload { remaining } => {
                    let to_read = buf.len().min(remaining.min(usize::MAX as u64) as usize);
                    let n = match self.read_limited(&mut buf[..to_read]) {
                        Ok(n) => n,
                        Err(error) => {
                            self.phase = StreamPhase::Payload { remaining };
                            return Err(error);
                        }
                    };
                    if n == 0 {
                        return Ok(0);
                    }
                    let left = remaining - n as u64;
                    self.phase = if left == 0 {
                        StreamPhase::NeedHeader
                    } else {
                        StreamPhase::Payload { remaining: left }
                    };
                    return Ok(n);
                }
                StreamPhase::CapturePax {
                    mut unpadded_remaining,
                    mut padding_remaining,
                    mut pax_buf,
                } => {
                    if unpadded_remaining > 0 {
                        let to_read = buf.len().min(unpadded_remaining);
                        let n = match self.read_limited(&mut buf[..to_read]) {
                            Ok(n) => n,
                            Err(error) => {
                                self.phase = StreamPhase::CapturePax {
                                    unpadded_remaining,
                                    padding_remaining,
                                    pax_buf,
                                };
                                return Err(error);
                            }
                        };
                        if n == 0 {
                            return Ok(0);
                        }
                        pax_buf.extend_from_slice(&buf[..n]);
                        unpadded_remaining -= n;
                        if unpadded_remaining == 0 {
                            self.pending_pax_size = parse_pax_size(&pax_buf);
                            if padding_remaining == 0 {
                                self.phase = StreamPhase::NeedHeader;
                                return Ok(n);
                            }
                        }
                        self.phase = StreamPhase::CapturePax {
                            unpadded_remaining,
                            padding_remaining,
                            pax_buf,
                        };
                        return Ok(n);
                    }
                    let to_read = buf.len().min(padding_remaining);
                    let n = match self.read_limited(&mut buf[..to_read]) {
                        Ok(n) => n,
                        Err(error) => {
                            self.phase = StreamPhase::CapturePax {
                                unpadded_remaining: 0,
                                padding_remaining,
                                pax_buf,
                            };
                            return Err(error);
                        }
                    };
                    if n == 0 {
                        return Ok(0);
                    }
                    padding_remaining -= n;
                    self.phase = if padding_remaining == 0 {
                        StreamPhase::NeedHeader
                    } else {
                        StreamPhase::CapturePax {
                            unpadded_remaining: 0,
                            padding_remaining,
                            pax_buf,
                        }
                    };
                    return Ok(n);
                }
            }
        }
    }
}

/// Erster Archiv-Durchgang ohne Mutation (r-10): prüft genau einen
/// Top-Level-Ordner mit dem erwarteten Tag, jede Eintragsart, die Eintragszahl
/// und die entpackte Gesamtgröße. Derselbe Code wie zuvor, nur aus
/// `extract_blocking_with_tag` herausgezogen; Fehler und deren Reihenfolge
/// bleiben unverändert. Gibt die validierte Gesamtgröße zurück, damit die
/// freier-Platz-Prüfung denselben Bedarf sieht.
fn validate_archive_entries(
    file: &mut fs::File,
    expected_tag: &str,
    max_unpack_bytes: u64,
    max_entries: usize,
    cancel: &CancelSignal,
) -> Result<u64, errcode::AppError> {
    use flate2::read::GzDecoder;
    use tar::Archive;

    file.seek(SeekFrom::Start(0)).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("rewind archive before validation: {error}"),
        )
    })?;
    let mut root_seen = false;
    let mut total = 0u64;
    let mut entries = 0usize;
    {
        let decoder = GzDecoder::new(&mut *file);
        let bounded = BoundedTarStream::new(decoder, max_unpack_bytes, max_entries);
        let mut archive = Archive::new(bounded);
        for entry_result in archive
            .entries()
            .map_err(|error| map_tar_io_error(&error, "read archive"))?
        {
            if cancel.is_cancelled() {
                return Err(errcode::AppError::new(errcode::CANCELLED));
            }
            let entry =
                entry_result.map_err(|error| map_tar_io_error(&error, "read archive entry"))?;
            let entry_type = entry.header().entry_type();
            if is_archive_metadata(entry_type) {
                continue;
            }
            entries += 1;
            if entries > max_entries {
                return Err(errcode::AppError::with_detail(
                    errcode::SIZE_LIMIT,
                    "too many archive entries",
                ));
            }
            let path = archive_entry_path(&entry)?;
            let mut components = path.components();
            let Some(Component::Normal(root)) = components.next() else {
                return Err(errcode::AppError::new(errcode::INCOMPLETE));
            };
            if root != expected_tag {
                return Err(errcode::AppError::with_detail(
                    errcode::INCOMPLETE,
                    expected_tag,
                ));
            }
            if components.next().is_none() {
                if entry_type != tar::EntryType::Directory || root_seen {
                    return Err(errcode::AppError::new(errcode::INCOMPLETE));
                }
                root_seen = true;
            }

            validate_entry_type(&entry, entry_type, &path)?;

            // header().size() ignoriert die pax-größe, entry.size() nicht.
            total = total.checked_add(entry.size()).ok_or_else(|| {
                errcode::AppError::with_detail(errcode::SIZE_LIMIT, "archive size overflow")
            })?;
            if total > max_unpack_bytes {
                return Err(errcode::AppError::with_detail(errcode::SIZE_LIMIT, total));
            }
        }
    }
    if !root_seen {
        return Err(errcode::AppError::new(errcode::INCOMPLETE));
    }
    Ok(total)
}

/// wie `extract_blocking_with_tag`, zusätzlich mit `guard_rename`: er bekommt
/// den finalen Installations-Rename und führt ihn aus, etwa unter dem
/// Environment-Mutex. Ein Fehler davor (etwa ein gewechselter Steam-Root)
/// bricht ab, ohne umzubenennen.
pub(super) fn extract_blocking_with_tag_with_hook(
    file: &mut fs::File,
    target: ExtractTarget<'_>,
    limits: ExtractLimits,
    scope_ok: &dyn Fn(&Path) -> bool,
    cancel: &CancelSignal,
    guard_rename: &mut RenameGuard<'_>,
) -> Result<(), errcode::AppError> {
    let ExtractTarget {
        dest_dir,
        expected_tag,
    } = target;
    let dest = Path::new(dest_dir);
    let dest_ancestor_canon = canonicalize_nearest_ancestor(dest, "extract dest")?;
    if !scope_ok(&dest_ancestor_canon) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }
    fs::create_dir_all(dest).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_write_io(&error),
            format!("create extract destination: {error}"),
        )
    })?;
    let dest_canon = fs::canonicalize(dest).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("canonicalize extract destination: {error}"),
        )
    })?;
    if !dest_canon.is_dir() || !is_safe_path(&dest_canon.to_string_lossy()) {
        return Err(errcode::AppError::new(errcode::BLOCKED_LOCATION));
    }

    let expected_tag = expected_tag.ok_or_else(|| {
        errcode::AppError::with_detail(errcode::INVALID_ID, "archive install name is required")
    })?;
    if expected_tag.is_empty()
        || expected_tag.contains('\0')
        || expected_tag.contains('/')
        || expected_tag.contains('\\')
        || !matches!(
            Path::new(expected_tag)
                .components()
                .collect::<Vec<_>>()
                .as_slice(),
            [Component::Normal(_)]
        )
    {
        return Err(errcode::AppError::new(errcode::INVALID_ID));
    }
    let target = dest_canon.join(expected_tag);
    if exists_without_following(&target)? {
        return Err(errcode::AppError::with_detail(
            errcode::TOOL_EXISTS,
            "extract target",
        ));
    }

    validate_archive_entries(
        file,
        expected_tag,
        limits.max_unpack_bytes,
        limits.max_entries,
        cancel,
    )
    .and_then(|unpack_total| require_free_space(&dest_canon, unpack_total))?;

    extract_archive_into_bound_parent_with_limits(
        file,
        &dest_canon,
        expected_tag,
        limits,
        cancel,
        guard_rename,
    )
}

#[cfg(test)]
fn extract_archive_into_bound_parent(
    file: &mut fs::File,
    dest_canon: &Path,
    expected_tag: &str,
    max_unpack_bytes: u64,
    cancel: &CancelSignal,
    guard_rename: &mut RenameGuard<'_>,
) -> Result<(), errcode::AppError> {
    extract_archive_into_bound_parent_with_limits(
        file,
        dest_canon,
        expected_tag,
        ExtractLimits {
            max_unpack_bytes,
            max_entries: MAX_ENTRIES,
        },
        cancel,
        guard_rename,
    )
}

/// Zweiter Archiv-Pass mit Mutation. Der autorisierte `compatibilitytools.d`-
/// Parent bleibt von der Bindung bis zum finalen Rename deskriptorgebunden:
/// Temp-Anlage, Entpacken und der Installations-Rename laufen über den
/// gebundenen Deskriptor (`/proc/self/fd`), der finale Rename über
/// `renameat2(RENAME_NOREPLACE)` direkt im Parent-Deskriptor. Ein Parent- oder
/// Ziel-Tausch installiert dadurch nie außerhalb dieses Parents und
/// überschreibt kein zwischenzeitlich aufgetauchtes Ziel. Fehler und Cancel
/// räumen das Temp-Verzeichnis auf; ein Crash hinterlässt einen sichtbaren
/// `.protium-extract-*`-Rest, den der nächste Lauf meldet statt löscht.
fn extract_archive_into_bound_parent_with_limits(
    file: &mut fs::File,
    dest_canon: &Path,
    expected_tag: &str,
    limits: ExtractLimits,
    cancel: &CancelSignal,
    guard_rename: &mut RenameGuard<'_>,
) -> Result<(), errcode::AppError> {
    use crate::commands::steam_layout::EXTRACT_PREFIX;
    use std::os::fd::AsRawFd;

    let dest_fd = open_bound_extract_parent(dest_canon)?;
    let dest_dir_file = fs::File::from(dest_fd);
    let temp_name = format!("{EXTRACT_PREFIX}{}-{}", std::process::id(), random_suffix());
    let temp_path = Path::new("/proc/self/fd")
        .join(dest_dir_file.as_raw_fd().to_string())
        .join(&temp_name);
    fs::create_dir(&temp_path).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_write_io(&error),
            format!("create extract temp directory: {error}"),
        )
    })?;
    let result = (|| -> Result<(), errcode::AppError> {
        unpack_bounded_archive_into(file, &temp_path, limits, cancel)?;
        verify_extracted_tool(dest_canon, expected_tag, &temp_path)?;
        install_extracted_tool(&dest_dir_file, &temp_name, expected_tag, guard_rename)
    })();
    let _ = fs::remove_dir_all(&temp_path);
    result
}

fn open_bound_extract_parent(dest_canon: &Path) -> Result<std::os::fd::OwnedFd, errcode::AppError> {
    crate::commands::fd::open_bound_root_fd(dest_canon, &mut || {
        #[cfg(test)]
        EXTRACT_BIND_PROBE.with(|slot| {
            if let Some(probe) = slot.borrow_mut().as_mut() {
                probe();
            }
        });
    })
    .map_err(|error| error.with_context("bind extract destination"))
}

fn unpack_bounded_archive_into(
    file: &mut fs::File,
    temp_path: &Path,
    limits: ExtractLimits,
    cancel: &CancelSignal,
) -> Result<(), errcode::AppError> {
    use flate2::read::GzDecoder;
    use tar::Archive;

    file.seek(SeekFrom::Start(0)).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("rewind archive before extraction: {error}"),
        )
    })?;
    let decoder = GzDecoder::new(&mut *file);
    let bounded = BoundedTarStream::new(decoder, limits.max_unpack_bytes, limits.max_entries);
    let mut archive = Archive::new(bounded);
    // a-08: explizites chmod (`mode & 0o777`) umgeht die prozess-umask.
    // 0o022 nimmt gruppen- und weltschreibrechte, ein 0o777-binary wird 0o755.
    archive.set_mask(0o022);
    let mut total = 0u64;
    for entry_result in archive
        .entries()
        .map_err(|error| map_tar_io_error(&error, "read archive"))?
    {
        if cancel.is_cancelled() {
            return Err(errcode::AppError::new(errcode::CANCELLED));
        }
        let mut entry =
            entry_result.map_err(|error| map_tar_io_error(&error, "read archive entry"))?;
        if is_archive_metadata(entry.header().entry_type()) {
            continue;
        }
        total = total.checked_add(entry.size()).ok_or_else(|| {
            errcode::AppError::with_detail(errcode::SIZE_LIMIT, "archive size overflow")
        })?;
        if total > limits.max_unpack_bytes {
            return Err(errcode::AppError::with_detail(errcode::SIZE_LIMIT, total));
        }
        entry
            .unpack_in(temp_path)
            .map_err(|error| map_tar_write_io_error(&error, "unpack archive entry"))?;
    }
    if cancel.is_cancelled() {
        return Err(errcode::AppError::new(errcode::CANCELLED));
    }
    Ok(())
}

fn verify_extracted_tool(
    dest_canon: &Path,
    expected_tag: &str,
    temp_path: &Path,
) -> Result<(), errcode::AppError> {
    let unpacked = temp_path.join(expected_tag);
    let metadata = fs::symlink_metadata(&unpacked).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::code_for_io(&error),
            format!("inspect extracted top-level directory: {error}"),
        )
    })?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(errcode::AppError::new(errcode::INCOMPLETE));
    }
    ensure_extracted_symlinks_stay_inside(&unpacked)?;
    if exists_without_following(&dest_canon.join(expected_tag))? {
        return Err(errcode::AppError::new(errcode::TOOL_EXISTS));
    }
    Ok(())
}

fn install_extracted_tool(
    dest_dir_file: &fs::File,
    temp_name: &str,
    expected_tag: &str,
    guard_rename: &mut RenameGuard<'_>,
) -> Result<(), errcode::AppError> {
    use crate::commands::fd::{renameat2_no_replace, sync_dir_fd};
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;

    let mut relative_source = PathBuf::from(temp_name);
    relative_source.push(expected_tag);
    guard_rename(&mut || {
        renameat2_no_replace(
            dest_dir_file,
            relative_source.as_os_str(),
            dest_dir_file,
            std::ffi::OsStr::from_bytes(expected_tag.as_bytes()),
        )
        .map_err(|error| {
            let code = match error.raw_os_error() {
                Some(libc::EEXIST | libc::ENOTEMPTY) => errcode::TOOL_EXISTS,
                _ => errcode::code_for_rename_io(&error),
            };
            errcode::AppError::with_detail(
                code,
                format!("atomically install extracted tool: {error}"),
            )
        })
    })?;
    // r-08: ohne verzeichnis-fsync kann die tool-installation nach absturz
    // driftig sichtbar sein. quell- und zielendpunkt des renames liegen
    // beide in dest_dir_file, ein sync deckt den neuen dirent ab; ein
    // zusätzlicher sync des temp-verzeichnisses hätte keine wirkung, weil
    // es direkt danach entfernt wird. ein sync-fehler meldet die möglich
    // angewandte mutation statt "nichts passiert"
    sync_dir_fd(dest_dir_file.as_raw_fd()).map_err(|error| {
        errcode::AppError::with_detail(
            errcode::WRITE_UNCERTAIN,
            format!("extract target sync: {error}"),
        )
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;
