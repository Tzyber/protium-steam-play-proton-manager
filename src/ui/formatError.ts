import { parseError } from "../core/errtext";
import { type Key, t } from "./i18n";

/** Code zu gepflegtem Text. Codes ohne eigenen Eintrag fallen auf die
 *  Uebersetzung ihrer Fehlerklasse zurueck; Rohtext zeigt die UI nie. */
const CODE_KEYS: Record<string, Key> = {
  "steam-running": "errors.codes.steamRunning",
  "steam-check-unavailable": "errors.codes.steamCheckUnavailable",
  "steam-not-found": "errors.codes.steamNotFound",
  "steam-root-symlink-unsupported": "errors.codes.steamRootSymlinkUnsupported",
  "steamapps-symlink-unsupported": "errors.codes.steamappsSymlinkUnsupported",
  "handler-unavailable": "errors.codes.handlerUnavailable",
  "unsupported-arch": "errors.codes.unsupportedArch",
  "tool-already-exists": "errors.codes.toolAlreadyExists",
  "invalid-appid": "errors.codes.invalidAppId",
  "invalid-id": "errors.codes.invalidId",
  "invalid-value": "errors.codes.invalidValue",
  "invalid-account-id": "errors.codes.invalidAccountId",
  "invalid-url": "errors.codes.invalidUrl",
  "unallowed-scheme": "errors.codes.unallowedScheme",
  "credentials-disallowed": "errors.codes.credentialsDisallowed",
  "host-disallowed": "errors.codes.hostDisallowed",
  "blocked-location": "errors.codes.blockedLocation",
  "not-a-steam-config": "errors.codes.notASteamConfig",
  "unknown-tool": "errors.codes.unknownTool",
  "size-limit-exceeded": "errors.codes.sizeLimitExceeded",
  "too-large-for-trash": "errors.codes.tooLargeForTrash",
  "not-found": "errors.codes.notFound",
  "not-a-directory": "errors.codes.notADirectory",
  "symlink-rejected": "errors.codes.symlinkRejected",
  "token-expired": "errors.codes.tokenExpired",
  "token-unknown": "errors.codes.tokenUnknown",
  "target-changed": "errors.codes.targetChanged",
  "target-already-exists": "errors.codes.targetAlreadyExists",
  "unsupported-target": "errors.codes.unsupportedTarget",
  "not-an-orphan": "errors.codes.notAnOrphan",
  "library-not-listed": "errors.codes.libraryNotListed",
  "not-a-managed-tool": "errors.codes.notAManagedTool",
  "write-may-have-applied": "errors.codes.writeMayHaveApplied",
  "cross-device": "errors.codes.crossDevice",
  "no-space": "errors.codes.noSpace",
  "permission-denied": "errors.codes.permissionDenied",
  "read-only-fs": "errors.codes.readOnlyFs",
  "rename-unsupported": "errors.codes.renameUnsupported",
  "unverified-rejected": "errors.codes.unverifiedRejected",
  cancelled: "errors.codes.cancelled",
  "checksum-failed": "errors.codes.checksumFailed",
  "download-active": "errors.codes.downloadActive",
  "size-invalid": "errors.codes.sizeInvalid",
  "size-missing": "errors.codes.sizeMissing",
  "manifest-missing-appstate": "errors.codes.manifestMissingAppstate",
  "manifest-invalid-appid": "errors.codes.manifestInvalidAppid",
  "manifest-invalid-vdf": "errors.codes.manifestInvalidVdf",
  "vdf-limit": "errors.codes.vdfLimit",
  "invalid-environment-snapshot": "errors.codes.invalidEnvironmentSnapshot",
  // nur TS-seitig (configStore.ts, protonStore.ts), nicht in errcode.rs:
  // absichtsfehler der stores. ohne eintrag fielen sie auf "unbekannt" zurück
  // und die ursache war nirgends sichtbar (N-3). die texte bestehen bereits,
  // deshalb greifen die codes hier auf die errors-sätze statt auf eigene
  // codes-einträge.
  "no-scan-result": "errors.noScanResult",
  "no-steam-account": "errors.noSteamAccount",
  "bulk-busy": "errors.codes.bulkBusy",
};

const KIND_KEYS: Record<string, Key> = {
  unavailable: "errors.kinds.unavailable",
  unreadable: "errors.kinds.unreadable",
  incomplete: "errors.kinds.incomplete",
  "not-found": "errors.kinds.notFound",
  unknown: "errors.kinds.unknown",
  blocked: "errors.kinds.blocked",
};

/**
 * Wandelt Fehler einheitlich in lokalisierte Strings um (B1 Fehlersemantik).
 * Bekannte Codes bekommen ihren eigenen Text, alles andere die Uebersetzung
 * der Fehlerklasse. Rohe Backend-Strings oder unuebersetzte Ausnahmen zeigt
 * die Oberflaeche nie.
 */
export function formatErrorKind(kind: string): string {
  return t(KIND_KEYS[kind] ?? "errors.kinds.unknown");
}

export function formatError(e: unknown): string {
  const parsed = parseError(e);
  const key = CODE_KEYS[parsed.code] ?? KIND_KEYS[parsed.kind] ?? "errors.kinds.unknown";
  const text = t(key);
  // nur der klassen-code `incomplete` trägt eine handlungsanweisung im detail
  // (liegengebliebene extraktionsreste, zu entfernende pfade). details der
  // spezifischen codes sind diagnostik und bleiben draußen (5.6).
  const showDetail = parsed.kind === "incomplete" && parsed.code === "incomplete";
  return showDetail && parsed.detail ? `${text} (${parsed.detail})` : text;
}

/**
 * Detailklammer fuer gespeicherte Rohwerte (Scan-Warnungen): uebersetzt nur,
 * was als kanonischer Code erkennbar ist. Ein unbekannter Rohtext verschwindet
 * aus der Oberflaeche; der klassifizierte Grund bleibt sichtbar, der Rohtext
 * bleibt im lokalen Protokoll.
 */
export function formatDetail(raw: string | undefined): string | undefined {
  if (raw === undefined || raw.trim() === "") return undefined;
  if (parseError(raw).code === "unknown") return undefined;
  return formatError(raw);
}
