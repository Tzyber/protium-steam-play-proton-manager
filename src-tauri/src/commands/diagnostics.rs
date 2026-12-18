use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use tauri::Manager;

use crate::commands::errcode;
use crate::commands::external::{open_directory_with_handler, spawn_detached_os};
use crate::commands::path::unix_seconds;
use crate::commands::scope::{
    ensure_private_dir, owner_only_mode, prepare_app_dir, EnvironmentState,
};
use crate::commands::spawn_blocking_io;

pub const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024; // 2 MB
pub const MAX_LOG_GENERATIONS: usize = 3;
/// Eine einzelne Diagnosezeile bleibt kurz; eine riesige Nachricht darf die
/// Rotation nicht bis zum naechsten Aufruf aushebeln.
pub const MAX_LOG_MESSAGE_CHARS: usize = 2000;

/// Serialisiert Rotation, Append und Tail-Read derselben Logdatei: Rename und
/// Append sind sonst nicht atomar zueinander, und ein Tail-Read könnte während
/// der Rotation einen halben Zustand sehen. Der Panic-Hook nimmt die Sperre mit
/// `into_inner`, damit eine Panik im geschützten Abschnitt ihn nicht blockiert.
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_log() -> std::sync::MutexGuard<'static, ()> {
    LOG_LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

/// Kaskadiert die Loggenerationen. Muss unter `LOG_LOCK` laufen; die Sperre
/// nehmen die Aufrufer, damit Rotation und Append ein kritischer Abschnitt
/// bleiben (kein verschachteltes Lock).
pub fn rotate_logs_if_needed(log_dir: &Path) {
    let main_log = log_dir.join("protium.log");
    if let Ok(metadata) = fs::metadata(&main_log) {
        if metadata.len() >= MAX_LOG_BYTES {
            for i in (1..MAX_LOG_GENERATIONS).rev() {
                let from = if i == 1 {
                    main_log.clone()
                } else {
                    log_dir.join(format!("protium.log.{}", i - 1))
                };
                let to = log_dir.join(format!("protium.log.{i}"));
                if from.exists() {
                    // R-04 (Audit 2026-11-17): best effort wie der panic-pfad -
                    // ein fehlgeschlagenes rename darf das loggen nicht
                    // abbrechen. Restrisiko: schlägt es dauerhaft fehl (z. b.
                    // ist `protium.log.1` ein verzeichnis), wächst das log
                    // ueber die 2-MiB-grenze weiter.
                    let _ = fs::rename(&from, &to);
                }
            }
        }
    }
}

/// Logfile ohne Symlink-Verfolgung oeffnen (No-follow wie im Write-Gate).
/// `0600` gilt nur bei der Neuanlage; Bestand zieht `write_log_line` nach.
fn open_log_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// Nur lesend oeffnen; ein Append-Handle laesst sich nicht lesen.
fn open_log_file_for_read(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// Best effort: Bestand aus aelteren Versionen verengen, ohne einen bereits
/// engeren Modus zu weiten. Gruppen-/Andere-Rechte und Spezialbits (setuid,
/// setgid, sticky) entfernt dieselbe Regel wie bei den App-Verzeichnissen
/// (`owner_only_mode`). Rotationsgenerationen erben den Modus der Datei
/// und bleiben ueber den 0700-Logordner geschuetzt.
fn restrict_log_file_to_owner(file: &fs::File) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(metadata) = file.metadata() else {
        return;
    };
    if let Some(private) = owner_only_mode(metadata.permissions().mode() & 0o7777) {
        let _ = file.set_permissions(fs::Permissions::from_mode(private));
    }
}

pub fn append_log_entry(
    log_dir: &Path,
    level: &str,
    message: &str,
) -> Result<(), errcode::AppError> {
    append_log_entry_with_roots(log_dir, level, message, &[])
}

fn append_log_entry_with_roots(
    log_dir: &Path,
    level: &str,
    message: &str,
    library_roots: &[&str],
) -> Result<(), errcode::AppError> {
    let _guard = lock_log();
    write_log_line(log_dir, level, message, true, library_roots)
}

/// Pfad des Panic-Hooks: blockiert nie, denn der abstürzende Thread kann die
/// Sperre selbst halten (`std::sync::Mutex` ist nicht reentrant) und würde
/// sonst im Hook hängen bleiben. Ohne Rotation, reines Best effort.
/// S-13: nimmt auch keinen `EnvironmentState`-Lock (Deadlock-Gefahr im Hook).
fn append_panic_entry(log_dir: &Path, message: &str) {
    let _guard = LOG_LOCK.try_lock().ok();
    let _ = write_log_line(log_dir, "error", message, false, &[]);
}

fn maskable_user(user: &str) -> bool {
    // `/media/..` wäre kein Benutzername, würde aber Elternpfade umschreiben.
    !user.is_empty()
        && user != "."
        && user != ".."
        && !user.contains('/')
        && !user.contains('\\')
        && !user.contains('\0')
}

fn canonical_home_path(home: Option<&str>) -> Option<String> {
    std::fs::canonicalize(home?)
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

fn is_segment_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')
}

fn at_segment_start(text: &str, index: usize) -> bool {
    index == 0
        || text[..index]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_segment_char(ch))
}

/// Punkte direkt vor einem Nicht-Segmentzeichen oder dem Textende sind
/// Satzzeichen (`… unter /home/name.`), `/home/name.alt` bleibt ein Segment.
fn at_segment_end(text: &str, index: usize) -> bool {
    text[index..]
        .chars()
        .find(|ch| *ch != '.')
        .is_none_or(|ch| !is_segment_char(ch))
}

/// Ersetzt nur ein ganzes Pfadsegment an beiden Enden. `nutzer` darf
/// `nutzer2` nicht treffen, `/root` nicht `/run/media/root`.
fn replace_bounded(text: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(relative) = text[cursor..].find(needle) {
        let start = cursor + relative;
        let end = start + needle.len();
        if at_segment_start(text, start) && at_segment_end(text, end) {
            out.push_str(&text[cursor..start]);
            out.push_str(replacement);
            cursor = end;
        } else {
            let next = start + text[start..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&text[cursor..next]);
            cursor = next;
        }
    }
    out.push_str(&text[cursor..]);
    out
}

fn mask_first_media_segment_prefix(text: &str, prefix: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(relative) = text[cursor..].find(prefix) {
        let start = cursor + relative;
        let seg_start = start + prefix.len();
        let raw_len = text[seg_start..]
            .chars()
            .take_while(|ch| is_segment_char(*ch))
            .map(char::len_utf8)
            .sum::<usize>();
        let raw_seg = &text[seg_start..seg_start + raw_len];
        let seg = raw_seg.trim_end_matches('.');
        let seg_end = seg_start + seg.len();
        // `is_segment_char` + `trim_end_matches('.')` schließt `.`, `..`, `~`
        // sowie nachfolgende Segmentzeichen per Konstruktion aus.
        if !seg.is_empty() && at_segment_start(text, start) {
            out.push_str(&text[cursor..start]);
            out.push_str(replacement);
            cursor = seg_end;
        } else {
            let next = start + text[start..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&text[cursor..next]);
            cursor = next;
        }
    }
    out.push_str(&text[cursor..]);
    out
}

fn mask_first_media_segment(text: &str) -> String {
    let with_run = mask_first_media_segment_prefix(text, "/run/media/", "/run/media/~");
    mask_first_media_segment_prefix(&with_run, "/media/", "/media/~")
}

fn mask_media_user(text: &str, user: Option<&str>) -> String {
    let Some(user) = user.filter(|value| maskable_user(value)) else {
        return mask_first_media_segment(text);
    };
    // `/run/media/$USER` enthält den Teilstring `/media/$USER`. Der längere
    // Präfix muss zuerst weg, sonst wird `/run/media/name` zu `/run~`.
    let with_run = replace_bounded(text, &format!("/run/media/{user}"), "/run/media/~");
    replace_bounded(&with_run, &format!("/media/{user}"), "/media/~")
}

fn redact_userdata_ids(text: &str) -> String {
    const MARKER: &str = "userdata/";
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(relative) = text[cursor..].find(MARKER) {
        let start = cursor + relative;
        let id_at = start + MARKER.len();
        let id_len = text[id_at..].bytes().take_while(u8::is_ascii_digit).count();
        let id_end = id_at + id_len;
        if id_len > 0 && at_segment_start(text, start) && at_segment_end(text, id_end) {
            out.push_str(&text[cursor..start]);
            out.push_str("userdata/<redacted>");
            cursor = id_end;
        } else {
            let next = start + text[start..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&text[cursor..next]);
            cursor = next;
        }
    }
    out.push_str(&text[cursor..]);
    out
}

/// `/` als Wurzel würde jeden absoluten Pfad umschreiben.
fn maskable_root(root: &str) -> Option<&str> {
    let trimmed = root.starts_with('/').then(|| root.trim_end_matches('/'))?;
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Maskiert gültige Wurzelpräfixe absteigend nach Länge, damit kürzere Pfade
/// (z. B. `/home/name` in `/var/home/name` oder `/mnt/games` in
/// `/mnt/games/SteamLibrary`) keinen Teil eines längeren Präfixes zerreißen.
fn mask_root_prefixes<'a>(
    text: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    replacement: &str,
) -> String {
    let mut prefixes: Vec<&str> = candidates.into_iter().filter_map(maskable_root).collect();
    prefixes.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    prefixes.dedup();
    let mut masked = text.to_string();
    for prefix in prefixes {
        masked = replace_bounded(&masked, prefix, replacement);
    }
    masked
}

/// Ersetzt Home, Medien-Mount, externe Library-Wurzeln und Steam-Account in
/// einer Diagnosezeile. Das lokale Protokoll wird weitergereicht; die Aussage
/// bleibt, Benutzername, Mount-Struktur und Account-ID nicht. `$HOME` kann ein
/// Symlink-Pfad sein, deshalb wird auch das kanonisierte Home maskiert.
fn redact_log_text(
    text: &str,
    home: Option<&str>,
    canonical_home: Option<&str>,
    user: Option<&str>,
    library_roots: &[&str],
) -> String {
    let with_homes = mask_root_prefixes(text, [home, canonical_home].into_iter().flatten(), "~");
    // S-13: Externe Library-Wurzeln nach Home und vor generischer/USER-Medien-Maske
    // maskieren, damit `$HOME`-Libraries bei `~/...` und bekannte `/run/media/...`-
    // Libraries vollständig bei `<library>` bleiben (Reihenfolge).
    let with_libraries =
        mask_root_prefixes(&with_homes, library_roots.iter().copied(), "<library>");
    let with_media = mask_media_user(&with_libraries, user);
    redact_userdata_ids(&with_media)
}

/// Erst redigieren, dann kürzen: ein an der Grenze abgeschnittenes
/// `/home/na` träfe keine Maske mehr. Webview-Nachrichten sind unbegrenzt,
/// deshalb vorher großzügig vorkürzen; die Reserve deckt Masken, die beim
/// Redigieren schrumpfen.
fn clean_log_message(
    message: &str,
    home: Option<&str>,
    canonical_home: Option<&str>,
    user: Option<&str>,
    library_roots: &[&str],
) -> String {
    let bounded = message
        .char_indices()
        .nth(16 * MAX_LOG_MESSAGE_CHARS)
        .map_or(message, |(end, _)| &message[..end]);
    redact_log_text(bounded, home, canonical_home, user, library_roots)
        .chars()
        .take(MAX_LOG_MESSAGE_CHARS)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// S-13: Best-effort-Kopie bekannter Library-Wurzeln vor dem Blocking-Pool;
/// ein fehlender Snapshot oder poisoned Lock darf Diagnose-Logging nie blockieren.
fn snapshot_library_roots(state: &EnvironmentState) -> Vec<String> {
    let Ok(snapshot) = state.current() else {
        return Vec::new();
    };
    snapshot
        .libraries
        .iter()
        .filter_map(|path| path.to_str().map(str::to_owned))
        .chain(
            snapshot
                .unavailable_libraries
                .into_iter()
                .map(|entry| entry.path),
        )
        .collect()
}

fn write_log_line(
    log_dir: &Path,
    level: &str,
    message: &str,
    rotate: bool,
    library_roots: &[&str],
) -> Result<(), errcode::AppError> {
    // r-14: die codes kommen als konstante aus errcode, nicht handgeformt
    // als praefix im format-string.
    //
    // r-10: `log_dir` wird hier angelegt. Ist der Pfad schon eine Datei,
    // scheitert `ensure_private_dir` beim mkdir und der Vorgang endet als
    // `unavailable` (die app-wurzel steht nicht bereit), nicht als lesefehler.
    ensure_private_dir(log_dir)
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
    if rotate {
        rotate_logs_if_needed(log_dir);
    }
    let main_log = log_dir.join("protium.log");
    let mut file = open_log_file(&main_log)
        .map_err(|error| errcode::AppError::with_detail(errcode::UNREADABLE, error))?;
    if !file.metadata().map(|m| m.is_file()).unwrap_or(false) {
        return Err(errcode::AppError::new(errcode::BLOCKED));
    }
    restrict_log_file_to_owner(&file);

    let now = unix_seconds(std::time::SystemTime::now())?;

    let clean_level = match level.to_ascii_lowercase().as_str() {
        "warn" | "warning" => "WARN",
        "error" => "ERROR",
        _ => "INFO",
    };
    let home = std::env::var("HOME").ok();
    let user = std::env::var("USER").ok();
    let canonical_home = canonical_home_path(home.as_deref());
    let clean_msg = clean_log_message(
        message,
        home.as_deref(),
        canonical_home.as_deref(),
        user.as_deref(),
        library_roots,
    );
    writeln!(file, "[{now}] [{clean_level}] {clean_msg}").map_err(|error| {
        errcode::AppError::with_detail(
            errcode::UNAVAILABLE,
            format!("cannot write to log file: {error}"),
        )
    })?;
    Ok(())
}

/// Obergrenze fuer die angezeigte Logdatei; es wird nur der Schluss gelesen.
pub const MAX_LOG_TAIL_BYTES: u64 = 32 * 1024;

/// Liest den Schluss der aktuellen Logdatei. Fehlt sie, ist das leer (noch
/// nichts passiert), kein Fehler; ein Symlink oder Nicht-Datei ist blockiert.
/// Der Start liegt auf einer beliebigen Byteposition: begonnene Zeilen werden
/// verworfen, statt mitten in einer UTF-8-Sequenz zu scheitern.
pub fn read_log_tail_from_dir(log_dir: &Path) -> Result<String, errcode::AppError> {
    let _guard = lock_log();
    let main_log = log_dir.join("protium.log");
    let metadata = match fs::symlink_metadata(&main_log) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        // r-10: ENOTDIR bleibt `unreadable` - anders als `write_log_line`, weil
        // das tail nichts anlegt; ein Nicht-Verzeichnis als `log_dir` ist damit
        // ein echter lesefehler des angeforderten pfads, keine fehlende app-wurzel.
        Err(error) => return Err(errcode::AppError::with_detail(errcode::UNREADABLE, error)),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(errcode::AppError::new(errcode::BLOCKED));
        }
        Ok(metadata) => metadata,
    };

    let mut file = open_log_file_for_read(&main_log)
        .map_err(|error| errcode::AppError::with_detail(errcode::UNREADABLE, error))?;
    let length = metadata.len();
    let start = length.saturating_sub(MAX_LOG_TAIL_BYTES);
    if start > 0 {
        file.seek(SeekFrom::Start(start))
            .map_err(|error| errcode::AppError::with_detail(errcode::UNREADABLE, error))?;
    }
    let mut bytes = Vec::new();
    file.take(MAX_LOG_TAIL_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| errcode::AppError::with_detail(errcode::UNREADABLE, error))?;
    let slice = if start > 0 {
        match bytes.iter().position(|byte| *byte == b'\n') {
            Some(newline) => &bytes[newline + 1..],
            None => &[][..],
        }
    } else {
        &bytes[..]
    };
    Ok(String::from_utf8_lossy(slice).into_owned())
}

#[tauri::command]
pub async fn read_log_tail(app: tauri::AppHandle) -> Result<String, errcode::AppError> {
    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
    spawn_blocking_io(move || {
        // FR-7: anlegen und verengen sind blockierende io und laufen deshalb im
        // blocking-pool statt auf dem Tokio-Worker.
        let log_dir = prepare_app_dir(&data_dir.join("logs"), &data_dir, "app logs")?;
        read_log_tail_from_dir(&log_dir)
    })
    .await
}

fn run_chained<T: ?Sized>(info: &T, first: impl FnOnce(&T), then: impl FnOnce(&T)) {
    first(info);
    then(info);
}

/// Panic-Hook: schreibt in dieselbe rotierende Datei, aber nie blockierend
/// (siehe `append_panic_entry`). Eigene Fehler werden geschluckt; der
/// vorherige Hook läuft danach weiter, damit Panics auf stderr sichtbar bleiben.
pub fn install_panic_hook(log_dir: std::path::PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        run_chained(
            info,
            |panic_info| {
                let message = panic_info.to_string();
                append_panic_entry(&log_dir, &format!("panic: {message}"));
            },
            |panic_info| previous(panic_info),
        );
    }));
}

#[tauri::command]
pub async fn log_diagnostic(
    app: tauri::AppHandle,
    state: tauri::State<'_, EnvironmentState>,
    level: String,
    message: String,
) -> Result<(), errcode::AppError> {
    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
    let library_roots = snapshot_library_roots(&state);
    spawn_blocking_io(move || {
        let log_dir = prepare_app_dir(&data_dir.join("logs"), &data_dir, "app logs")?;
        let root_refs: Vec<&str> = library_roots.iter().map(String::as_str).collect();
        append_log_entry_with_roots(&log_dir, &level, &message, &root_refs)
    })
    .await
}

#[tauri::command]
pub async fn open_logs_folder(app: tauri::AppHandle) -> Result<(), errcode::AppError> {
    let data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|error| errcode::AppError::with_detail(errcode::UNAVAILABLE, error))?;
    #[cfg(target_os = "linux")]
    {
        spawn_blocking_io(move || {
            let log_dir = prepare_app_dir(&data_dir.join("logs"), &data_dir, "app logs")?;
            open_directory_with_handler(&mut spawn_detached_os, &log_dir)
        })
        .await
    }
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
