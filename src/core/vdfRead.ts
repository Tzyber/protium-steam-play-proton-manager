// bytegenauer VDF-leser für den string-patch-pfad (getVdfValue; das patchen
// selbst lebt in rust, vdf_patch.rs). der tokenizer liegt in vdfTokenizer.ts.

import { ProtiumError } from "./errors.js";
import { errText } from "./errtext.js";
import { parseSafeAppId } from "./guards.js";
import { tokenizeVdf, type VdfToken } from "./vdfTokenizer.js";

/** strukturbruch im VDF (wird im manifest-leser gezielt als `manifest-invalid-vdf` abgebildet). */
export class VdfPatchError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "VdfPatchError";
  }
}

interface Entry {
  key: VdfToken;
  value: VdfToken;
  /** token-index-range des block-inhalts (ohne die braces selbst). */
  block?: { from: number; to: number };
}

// vdfRead ist der bytegenaue leser und meldet einen unterminierten string
// bzw. blockkommentar als fehler, statt wie manifest/vdf roh abzubrechen. ein
// überschrittenes token-/tiefen-cap (P12a) bricht mit dem kanonischen code ab;
// die meldung trägt wie bei `SteamRunningError` nur den code, das detail die
// diagnostik (K-09).
function tokenize(text: string): VdfToken[] {
  const { tokens, unterminated, limitExceeded } = tokenizeVdf(text);
  if (limitExceeded !== undefined) {
    throw new ProtiumError(
      "unreadable",
      "vdf-limit",
      "vdf-limit",
      limitExceeded === "tokens" ? "vdf token limit" : "vdf depth limit",
    );
  }
  if (unterminated === "string") throw new VdfPatchError("unterminierter string");
  if (unterminated === "block-comment") throw new VdfPatchError("unterminierter block-kommentar");
  return tokens;
}

function tokenAt(tokens: readonly VdfToken[], idx: number): VdfToken {
  const t = tokens[idx];
  if (!t) throw new VdfPatchError(`interner indexfehler bei token ${idx}`);
  return t;
}

// direkte einträge eines token-range (ein block-inhalt bzw. top-level).
// wirft bei strukturbruch, statt eine unvollständige Struktur zu liefern.
function scanEntries(tokens: readonly VdfToken[], from: number, to: number): Entry[] {
  const entries: Entry[] = [];
  let i = from;
  while (i < to) {
    const t = tokenAt(tokens, i);
    if (t.kind === "conditional") {
      i++; // [conditional]-marker nach wert/block: gehört zum vorigen eintrag
      continue;
    }
    if (t.kind !== "string") {
      throw new VdfPatchError(`unerwartetes "${t.value}" (offset ${t.start})`);
    }
    // marker zwischen key und wert werden ausgelassen: der marker zählt nie als
    // wert. `key [cond] value` paart damit key→value, `key [cond]` ohne echten
    // wert bleibt strukturbruch wie `key` allein (N-01). steam schreibt marker
    // nach dem wert, die fälle sind degeneriert.
    let valueIdx = i + 1;
    while (valueIdx < to && tokenAt(tokens, valueIdx).kind === "conditional") valueIdx++;
    if (valueIdx >= to) throw new VdfPatchError(`key "${t.value}" ohne wert`);
    const next = tokenAt(tokens, valueIdx);
    if (next.kind === "open") {
      let depth = 1;
      let j = valueIdx + 1;
      while (j < to && depth > 0) {
        const tj = tokenAt(tokens, j);
        if (tj.kind === "open") depth++;
        else if (tj.kind === "close") depth--;
        j++;
      }
      if (depth !== 0) throw new VdfPatchError(`unbalancierte klammern bei "${t.value}"`);
      entries.push({ key: t, value: next, block: { from: valueIdx + 1, to: j - 1 } });
      i = j;
      continue;
    }
    if (next.kind === "close") throw new VdfPatchError(`key "${t.value}" ohne wert`);
    entries.push({ key: t, value: next });
    i = valueIdx + 1;
  }
  return entries;
}

function findEntry(
  tokens: readonly VdfToken[],
  from: number,
  to: number,
  key: string,
): Entry | undefined {
  const lower = key.toLowerCase(); // steam schreibt keys mal groß, mal klein
  return scanEntries(tokens, from, to).find((e) => e.key.value.toLowerCase() === lower);
}

function resolveBlockRange(
  tokens: readonly VdfToken[],
  path: readonly string[],
): { from: number; to: number } | undefined {
  let from = 0;
  let to = tokens.length;
  for (const key of path) {
    const entry = findEntry(tokens, from, to, key);
    if (!entry?.block) return undefined;
    from = entry.block.from;
    to = entry.block.to;
  }
  return { from, to };
}

/** VDF-Text genau einmal für mehrere Lese-Abfragen tokenisieren. */
export function parseVdfTokens(text: string): VdfToken[] {
  return tokenize(text);
}

/** CompatToolMapping am Pfad über bereits tokenisierten VDF-Text einlesen.
 *  Wie `childKeys` + `getVdfValue(..., [..., key, "name"])` (first-wins inkl.
 *  skalarer Überschattung), aber ohne erneute Tokenisierung; zusätzlich gilt
 *  der filter auf kanonische AppID-keys (nur dezimalziffern, keine führenden
 *  nullen, ausnahme "0"). */
export function readMappingNames(
  tokens: readonly VdfToken[],
  path: readonly string[],
  out: Map<number, string> = new Map(),
): Map<number, string> {
  const range = resolveBlockRange(tokens, path);
  if (!range) return out;
  const seenKeys = new Set<string>();
  for (const entry of scanEntries(tokens, range.from, range.to)) {
    // first-wins gilt schon auf Roh-Key-Ebene: ein Skalar verdeckt einen späteren Block.
    const lower = entry.key.value.toLowerCase();
    if (seenKeys.has(lower)) continue;
    seenKeys.add(lower);

    const appId = entry.key.value === "0" ? 0 : parseSafeAppId(entry.key.value);
    if (appId === null || (appId !== 0 && String(appId) !== entry.key.value) || out.has(appId)) {
      continue;
    }
    if (!entry.block) continue;

    const nameEntry = findEntry(tokens, entry.block.from, entry.block.to, "name");
    const name = nameEntry && !nameEntry.block ? nameEntry.value.value : undefined;
    if (name && name.trim() !== "") out.set(appId, name);
  }
  return out;
}

/** wert am pfad lesen (unescaped, case-insensitive navigation). undefined wenn nicht da. */
export function getVdfValue(text: string, path: readonly string[]): string | undefined {
  if (path.length === 0) return undefined;
  const tokens = tokenize(text);
  const parent = resolveBlockRange(tokens, path.slice(0, -1));
  if (!parent) return undefined;
  const leaf = path[path.length - 1];
  if (leaf === undefined) return undefined;
  const entry = findEntry(tokens, parent.from, parent.to, leaf);
  return entry && !entry.block ? entry.value.value : undefined;
}

/** direkte kind-keys am pfad in quellreihenfolge (case-insensitive first-wins deduplikation). */
export function childKeys(text: string, path: readonly string[]): string[] {
  const tokens = tokenize(text);
  const range = resolveBlockRange(tokens, path);
  if (!range) return [];
  const keys: string[] = [];
  const seen = new Set<string>();
  for (const entry of scanEntries(tokens, range.from, range.to)) {
    const lower = entry.key.value.toLowerCase();
    if (seen.has(lower)) continue;
    seen.add(lower);
    keys.push(entry.key.value);
  }
  return keys;
}

/** true, wenn der pfad auf einen strukturell gültigen VDF-block zeigt (first-wins). */
export function isBlock(text: string, path: readonly string[]): boolean {
  if (path.length === 0) return false;
  const tokens = tokenize(text);
  const range = resolveBlockRange(tokens, path);
  if (!range) return false;
  scanEntries(tokens, range.from, range.to);
  return true;
}

/** alle direkten kind-blöcke am pfad in EINEM tokenize-lauf lesen:
 *  blockKey → (angefragter leafKey → wert). leere map, wenn der pfad fehlt.
 *  nur defekte kind-blöcke werden übersprungen und als erster fehler gemeldet,
 *  damit der scan wie bisher degradiert. ein strukturbruch außerhalb der
 *  kind-blöcke (pfadnavigation oder kind-ebene selbst) wirft dagegen, weil
 *  dort kein einzelner block zum überspringen bleibt; den wirf fängt der
 *  aufrufer und degradiert dort (INV-2, N-8). */
export function getVdfChildFieldValues(
  text: string,
  path: readonly string[],
  leafKeys: readonly string[],
): { values: Map<string, Map<string, string>>; firstError: string | null } {
  const tokens = tokenize(text);
  const values = new Map<string, Map<string, string>>();
  const range = resolveBlockRange(tokens, path);
  if (!range) return { values, firstError: null };
  let firstError: string | null = null;
  // gesehene app-keys werden unabhängig vom treffer gemerkt: die
  // first-match-semantik von `getVdfValue` und des rust-writers gilt auch,
  // wenn der erste block keines der angefragten felder enthält. der
  // schlüsselvergleich läuft wie `findEntry` case-insensitiv.
  const seen = new Set<string>();
  for (const child of scanEntries(tokens, range.from, range.to)) {
    if (!child.block) continue;
    const key = child.key.value.toLowerCase();
    // vor dem parse gemerkt: auch ein defekter erster block belegt den key,
    // sonst lieferte ein späteres duplikat die werte.
    const first = !seen.has(key);
    seen.add(key);
    try {
      const fields = new Map<string, string>();
      for (const leafKey of leafKeys) {
        const entry = findEntry(tokens, child.block.from, child.block.to, leafKey);
        if (entry && !entry.block) fields.set(leafKey, entry.value.value);
      }
      // duplikate werden weiter geparst, damit ihr fehler gemeldet wird
      if (!first) continue;
      // block ohne einen der leafs bleibt draußen, sonst ändert der wrapper sein verhalten
      if (fields.size > 0) values.set(child.key.value, fields);
    } catch (e) {
      if (firstError === null) firstError = errText(e);
    }
  }
  return { values, firstError };
}
