use crate::commands::errcode;
use crate::commands::spawn_blocking_io;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use sysinfo::{ProcessRefreshKind, RefreshKind, System};

/// Belegt zuerst die Lesbarkeit der Prozessliste und meldet dann, ob ein
/// Prozessname `steam` enthält. „Nicht belegbar" ist ein Fehler, kein `false`
/// (Audit 5.5): eine verdeckte Liste sieht sonst wie „kein Steam" aus.
/// Die Webview übergibt keinen Prozessnamen: ein generisches
/// Process-Enumeration-Werkzeug wäre von dort aus wählbar.
/// async + spawn_blocking: sync commands laufen bei tauri v2 auf dem main-thread,
/// und dieser check steht vor JEDEM write-gate.
#[cfg(target_os = "linux")]
pub(super) fn is_steam_running_sync() -> Result<bool, errcode::AppError> {
    probe_proc(Path::new("/proc"))?;
    // nur die prozessliste refreshen, new_all() baute eine komplette
    // system-inventur (CPU/RAM/disks/netzwerk) für einen namens-check.
    // name() kommt aus /proc/<pid>/stat und ist auch mit
    // ProcessRefreshKind::nothing() befüllt.
    let sys = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing()),
    )
    .map_err(|error| {
        errcode::AppError::with_detail(
            errcode::STEAM_CHECK_UNAVAILABLE,
            format!("sysinfo process scan: {error}"),
        )
    })?;
    let own_pid = sysinfo::Pid::from_u32(std::process::id());
    steam_running_from(
        sys.processes().contains_key(&own_pid),
        sys.processes().values().map(|process| process.name()),
    )
}

/// Entscheidung über den befund des prozess-scans, ohne sysinfo: eine liste
/// ohne den eigenen prozess ist nicht belegbar (hidepid, fremde
/// PID-Namespace), nicht etwa „kein Steam", und bleibt ein Fehler. Der
/// Substring-Match schließt absichtlich Steam-Helper wie steamwebhelper ein;
/// eine false-positive Blockade ist sicherer als ein false-negative während
/// Writes. Die namen laufen als `&OsStr` durch: kein String pro prozess.
#[cfg(target_os = "linux")]
fn steam_running_from<'a>(
    own_pid_visible: bool,
    names: impl IntoIterator<Item = &'a OsStr>,
) -> Result<bool, errcode::AppError> {
    if !own_pid_visible {
        return Err(errcode::AppError::with_detail(
            errcode::STEAM_CHECK_UNAVAILABLE,
            format!("process list without own pid {}", std::process::id()),
        ));
    }
    Ok(names.into_iter().any(is_steam_process_name))
}

/// Fehlerform jedes nicht belegten Probe-Zustands: Code plus Pfad/Zustand im
/// Detail, damit das Log den Grund zeigt und die Klasse `unavailable` bleibt.
#[cfg(target_os = "linux")]
fn probe_error(path: &Path, state: impl std::fmt::Display) -> errcode::AppError {
    errcode::AppError::with_detail(
        errcode::STEAM_CHECK_UNAVAILABLE,
        format!("probe {}: {state}", path.display()),
    )
}

/// `comm` trägt ein abschließendes Newline; nur exakt `kthreadd` ist der
/// belegte Kernel-Thread, jede andere Schreibweise sperrt.
#[cfg(target_os = "linux")]
fn comm_is_kthreadd(comm: &str) -> bool {
    comm.trim_end_matches('\n') == "kthreadd"
}

/// Belegt, dass die Prozessliste des Kernels lesbar und plausibel ist: PID 2
/// ist der Kernel-Thread `kthreadd` mit ppid 0 und ohne auflösbaren
/// `exe`-Link. Ohne diesen Beleg ist „kein Steam sichtbar" nicht von einer
/// verdeckten Liste zu unterscheiden (hidepid, `ProtectProc`, fremde
/// PID-Namespace); jeder Zweifel sperrt.
///
/// Grenze des Belegs: `read_dir` zeigt nur, dass sich die Liste öffnen und
/// lesen lässt, nicht dass sie vollständig ist. Die anschließende Auswertung
/// über sysinfo verwirft einzelne unlesbare Prozesse still; die Probe bleibt
/// deshalb eine Plausibilitätsprüfung und keine Vollständigkeitsaussage.
#[cfg(target_os = "linux")]
fn probe_proc(root: &Path) -> Result<(), errcode::AppError> {
    fs::read_dir(root).map_err(|error| probe_error(root, error))?;

    let init = root.join("2");
    let comm_path = init.join("comm");
    let comm = fs::read_to_string(&comm_path).map_err(|error| probe_error(&comm_path, error))?;
    if !comm_is_kthreadd(&comm) {
        let comm = comm.trim_end_matches('\n');
        return Err(probe_error(
            &comm_path,
            format!("comm is {comm:?}, expected \"kthreadd\""),
        ));
    }

    let stat_path = init.join("stat");
    let stat = fs::read_to_string(&stat_path).map_err(|error| probe_error(&stat_path, error))?;
    match stat_ppid(&stat) {
        Some(0) => {}
        other => {
            return Err(probe_error(
                &stat_path,
                format!("ppid is {other:?}, expected 0"),
            ));
        }
    }

    probe_exe_not_resolvable(&init.join("exe"))
}

/// ppid ist Feld 4 der `stat`-Zeile. Der comm (Feld 2) ist geklammert und kann
/// selbst Klammern und Leerzeichen enthalten, deshalb beginnt die Zerlegung
/// erst nach dem LETZTEN `)`.
#[cfg(target_os = "linux")]
fn stat_ppid(stat: &str) -> Option<u32> {
    let rest = stat.get(stat.rfind(')')? + 1..)?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// Kernel-Threads haben keinen `exe`-Link (ENOENT; mit `hidepid` auch EPERM,
/// das Rust auf `PermissionDenied` abbildet). Nur diese beiden Fehlerarten sind
/// belegte Abwesenheit; jedes `Ok` und jeder andere Fehler (etwa `EINVAL` bei
/// einer regulären Datei) widerspricht dem erwarteten Prozessbild und sperrt.
#[cfg(target_os = "linux")]
fn exe_error_is_expected(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
    )
}

/// Eigenständig prüfbar, weil EACCES über den vollen Probe-Pfad nicht
/// konstruierbar ist: `comm` und `stat` brauchen denselben durchsuchbaren
/// Parent wie `exe`. Die Entscheidung selbst liegt deshalb in
/// `exe_error_is_expected`.
#[cfg(target_os = "linux")]
fn probe_exe_not_resolvable(exe: &Path) -> Result<(), errcode::AppError> {
    match fs::read_link(exe) {
        Err(error) if exe_error_is_expected(error.kind()) => Ok(()),
        Err(error) => Err(probe_error(exe, error)),
        Ok(target) => Err(probe_error(
            exe,
            format!("resolves to {}", target.display()),
        )),
    }
}

#[cfg(target_os = "linux")]
const EXCLUDED_STEAM_PROCESS_NAMES: &[&str] = &[];

#[cfg(target_os = "linux")]
fn is_steam_process_name_with_exclusions(name: &OsStr, excluded: &[&str]) -> bool {
    let bytes = name.as_bytes();
    if excluded
        .iter()
        .any(|entry| bytes.eq_ignore_ascii_case(entry.as_bytes()))
    {
        return false;
    }
    bytes
        .windows(5)
        .any(|window| window.eq_ignore_ascii_case(b"steam"))
}

/// Namensvergleich auf den rohbytes: `steam` in beliebiger schreibweise,
/// ohne String-kopie und ohne lowercase-puffer pro prozess. Prozessnamen
/// können nicht-UTF-8 sein; `as_bytes()` liest sie verlustfrei.
#[cfg(target_os = "linux")]
fn is_steam_process_name(name: &OsStr) -> bool {
    is_steam_process_name_with_exclusions(name, EXCLUDED_STEAM_PROCESS_NAMES)
}

#[tauri::command]
pub async fn is_steam_running() -> Result<bool, errcode::AppError> {
    spawn_blocking_io(is_steam_running_sync).await
}

#[cfg(test)]
#[path = "steam_process_tests.rs"]
mod tests;
