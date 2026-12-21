use super::*;
use crate::commands::test_util::TestDir;
use futures_util::stream;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::ops::Deref;
use std::sync::Arc;
use std::thread;

#[test]
fn anonymous_download_nutzt_tmpfile_ohne_unlink_naht() {
    let download = crate::commands::test_util::production_source(include_str!("download.rs"));
    assert!(
        download.contains("open_anonymous_at("),
        "download.rs muss den anonymen TMPFILE-Helfer aus fd.rs rufen"
    );
    assert!(
        !download.contains("libc::openat("),
        "download.rs darf keinen Pfad selbst öffnen"
    );
    assert!(
        !download.contains("libc::O_TMPFILE"),
        "download.rs darf das TMPFILE-Flag nicht selbst setzen"
    );
    let fd = include_str!("fd.rs");
    let body = crate::commands::test_util::funktion_body(fd, "fn open_anonymous_at(");
    assert!(
        body.contains("libc::O_TMPFILE"),
        "fd::open_anonymous_at muss O_TMPFILE nutzen"
    );
    assert!(
        body.contains("libc::openat"),
        "fd::open_anonymous_at muss über libc::openat öffnen"
    );
}

/// P15/FR-3: `download_stream_in_directory` trug einen funktionslosen
/// `async { ... }.await`-Block. Der rumpf beginnt nach der signatur direkt mit
/// dem client-aufbau; ein wieder eingeführter wrapper bricht den pin. Verglichen
/// wird der whitespace-normalisierte text (Review P2-2): Umbrüche und
/// Einrückung sind nicht teil des vertrags, die reihenfolge der anweisungen ist
/// es.
#[test]
fn download_stream_in_directory_ohne_async_wrapper() {
    let production = crate::commands::test_util::production_source(include_str!("download.rs"));
    let body =
        crate::commands::test_util::funktion_body(production, "fn download_stream_in_directory(");
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        !body.contains("async {"),
        "kein async-block im rumpf: {body}"
    );
    let rumpf = body
        .split_once('{')
        .expect("rumpf-beginn fehlt")
        .1
        .trim_start();
    assert!(
        rumpf.starts_with("let client = build_client(redirect_ok)?;"),
        "rumpf beginnt ohne wrapper mit dem client-aufbau: {rumpf}"
    );
}

#[test]
fn download_id_ist_begrenzt_und_ascii_sicher() {
    assert!(validate_download_id("GE-Proton10-1").is_ok());
    assert!(validate_download_id("").is_err());
    assert!(validate_download_id("../escape").is_err());
    assert!(validate_download_id(&"x".repeat(129)).is_err());
}

#[test]
fn registry_erlaubt_nur_einen_aktiven_download() {
    let registry = CancelRegistry::default();
    assert!(register_download(&registry, "GE-Proton10-1").is_ok());
    assert_eq!(
        register_download(&registry, "GE-Proton10-2").unwrap_err(),
        errcode::AppError::new(errcode::DOWNLOAD_ACTIVE),
    );
}

// ---- cancel-registry: unbekannte ID, bekannter eintrag, poison ----

/// vergiftet die registry echt mit einem stehengebliebenen eintrag: ein panik
/// unter gehaltenem lock hinterlässt den poison-zustand, den `catch_unwind`
/// hier einsammelt.
fn poison_registry_with_entry(registry: &CancelRegistry, download_id: &str) {
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut map = registry.0.lock().unwrap();
        map.insert(download_id.to_string(), Arc::new(CancelSignal::new()));
        panic!("registry-poison mit stehengebliebenem eintrag");
    }));
    assert!(panicked.is_err(), "der test muss die registry vergiften");
    assert!(registry.0.lock().is_err(), "registry muss vergiftet sein");
}

#[test]
fn cancel_unbekannte_id_ist_not_found() {
    let registry = CancelRegistry::default();
    assert_eq!(
        cancel_registered_download(&registry, "nie-registriert").unwrap_err(),
        errcode::AppError::new(errcode::NOT_FOUND)
    );
}

#[test]
fn cancel_bekannter_eintrag_setzt_flag_und_gibt_ok() {
    let registry = CancelRegistry::default();
    let signal = register_download(&registry, "cancel-bekannt").unwrap();
    assert!(!signal.is_cancelled());

    assert_eq!(
        cancel_registered_download(&registry, "cancel-bekannt"),
        Ok(())
    );
    assert!(
        signal.is_cancelled(),
        "ein bekannter eintrag muss abgebrochen werden"
    );
}

#[test]
fn register_nach_poison_verwirft_den_stehengebliebenen_eintrag() {
    let registry = CancelRegistry::default();
    poison_registry_with_entry(&registry, "alt");

    // der unzuverlässige inhalt darf den nächsten lauf nicht als belegung sperren
    let signal = register_download(&registry, "nach-poison")
        .expect("poison mit altem eintrag darf keinen neuen download blockieren");
    assert!(!signal.is_cancelled());

    let map = registry
        .0
        .lock()
        .expect("register_download muss den poison geheilt haben");
    assert_eq!(
        map.len(),
        1,
        "nur der neue eintrag darf nach dem poison übrig sein"
    );
    assert!(
        map.get("nach-poison")
            .is_some_and(|entry| Arc::ptr_eq(entry, &signal)),
        "der übrige eintrag muss der neue mit frischem flag sein"
    );
    assert!(
        !map.contains_key("alt"),
        "der stehengebliebene eintrag muss verworfen sein"
    );
}

#[test]
fn cancel_bei_poison_ist_unavailable_und_registry_bleibt_benutzbar() {
    let registry = CancelRegistry::default();
    poison_registry_with_entry(&registry, "alt");

    let error = cancel_registered_download(&registry, "alt").unwrap_err();
    assert!(
        error.has_code(errcode::UNAVAILABLE),
        "poison muss unavailable tragen: {error}"
    );
    assert!(registry.0.lock().is_ok(), "poison muss geheilt sein");

    // der poison darf auch nach zuerst aufgerufenem cancel den nächsten lauf
    // nicht mit einem stehengebliebenen eintrag als download-active sperren
    let signal = register_download(&registry, "nach-poison").unwrap();
    assert!(
        !signal.is_cancelled(),
        "neues flag darf nicht vorbelastet sein"
    );
    assert_eq!(cancel_registered_download(&registry, "nach-poison"), Ok(()));
    assert!(signal.is_cancelled());
}

#[test]
fn clear_entfernt_eintrag_auch_bei_poison() {
    let registry = CancelRegistry::default();
    poison_registry_with_entry(&registry, "poison-clear");

    clear_registered_download(&registry, "poison-clear");
    assert!(registry.0.lock().is_ok(), "poison muss geheilt sein");

    let map = registry
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    assert!(map.is_empty(), "eintrag muss auch bei poison entfernt sein");
}

#[test]
fn download_url_rejects_http() {
    assert!(validate_download_url(
        "http://github.com/GloriousEggroll/proton-ge-custom/releases/download/1/f.tar.gz"
    )
    .is_err());
    assert!(validate_download_url("HTTP://example.com/file").is_err());
}

#[test]
fn download_url_rejects_credentials() {
    assert!(validate_download_url("https://user:pass@github.com/GloriousEggroll/proton-ge-custom/releases/download/1/f.tar.gz").is_err());
    assert!(validate_download_url("https://objects.githubusercontent.com@evil.com/f").is_err());
}

#[test]
fn download_url_rejects_other_domains() {
    assert!(validate_download_url("https://evil.com/payload.tar.gz").is_err());
    assert!(validate_download_url("https://objects.githubusercontent.com.evil.com/f").is_err());
}

#[test]
fn download_url_allows_ge_release_path() {
    assert!(validate_download_url("https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz").is_ok());
    assert!(validate_download_url("https://github.com:443/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz").is_ok());
    assert!(validate_download_url("https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz?x=1").is_err());
}

#[test]
fn download_url_identity_rejects_query_fragment_encoding_and_extra_segments() {
    let base = "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.tar.gz";
    for suffix in ["?x=1", "#fragment", "/extra"] {
        assert!(
            validate_download_url(&format!("{base}{suffix}")).is_err(),
            "suffix {suffix:?} muss scheitern"
        );
    }
    assert!(validate_download_url("https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton%39-27/GE-Proton9-27.tar.gz").is_err());
}

#[test]
fn download_url_rejects_non_default_port() {
    assert!(validate_download_url(
        "https://github.com:8443/GloriousEggroll/proton-ge-custom/releases/download/1/f.tar.gz"
    )
    .is_err());
}

#[test]
fn download_url_pins_ge_repo_path() {
    // cache-poisoning-kette: jede github.com-url wäre sonst ein download-ziel
    assert!(validate_download_url(
        "https://github.com/attacker/evil/releases/download/1/payload.tar.gz"
    )
    .is_err());
    assert!(validate_download_url(
        "https://github.com/GloriousEggroll/other/releases/download/1/f.tar.gz"
    )
    .is_err());
    assert!(validate_download_url(
        "https://github.com/GloriousEggroll/proton-ge-custom/archive/refs/tags/v1.tar.gz"
    )
    .is_err());
}

#[test]
fn download_url_rejects_cdn_hosts_as_initial_url() {
    // CDN-hosts sind nur redirect-ziele, nie initiale URLs
    assert!(validate_download_url(
        "https://objects.githubusercontent.com/github-production-release-asset-2e/f.tar.gz"
    )
    .is_err());
    assert!(validate_download_url("https://release-assets.githubusercontent.com/github-production-release-asset-2e/f.tar.gz?jwt=abc").is_err());
}

#[test]
fn redirect_url_allows_cdn_hosts() {
    assert!(validate_redirect_url(
        "https://objects.githubusercontent.com/github-production-release-asset-2e/f.tar.gz"
    )
    .is_ok());
    assert!(validate_redirect_url(
        "https://objects.githubusercontent.com:443/github-production-release-asset-2e/f.tar.gz"
    )
    .is_ok());
    assert!(
        validate_redirect_url("https://release-assets.githubusercontent.com/x?jwt=abc@def").is_ok()
    );
}

#[test]
fn redirect_url_rejects_http_credentials_and_non_default_port() {
    assert!(validate_redirect_url("http://objects.githubusercontent.com/f").is_err());
    assert!(validate_redirect_url("https://user:pass@objects.githubusercontent.com/f").is_err());
    assert!(validate_redirect_url("https://objects.githubusercontent.com:8443/f").is_err());
}

#[test]
fn redirect_url_rejects_github_and_others() {
    // github.com als redirect-ziel wäre ein umweg um das pfad-pinning
    assert!(validate_redirect_url(
        "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/1/f.tar.gz"
    )
    .is_err());
    assert!(validate_redirect_url("https://evil.com/f").is_err());
}

#[test]
fn download_url_rejects_no_host() {
    assert!(validate_download_url("https:///path").is_err());
}

// ---- download-stream redirect-policy tests ----

/// HTTP-stub: kündigt `announce` bytes an, sendet nur `send`.
/// send < announce simuliert einen netzabbruch (vorzeitiger EOF).
fn serve_once(announce: usize, send: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf); // request ignorieren
            let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {announce}\r\n\r\n");
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&vec![0xABu8; send]);
            // bei send < announce: stream wird hier gedroppt → client sieht EOF zu früh
        }
    });
    format!("http://{addr}/")
}

/// HTTP-stub mit `Transfer-Encoding: chunked` ohne `Content-Length`, damit
/// `resp.content_length()` `None` bleibt und der streaming-loop selbst zählt.
fn serve_chunked(chunk_sizes: &[usize]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let chunk_sizes = chunk_sizes.to_vec();
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_nodelay(true);
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf); // request ignorieren
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
            let _ = stream.flush();
            let mut sent_any = false;
            for &len in &chunk_sizes {
                if len == 0 {
                    continue;
                }
                if sent_any {
                    // pause trennt die chunks auf dem wire, damit on_progress
                    // für den ersten chunk auslöst bevor der nächste das limit sprengt
                    thread::sleep(std::time::Duration::from_millis(15));
                }
                let mut frame = format!("{len:x}\r\n").into_bytes();
                frame.extend_from_slice(&vec![0xABu8; len]);
                frame.extend_from_slice(b"\r\n");
                let _ = stream.write_all(&frame);
                let _ = stream.flush();
                sent_any = true;
            }
            let _ = stream.write_all(b"0\r\n\r\n");
            let _ = stream.flush();
        }
    });
    format!("http://{addr}/")
}

/// HTTP-stub: kündigt `announce` bytes an, sendet nie einen body und hält
/// die verbindung offen → der client hängt im body-read.
fn serve_stalled(announce: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf); // request ignorieren
            let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {announce}\r\n\r\n");
            let _ = stream.write_all(header.as_bytes());
            // stream bleibt offen, body kommt nie
            thread::sleep(std::time::Duration::from_secs(30));
        }
    });
    format!("http://{addr}/")
}

struct TmpFile {
    _dir: TestDir,
    path: std::path::PathBuf,
}

impl TmpFile {
    fn new(tag: &str) -> Self {
        let dir = TestDir::new("dltest", tag);
        let path = dir.join("file.bin");
        Self { _dir: dir, path }
    }
}

impl Deref for TmpFile {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.path
    }
}

impl AsRef<std::path::Path> for TmpFile {
    fn as_ref(&self) -> &std::path::Path {
        &self.path
    }
}

fn tmp(tag: &str) -> TmpFile {
    TmpFile::new(tag)
}

/// HTTP-stub mit redirects: baut eine kette von antworten auf.
/// jeder eintrag = (status_code, location, body). der stub akzeptiert
/// nacheinander verbindungen und serviert die antworten in der vorgegebenen
/// reihenfolge. die URL wird erst beim bind ermittelt und per closure
/// an die response-kette übergeben (chicken-egg-problem).
fn serve_redirect_chain(
    f: impl FnOnce(String) -> Vec<(u16, Option<String>, Option<Vec<u8>>)>,
) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}/");
    let chain = f(base.clone());
    std::thread::spawn(move || {
        for (status, location, body) in chain {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let reason = if status == 302 { "Found" } else { "OK" };
                let mut header = format!("HTTP/1.1 {status} {reason}\r\n");
                if let Some(ref loc) = location {
                    header.push_str(&format!("Location: {}\r\n", loc));
                }
                if status == 302 {
                    header.push_str("Connection: close\r\n");
                }
                if let Some(ref b) = body {
                    header.push_str(&format!("Content-Length: {}\r\n", b.len()));
                } else {
                    header.push_str("Content-Length: 0\r\n");
                }
                header.push_str("\r\n");
                let _ = stream.write_all(header.as_bytes());
                if let Some(ref b) = body {
                    let _ = stream.write_all(b);
                }
            }
        }
    });
    base
}

#[tokio::test]
async fn erfolg_berechnet_hash_und_behaelt_datei() {
    let dest = tmp("ok");
    let url = serve_once(32, 32);
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(res.is_ok(), "sollte erfolgreich sein: {res:?}");
    let artifact = res.unwrap();
    assert_eq!(artifact.hash.len(), 128); // sha512 hex = 128 zeichen
    assert!(artifact.file.metadata().unwrap().is_file());
    assert!(!dest.exists(), "erfolgsfall: downloadpfad muss anonym sein");
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
    drop(artifact);
}

#[tokio::test]
async fn netzabbruch_raeumt_partielle_datei_auf() {
    let dest = tmp("net");
    let url = serve_once(1_000_000, 4096); // 1MB angekündigt, nur 4KB gesendet
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(res.is_err(), "vorzeitiger EOF muss fehler sein");
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[tokio::test]
async fn cancel_stoppt_und_raeumt_auf() {
    let dest = tmp("cancel");
    let url = serve_once(32, 32);
    let cancel = CancelSignal::new();
    cancel.cancel(); // sofort gesetzt → bricht beim ersten chunk ab
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert_eq!(res.unwrap_err(), errcode::AppError::new(errcode::CANCELLED));
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn guessed_symlink_bleibt_unberuehrt() {
    use std::os::unix::fs::symlink;

    let root = TestDir::new("dltest", "symlink");
    let dest = root.join("download.tar.gz");
    let outside = root.join("outside.bin");
    std::fs::write(&outside, b"unchanged").unwrap();
    symlink(&outside, &dest).unwrap();

    let url = serve_once(32, 32);
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(
        res.is_ok(),
        "der guessed-name darf den anonymen download nicht blockieren"
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"unchanged");
    assert!(std::fs::symlink_metadata(&dest)
        .unwrap()
        .file_type()
        .is_symlink());
    drop(res);
}

#[tokio::test]
async fn falsche_directory_identity_scheitert_vor_tmpfile_und_pfad_bleibt_unsichtbar() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let root = TestDir::new("dltest", "wrong-identity");
    let visible = root.join("downloads");
    let destination = visible.join("download.tar.gz");
    std::fs::create_dir_all(&visible).unwrap();
    std::fs::write(visible.join("marker"), b"untouched").unwrap();
    let directory = std::fs::File::open(&visible).unwrap();
    let identity = super::file_identity(&directory).unwrap();
    let opened = Arc::new(AtomicBool::new(false));
    let opened_for_hook = Arc::clone(&opened);
    let _probe = set_download_open_probe(move || {
        opened_for_hook.store(true, Ordering::Release);
    });

    let url = serve_once(32, 32);
    let cancel = CancelSignal::new();
    let result = super::download_stream_in_directory(
        &url,
        |_| true,
        &cancel,
        |_, _| {},
        DownloadStorage {
            max_bytes: MAX_DOWNLOAD_BYTES,
            directory: DownloadDirectoryBinding {
                file: &directory,
                identity: (identity.0 ^ 1, identity.1),
            },
        },
    )
    .await;

    assert!(
        result
            .as_ref()
            .unwrap_err()
            .detail
            .contains("bound download directory identity changed"),
        "falsche binding-identität muss vor O_TMPFILE scheitern: {result:?}"
    );
    assert!(!opened.load(Ordering::Acquire));
    assert!(
        !destination.exists(),
        "sichtbarer zielpfad darf nicht entstehen"
    );
    assert_eq!(std::fs::read(visible.join("marker")).unwrap(), b"untouched");
}

#[tokio::test]
async fn gebundener_directory_fd_bleibt_bei_sichtbarem_symlink_swap_autoritaet() {
    use std::io::{Read, Seek, SeekFrom};
    use std::os::unix::fs::symlink;

    let root = TestDir::new("dltest", "bound-directory-swap");
    let visible = root.join("downloads");
    let moved = root.join("moved");
    let foreign = root.join("foreign");
    let destination = visible.join("download.tar.gz");
    std::fs::create_dir_all(&visible).unwrap();
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("foreign-marker"), b"untouched").unwrap();
    let directory = std::fs::File::open(&visible).unwrap();
    let identity = super::file_identity(&directory).unwrap();

    let (swap_visible, swap_moved, swap_foreign) =
        (visible.clone(), moved.clone(), foreign.clone());
    let _probe = set_download_open_probe(move || {
        std::fs::rename(&swap_visible, &swap_moved).unwrap();
        symlink(&swap_foreign, &swap_visible).unwrap();
    });
    let url = serve_once(32, 32);
    let cancel = CancelSignal::new();
    let mut artifact = super::download_stream_in_directory(
        &url,
        |_| true,
        &cancel,
        |_, _| {},
        DownloadStorage {
            max_bytes: MAX_DOWNLOAD_BYTES,
            directory: DownloadDirectoryBinding {
                file: &directory,
                identity,
            },
        },
    )
    .await
    .expect("gebundener directory-fd muss trotz sichtbarem swap funktionieren");

    artifact.file.seek(SeekFrom::Start(0)).unwrap();
    let mut bytes = Vec::new();
    artifact.file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, vec![0xAB; 32]);
    assert!(
        !destination.exists(),
        "sichtbarer fremdpfad darf kein ziel erhalten"
    );
    assert_eq!(
        std::fs::read(foreign.join("foreign-marker")).unwrap(),
        b"untouched"
    );
    assert!(std::fs::symlink_metadata(&visible)
        .unwrap()
        .file_type()
        .is_symlink());
    drop(artifact);
}

#[tokio::test]
async fn derselbe_download_handle_bleibt_nach_pfad_swap_verfügbar() {
    let root = TestDir::new("dltest", "handle");
    let dest = root.join("download.tar.gz");
    let url = serve_once(32, 32);
    let cancel = CancelSignal::new();
    let mut artifact = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await
    .unwrap();
    assert!(!dest.exists(), "anonymer handle darf keinen pfad behalten");
    std::fs::write(&dest, b"attacker bytes").unwrap();
    use std::io::{Read, Seek, SeekFrom};
    artifact.file.seek(SeekFrom::Start(0)).unwrap();
    let mut bytes = Vec::new();
    artifact.file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, vec![0xAB; 32]);
    assert_eq!(artifact.hash.len(), 128);
    drop(artifact.file);
    assert_eq!(std::fs::read(&dest).unwrap(), b"attacker bytes");
}

#[tokio::test]
async fn cancel_weckt_blockierten_sha_future_aktiv_auf() {
    let cancel = Arc::new(CancelSignal::new());
    let future = select_with_cancel(
        async { std::future::pending::<Result<(), Sha512FetchError>>().await },
        Arc::clone(&cancel),
    );
    cancel.cancel();
    let result = tokio::time::timeout(std::time::Duration::from_millis(100), future)
        .await
        .expect("cancel muss die blockierte sha-naht aufwecken")
        .unwrap_err();
    assert_eq!(result, Sha512FetchError::Cancelled);
}

// ---- cancel-registry: freigabe nach clear ----

#[test]
fn cancel_registry_clear_gibt_neue_registrierung_ohne_stale_flag_frei() {
    let registry = CancelRegistry::default();

    // erster lauf: registrieren und wie der install-wrapper wieder abräumen
    let first = register_download(&registry, "x").unwrap();
    first.cancel();
    clear_registered_download(&registry, "x");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "clear muss den eintrag des ersten laufs entfernen"
    );

    // zweiter lauf: frisches flag, kein stale cancel vom ersten lauf
    let second = register_download(&registry, "x").unwrap();
    assert!(
        !second.is_cancelled(),
        "neues flag darf nicht vorbelastet sein"
    );
    assert_eq!(cancel_registered_download(&registry, "x"), Ok(()));
    assert!(
        second.is_cancelled(),
        "cancel muss das flag des zweiten laufs treffen"
    );
    clear_registered_download(&registry, "x");
    assert!(
        registry.0.lock().unwrap().is_empty(),
        "registry muss nach dem zweiten lauf leer sein"
    );
}

#[tokio::test]
async fn cancel_weckt_blockierten_body_read_aktiv_auf() {
    // server kündigt 64 KiB an, sendet aber nie einen body: ohne aktiven
    // cancel würde der read bis zum 120-s-stall-timeout hängen.
    let dest = tmp("stall-cancel");
    let dest_str = dest.to_string_lossy().into_owned();
    let url = serve_stalled(64 * 1024);
    let cancel = Arc::new(CancelSignal::new());
    let cancel_flag = Arc::clone(&cancel);
    let task = tokio::spawn(async move {
        download_stream(
            &url,
            &dest_str,
            |_| true,
            &cancel_flag,
            |_, _| {},
            MAX_DOWNLOAD_BYTES,
        )
        .await
    });
    // warten, bis der client im body-read hängt, dann cancel setzen
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    cancel.cancel();
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), task)
        .await
        .expect("cancel muss den blockierten body-read aktiv aufwecken")
        .unwrap();
    assert_eq!(
        result.unwrap_err(),
        errcode::AppError::new(errcode::CANCELLED)
    );
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[tokio::test]
async fn download_stream_bricht_haengenden_header_send_bei_cancel_ab() {
    // S-06: server akzeptiert TCP-verbindung, sendet aber keine HTTP-header.
    // Ohne tokio::select! um send() wuerde cancel_download ignoriert.
    let dest = tmp("header-stall-cancel");
    let dest_str = dest.to_string_lossy().into_owned();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 512];
        let _ = stream.read(&mut buf);
        let _ = accepted_tx.send(());
        let _ = done_rx.recv();
    });
    let url = format!("http://127.0.0.1:{port}/asset.tar.gz");
    let cancel = Arc::new(CancelSignal::new());
    let cancel_flag = Arc::clone(&cancel);
    let task = tokio::spawn(async move {
        download_stream(
            &url,
            &dest_str,
            |_| true,
            &cancel_flag,
            |_, _| {},
            MAX_DOWNLOAD_BYTES,
        )
        .await
    });
    accepted_rx.await.unwrap();
    cancel.cancel();
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), task).await;
    let _ = done_tx.send(());
    let _ = server.join();

    let result = result
        .expect("cancel muss auch ein haengendes send() vor den headern aufwecken")
        .unwrap();
    assert_eq!(
        result.unwrap_err(),
        errcode::AppError::new(errcode::CANCELLED)
    );
}

#[tokio::test]
async fn cancel_nach_abschluss_startet_zweiten_download_normal() {
    let dest1 = tmp("stale-1");
    let url1 = serve_once(32, 32);
    let cancel = CancelSignal::new();

    let res = download_stream(
        &url1,
        dest1.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(res.is_ok(), "erster download muss ok sein: {res:?}");

    // simulate late cancel (nach abschluss), cancel-flag bleibt false
    // (die registry hätte den eintrag bereits entfernt)

    // zweiter download mit anderer url startet normal
    let dest2 = tmp("stale-2");
    let url2 = serve_once(32, 32);
    let res2 = download_stream(
        &url2,
        dest2.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(
        res2.is_ok(),
        "zweiter download muss normal starten: {res2:?}"
    );
}

// ---- download size-cap und stall-timeout ----

#[tokio::test]
async fn content_length_ueber_limit_wird_abgelehnt() {
    let dest = tmp("sizecap-cl");
    // stub kündigt 9999 bytes an → über dem test-limit von 100
    let url = serve_once(9999, 0);
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        100, // kleines test-limit
    )
    .await;
    assert!(
        res.is_err(),
        "content-length über limit muss Err liefern: {res:?}"
    );
    assert!(
        res.as_ref().unwrap_err().has_code(errcode::SIZE_LIMIT),
        "fehler soll content-length nennen: {res:?}"
    );
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[tokio::test]
async fn bytes_ueber_limit_raeumt_partielle_datei_auf() {
    let dest = tmp("sizecap-bytes");
    // ohne Content-Length prüft allein der byte-counter im streaming-loop (limit = 8);
    // der erste 6-byte-chunk muss on_progress((6, None)) auslösen, erst der zweite sprengt das limit.
    let url = serve_chunked(&[6, 6]);
    let cancel = CancelSignal::new();
    let mut progress = Vec::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |downloaded, content_length| progress.push((downloaded, content_length)),
        8, // kleines test-limit
    )
    .await;
    assert!(res.is_err(), "bytes über limit muss Err liefern: {res:?}");
    assert!(
        res.as_ref().unwrap_err().has_code(errcode::SIZE_LIMIT),
        "fehler soll size-limit nennen: {res:?}"
    );
    assert_eq!(
        progress,
        vec![(6, None)],
        "erster chunk muss im streaming-loop ohne content-length gelaufen sein"
    );
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[tokio::test]
async fn bytes_an_exaktem_limit_erlaubt_download() {
    use std::io::{Seek, SeekFrom};

    let dest = tmp("sizecap-exact");
    // 4 + 4 == 8 pinnt `>` statt `>=` im streaming-loop (download.rs:356)
    let url = serve_chunked(&[4, 4]);
    let cancel = CancelSignal::new();
    let mut progress = Vec::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |downloaded, content_length| progress.push((downloaded, content_length)),
        8,
    )
    .await;
    assert!(
        res.is_ok(),
        "exakt max_bytes muss erfolgreich sein: {res:?}"
    );
    let mut artifact = res.unwrap();
    assert_eq!(progress, vec![(4, None), (8, None)]);
    assert_eq!(artifact.file.metadata().unwrap().len(), 8);
    artifact.file.seek(SeekFrom::Start(0)).unwrap();
    let mut bytes = Vec::new();
    artifact.file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, vec![0xABu8; 8]);
    let expected_hash = crate::commands::fd::hex_lower(&Sha512::digest([0xABu8; 8]));
    assert_eq!(artifact.hash, expected_hash);
    assert!(!dest.exists(), "erfolgsfall: downloadpfad muss anonym sein");
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
    drop(artifact);
}

#[tokio::test]
async fn redirect_erlaubt_folgt_302_und_liefert_inhalt() {
    let dest = tmp("redirect-ok");
    let body = vec![0xAB; 32];
    let url = serve_redirect_chain(|base| {
        vec![
            (302, Some(base.clone()), None),
            (200, None, Some(body.clone())),
        ]
    });
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |u| u.starts_with("http://127.0.0.1:"),
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(
        res.is_ok(),
        "redirect zu eigenem stub muss durchlaufen: {res:?}"
    );
    assert_eq!(res.unwrap().hash.len(), 128);
    assert!(!dest.exists(), "redirect-erfolg muss anonym bleiben");
}

#[tokio::test]
async fn redirect_auf_evil_host_wird_abgelehnt_und_raeumt_auf() {
    let dest = tmp("redirect-evil");
    let url =
        serve_redirect_chain(|_| vec![(302, Some("https://evil.example/x".to_string()), None)]);
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |u| u.starts_with("http://127.0.0.1:"),
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(
        res.is_err(),
        "redirect zu evil-host muss abgelehnt werden: {res:?}"
    );
    assert!(res.as_ref().unwrap_err().detail.contains("redirect"));
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[tokio::test]
async fn redirect_schleife_bricht_nach_max_hops_ab() {
    let dest = tmp("redirect-loop");
    let url = serve_redirect_chain(|base| {
        vec![
            (302, Some(base.clone()), None),
            (302, Some(base.clone()), None),
            (302, Some(base.clone()), None),
            (302, Some(base.clone()), None),
            (302, Some(base.clone()), None),
            (302, Some(base), None),
        ]
    });
    let cancel = CancelSignal::new();
    let res = download_stream(
        &url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await;
    assert!(
        res.is_err(),
        "redirect-schleife muss abgebrochen werden: {res:?}"
    );
    assert!(
        res.as_ref().unwrap_err().detail.contains("redirect"),
        "fehler soll redirect-bezogen sein: {res:?}"
    );
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}

#[tokio::test]
async fn fetch_sha512_rejects_unpinned_github_path() {
    let err = fetch_sha512_text(
        "https://github.com/someone/else/releases/download/x.sha512sum",
        Arc::new(CancelSignal::new()),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("invalid-url"), "err was: {err}");
}

#[tokio::test]
async fn fetch_sha512_rejects_non_https() {
    let err = fetch_sha512_text(
        "http://github.com/GloriousEggroll/proton-ge-custom/releases/download/x.sha512sum",
        Arc::new(CancelSignal::new()),
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("unallowed-scheme"),
        "err was: {err}"
    );
}

#[tokio::test]
async fn sha512_stream_accepts_body_at_limit_without_content_length() {
    let stream = stream::iter([
        Ok::<Vec<u8>, &'static str>(vec![0xAB; MAX_HASH_BYTES / 2]),
        Ok(vec![0xCD; MAX_HASH_BYTES / 2]),
    ]);
    let body = collect_limited_body(stream, MAX_HASH_BYTES).await.unwrap();
    assert_eq!(body.len(), MAX_HASH_BYTES);
    assert_eq!(body[0], 0xAB);
    assert_eq!(body[MAX_HASH_BYTES - 1], 0xCD);
}

#[tokio::test]
async fn sha512_stream_rejects_chunked_body_over_limit() {
    let stream = stream::iter([
        Ok::<Vec<u8>, &'static str>(vec![0xAB; MAX_HASH_BYTES]),
        Ok(vec![0xCD]),
    ]);
    let err = collect_limited_body(stream, MAX_HASH_BYTES)
        .await
        .unwrap_err();
    assert_eq!(err, errcode::AppError::new(errcode::SIZE_LIMIT));
}

#[tokio::test]
async fn sha512_stream_propagates_stream_errors() {
    let stream = stream::iter([
        Ok::<Vec<u8>, &'static str>(b"partial".to_vec()),
        Err("controlled stream failure"),
    ]);
    let err = collect_limited_body(stream, MAX_HASH_BYTES)
        .await
        .unwrap_err();
    // der fehler traegt seinen code (unavailable: …), das detail bleibt der
    // rohfehler der quelle.
    assert!(err.has_code(errcode::UNAVAILABLE), "{err}");
    assert!(err.detail.contains("controlled stream failure"), "{err}");
}

#[test]
fn download_fehler_tragen_ihren_code() {
    // regressionsschutz zur kodierungsrunde: rohtexte wie `e.to_string()`
    // erschienen in der oberflaeche als "unbekannt".
    let production = crate::commands::test_util::production_source(include_str!("download.rs"));
    assert!(
        !production.contains("e.to_string()"),
        "download-fehler tragen ihren code, kein rohtext"
    );
}

#[tokio::test]
async fn s13_redirect_fehler_verraet_keine_signed_url() {
    let dest = tmp("redirect-redacted");
    let query_marker = "marker=redacted-url-param";
    let base_url = serve_redirect_chain(move |_| {
        vec![(
            302,
            Some(format!("https://evil.example/payload?{query_marker}")),
            None,
        )]
    });
    let request_url = format!("{base_url}?{query_marker}");
    let cancel = CancelSignal::new();
    let err = download_stream(
        &request_url,
        dest.to_str().unwrap(),
        |u| u.starts_with("http://127.0.0.1:"),
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await
    .unwrap_err();

    assert!(err.has_code(errcode::UNAVAILABLE), "{err}");
    assert!(err.detail.contains("redirect"), "{err}");
    assert!(!err.detail.contains(query_marker), "{err}");
    assert!(!err.detail.contains("evil.example"), "{err}");
}

#[tokio::test]
async fn s13_body_stream_fehler_verraet_keine_signed_url() {
    let dest = tmp("body-redacted");
    let query_marker = "marker=redacted-body-param";
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\nConnection: close\r\n\r\nabcd",
            );
            let _ = stream.flush();
        }
    });
    let request_url = format!("http://{addr}/payload.tar.gz?{query_marker}");
    let cancel = CancelSignal::new();
    let err = download_stream(
        &request_url,
        dest.to_str().unwrap(),
        |_| true,
        &cancel,
        |_, _| {},
        MAX_DOWNLOAD_BYTES,
    )
    .await
    .unwrap_err();

    assert!(err.has_code(errcode::UNAVAILABLE), "{err}");
    assert!(!err.detail.contains(query_marker), "{err}");
    assert!(!err.detail.contains(&addr.to_string()), "{err}");
    assert_eq!(
        std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
        0,
        "download-verzeichnis muss leer bleiben"
    );
}
