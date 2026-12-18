// Laufzeit-Guards für App-IDs und Rohformen, aus `types.ts` herausgelöst
// (R-11): `types.ts` beschreibt die Domänenformen, die Prüfungen liegen hier.

/** Prüft vor `parseSafeAppId`, ob eine App-ID nur Ziffern enthält. */
export const NUMERIC_RE = /^\d+$/;

/** Positive kanonische Steam3-Account-ID (Spiegel zu `write_gate::is_valid_account_id`):
 *  nur ASCII-Ziffern, keine führende Null (schließt "", "0", "0123", "+1" aus). */
export function isCanonicalAccountId(value: unknown): value is string {
  return typeof value === "string" && NUMERIC_RE.test(value) && !value.startsWith("0");
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isString(value: unknown): value is string {
  return typeof value === "string";
}

/** Obergrenze gültiger Steam-App-IDs: u32::MAX. Spiegel zur Rust-Grenze in
 *  `parse_app_id` (scope.rs). Non-Steam-Shortcut-IDs belegen legitim den
 *  Bereich 2^31..2^32−1 (Bit 31 gesetzt) und müssen angeboten werden können. */
export const MAX_APP_ID = 4_294_967_295;

/** Riesige Ziffernfolgen parsen jenseits der JS-Präzision (NAME_MAX erlaubt
 *  254 Ziffern → 1.8e254). solche strings liegen über MAX_APP_ID und werden
 *  schon von der Grenzprüfung abgewiesen; jeder wert ≤ MAX_APP_ID ist ohnehin
 *  ein sicherer Integer, ein eigener `isSafeInteger`-Guard wäre tot (K-14).
 *  null = kein brauchbarer wert. */
export function parseSafeAppId(str: string): number | null {
  if (!NUMERIC_RE.test(str)) return null;
  const appId = Number.parseInt(str, 10);
  if (appId < 1 || appId > MAX_APP_ID) return null;
  return appId;
}

/** kanonischer AppID-key in einer VDF (`"620"`), wie Steam ihn schreibt:
 *  `parseSafeAppId` akzeptiert auch `"0620"`; ein key gilt nur, wenn seine
 *  dezimalform ihn unverändert wiedergibt. */
export function parseCanonicalAppIdKey(key: string): number | null {
  const appId = parseSafeAppId(key);
  return appId !== null && String(appId) === key ? appId : null;
}

/** appId, die im bericht genannt werden darf; alles andere wird verworfen. */
export function validAppId(value: unknown): number | null {
  return typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value >= 1 &&
    value <= MAX_APP_ID
    ? value
    : null;
}

export function validNonNegativeInteger(value: unknown): number | null {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

/** prädikat-form von `validAppId` für `requireArrayOf` (N5a/5.15): die
 *  bereichsgrenzen stehen nur in `validAppId`, hier wird nichts kopiert. */
export function isValidAppId(value: unknown): value is number {
  return validAppId(value) !== null;
}

/** struktur-guard für arrays aus der wire: liefert die liste nur, wenn jedes
 *  element das prädikat erfüllt, sonst `null` (fail-closed). fremde elemente
 *  werden nicht weggefiltert — sonst sähe ein vertragsbruch wie gültige
 *  daten aus. */
export function requireArrayOf<T>(
  value: unknown,
  isElement: (raw: unknown) => raw is T,
): T[] | null {
  if (!Array.isArray(value)) return null;
  const elements: unknown[] = value;
  const result: T[] = [];
  for (const element of elements) {
    if (!isElement(element)) return null;
    result.push(element);
  }
  return result;
}
