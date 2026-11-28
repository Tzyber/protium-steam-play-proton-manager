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

pub(crate) const CANCELLED: &str = "cancelled";
pub(crate) const CHECKSUM_FAILED: &str = "checksum-failed";
pub(crate) const UNVERIFIED_REJECTED: &str = "unverified-rejected";
pub(crate) const DOWNLOAD_ACTIVE: &str = "download-active";
pub(crate) const UNSUPPORTED_ARCH: &str = "unsupported-arch";

pub(crate) const BLOCKED: &str = "blocked";
pub(crate) const UNAVAILABLE: &str = "unavailable";
pub(crate) const UNREADABLE: &str = "unreadable";
pub(crate) const INCOMPLETE: &str = "incomplete";
/// Kein erkannter Code. Traegt eine Meldung ohne Code, damit die Oberflaeche
/// dieselbe Klasse sieht wie zuvor beim String-Format: `unknown`.
pub(crate) const UNKNOWN: &str = "unknown";

/// Strukturierter Command-Fehler. Der Code ist der Vertrag zur Oberflaeche,
/// das Detail ist fuer Diagnose und Log. `Serialize` liefert `{ code, detail }`
/// als JSON-Objekt an die Webview (Tauri v2: `InvokeError` traegt einen
/// `serde_json::Value`); `Display` erzeugt weiterhin `"code: detail"`, damit
/// Logzeilen und Tests byte-identisch bleiben.
#[derive(Debug, Clone, serde::Serialize)]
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

    /// Übergang von den bisherigen String-Fehlern: erkennt `"code"` und
    /// `"code: detail"` über `ALL_CODES`; alles andere wird `unknown` mit dem
    /// Volltext als Detail. Der Erkenner faellt mit dem Ende der Migration
    /// weg.
    pub fn from_text(text: String) -> Self {
        for code in ALL_CODES {
            if text == code {
                return Self::new(code);
            }
            if let Some(detail) = text
                .strip_prefix(code)
                .and_then(|rest| rest.strip_prefix(": "))
            {
                return Self::with_detail(code, detail);
            }
        }
        Self::with_detail(UNKNOWN, text)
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

/// Übergang, nur während der Migration: nimmt die bisherigen String-Fehler der
/// noch nicht umgestellten Helfer an. Am Ende der Migration entfaellt diese
/// Implementierung zusammen mit `from_text`.
impl From<String> for AppError {
    fn from(text: String) -> Self {
        Self::from_text(text)
    }
}

/// Übergang, nur während der Migration: laesst migrierte Helfer in noch
/// nicht migrierte `String`-Pfade zuruecklaufen. Am Ende der Migration
/// entfaellt diese Implementierung.
impl From<AppError> for String {
    fn from(error: AppError) -> Self {
        error.to_string()
    }
}

/// Code mit Detail. Das Detail darf Pfad- oder Kontextanteile enthalten und
/// landet im Log, nicht in der Uebersetzung.
pub(crate) fn with_detail(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{code}: {detail}")
}

/// Traegt der Text diesen Code (allein oder mit Detail)?
pub(crate) fn has_code(text: &str, code: &str) -> bool {
    text == code || text.starts_with(&format!("{code}: "))
}

/// Bildet `error` genau dann auf `SIZE_LIMIT` mit neuem Detail ab, wenn er den
/// Code traegt; sonst unveraendert. Die Aufrufer waehlen ihr eigenes Detail
/// (welche Datei), damit die Log-Zeile unterscheidbar bleibt.
pub(crate) fn remap_size_limit(error: String, detail: impl std::fmt::Display) -> String {
    if has_code(&error, SIZE_LIMIT) {
        with_detail(SIZE_LIMIT, detail)
    } else {
        error
    }
}

/// `"<label>: <io-fehler>"` mit der io-Regel (`not-found`/`unreadable`) als
/// Code: der wiederholte Bau fuer fehlgeschlagene Metadaten- und Oeffnungs-
/// aufrufe auf einem bereits autorisierten Pfad.
pub(crate) fn label_error(label: &str, error: &std::io::Error) -> String {
    with_detail(code_for_io(error), format!("{label}: {error}"))
}

/// `"cannot read <label>: <fehler>"` als `unreadable`: Lese- und
/// Dekodierfehler einer bereits geoeffneten Datei.
pub(crate) fn read_error(label: &str, error: impl std::fmt::Display) -> String {
    with_detail(UNREADABLE, format!("cannot read {label}: {error}"))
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

/// Alle Codes dieser Datei. Die Liste ist die Vollstaendigkeitsklammer fuer
/// die Frage "ist das ein bekannter Code?": driftet eine Konstante gegen sie,
/// faellt das im Test `all_codes_spiegelt_jede_code_konstante_der_datei` auf.
pub(crate) const ALL_CODES: [&str; 40] = [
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
    UNSUPPORTED_TARGET,
    NOT_A_DIRECTORY,
    SYMLINK_REJECTED,
    INVALID_ID,
    NOT_AN_ORPHAN,
    LIBRARY_NOT_LISTED,
    NOT_A_MANAGED_TOOL,
    WRITE_UNCERTAIN,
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

/// Beginnt der Text mit einem Code aus `ALL_CODES`?
pub(crate) fn has_known_code(text: &str) -> bool {
    ALL_CODES.iter().any(|code| has_code(text, code))
}

/// Setzt einen Kontext vor einen Fehler, ohne einen bereits gesetzten Code aus
/// dem Leitfeld zu verdraengen: die Klassifikation (Rust wie TypeScript) liest
/// den Code am Anfang. Traegt `error` einen bekannten Code, wandert der
/// Kontext ins Detail, sonst bleibt der Aufbau wie bei `format!("{context}: ...")`.
pub(crate) fn with_context(context: impl std::fmt::Display, error: &str) -> String {
    for code in ALL_CODES {
        if let Some(detail) = error.strip_prefix(&format!("{code}: ")) {
            return with_detail(code, format!("{context}: {detail}"));
        }
        if error == code {
            return with_detail(code, context);
        }
    }
    format!("{context}: {error}")
}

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

    #[test]
    fn has_known_code_erkennt_code_allein_und_mit_detail() {
        for code in ALL_CODES {
            assert!(has_known_code(code), "reiner Code {code} nicht erkannt");
            assert!(
                has_known_code(&with_detail(code, "detail")),
                "Code {code} mit Detail nicht erkannt"
            );
        }
        assert!(!has_known_code(""));
        assert!(!has_known_code("unreadable "));
        assert!(!has_known_code("unknown-code: detail"));
    }

    #[test]
    fn has_code_verwechselt_keine_praefix_codes() {
        // Der Trenner ": " verhindert, dass ein laengerer Code als sein eigenes
        // Praefix gelesen wird; ohne ihn wuerde "blocked-location" als "blocked"
        // und "invalid-appid-x" als "invalid-appid" gelten.
        assert!(!has_code("blocked-location: x", BLOCKED));
        assert!(!has_code("invalid-appid-x: y", INVALID_APPID));
        assert!(!has_code("not-found-something", NOT_FOUND));
        assert!(has_code("blocked-location: x", BLOCKED_LOCATION));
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
        assert_eq!(
            detailed.to_string(),
            with_detail(SIZE_LIMIT, "libraryfolders.vdf")
        );
    }

    /// `from_text` ist die Brücke aus dem String-Zeitalter: bekannte Codes
    /// behalten Code und Detail, unbekannte Texte werden `unknown` mit dem
    /// Volltext als Detail. Ohne diesen Erkenner ginge die Klassifikation
    /// aller noch nicht migrierten Helfer verloren.
    /// Ein Detail, das selbst einen Code nennt, bleibt Detail: die Erkennung
    /// liest nur den Anfang und den ersten Trenner.
    #[test]
    fn from_text_verwechselt_detail_codes_nicht() {
        let nested = AppError::from_text("unreadable: blocked-location: /pfad".to_string());
        assert_eq!(nested.code, UNREADABLE);
        assert_eq!(nested.detail, "blocked-location: /pfad");
        assert_eq!(nested.to_string(), "unreadable: blocked-location: /pfad");

        // Ein laengerer Code darf nicht als sein Praefix gelesen werden.
        let longer = AppError::from_text("blocked-location: x".to_string());
        assert_eq!(longer.code, BLOCKED_LOCATION);
        assert_eq!(longer.to_string(), "blocked-location: x");
    }

    #[test]
    fn from_text_erkennt_code_und_detail() {
        let bare = AppError::from_text(STEAM_RUNNING.to_string());
        assert_eq!((bare.code, bare.detail.as_str()), (STEAM_RUNNING, ""));

        let detailed = AppError::from_text(with_detail(UNREADABLE, "cannot read x"));
        assert_eq!(detailed.code, UNREADABLE);
        assert_eq!(detailed.detail, "cannot read x");
        assert_eq!(detailed.to_string(), "unreadable: cannot read x");

        let unknown = AppError::from_text("steam is running".to_string());
        assert_eq!(unknown.code, UNKNOWN);
        assert_eq!(unknown.detail, "steam is running");
        assert_eq!(unknown.to_string(), "unknown: steam is running");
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
            with_detail(SIZE_LIMIT, "libraryfolders.vdf")
        );

        let from_legacy = AppError::from_text(with_detail(UNREADABLE, "cannot read x"));
        assert_eq!(
            from_legacy.serialize(WireSerializer).unwrap(),
            WireValue::Object(vec![
                (
                    "code".to_string(),
                    WireValue::String(UNREADABLE.to_string())
                ),
                (
                    "detail".to_string(),
                    WireValue::String("cannot read x".to_string()),
                ),
            ])
        );
        assert_eq!(
            from_legacy.to_string(),
            with_detail(UNREADABLE, "cannot read x")
        );
    }

    #[test]
    fn app_error_konvertierungen_und_from_text_randfaelle() {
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

        assert_eq!(String::from(AppError::new(STEAM_RUNNING)), STEAM_RUNNING);
        assert_eq!(
            String::from(AppError::with_detail(SIZE_LIMIT, "x")),
            with_detail(SIZE_LIMIT, "x")
        );

        let empty = AppError::from_text(String::new());
        assert_eq!((empty.code, empty.detail.as_str()), (UNKNOWN, ""));

        let empty_detail = AppError::from_text(format!("{UNREADABLE}: "));
        assert_eq!(
            (empty_detail.code, empty_detail.detail.as_str()),
            (UNREADABLE, "")
        );

        let already_unknown = AppError::from_text("unknown: x".to_string());
        assert_eq!(
            (already_unknown.code, already_unknown.detail.as_str()),
            (UNKNOWN, "x")
        );

        let missing_space = AppError::from_text(format!("{UNREADABLE}:x"));
        assert_eq!(
            (missing_space.code, missing_space.detail.as_str()),
            (UNKNOWN, "unreadable:x")
        );

        let blocked = AppError::from_text("blocked: x".to_string());
        assert_eq!((blocked.code, blocked.detail.as_str()), (BLOCKED, "x"));

        let blocked_location = AppError::from_text("blocked-location: x".to_string());
        assert_eq!(
            (blocked_location.code, blocked_location.detail.as_str()),
            (BLOCKED_LOCATION, "x")
        );
    }

    #[test]
    fn label_error_und_read_error_erzeugen_die_bisherigen_texte() {
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        assert_eq!(
            label_error("config.vdf", &missing),
            "not-found: config.vdf: gone"
        );
        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        assert_eq!(
            label_error("config.vdf", &denied),
            "unreadable: config.vdf: denied"
        );
        assert_eq!(
            read_error("config.vdf", "bad utf8"),
            "unreadable: cannot read config.vdf: bad utf8"
        );
    }

    #[test]
    fn with_context_behaelt_einen_bekannten_code_im_leitfeld() {
        let coded = with_detail(UNREADABLE, "cannot read x");
        assert_eq!(
            with_context("label", &coded),
            "unreadable: label: cannot read x"
        );
        assert_eq!(with_context("label", "plain text"), "label: plain text");
    }
}
