// Kanonische Fehlercodes der Rust-Commands (Spec Welle B, Abschnitt 1.3).
//
// Der Code ist der Vertrag zur Oberflaeche, das Detail ist fuer Diagnose und
// Log. Format: "code" oder "code: detail". Die Fehlerklasse leitet die
// TypeScript-Seite aus dem Code ab; rohe englische Saetze sind kein Vertrag
// mehr.

pub(crate) const INVALID_APPID: &str = "invalid-appid";
/// Ein Eingabewert ist syntaktisch unzulaessig (z. B. unerlaubte Zeichen im
/// gepatchten Wert). Klasse `blocked` wie die uebrigen abgelehnten Eingaben
/// (unallowed-scheme, symlink-rejected), nicht `unknown` wie die invalid-*-
/// Codes: der Wert ist geprueft und bewusst abgelehnt, nicht unklar.
pub(crate) const INVALID_VALUE: &str = "invalid-value";
pub(crate) const INVALID_URL: &str = "invalid-url";
pub(crate) const UNALLOWED_SCHEME: &str = "unallowed-scheme";
pub(crate) const CREDENTIALS_DISALLOWED: &str = "credentials-disallowed";
pub(crate) const HOST_DISALLOWED: &str = "host-disallowed";
pub(crate) const HANDLER_UNAVAILABLE: &str = "handler-unavailable";

pub(crate) const STEAM_RUNNING: &str = "steam-running";
/// Der Steam-Status ist nicht belegbar (z. B. `/proc` nicht lesbar): Schreiben
/// und Löschen bleiben gesperrt, nur der Papierkorb ist ausgenommen.
pub(crate) const STEAM_CHECK_UNAVAILABLE: &str = "steam-check-unavailable";
pub(crate) const STEAM_NOT_FOUND: &str = "steam-not-found";
pub(crate) const STEAM_ROOT_SYMLINK_UNSUPPORTED: &str = "steam-root-symlink-unsupported";
pub(crate) const STEAMAPPS_SYMLINK_UNSUPPORTED: &str = "steamapps-symlink-unsupported";
pub(crate) const INVALID_ACCOUNT_ID: &str = "invalid-account-id";
pub(crate) const BLOCKED_LOCATION: &str = "blocked-location";
pub(crate) const NOT_A_STEAM_CONFIG: &str = "not-a-steam-config";
pub(crate) const UNKNOWN_TOOL: &str = "unknown-tool";
pub(crate) const TOOL_EXISTS: &str = "tool-already-exists";
pub(crate) const SIZE_LIMIT: &str = "size-limit-exceeded";
pub(crate) const TOO_LARGE_FOR_TRASH: &str = "too-large-for-trash";

pub(crate) const NOT_FOUND: &str = "not-found";
pub(crate) const TOKEN_EXPIRED: &str = "token-expired";
/// Ein Lösch-Token ist unbekannt oder wurde aus der Registry verdrängt. Klasse
/// `blocked` wie `token-expired`: die Bestätigung ist nicht mehr gültig, das
/// Ziel ist es weiterhin. `invalid-id` bleibt den syntaktisch falschen IDs.
pub(crate) const TOKEN_UNKNOWN: &str = "token-unknown";
pub(crate) const TARGET_CHANGED: &str = "target-changed";
pub(crate) const TARGET_EXISTS: &str = "target-already-exists";
pub(crate) const UNSUPPORTED_TARGET: &str = "unsupported-target";
pub(crate) const NOT_A_DIRECTORY: &str = "not-a-directory";
pub(crate) const SYMLINK_REJECTED: &str = "symlink-rejected";
pub(crate) const INVALID_ID: &str = "invalid-id";
/// Live-Ablehnungen der Löschinspektion: das Ziel ist kein verwaister Eintrag.
pub(crate) const NOT_AN_ORPHAN: &str = "not-an-orphan";
/// Die Ziel-Library steht nicht (mehr) in `libraryfolders.vdf`.
pub(crate) const LIBRARY_NOT_LISTED: &str = "library-not-listed";
/// Nur verwaltete GE-Proton-Tools dürfen gelöscht werden.
pub(crate) const NOT_A_MANAGED_TOOL: &str = "not-a-managed-tool";
/// Nach der Mutation ist der Abschluss offen (z. B. Parent-fsync-Fehler): die
/// Änderung kann angewendet sein, darf aber nicht als "nichts passiert"
/// dargestellt werden.
pub(crate) const WRITE_UNCERTAIN: &str = "write-may-have-applied";
pub(crate) const CROSS_DEVICE: &str = "cross-device";
pub(crate) const NO_SPACE: &str = "no-space";
pub(crate) const PERMISSION_DENIED: &str = "permission-denied";
pub(crate) const READ_ONLY_FS: &str = "read-only-fs";
pub(crate) const RENAME_UNSUPPORTED: &str = "rename-unsupported";

pub(crate) const CANCELLED: &str = "cancelled";
pub(crate) const CHECKSUM_FAILED: &str = "checksum-failed";
pub(crate) const UNVERIFIED_REJECTED: &str = "unverified-rejected";
pub(crate) const DOWNLOAD_ACTIVE: &str = "download-active";
pub(crate) const UNSUPPORTED_ARCH: &str = "unsupported-arch";

pub(crate) const BLOCKED: &str = "blocked";
pub(crate) const UNAVAILABLE: &str = "unavailable";
pub(crate) const UNREADABLE: &str = "unreadable";
pub(crate) const INCOMPLETE: &str = "incomplete";
/// Kein erkannter Code. Bleibt als kanonische Konstante im Vertrag mit
/// `tests/security/mirrored-constants.test.ts` erhalten.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const UNKNOWN: &str = "unknown";

/// Strukturierter Command-Fehler. Der Code ist der Vertrag zur Oberflaeche,
/// das Detail ist fuer Diagnose und Log. `Serialize` liefert `{ code, detail }`
/// als JSON-Objekt an die Webview (Tauri v2: `InvokeError` traegt einen
/// `serde_json::Value`); `Display` erzeugt weiterhin `"code: detail"`, damit
/// Logzeilen und Tests byte-identisch bleiben.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AppError {
    pub code: &'static str,
    pub detail: String,
}

impl AppError {
    pub fn new(code: &'static str) -> Self {
        Self {
            code,
            detail: String::new(),
        }
    }

    pub fn with_detail(code: &'static str, detail: impl std::fmt::Display) -> Self {
        Self {
            code,
            detail: detail.to_string(),
        }
    }

    /// `"<label>: <io-fehler>"` mit der io-Regel (`not-found`/`unreadable`) als
    /// Code: der wiederholte Bau fuer fehlgeschlagene Metadaten- und Oeffnungs-
    /// aufrufe auf einem bereits autorisierten Pfad.
    pub fn label_error(label: &str, error: &std::io::Error) -> Self {
        Self::with_detail(code_for_io(error), format!("{label}: {error}"))
    }

    /// `"cannot read <label>: <fehler>"` als `unreadable`: Lese- und
    /// Dekodierfehler einer bereits geoeffneten Datei.
    pub fn read_error(label: &str, error: impl std::fmt::Display) -> Self {
        Self::with_detail(UNREADABLE, format!("cannot read {label}: {error}"))
    }

    /// Bildet `self` genau dann auf `SIZE_LIMIT` mit neuem Detail ab, wenn es
    /// den Code traegt; sonst unveraendert.
    pub fn remap_size_limit(self, detail: impl std::fmt::Display) -> Self {
        if self.code == SIZE_LIMIT {
            Self::with_detail(SIZE_LIMIT, detail)
        } else {
            self
        }
    }

    /// Setzt einen Kontext vor das Detail, ohne den Code im Leitfeld zu
    /// verdraengen.
    pub fn with_context(self, context: impl std::fmt::Display) -> Self {
        if self.detail.is_empty() {
            Self::with_detail(self.code, context)
        } else {
            Self::with_detail(self.code, format!("{context}: {}", self.detail))
        }
    }

    /// Traegt dieser Fehler exakt den angegebenen Code?
    pub fn has_code(&self, code: &str) -> bool {
        self.code == code
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.detail.is_empty() {
            formatter.write_str(self.code)
        } else {
            write!(formatter, "{}: {}", self.code, self.detail)
        }
    }
}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        Self::with_detail(code_for_io(&error), error)
    }
}

/// io-regel fuer belegte abwesenheit: `NotFound` ist `NOT_FOUND` (INV-2: nur das
/// darf still uebersprungen werden), jeder andere io-fehler `UNREADABLE`.
pub(crate) fn code_for_io(error: &std::io::Error) -> &'static str {
    if error.kind() == std::io::ErrorKind::NotFound {
        NOT_FOUND
    } else {
        UNREADABLE
    }
}

/// Schreibpfad-Variante zu `code_for_io`: unterscheidet Dateisystem-/Rechte-
/// Fehler (`EXDEV`, `ENOSPC`/`EDQUOT`, `EACCES`/`EPERM`, `EROFS`), ohne die
/// Leseregeln von `code_for_io` zu verändern. `ENOENT` braucht keinen eigenen
/// Arm: `std` bildet es auf `ErrorKind::NotFound` ab, das der letzte Guard
/// abfängt.
pub(crate) fn code_for_write_io(error: &std::io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(libc::EXDEV) => CROSS_DEVICE,
        Some(libc::ENOSPC | libc::EDQUOT) => NO_SPACE,
        Some(libc::EACCES | libc::EPERM) => PERMISSION_DENIED,
        Some(libc::EROFS) => READ_ONLY_FS,
        _ if error.kind() == std::io::ErrorKind::NotFound => NOT_FOUND,
        _ => UNREADABLE,
    }
}

/// Rename-Variante für `renameat2(RENAME_NOREPLACE)`: fehlende Kernel-/FS-
/// Unterstützung (`EINVAL`/`ENOSYS`) wird von generischen Schreibfehlern getrennt.
pub(crate) fn code_for_rename_io(error: &std::io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(libc::EINVAL | libc::ENOSYS) => RENAME_UNSUPPORTED,
        _ => code_for_write_io(error),
    }
}

/// Alle Codes dieser Datei. Die Liste ist die Vollstaendigkeitsklammer fuer
/// die Frage "ist das ein bekannter Code?": driftet eine Konstante gegen sie,
/// faellt das im Test `all_codes_spiegelt_jede_code_konstante_der_datei` auf.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const ALL_CODES: [&str; 47] = [
    INVALID_APPID,
    INVALID_VALUE,
    INVALID_URL,
    UNALLOWED_SCHEME,
    CREDENTIALS_DISALLOWED,
    HOST_DISALLOWED,
    HANDLER_UNAVAILABLE,
    STEAM_RUNNING,
    STEAM_CHECK_UNAVAILABLE,
    STEAM_NOT_FOUND,
    STEAM_ROOT_SYMLINK_UNSUPPORTED,
    STEAMAPPS_SYMLINK_UNSUPPORTED,
    INVALID_ACCOUNT_ID,
    BLOCKED_LOCATION,
    NOT_A_STEAM_CONFIG,
    UNKNOWN_TOOL,
    TOOL_EXISTS,
    SIZE_LIMIT,
    TOO_LARGE_FOR_TRASH,
    NOT_FOUND,
    TOKEN_EXPIRED,
    TOKEN_UNKNOWN,
    TARGET_CHANGED,
    TARGET_EXISTS,
    UNSUPPORTED_TARGET,
    NOT_A_DIRECTORY,
    SYMLINK_REJECTED,
    INVALID_ID,
    NOT_AN_ORPHAN,
    LIBRARY_NOT_LISTED,
    NOT_A_MANAGED_TOOL,
    WRITE_UNCERTAIN,
    CROSS_DEVICE,
    NO_SPACE,
    PERMISSION_DENIED,
    READ_ONLY_FS,
    RENAME_UNSUPPORTED,
    CANCELLED,
    CHECKSUM_FAILED,
    UNVERIFIED_REJECTED,
    DOWNLOAD_ACTIVE,
    UNSUPPORTED_ARCH,
    BLOCKED,
    UNAVAILABLE,
    UNREADABLE,
    INCOMPLETE,
    UNKNOWN,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Liest die Code-Konstanten aus dem eigenen Quelltext. Das Muster wird
    /// bewusst nicht im Klartext wiederholt: der TypeScript-Spiegel
    /// (`tests/security/mirrored-constants.test.ts`) liest diese Datei als Text
    /// und hielte einen Beispielcode sonst fuer einen echten Code.
    fn declared_codes(source: &str) -> Vec<&str> {
        source
            .lines()
            .filter_map(|line| {
                let rest = line.strip_prefix("pub(crate) const ")?;
                let (_, value) = rest.split_once(": &str = \"")?;
                value.strip_suffix("\";")
            })
            .collect()
    }

    #[test]
    fn all_codes_spiegelt_jede_code_konstante_der_datei() {
        // Die Liste ist die Vollstaendigkeitsklammer fuer "ist das ein bekannter
        // Code?": jede Konstante muss in ALL_CODES stehen und umgekehrt.
        let source = include_str!("errcode.rs");
        let mut declared = declared_codes(source);
        let mut listed = ALL_CODES.to_vec();
        declared.sort_unstable();
        listed.sort_unstable();
        assert_eq!(declared, listed);
        assert_eq!(ALL_CODES.len(), declared.len());
    }

    /// Der Fehler erreicht die Webview als Objekt `{ code, detail }`; `Display`
    /// bleibt beim bisherigen String-Format, damit Logzeilen unverändert sind.
    #[test]
    fn app_error_traegt_code_und_detail_byte_identisch() {
        let bare = AppError::new(STEAM_RUNNING);
        assert_eq!(bare.code, STEAM_RUNNING);
        assert_eq!(bare.detail, "");
        assert_eq!(bare.to_string(), STEAM_RUNNING);

        let detailed = AppError::with_detail(SIZE_LIMIT, "libraryfolders.vdf");
        assert_eq!(detailed.code, SIZE_LIMIT);
        assert_eq!(detailed.detail, "libraryfolders.vdf");
        assert_eq!(
            detailed.to_string(),
            "size-limit-exceeded: libraryfolders.vdf"
        );
    }

    #[test]
    fn app_error_serialisiert_als_code_detail_objekt() {
        use crate::commands::test_util::{WireSerializer, WireValue};
        use serde::Serialize;

        let bare = AppError::new(STEAM_RUNNING);
        assert_eq!(
            bare.serialize(WireSerializer).unwrap(),
            WireValue::Object(vec![
                (
                    "code".to_string(),
                    WireValue::String(STEAM_RUNNING.to_string())
                ),
                ("detail".to_string(), WireValue::String(String::new())),
            ])
        );
        assert_eq!(bare.to_string(), STEAM_RUNNING);

        let detailed = AppError::with_detail(SIZE_LIMIT, "libraryfolders.vdf");
        assert_eq!(
            detailed.serialize(WireSerializer).unwrap(),
            WireValue::Object(vec![
                (
                    "code".to_string(),
                    WireValue::String(SIZE_LIMIT.to_string())
                ),
                (
                    "detail".to_string(),
                    WireValue::String("libraryfolders.vdf".to_string()),
                ),
            ])
        );
        assert_eq!(
            detailed.to_string(),
            "size-limit-exceeded: libraryfolders.vdf"
        );
    }

    #[test]
    fn app_error_konvertierung_aus_io_error() {
        let missing = AppError::from(std::io::Error::new(std::io::ErrorKind::NotFound, "missing"));
        assert_eq!(
            (missing.code, missing.detail.as_str()),
            (NOT_FOUND, "missing")
        );

        let denied = AppError::from(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied",
        ));
        assert_eq!(
            (denied.code, denied.detail.as_str()),
            (UNREADABLE, "denied")
        );
    }

    #[test]
    fn app_error_label_error_und_read_error_erzeugen_exakten_code_und_text() {
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        let missing_err = AppError::label_error("config.vdf", &missing);
        assert_eq!(missing_err.code, NOT_FOUND);
        assert_eq!(missing_err.detail, "config.vdf: gone");
        assert_eq!(missing_err.to_string(), "not-found: config.vdf: gone");

        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let denied_err = AppError::label_error("config.vdf", &denied);
        assert_eq!(denied_err.code, UNREADABLE);
        assert_eq!(denied_err.detail, "config.vdf: denied");
        assert_eq!(denied_err.to_string(), "unreadable: config.vdf: denied");

        let read_err = AppError::read_error("config.vdf", "bad utf8");
        assert_eq!(read_err.code, UNREADABLE);
        assert_eq!(read_err.detail, "cannot read config.vdf: bad utf8");
        assert_eq!(
            read_err.to_string(),
            "unreadable: cannot read config.vdf: bad utf8"
        );
    }

    #[test]
    fn app_error_remap_size_limit_aendert_nur_size_limit() {
        let size = AppError::with_detail(SIZE_LIMIT, "alt").remap_size_limit("config.vdf");
        assert_eq!(size, AppError::with_detail(SIZE_LIMIT, "config.vdf"));
        assert_eq!(size.to_string(), "size-limit-exceeded: config.vdf");

        let other = AppError::with_detail(UNREADABLE, "denied").remap_size_limit("config.vdf");
        assert_eq!(other, AppError::with_detail(UNREADABLE, "denied"));
    }

    #[test]
    fn app_error_with_context_erhaelt_code_fuer_leeres_und_gefuelltes_detail() {
        let bare = AppError::new(UNREADABLE).with_context("label");
        assert_eq!(bare.code, UNREADABLE);
        assert_eq!(bare.detail, "label");
        assert_eq!(bare.to_string(), "unreadable: label");

        let detailed = AppError::with_detail(UNREADABLE, "cannot read x").with_context("label");
        assert_eq!(detailed.code, UNREADABLE);
        assert_eq!(detailed.detail, "label: cannot read x");
        assert_eq!(detailed.to_string(), "unreadable: label: cannot read x");

        let unknown = AppError::with_detail(UNKNOWN, "raw").with_context("label");
        assert_eq!(unknown.code, UNKNOWN);
        assert_eq!(unknown.detail, "label: raw");
    }

    #[test]
    fn app_error_has_code_prueft_exakten_code_ohne_praefix_verwechslung() {
        let blocked_loc = AppError::with_detail(BLOCKED_LOCATION, "x");
        assert!(blocked_loc.has_code(BLOCKED_LOCATION));
        assert!(!blocked_loc.has_code(BLOCKED));
        assert!(!AppError::new(NOT_FOUND).has_code(UNREADABLE));
    }

    #[test]
    fn code_for_write_io_maps_exdev_enospc_eacces_erofs() {
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::ENOENT)),
            NOT_FOUND
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::EXDEV)),
            CROSS_DEVICE
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::ENOSPC)),
            NO_SPACE
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::EDQUOT)),
            NO_SPACE
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::EACCES)),
            PERMISSION_DENIED
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::EPERM)),
            PERMISSION_DENIED
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::EROFS)),
            READ_ONLY_FS
        );
        assert_eq!(
            code_for_write_io(&std::io::Error::from_raw_os_error(libc::EIO)),
            UNREADABLE
        );
    }

    #[test]
    fn code_for_rename_io_maps_einval_enosys() {
        assert_eq!(
            code_for_rename_io(&std::io::Error::from_raw_os_error(libc::EINVAL)),
            RENAME_UNSUPPORTED
        );
        assert_eq!(
            code_for_rename_io(&std::io::Error::from_raw_os_error(libc::ENOSYS)),
            RENAME_UNSUPPORTED
        );
        assert_eq!(
            code_for_rename_io(&std::io::Error::from_raw_os_error(libc::EXDEV)),
            CROSS_DEVICE
        );
        assert_eq!(
            code_for_rename_io(&std::io::Error::from_raw_os_error(libc::EIO)),
            UNREADABLE
        );
    }

    #[test]
    fn code_for_io_is_unchanged() {
        assert_eq!(
            code_for_io(&std::io::Error::from_raw_os_error(libc::ENOENT)),
            NOT_FOUND
        );
        assert_eq!(
            code_for_io(&std::io::Error::from_raw_os_error(libc::EACCES)),
            UNREADABLE
        );
        assert_eq!(
            code_for_io(&std::io::Error::from_raw_os_error(libc::EXDEV)),
            UNREADABLE
        );
    }
}
