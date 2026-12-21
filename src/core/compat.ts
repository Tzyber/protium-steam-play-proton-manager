import { DELETE_CLAIM_PREFIX } from "./cleanup.js";
import type { CompatToolMapping } from "./compatTools.js";
import { readToolVdf, usedBy } from "./compatTools.js";
import { errText, parseError } from "./errtext.js";
import { validNonNegativeInteger } from "./guards.js";
import { paths } from "./paths.js";
import type { DirEntry, FileSystem, PathIdentity, System } from "./ports.js";
import type { CompatTool, ReadFailedCounts, ScanWarning } from "./types.js";

/** präfix der temporären extraktionsverzeichnisse: entsteht beim entpacken in
 *  `extract.rs` und wird erst nach abschluss umbenannt (auf rust-seite
 *  geteilt über `steam_layout::EXTRACT_PREFIX`, gepinnt in
 *  `mirrored-constants.test.ts`). liegengebliebene reste prüft `ge_install.rs`
 *  und meldet den installationspfad bereits als `INCOMPLETE`, weshalb der
 *  compat-scan sie still überspringt. */
export const EXTRACT_TEMP_PREFIX = ".protium-extract-";

interface CompatToolScanResult {
  tools: CompatTool[];
  warnings: ScanWarning[];
  counts: ReadFailedCounts;
}

/** eine warnung des compat-scans, ohne zähler: für belegte zustände, die kein
 *  lesefehler sind (z. b. ein ordner ohne nutzbare tool-vdf). */
function warnCompatTool(
  warnings: ScanWarning[],
  reason: Extract<ScanWarning, { type: "compat-tool" }>["reason"],
  detail: string,
  dir: string,
  toolName?: string,
): void {
  warnings.push({ type: "compat-tool", directory: dir, toolName, reason, detail });
}

/** ein fehlgeschlagener schritt erzeugt immer dieselbe form: zähler hoch und
 *  eine warnung mit grund. die warnungsform lebt in `warnCompatTool`, damit
 *  warnende und fehlgeschlagene fälle nicht auseinanderlaufen. */
function failCompatTool(
  warnings: ScanWarning[],
  counts: ReadFailedCounts,
  reason: Extract<ScanWarning, { type: "compat-tool" }>["reason"],
  detail: string,
  dir: string,
  toolName?: string,
): void {
  counts.failed += 1;
  warnCompatTool(warnings, reason, detail, dir, toolName);
}

/** wertet ein compat-tool-verzeichnis aus: existenz, kanonische identität gegen
 *  ein bereits gesehenes (symlink-)verzeichnis und die einträge selbst. liefert
 *  `null`, wenn der ordner fehlt, unlesbar ist oder ein duplikat ist. */
async function readCompatDirEntries(
  fs: FileSystem,
  system: Pick<System, "pathIdentity">,
  dir: string,
  seenDirs: Set<string>,
  warnings: ScanWarning[],
  counts: ReadFailedCounts,
): Promise<DirEntry[] | null> {
  let present: boolean;
  try {
    present = await fs.exists(dir);
  } catch (e) {
    failCompatTool(warnings, counts, "directory-unreadable", errText(e), dir);
    return null;
  }
  if (!present) return null;

  // `pathIdentity` rejectet, wenn die datei nicht erreichbar ist (ports.ts):
  // die warnung trägt den klassifizierten code statt eines stillen leerwerts.
  let identity: PathIdentity;
  try {
    identity = await system.pathIdentity(dir);
  } catch (e) {
    failCompatTool(warnings, counts, "path-identity", parseError(e).code, dir);
    return null;
  }
  const identityKeys = [`path:${identity.realpath}`, `inode:${identity.dev}:${identity.ino}`];
  if (identityKeys.some((key) => seenDirs.has(key))) return null;
  for (const key of identityKeys) seenDirs.add(key); // symlink-duplikat

  try {
    return await fs.readDir(dir);
  } catch (e) {
    failCompatTool(
      warnings,
      counts,
      "directory-unreadable",
      `compat directory "${dir}" not readable: ${errText(e)}`,
      dir,
    );
    return null;
  }
}

/** wertet einen verzeichnis-eintrag als tool aus: vdf-name, größe. liefert
 *  `null` bei symlink, fehlendem verzeichnisflag oder vdf-fehler. eine
 *  fehlgeschlagene größenmessung bleibt im inventar (größe unbekannt). */
async function readCompatToolInfo(
  fs: FileSystem,
  system: Pick<System, "dirSize">,
  dir: string,
  entry: DirEntry,
  warnings: ScanWarning[],
  counts: ReadFailedCounts,
): Promise<{
  name: string;
  internalName: string;
  displayName: string;
  sizeBytes?: number;
  steamUsable: boolean;
} | null> {
  if (entry.isSymlink) {
    // ein symlink in compatibilitytools.d kann nach ausserhalb zeigen und
    // wird deshalb nicht als Tool geführt und als Warnung gemeldet,
    // sonst verschwindet ein sichtbares verzeichnis ohne erklärung.
    failCompatTool(
      warnings,
      counts,
      "symlink",
      `"${entry.name}" in ${dir} is a symlink, skipped`,
      dir,
      entry.name,
    );
    return null;
  }
  if (!entry.isDirectory) return null;
  const name = entry.name;
  let internalName = name;
  let displayName = name;
  let steamUsable = true;
  const vdfPath = paths.compatToolVdfIn(dir, name);
  let hasVdf: boolean;
  try {
    hasVdf = await fs.exists(vdfPath);
  } catch (e) {
    failCompatTool(warnings, counts, "vdf-unreadable", errText(e), dir, name);
    return null;
  }
  if (hasVdf) {
    let text: string;
    try {
      text = await fs.readTextFile(vdfPath);
    } catch (e) {
      failCompatTool(warnings, counts, "vdf-unreadable", errText(e), dir, name);
      return null;
    }
    let hasEntry: boolean;
    try {
      ({ internalName, displayName, hasEntry } = readToolVdf(text, name));
    } catch (e) {
      failCompatTool(warnings, counts, "vdf-invalid", errText(e), dir, name);
      return null;
    }
    if (!hasEntry) {
      // ein bekannter, unbrauchbarer ordner ist kein lesefehler: warning ohne
      // zähler, sonst kippt die coverage fälschlich auf `incomplete`.
      warnCompatTool(
        warnings,
        "vdf-missing",
        `compatibilitytool.vdf in "${dir}/${name}" has no compat_tools entry`,
        dir,
        name,
      );
      steamUsable = false;
    }
  } else {
    // ohne compatibilitytool.vdf ignoriert steam den ordner; im manager bleibt
    // er mit seiner gemessenen größe sichtbar und löschbar, weil der zustand
    // belegt ist. deshalb nur eine warnung ohne zähler.
    warnCompatTool(
      warnings,
      "vdf-missing",
      `compatibilitytool.vdf missing in "${dir}/${name}"`,
      dir,
      name,
    );
    steamUsable = false;
  }

  let sizeBytes: number | undefined;
  try {
    const size = await system.dirSize(paths.compatToolDirIn(dir, name));
    if (size.status === "measured") {
      if (validNonNegativeInteger(size.sizeBytes) === null) {
        throw new Error(`invalid size: ${size.sizeBytes}`);
      }
      sizeBytes = size.sizeBytes;
    } else {
      throw new Error(
        size.status === "failed"
          ? (size.detail ?? "size measurement failed")
          : "path disappeared during size measurement",
      );
    }
  } catch (e) {
    failCompatTool(warnings, counts, "size-unreadable", errText(e), dir, name);
    // tool bleibt im inventar: internalName/displayName sind bekannt, nur
    // die größe nicht. ein unvollständiges inventar darf später keinen
    // falschen tool-not-recognized erzeugen (protoncheck.ts).
  }

  return { name, internalName, displayName, sizeBytes, steamUsable };
}

export async function listCompatTools(
  fs: FileSystem,
  system: Pick<System, "pathIdentity" | "dirSize">,
  steamRoot: string,
  mapping: CompatToolMapping,
  installedAppIds: ReadonlySet<number>,
  systemCompatDirs: readonly string[] = [],
): Promise<CompatToolScanResult> {
  const warnings: ScanWarning[] = [];
  const counts: ReadFailedCounts = { read: 0, failed: 0 };
  const candidateDirs = [paths.compatToolsDir(steamRoot), ...systemCompatDirs];
  const userDir = paths.compatToolsDir(steamRoot);

  const tools: CompatTool[] = [];
  const seenDirs = new Set<string>(); // dedup via canonical path or (dev, ino)
  const seenInternal = new Set<string>(); // dedup tools über internen namen

  for (const dir of candidateDirs) {
    const source: "user" | "system" = dir === userDir ? "user" : "system";
    const entries = await readCompatDirEntries(fs, system, dir, seenDirs, warnings, counts);
    if (entries === null) continue;

    for (const entry of entries) {
      // liegengebliebene extraktionsreste: kein tool, kein zähler, keine
      // warnung. der installer meldet sie als `INCOMPLETE`, hier zählen sie
      // weder in `counts.read` noch als warnung.
      if (entry.name.startsWith(EXTRACT_TEMP_PREFIX)) continue;
      // claim-reste einer abgebrochenen löschung sind keine tools; sie meldet
      // `findIncompleteDeletions` (cleanup.ts) bereits.
      if (entry.name.startsWith(DELETE_CLAIM_PREFIX)) continue;

      const info = await readCompatToolInfo(fs, system, dir, entry, warnings, counts);
      if (info === null) continue;

      if (!info.steamUsable) {
        // unbrauchbare ordner bleiben fürs löschen sichtbar, belegen aber weder
        // `counts.read` noch `seenInternal` (damit kein gültiges system-tool verdeckt wird).
        tools.push({
          name: info.name,
          internalName: info.internalName,
          displayName: info.displayName,
          sizeBytes: info.sizeBytes,
          usedBy: [],
          source,
          steamUsable: false,
        });
        continue;
      }

      counts.read += 1;
      if (seenInternal.has(info.internalName)) continue; // aus höher-priorisierter quelle
      seenInternal.add(info.internalName);
      // nur der interne name: er steht im mapping und im library-filter
      // (uiStore.showLibraryForTool). ein zusätzlicher treffer über den
      // verzeichnisnamen würde spiele zählen, die die library danach nicht zeigt.
      // nur installierte echte spiele: keine stale einträge, kein appId 0,
      // keine non-steam-shortcuts.
      const usedByApps = usedBy(info.internalName, mapping, installedAppIds);
      tools.push({
        name: info.name,
        internalName: info.internalName,
        displayName: info.displayName,
        sizeBytes: info.sizeBytes,
        usedBy: usedByApps,
        source,
        steamUsable: true,
      });
    }
  }
  return { tools, warnings, counts };
}
