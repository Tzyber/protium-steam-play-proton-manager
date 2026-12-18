// Reiner Abgleich eines Backups gegen den aktuellen Scan (F2): liefert nur
// abweichende Werte, aus denen der Dialog die Write-Gate-Aufrufe baut.
// INV-5: keine UI-Typen, keine Ports-Aufrufe; Eingaben kommen vom Aufrufer.

import { steamUsableTools } from "./compatTools.js";
import { isCanonicalAccountId, parseSafeAppId } from "./guards.js";
import type { ConfigBackupValues } from "./ports.js";
import type { Game, ScanResult } from "./types.js";

/** interner Wert für "kein explizites Mapping" (gleiche Konvention wie der
 *  Schreibpfad: `toolName: null` wird im Store als "default" dargestellt). */
const NO_EXPLICIT_MAPPING = "default";

export interface BackupDiffRow {
  appId: number;
  /** Spielname; AppID-String, wenn das Spiel nicht (mehr) installiert ist. */
  name: string;
  currentValue: string;
  backupValue: string;
  /** Spiel fehlt im aktuellen Scan; der Wert ist wiederherstellbar, aber die
   *  aktuelle Belegung ist unbekannt. */
  unknownApp: boolean;
  /** nur compat: das Backup-Tool ist nicht mehr installiert; das Backend
   *  lehnt das Zurückspielen fail-closed ab (UNKNOWN_TOOL). */
  toolMissing: boolean;
}

export interface BackupGlobalDefaultDiff {
  currentValue: string | null;
  backupValue: string | null;
  changed: boolean;
  toolMissing: boolean;
}

export interface BackupDiffResult {
  /** nur tatsächlich abweichende Zeilen, nach AppID aufsteigend. */
  rows: BackupDiffRow[];
  /** Diff des globalen Standards; nur bei config-Backups gesetzt. */
  globalDefault: BackupGlobalDefaultDiff | null;
  /** C-3: localconfig-Backup eines fremden Accounts; es gibt nichts
   *  Zurückspielbares. */
  accountMismatch: boolean;
  /** INV-2 / Q3: aktuelle Config-Lage ist unklar/unlesbar; kein Schein-Diff. */
  configUnavailable: boolean;
}

function explicitCompatValue(game: Game | undefined): string {
  if (!game) return "";
  return game.compatToolSource === "explicit" ? game.compatTool : NO_EXPLICIT_MAPPING;
}

function availableTools(scan: ScanResult): Set<string> {
  const names = new Set<string>();
  for (const tool of steamUsableTools(scan.compatToolsInstalled)) names.add(tool.internalName);
  for (const proton of scan.builtinProtonsInstalled) names.add(proton.internalName);
  return names;
}

function collectCanonicalAppIds(record: Record<string, string>, appIds: Set<number>): void {
  for (const key of Object.keys(record)) {
    const appId = parseSafeAppId(key);
    if (appId !== null && String(appId) === key) appIds.add(appId);
  }
}

/** Compat-Diff über die Vereinigungsmenge der Backup-AppIDs und der Apps mit
 *  explizitem Mapping im Scan. Apps ohne Mapping im Backup bekommen
 *  `backupValue: "default"` (Zurückspielen entfernt das Mapping). */
function buildCompatRows(
  values: Extract<ConfigBackupValues, { kind: "config" }>,
  scan: ScanResult,
  available: ReadonlySet<string>,
): BackupDiffRow[] {
  const gamesByAppId = new Map(scan.games.map((game) => [game.appId, game] as const));
  const appIds = new Set<number>();
  collectCanonicalAppIds(values.compatMappings, appIds);
  for (const game of scan.games) {
    if (game.compatToolSource === "explicit") appIds.add(game.appId);
  }

  const rows: BackupDiffRow[] = [];
  for (const appId of [...appIds].sort((a, b) => a - b)) {
    const game = gamesByAppId.get(appId);
    const rawBackup = values.compatMappings[String(appId)];
    const backupValue =
      rawBackup !== undefined && rawBackup.trim() !== "" ? rawBackup : NO_EXPLICIT_MAPPING;
    const currentValue = explicitCompatValue(game);
    const unknownApp = game === undefined;
    const changed = unknownApp || currentValue !== backupValue;
    if (!changed) continue;
    rows.push({
      appId,
      name: game?.name ?? String(appId),
      currentValue,
      backupValue,
      unknownApp,
      toolMissing: backupValue !== NO_EXPLICIT_MAPPING && !available.has(backupValue),
    });
  }
  return rows;
}

/** Startoptionen-Diff über die Vereinigungsmenge der Backup-AppIDs und der
 *  Apps mit bekannten Startoptionen im Scan. Fehlt der Backup-Eintrag, heißt
 *  Zurückspielen Entfernen (`backupValue: ""`). */
function buildLaunchRows(
  values: Extract<ConfigBackupValues, { kind: "localconfig" }>,
  scan: ScanResult,
): BackupDiffRow[] {
  const gamesByAppId = new Map(scan.games.map((game) => [game.appId, game] as const));
  const appIds = new Set<number>();
  collectCanonicalAppIds(values.launchOptions, appIds);
  for (const game of scan.games) {
    if (game.launchOptions !== undefined) appIds.add(game.appId);
  }

  const rows: BackupDiffRow[] = [];
  for (const appId of [...appIds].sort((a, b) => a - b)) {
    const game = gamesByAppId.get(appId);
    const backupValue = values.launchOptions[String(appId)] ?? "";
    const currentValue = game?.launchOptions ?? "";
    const unknownApp = game === undefined;
    const changed = unknownApp || currentValue !== backupValue;
    if (!changed) continue;
    rows.push({
      appId,
      name: game?.name ?? String(appId),
      currentValue,
      backupValue,
      unknownApp,
      toolMissing: false,
    });
  }
  return rows;
}

/** Baut den Abgleich. Bei einem Account-Mismatch (C-3) oder unklarer
 *  Config-Lage bleibt das Ergebnis leer: die UI blockiert das Zurückspielen. */
export function buildBackupDiff(values: ConfigBackupValues, scan: ScanResult): BackupDiffResult {
  if (values.kind === "localconfig") {
    if (
      !isCanonicalAccountId(scan.steamUserId) ||
      !isCanonicalAccountId(values.accountId) ||
      scan.steamUserId !== values.accountId
    ) {
      return { rows: [], globalDefault: null, accountMismatch: true, configUnavailable: false };
    }
    if (scan.launchConfigStatus !== "available") {
      return { rows: [], globalDefault: null, accountMismatch: false, configUnavailable: true };
    }
    return {
      rows: buildLaunchRows(values, scan),
      globalDefault: null,
      accountMismatch: false,
      configUnavailable: false,
    };
  }
  if (scan.compatConfigStatus !== "available") {
    return { rows: [], globalDefault: null, accountMismatch: false, configUnavailable: true };
  }
  const available = availableTools(scan);
  const backupGlobalDefault =
    values.globalDefault !== null && values.globalDefault.trim() !== ""
      ? values.globalDefault
      : null;
  return {
    rows: buildCompatRows(values, scan, available),
    globalDefault: {
      currentValue: scan.defaultCompatTool,
      backupValue: backupGlobalDefault,
      changed: scan.defaultCompatTool !== backupGlobalDefault,
      toolMissing:
        backupGlobalDefault !== null &&
        backupGlobalDefault !== NO_EXPLICIT_MAPPING &&
        !available.has(backupGlobalDefault),
    },
    accountMismatch: false,
    configUnavailable: false,
  };
}
