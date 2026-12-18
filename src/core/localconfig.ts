// localconfig.vdf (pro steam-account): startoptionen lesen + aktiven user finden (geschrieben wird in rust, vdf_patch.rs).
import { errText } from "./errtext.js";
import { isCanonicalAccountId, parseSafeAppId } from "./guards.js";
import { paths } from "./paths.js";
import type { FileSystem } from "./ports.js";
import { childKeys, getVdfChildFieldValues, getVdfValue } from "./vdfRead.js";

const APPS_PATH = ["UserLocalConfigStore", "Software", "Valve", "Steam", "Apps"];

/** pfad des LaunchOptions-werts eines spiels in localconfig.vdf. */
function launchOptionsPath(appId: number): string[] {
  return [...APPS_PATH, String(appId), "LaunchOptions"];
}

/** startoptionen UND `LastPlayed` aller apps in EINEM tokenize-lauf:
 *  appId → rohwert. `lastPlayed` bleibt roh (steam schreibt `"0"` für nie
 *  gespielt); die interpretation liegt beim aufrufer. */
export function readAppFields(localConfigText: string): {
  launchOptions: Map<number, string>;
  lastPlayed: Map<number, string>;
  firstError: string | null;
} {
  const { values, firstError } = getVdfChildFieldValues(localConfigText, APPS_PATH, [
    "LaunchOptions",
    "LastPlayed",
  ]);
  const launchOptions = new Map<number, string>();
  const lastPlayed = new Map<number, string>();
  for (const [key, fields] of values) {
    const appId = parseSafeAppId(key);
    if (appId === null || String(appId) !== key) continue;
    const launch = fields.get("LaunchOptions");
    if (launch !== undefined) launchOptions.set(appId, launch);
    const played = fields.get("LastPlayed");
    if (played !== undefined) lastPlayed.set(appId, played);
  }
  return { launchOptions, lastPlayed, firstError };
}

/** erkennt lexikalische defekte der localconfig (unterminierter string oder
 *  block-kommentar). die treffen die ganze datei und lassen deshalb JEDEN
 *  `getVdfValue`-aufruf werfen; der scan prüft das einmal vorab statt pro spiel
 *  (INV-2). strukturelle defekte unterhalb des geprüften pfads erkennt diese
 *  probe NICHT; `scanGames` fängt dafür den einen tokenize-lauf von
 *  `readAppFields` ab und degradiert die quelle (localConfigDegraded). */
export function isLocalConfigParseable(localConfigText: string): { detail: string } | null {
  try {
    getVdfValue(localConfigText, launchOptionsPath(0));
    return null;
  } catch (e) {
    return { detail: errText(e) };
  }
}

/** spielnamen für mehrere appIds aus steams localconfig (`Apps/<appId>/name`) in einem tokenize-lauf. */
export function readAppNames(
  localConfigText: string,
  appIds: readonly number[],
): Map<number, string> {
  const requested = new Set(appIds);
  const result = new Map<number, string>();
  if (requested.size === 0) return result;
  const { values } = getVdfChildFieldValues(localConfigText, APPS_PATH, ["name"]);
  for (const [key, fields] of values) {
    const appId = parseSafeAppId(key);
    if (appId === null || String(appId) !== key || !requested.has(appId)) continue;
    const name = fields.get("name");
    if (name && name.trim() !== "") result.set(appId, name);
  }
  return result;
}

/** spielname aus steams localconfig (Apps/<appId>/name). steam pflegt die
 *  einträge auch für deinstallierte spiele weiter, daher die quelle für
 *  namen in der cleanup-liste. undefined = kein eintrag. */
export function readAppName(localConfigText: string, appId: number): string | undefined {
  return readAppNames(localConfigText, [appId]).get(appId);
}

// steamID64 → accountID (= userdata-ordnername); nur individuelle accounts.
function accountIdOf(steamId64: string): string | null {
  const BASE = 76561197960265728n;
  try {
    const id = BigInt(steamId64);
    return id > BASE ? (id - BASE).toString() : null;
  } catch {
    return null;
  }
}

// loginusers.vdf: der zuletzt eingeloggte account ("MostRecent" "1").
async function mostRecentUser(fs: FileSystem, steamRoot: string): Promise<string | null> {
  try {
    const p = paths.loginusersVdf(steamRoot);
    if (!(await fs.exists(p))) return null;
    const text = await fs.readTextFile(p);
    for (const key of childKeys(text, ["users"])) {
      if (getVdfValue(text, ["users", key, "MostRecent"])?.trim() === "1") {
        return accountIdOf(key);
      }
    }
  } catch {
    // Defekte Daten lassen den Aufrufer auf den Fallback zurückfallen.
  }
  return null;
}

type ActiveUserSearchResult =
  | { status: "missing" }
  | { status: "unreadable"; detail: string }
  | { status: "selected"; userId: string; selection: "unique" | "ambiguous" };

/**
 * der account, dessen localconfig.vdf wir lesen/schreiben: kandidaten sind userdata-dirs
 * MIT localconfig.vdf. bei mehreren entscheidet loginusers.vdf (MostRecent), sonst fallback.
 */
export async function findActiveUser(
  fs: FileSystem,
  steamRoot: string,
): Promise<ActiveUserSearchResult> {
  const candidates: string[] = [];
  try {
    const dir = paths.userdataDir(steamRoot);
    if (!(await fs.exists(dir))) return { status: "missing" };
    for (const e of await fs.readDir(dir)) {
      if (e.isSymlink) {
        return {
          status: "unreadable",
          detail: `symlink-rejected: ${paths.userdataAccountDir(steamRoot, e.name)}`,
        };
      }
      if (!e.isDirectory || !isCanonicalAccountId(e.name)) continue;
      if (await fs.exists(paths.localConfigVdf(steamRoot, e.name))) candidates.push(e.name);
    }
  } catch (e) {
    return { status: "unreadable", detail: errText(e) };
  }
  // numerisch sortieren: lexikographisch läge "10" vor "2".
  const first = candidates.sort((a, b) => Number(a) - Number(b))[0];
  if (first === undefined) return { status: "missing" };
  if (candidates.length === 1) return { status: "selected", userId: first, selection: "unique" };

  const recent = await mostRecentUser(fs, steamRoot);
  if (recent && candidates.includes(recent)) {
    return { status: "selected", userId: recent, selection: "unique" };
  }
  return { status: "selected", userId: first, selection: "ambiguous" };
}
