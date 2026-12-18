// Reiner Snapshot-Vergleich zwischen zwei lokalen Scans (INV-5: UI-frei).
// Datenschutz: launchOptions, steamRoot und steamUserId werden nie im Klartext
// im Cache abgelegt, sondern als domänengetrennte SHA-256-Hex-Hashes.

import { isRecord } from "./guards.js";
import type { Cache } from "./ports.js";
import { sha256Hex } from "./sha256.js";
import {
  asCompatConfigStatus,
  asCompatToolSource,
  asLaunchConfigStatus,
  type CompatConfigStatus,
  type CompatToolSource,
  type LaunchConfigStatus,
  type ScanResult,
} from "./types.js";

export { sha256Hex };
export const SCAN_SNAPSHOT_CACHE_KEY = "scan-snapshot:v1";

const HEX_64_RE = /^[0-9a-f]{64}$/;

export function hashLaunchOptions(launchOptions: string | undefined): string {
  return sha256Hex(`protium:launch:v1:${launchOptions ?? ""}`);
}

export function hashEnvironment(steamRoot: string, steamUserId: string | null): string {
  return sha256Hex(`protium:env:v1:${steamRoot}\0${steamUserId ?? ""}`);
}

export interface ScanSnapshotGame {
  compatTool: string;
  compatToolSource: CompatToolSource;
  launchOptionsHash: string;
}

export interface ScanSnapshotV1 {
  v: 1;
  scannedAt: number;
  environmentHash: string;
  compatConfigStatus: CompatConfigStatus;
  launchConfigStatus: LaunchConfigStatus;
  defaultCompatTool: string | null;
  games: Record<string, ScanSnapshotGame>;
}

export type ScanChangeEntry =
  | { kind: "default-compat-tool"; before: string | null; after: string | null }
  | { kind: "compat-tool"; appId: number; gameName: string; before: string; after: string }
  | { kind: "launch-options"; appId: number; gameName: string };

export type ScanDiffState =
  | "baseline"
  | "environment-changed"
  | "compared"
  | "config-unavailable"
  | "unavailable";

export interface ScanDiffResult {
  state: ScanDiffState;
  comparedAt: number | null;
  changes: ScanChangeEntry[];
}

export interface OwnWritePatch {
  /** app-scoped patch; fehlt bei einem globalen Standard-Patch. */
  appId?: number;
  compatTool?: { value: string; source: CompatToolSource };
  launchOptions?: string;
  /** globaler Standard (`CompatToolMapping["0"]`); `null` entfernt ihn. */
  globalDefaultCompatTool?: string | null;
}

export function buildScanSnapshot(result: ScanResult, scannedAt: number): ScanSnapshotV1 {
  const games: Record<string, ScanSnapshotGame> = {};
  for (const g of result.games) {
    games[String(g.appId)] = {
      compatTool: g.compatTool,
      compatToolSource: g.compatToolSource,
      launchOptionsHash: hashLaunchOptions(g.launchOptions),
    };
  }
  return {
    v: 1,
    scannedAt,
    environmentHash: hashEnvironment(result.steamRoot, result.steamUserId),
    compatConfigStatus: result.compatConfigStatus,
    launchConfigStatus: result.launchConfigStatus,
    defaultCompatTool: result.defaultCompatTool,
    games,
  };
}

export function parseScanSnapshot(raw: string | null): ScanSnapshotV1 | null {
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!isRecord(parsed) || parsed.v !== 1) return null;
    if (typeof parsed.scannedAt !== "number" || !Number.isFinite(parsed.scannedAt)) return null;
    if (typeof parsed.environmentHash !== "string" || !HEX_64_RE.test(parsed.environmentHash)) {
      return null;
    }
    const compatStatus = asCompatConfigStatus(parsed.compatConfigStatus);
    const launchStatus = asLaunchConfigStatus(parsed.launchConfigStatus);
    if (compatStatus === "unknown" || launchStatus === "unknown") return null;
    if (parsed.defaultCompatTool !== null && typeof parsed.defaultCompatTool !== "string") {
      return null;
    }
    if (!isRecord(parsed.games)) return null;
    const games: Record<string, ScanSnapshotGame> = {};
    for (const [id, entry] of Object.entries(parsed.games)) {
      if (!isRecord(entry) || typeof entry.compatTool !== "string") return null;
      if (typeof entry.launchOptionsHash !== "string" || !HEX_64_RE.test(entry.launchOptionsHash)) {
        return null;
      }
      games[id] = {
        compatTool: entry.compatTool,
        compatToolSource: asCompatToolSource(entry.compatToolSource),
        launchOptionsHash: entry.launchOptionsHash,
      };
    }
    return {
      v: 1,
      scannedAt: parsed.scannedAt,
      environmentHash: parsed.environmentHash,
      compatConfigStatus: compatStatus,
      launchConfigStatus: launchStatus,
      defaultCompatTool: parsed.defaultCompatTool,
      games,
    };
  } catch {
    return null;
  }
}

export function diffScanSnapshots(
  previous: ScanSnapshotV1 | null,
  currentResult: ScanResult,
  now = Date.now(),
): { nextSnapshot: ScanSnapshotV1; diff: ScanDiffResult } {
  const nextSnapshot = buildScanSnapshot(currentResult, now);
  if (previous === null) {
    return { nextSnapshot, diff: { state: "baseline", comparedAt: null, changes: [] } };
  }
  if (previous.environmentHash !== nextSnapshot.environmentHash) {
    return {
      nextSnapshot,
      diff: { state: "environment-changed", comparedAt: null, changes: [] },
    };
  }
  const canCompareCompat =
    previous.compatConfigStatus === "available" && nextSnapshot.compatConfigStatus === "available";
  const canCompareLaunch =
    previous.launchConfigStatus === "available" && nextSnapshot.launchConfigStatus === "available";
  if (!canCompareCompat && !canCompareLaunch) {
    return {
      nextSnapshot,
      diff: { state: "config-unavailable", comparedAt: previous.scannedAt, changes: [] },
    };
  }

  const changes: ScanChangeEntry[] = [];
  if (canCompareCompat && previous.defaultCompatTool !== nextSnapshot.defaultCompatTool) {
    changes.push({
      kind: "default-compat-tool",
      before: previous.defaultCompatTool,
      after: nextSnapshot.defaultCompatTool,
    });
  }
  const sortedGames = [...currentResult.games].sort((a, b) => a.appId - b.appId);
  for (const g of sortedGames) {
    const key = String(g.appId);
    const prevGame = previous.games[key];
    const currGame = nextSnapshot.games[key];
    if (!prevGame || !currGame) continue;
    if (canCompareCompat && prevGame.compatTool !== currGame.compatTool) {
      changes.push({
        kind: "compat-tool",
        appId: g.appId,
        gameName: g.name,
        before: prevGame.compatTool,
        after: currGame.compatTool,
      });
    }
    if (canCompareLaunch && prevGame.launchOptionsHash !== currGame.launchOptionsHash) {
      changes.push({ kind: "launch-options", appId: g.appId, gameName: g.name });
    }
  }
  return {
    nextSnapshot,
    diff: { state: "compared", comparedAt: previous.scannedAt, changes },
  };
}

export function applyOwnWriteToSnapshot(
  snapshot: ScanSnapshotV1,
  environmentHash: string,
  patch: OwnWritePatch,
): ScanSnapshotV1 | null {
  if (snapshot.environmentHash !== environmentHash) return null;
  if (patch.globalDefaultCompatTool !== undefined) {
    const defaultCompatTool = patch.globalDefaultCompatTool;
    if (snapshot.compatConfigStatus !== "available") {
      return { ...snapshot, defaultCompatTool };
    }
    const games: Record<string, ScanSnapshotGame> = {};
    for (const [key, entry] of Object.entries(snapshot.games)) {
      games[key] =
        entry.compatToolSource === "explicit"
          ? entry
          : {
              ...entry,
              compatTool: "default",
              compatToolSource: defaultCompatTool === null ? "unavailable" : "default",
            };
    }
    return { ...snapshot, defaultCompatTool, games };
  }
  if (patch.appId === undefined) return null;
  const key = String(patch.appId);
  const existing = snapshot.games[key];
  if (!existing) return null;
  return {
    ...snapshot,
    games: {
      ...snapshot.games,
      [key]: {
        compatTool: patch.compatTool ? patch.compatTool.value : existing.compatTool,
        compatToolSource: patch.compatTool ? patch.compatTool.source : existing.compatToolSource,
        launchOptionsHash:
          patch.launchOptions !== undefined
            ? hashLaunchOptions(patch.launchOptions)
            : existing.launchOptionsHash,
      },
    },
  };
}

const UNAVAILABLE_DIFF: ScanDiffResult = { state: "unavailable", comparedAt: null, changes: [] };

const cacheWriteQueues = new WeakMap<Cache, Promise<void>>();

/** serialisiert alle Lese-/Schreibvorgänge auf demselben `Cache`-Objekt, damit
 *  Snapshot-Persistierung und Own-Write-Patches sich nie gegenseitig überholen. */
function enqueueCacheTask<T>(cache: Cache, task: () => Promise<T>): Promise<T> {
  const previous = cacheWriteQueues.get(cache) ?? Promise.resolve();
  const next = previous.then(task, task);
  cacheWriteQueues.set(
    cache,
    next.then(
      () => undefined,
      () => undefined,
    ),
  );
  return next;
}

export async function compareAndPersistScanSnapshot(
  cache: Cache,
  result: ScanResult,
  now: () => number = Date.now,
  options?: { shouldPersist?: () => boolean },
): Promise<ScanDiffResult> {
  if (typeof cache?.get !== "function" || typeof cache?.set !== "function") {
    return UNAVAILABLE_DIFF;
  }
  return enqueueCacheTask(cache, async () => {
    try {
      const previous = parseScanSnapshot(await cache.get(SCAN_SNAPSHOT_CACHE_KEY));
      // erst nach dem asynchronen cache.get prüfen: ein inzwischen abgelöster
      // lauf darf den snapshot nicht mehr schreiben. vorher ist die prüfung
      // unobservierbar, weil zwischen ihr und dem get nichts passiert.
      if (options?.shouldPersist && !options.shouldPersist()) {
        return UNAVAILABLE_DIFF;
      }
      const { nextSnapshot, diff } = diffScanSnapshots(previous, result, now());
      await cache.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(nextSnapshot));
      return diff;
    } catch {
      return UNAVAILABLE_DIFF;
    }
  });
}

/** Ein Cache-Lese-/Schreiblauf für beliebig viele Patches (F3 Bulk): jede
 *  Änderung wird auf den zuletzt berechneten Stand angewandt, geschrieben wird
 *  höchstens einmal. Parallele Aufrufe auf demselben Cache werden serialisiert. */
export async function recordOwnWritesInCache(
  cache: Cache,
  steamRoot: string,
  steamUserId: string | null,
  patches: readonly OwnWritePatch[],
): Promise<void> {
  if (patches.length === 0) return;
  if (typeof cache?.get !== "function" || typeof cache?.set !== "function") return;
  await enqueueCacheTask(cache, async () => {
    try {
      const snapshot = parseScanSnapshot(await cache.get(SCAN_SNAPSHOT_CACHE_KEY));
      if (!snapshot) return;
      const environmentHash = hashEnvironment(steamRoot, steamUserId);
      let current = snapshot;
      let changed = false;
      for (const patch of patches) {
        const updated = applyOwnWriteToSnapshot(current, environmentHash, patch);
        if (updated) {
          current = updated;
          changed = true;
        }
      }
      if (changed) {
        await cache.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(current));
      }
    } catch {
      // cache-fehler darf einen abgeschlossenen steam-write nicht beeinträchtigen
    }
  });
}

export async function recordOwnWriteInCache(
  cache: Cache,
  steamRoot: string,
  steamUserId: string | null,
  patch: OwnWritePatch,
): Promise<void> {
  await recordOwnWritesInCache(cache, steamRoot, steamUserId, [patch]);
}
