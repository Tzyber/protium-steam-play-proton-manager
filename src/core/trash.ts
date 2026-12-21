import { DELETE_CLAIM_PREFIX } from "./cleanup.js";
import { parseError } from "./errtext.js";
import { parseSafeAppId } from "./guards.js";
import { paths } from "./paths.js";
import type { System, TrashListing } from "./ports.js";
import type { OrphanType } from "./types.js";

export interface TrashEntry {
  /** voller pfad des papierkorb-eintrags */
  path: string;
  library: string;
  /** verzeichnisname, z. b. "compatdata_1091500_1753372800123" */
  name: string;
  type: OrphanType;
  appId: number;
  /** unix-ms aus dem verzeichnisnamen */
  trashedAt: number;
  /** größe in bytes (vom store via batchDirSizes gesetzt) */
  sizeBytes?: number;
}

/** stand pro library, auch dann, wenn dort nichts liegt. der nutzer soll sehen,
 *  dass BEIDE libraries geprüft wurden, statt aus einer leeren liste schließen zu
 *  müssen, ob überhaupt geprüft wurde. */
export interface TrashLibraryStatus {
  library: string;
  /** kanonischer papierkorb-pfad, den das backend gelesen hat */
  dir: string;
  /** false = kein papierkorb-verzeichnis vorhanden (normalfall) */
  present: boolean;
  /** anzahl erkannter einträge in dieser library */
  count: number;
  /** gesetzt, wenn das lesen fehlgeschlagen ist (rechte, io): kanonischer
   *  Fehlercode; die oberfläche übersetzt ihn, Rohtext zeigt sie nie. */
  error?: string;
  /** gesetzt, wenn diese library denselben papierkorb-pfad hat wie eine
   *  frühere (symlink-library): eigene einträge zählt sie keine. */
  duplicateOf?: string;
}

interface TrashScanResult {
  entries: TrashEntry[];
  /** verzeichnisse im papierkorb, die dem muster NICHT entsprechen.
   *  werden nicht angeboten, aber gemeldet, damit nichts lautlos verschwindet. */
  unknown: string[];
  /** libraries, deren papierkorb existiert, aber nicht gelesen werden konnte.
   *  MUSS getrennt von "kein papierkorb vorhanden" behandelt werden: sonst sieht
   *  ein Lesefehler aus wie ein leerer Papierkorb. */
  unreadable: string[];
  /** eine zeile pro geprüfter library, unabhängig vom ergebnis */
  libraries: TrashLibraryStatus[];
}

const TRASH_NAME_RE = /^(compatdata|shadercache)_(\d+)_(\d+)$/;

/** zerlegt einen papierkorb-verzeichnisnamen; null = unbekanntes muster.
 *  Die abbruch-gründe bleiben in derselben reihenfolge wie in der schleife. */
function parseTrashName(
  name: string,
): { type: "compatdata" | "shadercache"; appId: number; trashedAt: number } | null {
  const match = TRASH_NAME_RE.exec(name);
  if (!match) return null;
  const [, typeRaw, appIdRaw, msRaw] = match;
  if (typeRaw === undefined || appIdRaw === undefined || msRaw === undefined) return null;
  // fail-closed statt `as`-cast: die regex-gruppe ist heute einer der beiden
  // typen, die prüfung hält den cast aus dem code (K-14).
  if (typeRaw !== "compatdata" && typeRaw !== "shadercache") return null;

  // Riesige Ziffernfolgen und 0 sind im Zeitstempelteil
  // nie gültige unix-ms (appId-guard steckt in parseSafeAppId)
  const appId = parseSafeAppId(appIdRaw);
  const trashedAt = Number.parseInt(msRaw, 10);
  if (appId === null || !Number.isSafeInteger(trashedAt) || trashedAt <= 0) return null;

  return { type: typeRaw, appId, trashedAt };
}

export async function findTrashEntries(
  libraries: readonly string[],
  system: Pick<System, "listTrashEntries">,
): Promise<TrashScanResult> {
  const entries: TrashEntry[] = [];
  const unknown: string[] = [];
  const unreadable: string[] = [];
  const status: TrashLibraryStatus[] = [];
  const seenDirs = new Map<string, string>();

  for (const lib of libraries) {
    let listing: TrashListing;
    try {
      // WARUM über rust und nicht per fs.readDir: der fs-scope des webviews wird
      // per glob (`<library>/**`) vergeben und erfasst ein verzeichnis mit
      // führendem punkt nicht zuverlässig. `.protium-trash` war in externen
      // libraries deshalb unlesbar, die app zeigte einen leeren papierkorb,
      // obwohl prefixes darin lagen. rust hat keinen webview-scope.
      listing = await system.listTrashEntries(lib);
    } catch (e) {
      status.push({
        library: lib,
        dir: "",
        present: true,
        count: 0,
        error: parseError(e).code,
      });
      unreadable.push(lib);
      continue;
    }

    const firstLib = seenDirs.get(listing.dir); // zwei libraries, ein realpath
    if (firstLib !== undefined) {
      // auch für das duplikat eine statuszeile: der nutzer sieht sonst eine
      // zeile weniger als libraries vorhanden sind, ohne erklärung.
      status.push({
        library: lib,
        dir: listing.dir,
        present: listing.present,
        count: 0,
        duplicateOf: firstLib,
      });
      continue;
    }
    seenDirs.set(listing.dir, lib);

    if (!listing.present) {
      status.push({ library: lib, dir: listing.dir, present: false, count: 0 });
      continue;
    }

    let count = 0;
    for (const entry of listing.entries) {
      // claim-reste einer abgebrochenen löschung sind weder eintrag noch
      // `unknown`; `findIncompleteDeletions` (cleanup.ts) meldet sie bereits.
      if (entry.name.startsWith(DELETE_CLAIM_PREFIX)) continue;

      // pfad aus dem verzeichnis des backends bauen, nicht selbst joinen, sonst
      // zeigt die UI einen anderen ort als den, der gelesen wurde
      const fullPath = paths.trashEntryIn(listing.dir, entry.name);
      const parsed = parseTrashName(entry.name);

      if (parsed === null) {
        unknown.push(fullPath);
        continue;
      }

      if (!entry.isDirectory || entry.isSymlink) {
        unknown.push(fullPath);
        continue;
      }

      entries.push({
        path: fullPath,
        library: lib,
        name: entry.name,
        type: parsed.type,
        appId: parsed.appId,
        trashedAt: parsed.trashedAt,
      });
      count++;
    }

    status.push({ library: lib, dir: listing.dir, present: true, count });
  }

  return { entries, unknown, unreadable, libraries: status };
}
