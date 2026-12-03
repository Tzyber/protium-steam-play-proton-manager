import { defineStore } from "pinia";
import { ProtiumError, SteamRunningError } from "../../core/errors";
import { errText, parseError } from "../../core/errtext";
import type { CompatToolBulkEntry, LaunchOptionsBulkEntry, WriteResult } from "../../core/ports";
import { recordOwnWriteInCache, recordOwnWritesInCache } from "../../core/scanDiff";
import type { CompatToolSource, ScanResult } from "../../core/types";
import { logError, logEvent } from "../diagnostics";
import { t } from "../i18n";
import { ports } from "../ports";
import { useScanStore } from "./scanStore";

/** Backend-Fehler auf Typen mappen. Der Fehlercode ist der Vertrag; strukturierte
 *  `{ code, detail }`-Objekte aus Rust bleiben als `ProtiumError` erhalten. */
function mapWriteError(e: unknown): never {
  const parsed = parseError(e);
  if (parsed.code === "steam-running") {
    logEvent("warn", "Steam-Write abgelehnt: steam-running");
    throw new SteamRunningError();
  }
  logError("Steam-Write fehlgeschlagen", e);
  if (e instanceof Error) throw e;
  if (parsed.code !== "unknown") {
    throw new ProtiumError(parsed.kind, parsed.code, parsed.message, parsed.detail);
  }
  throw new Error(errText(e));
}

function normalizeToolName(name: string | null): string | null {
  return name === null || name === "default" ? null : name;
}

/**
 * Ein Write läuft gegen den beim Aufruf gelesenen Scan (root/account). Ein
 * zwischenzeitlicher Rescan ersetzt `scan.result`; dann gehört der
 * geschriebene Wert nicht mehr in den neuen Snapshot, sonst zeigte die
 * Oberfläche in einem neuen Snapshot eine Änderung, die im alten Environment
 * geschrieben wurde (N6).
 */
function isSameSnapshot(snapshot: unknown, generation: number): boolean {
  const scan = useScanStore();
  return (
    scan.status !== "scanning" && scan.result === snapshot && scan.scanGeneration === generation
  );
}

interface GameConfigPatchItem {
  appId: number;
  patch: { launchOptions?: string; compatTool?: string };
}

async function applyPatchesOrRescan(
  snapshot: ScanResult,
  generation: number,
  items: readonly GameConfigPatchItem[],
  changedLog: string,
  globalDefaultCompatTool?: string | null,
): Promise<void> {
  const scan = useScanStore();
  const current = scan.result;
  const sameEnvironment =
    scan.status !== "scanning" &&
    current !== null &&
    current.steamRoot === snapshot.steamRoot &&
    current.steamUserId === snapshot.steamUserId;
  const globalStateUsable =
    globalDefaultCompatTool === undefined ||
    (current !== null && current.compatConfigStatus === "available");
  if ((isSameSnapshot(snapshot, generation) || sameEnvironment) && globalStateUsable) {
    for (const item of items) {
      scan.applyGameConfig(item.appId, item.patch);
    }
    if (globalDefaultCompatTool !== undefined) {
      scan.applyGlobalDefaultCompatTool(globalDefaultCompatTool);
    }
    return;
  }
  logEvent("info", changedLog);
  await scan.runScan();
}

function compatToolSourceFor(snapshot: ScanResult, internalName: string | null): CompatToolSource {
  if (internalName !== null) return "explicit";
  return snapshot.defaultCompatTool === null ? "unavailable" : "default";
}

async function withBulkLock<T>(store: { bulkWriting: boolean }, run: () => Promise<T>): Promise<T> {
  if (store.bulkWriting) {
    return mapWriteError(new ProtiumError("blocked", "bulk-busy", "bulk-busy"));
  }
  store.bulkWriting = true;
  try {
    return await run();
  } catch (e: unknown) {
    return mapWriteError(e);
  } finally {
    store.bulkWriting = false;
  }
}

// Einziger Weg von der UI zu Steam-Dateien; das Write-Gate liegt im Backend.
export const useConfigStore = defineStore("config", {
  state: () => ({
    /** sperrt parallele Bulk- und Global-Default-Schreibvorgänge in UI und Store. */
    bulkWriting: false,
  }),
  actions: {
    /** wirft (z. B. SteamRunningError), der drawer zeigt die meldung an. */
    async saveLaunchOptions(appId: number, value: string): Promise<WriteResult> {
      const scan = useScanStore();
      const snapshot = scan.result;
      const generation = scan.scanGeneration;
      try {
        // Absichtsfehler liegen bewusst im try: als ProtiumError tragen sie
        // ihren code (B1, formatError zeigt den gepflegten text statt
        // "unbekannt"), und mapWriteError protokolliert sie wie jeden anderen
        // schreibfehler (N-3).
        if (!snapshot) {
          throw new ProtiumError("not-found", "no-scan-result", t("errors.noScanResult"));
        }
        if (!snapshot.steamUserId) {
          throw new ProtiumError("not-found", "no-steam-account", t("errors.noSteamAccount"));
        }
        const r = await ports.system.saveLaunchOptions(
          snapshot.steamRoot,
          snapshot.steamUserId,
          appId,
          value,
        );
        if (r === "written") {
          await recordOwnWriteInCache(ports.cache, snapshot.steamRoot, snapshot.steamUserId, {
            appId,
            launchOptions: value,
          });
          await applyPatchesOrRescan(
            snapshot,
            generation,
            [{ appId, patch: { launchOptions: value } }],
            "Startoptionen geschrieben, Snapshot hat sich geändert",
          );
        }
        return r;
      } catch (e: unknown) {
        return mapWriteError(e);
      }
    },

    /**
     * setzt das proton/compat-tool für ein spiel.
     * internalName === null → mapping entfernen (standard/globaler default).
     */
    async saveCompatTool(appId: number, internalName: string | null): Promise<WriteResult> {
      const scan = useScanStore();
      const snapshot = scan.result;
      const generation = scan.scanGeneration;
      const normalized = normalizeToolName(internalName);
      try {
        // siehe saveLaunchOptions: code-tragender Absichtsfehler im try.
        if (!snapshot) {
          throw new ProtiumError("not-found", "no-scan-result", t("errors.noScanResult"));
        }
        const r = await ports.system.saveCompatTool(snapshot.steamRoot, appId, normalized);
        if (r === "written") {
          await recordOwnWriteInCache(ports.cache, snapshot.steamRoot, snapshot.steamUserId, {
            appId,
            compatTool: {
              value: normalized ?? "default",
              source: compatToolSourceFor(snapshot, normalized),
            },
          });
          await applyPatchesOrRescan(
            snapshot,
            generation,
            [{ appId, patch: { compatTool: normalized ?? "default" } }],
            "Compat-Tool geschrieben, Snapshot hat sich geändert",
          );
        }
        return r;
      } catch (e: unknown) {
        return mapWriteError(e);
      }
    },

    saveCompatToolsBulk(entries: CompatToolBulkEntry[]): Promise<WriteResult> {
      return withBulkLock(this, async () => {
        const scan = useScanStore();
        const snapshot = scan.result;
        const generation = scan.scanGeneration;
        if (!snapshot) {
          throw new ProtiumError("not-found", "no-scan-result", t("errors.noScanResult"));
        }
        if (entries.length === 0) return "unchanged";
        const normalizedEntries = entries.map((entry) => ({
          appId: entry.appId,
          toolName: normalizeToolName(entry.toolName),
        }));
        const r = await ports.system.saveCompatToolsBulk(snapshot.steamRoot, normalizedEntries);
        if (r === "written") {
          await recordOwnWritesInCache(
            ports.cache,
            snapshot.steamRoot,
            snapshot.steamUserId,
            normalizedEntries.map((entry) => ({
              appId: entry.appId,
              compatTool: {
                value: entry.toolName ?? "default",
                source: compatToolSourceFor(snapshot, entry.toolName),
              },
            })),
          );
          await applyPatchesOrRescan(
            snapshot,
            generation,
            normalizedEntries.map((entry) => ({
              appId: entry.appId,
              patch: { compatTool: entry.toolName ?? "default" },
            })),
            "Bulk-Compat-Tools geschrieben, Snapshot hat sich geändert",
          );
        }
        return r;
      });
    },

    /** setzt oder entfernt den globalen Proton-Standard (nicht-explizite Spiele folgen). */
    saveGlobalDefaultCompatTool(toolName: string | null): Promise<WriteResult> {
      return withBulkLock(this, async () => {
        const scan = useScanStore();
        const snapshot = scan.result;
        const generation = scan.scanGeneration;
        const normalized = normalizeToolName(toolName);
        if (!snapshot) {
          throw new ProtiumError("not-found", "no-scan-result", t("errors.noScanResult"));
        }
        const r = await ports.system.saveGlobalDefaultCompatTool(snapshot.steamRoot, normalized);
        if (r === "written") {
          await recordOwnWritesInCache(ports.cache, snapshot.steamRoot, snapshot.steamUserId, [
            { globalDefaultCompatTool: normalized },
          ]);
          await applyPatchesOrRescan(
            snapshot,
            generation,
            [],
            "Globaler Proton-Standard geschrieben, Snapshot hat sich geändert",
            normalized,
          );
        }
        return r;
      });
    },

    saveLaunchOptionsBulk(entries: LaunchOptionsBulkEntry[]): Promise<WriteResult> {
      return withBulkLock(this, async () => {
        const scan = useScanStore();
        const snapshot = scan.result;
        const generation = scan.scanGeneration;
        if (!snapshot) {
          throw new ProtiumError("not-found", "no-scan-result", t("errors.noScanResult"));
        }
        if (!snapshot.steamUserId) {
          throw new ProtiumError("not-found", "no-steam-account", t("errors.noSteamAccount"));
        }
        if (entries.length === 0) return "unchanged";
        const r = await ports.system.saveLaunchOptionsBulk(
          snapshot.steamRoot,
          snapshot.steamUserId,
          entries,
        );
        if (r === "written") {
          await recordOwnWritesInCache(
            ports.cache,
            snapshot.steamRoot,
            snapshot.steamUserId,
            entries.map((entry) => ({
              appId: entry.appId,
              launchOptions: entry.launchOptions,
            })),
          );
          await applyPatchesOrRescan(
            snapshot,
            generation,
            entries.map((entry) => ({
              appId: entry.appId,
              patch: { launchOptions: entry.launchOptions },
            })),
            "Bulk-Startoptionen geschrieben, Snapshot hat sich geändert",
          );
        }
        return r;
      });
    },
  },
});
