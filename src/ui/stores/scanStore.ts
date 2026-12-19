import { defineStore } from "pinia";
import { blocklistMappingNames } from "../../core/blocklist";
import {
  explicitUsedByForNames,
  recomputeToolUsedBy,
  steamUsableTools,
} from "../../core/compatTools";
import { parseError } from "../../core/errtext";
import { hasExternalCompatdata } from "../../core/footprint";
import type { PrefixVersion } from "../../core/ports";
import { evaluatePrefixDrift, type PrefixDriftResult } from "../../core/prefixDrift";
import { deriveProtonCheck } from "../../core/protoncheck";
import { deriveScanCoverage } from "../../core/scan/coverage";
import { scanLocal } from "../../core/scan/local";
import { enrichProtondb } from "../../core/scan/protondb";
import { compareAndPersistScanSnapshot, type ScanDiffResult } from "../../core/scanDiff";
import type { ScanResult } from "../../core/types";
import { logError, logEvent } from "../diagnostics";
import { formatError } from "../formatError";
import { t } from "../i18n";
import { ports } from "../ports";
import { useCleanupStore } from "./cleanupStore";
import { useLibraryStore } from "./libraryStore";
import { useUiStore } from "./uiStore";

export type ScanStatus = "idle" | "scanning" | "done" | "not-found" | "error";
export type PrefixMetaLoadStatus = "idle" | "loading" | "ready" | "unavailable";

const MAX_PREFIX_META_BATCH = 4096;

/** zwischenphase eines laufenden scans. der store hält sie getrennt vom status,
 *  damit die übersetzung erst in der ansicht entsteht (FR-1): ein im store
 *  abgelegter text bliebe sonst in der sprache des scan-zeitpunkts stehen. */
type ScanPhase = "idle" | "finding-steam" | "scanning-library";

// K-01: der ProtonDB-Nachlauf läuft bewusst im Store, nicht in einer
// core-Orchestrierung. Er muss das lokale Resultat sofort anzeigen und den
// Reststatus (protonDbRemaining, Generations-Guard) führen; ein gemeinsames
// scanLibrary würde den Store an einen blockierenden await binden. Deshalb lebt
// die Delay-Konstante genau einmal hier (die frühere Dopplung in scan.ts ist
// mit dieser Datei entfallen).
const PROTONDB_DELAY_MS = 150;

interface State {
  status: ScanStatus;
  scanPhase: ScanPhase;
  _errorSource: { error: unknown } | null;
  result: ScanResult | null;
  scanDiff: ScanDiffResult | null;
  prefixMetaByAppId: Record<number, PrefixVersion>;
  prefixMetaStatus: PrefixMetaLoadStatus;
  elapsedMs: number;
  protonDbRemaining: number;
  protonDbBreakerTripped: boolean;
  scanGeneration: number;
}

// gate ist "nicht unvollständig", nicht "vollständig": auch limited
// (launch-config ambiguous/missing, compat-config missing) beschneidet,
// weil das inventar aus result.games kommt, derselben quelle wie die
// chips. incomplete (fehlende library, manifest-/config-fehler) darf
// filter nicht löschen.
function pruneFiltersForResult(result: ScanResult): void {
  if (deriveScanCoverage(result).state !== "incomplete") {
    useLibraryStore().pruneFilters({
      libraries: result.games.map((g) => g.library),
      compatTools: result.games.map((g) => g.compatTool),
    });
  }
}

export const useScanStore = defineStore("scan", {
  state: (): State => ({
    status: "idle",
    scanPhase: "idle",
    _errorSource: null,
    result: null,
    scanDiff: null,
    prefixMetaByAppId: {},
    prefixMetaStatus: "idle",
    elapsedMs: 0,
    protonDbRemaining: 0,
    protonDbBreakerTripped: false,
    scanGeneration: 0,
  }),
  getters: {
    error: (s): string | null => (s._errorSource ? formatError(s._errorSource.error) : null),
    games: (s) => s.result?.games ?? [],
    warnings: (s) => s.result?.warnings ?? [],
    coverage: (s) => (s.status === "done" && s.result ? deriveScanCoverage(s.result) : null),
    compatTools: (s) => s.result?.compatToolsInstalled ?? [],
    builtinProtons: (s) => s.result?.builtinProtonsInstalled ?? [],
    runtimes: (s) => s.result?.runtimesInstalled ?? [],
    protonChecks: (s) => (s.result ? deriveProtonCheck(s.result) : []),
    protonCheckAppIds(): Set<number> {
      return new Set(this.protonChecks.map((check) => check.appId));
    },
    prefixDrifts(s): Record<number, PrefixDriftResult> {
      const result = s.result;
      if (!result) return {};
      const out: Record<number, PrefixDriftResult> = {};
      for (const game of result.games) {
        out[game.appId] = evaluatePrefixDrift({
          game,
          prefixMeta: s.prefixMetaStatus === "ready" ? s.prefixMetaByAppId[game.appId] : undefined,
          compatConfigStatus: result.compatConfigStatus,
          launchConfigStatus: result.launchConfigStatus,
          defaultCompatTool: result.defaultCompatTool,
          compatToolsInstalled: steamUsableTools(result.compatToolsInstalled),
          builtinProtonsInstalled: result.builtinProtonsInstalled,
        });
      }
      return out;
    },
    prefixDiffersAppIds(): Set<number> {
      const ids = new Set<number>();
      for (const [appId, drift] of Object.entries(this.prefixDrifts)) {
        if (drift.status === "differs") ids.add(Number(appId));
      }
      return ids;
    },
  },
  actions: {
    async runScan() {
      const generation = this.scanGeneration + 1;
      this.scanGeneration = generation;
      useCleanupStore().resetForLibraryScan();
      this.status = "scanning";
      this.scanPhase = "finding-steam";
      this._errorSource = null;
      this.prefixMetaByAppId = {};
      this.prefixMetaStatus = "idle";
      this.elapsedMs = 0;
      this.protonDbRemaining = 0;
      this.protonDbBreakerTripped = false;
      const t0 = performance.now();
      const isCurrent = (result?: ScanResult): boolean =>
        this.scanGeneration === generation && (result === undefined || this.result === result);
      try {
        const environment = await ports.system.discoverSteamEnvironment();
        if (!isCurrent()) return;
        this.scanPhase = "scanning-library";
        const local = await scanLocal(ports, environment);
        if (!isCurrent()) return;
        const previousProtonDb = new Map(
          (this.result?.games ?? [])
            .filter((entry) => entry.protonDb !== null)
            .map((entry) => [entry.appId, entry.protonDb] as const),
        );
        const games = local.games.map((entry) =>
          entry.protonDb === null && previousProtonDb.has(entry.appId)
            ? { ...entry, protonDb: previousProtonDb.get(entry.appId) ?? null }
            : entry,
        );
        this.result = { steamRoot: environment.steamRoot, ...local, games };
        const result = this.result;
        const diff = await compareAndPersistScanSnapshot(ports.cache, result, Date.now, {
          shouldPersist: () => isCurrent(result),
        });
        if (!isCurrent(result)) return;
        this.scanDiff = diff;
        pruneFiltersForResult(result);
        this.status = "done";
        this.scanPhase = "idle";
        logEvent(
          "info",
          `Scan abgeschlossen: ${result.games.length} Spiele, ${result.warnings.length} Warnungen`,
        );
        // Die Oberfläche zeigt vom Warnungs-Detail nur, was als bekannter
        // Fehlercode übersetzbar ist. Der Rohtext bleibt hier im lokalen
        // Protokoll erhalten, sonst wäre die Ursache (z. B. EACCES auf einer
        // Config) nirgends nachvollziehbar (V1).
        for (const warning of result.warnings) {
          if (warning.detail) {
            logEvent("warn", `Scan-Warnung ${warning.type}: ${warning.detail}`);
          }
        }
        this.protonDbRemaining = result.games.length;
        if (result.games.length === 0) {
          this.prefixMetaStatus = "ready";
          return;
        }

        void this.loadPrefixMetadata(result, () => isCurrent(result));

        void enrichProtondb(ports, result.games, PROTONDB_DELAY_MS, {
          shouldApply: () => isCurrent(result),
          onSettled: () => {
            if (!isCurrent(result)) return;
            this.protonDbRemaining = Math.max(0, this.protonDbRemaining - 1);
          },
          onBreakerTripped: () => {
            if (!isCurrent(result)) return;
            this.protonDbBreakerTripped = true;
          },
        })
          // beide pfade: bei fehlern (.catch) und nach abschluss (.then)
          // zählt der zähler auf 0; ohne .catch bliebe er bei einem
          // background-reject hängen.
          .catch(() => {
            if (isCurrent(result)) this.protonDbRemaining = 0;
          })
          .then(() => {
            if (isCurrent(result)) this.protonDbRemaining = 0;
          });
      } catch (e) {
        if (!isCurrent()) return;
        // ein altes ergebnis nach gescheitertem rescan zeigte root und tools,
        // die es so nicht mehr gibt; löschaktionen liefen gegen den alten root.
        this.result = null;
        this.scanDiff = null;
        this.prefixMetaByAppId = {};
        this.prefixMetaStatus = "idle";
        this.protonDbBreakerTripped = false;
        if (parseError(e).code === "steam-not-found") {
          logEvent("info", "Scan: keine Steam-Installation gefunden");
          this.status = "not-found";
          this.scanPhase = "idle";
        } else {
          this.status = "error";
          this.scanPhase = "idle";
          this._errorSource = { error: e };
          useUiStore().showNotification(t("status.scanFailed", { error: formatError(e) }));
          logError("Scan fehlgeschlagen", e);
        }
      } finally {
        if (isCurrent()) this.elapsedMs = Math.round(performance.now() - t0);
      }
    },

    async loadPrefixMetadata(result: ScanResult, isCurrent: () => boolean) {
      if (result.launchConfigStatus !== "available") {
        this.prefixMetaStatus = "unavailable";
        return;
      }
      const entries = result.games
        .filter((g) => !hasExternalCompatdata(g.launchOptions))
        .map((g) => ({ appId: g.appId, library: g.library }));
      if (entries.length === 0) {
        this.prefixMetaStatus = "ready";
        return;
      }
      this.prefixMetaStatus = "loading";
      try {
        const collected: Record<number, PrefixVersion> = {};
        for (let offset = 0; offset < entries.length; offset += MAX_PREFIX_META_BATCH) {
          const chunk = entries.slice(offset, offset + MAX_PREFIX_META_BATCH);
          const batch = await ports.system.readPrefixVersions(chunk);
          if (!isCurrent()) return;
          for (const item of batch) {
            collected[item.appId] = item;
          }
        }
        if (!isCurrent()) return;
        this.prefixMetaByAppId = collected;
        this.prefixMetaStatus = "ready";
      } catch (e) {
        if (!isCurrent()) return;
        this.prefixMetaByAppId = {};
        this.prefixMetaStatus = "unavailable";
        logError("Prefix-Metadaten laden fehlgeschlagen", e);
      }
    },

    /** einzige stelle, die spiel-konfigurationsfelder im scan-result setzt.
     *  kein throw: der write in die steam-datei war erfolgreich, das update
     *  im speicher ist nur ein cache. */
    applyGameConfig(appId: number, patch: { launchOptions?: string; compatTool?: string }) {
      const result = this.result;
      if (!result) return;
      const game = result.games.find((g) => g.appId === appId);
      if (!game) return;
      if (patch.launchOptions !== undefined) game.launchOptions = patch.launchOptions;
      if (patch.compatTool !== undefined) {
        game.compatTool = patch.compatTool;
        game.compatToolSource =
          patch.compatTool === "default"
            ? result.defaultCompatTool === null
              ? "unavailable"
              : "default"
            : "explicit";
        // usedBy der tools folgt dem mapping, nach dem wechsel neu aus den
        // spielen rechnen, sonst zeigt der proton-manager stale zähler.
        recomputeToolUsedBy(result.compatToolsInstalled, result.games);
        for (const builtin of result.builtinProtonsInstalled) {
          const names =
            builtin.appId !== undefined
              ? blocklistMappingNames(builtin.appId)
              : [builtin.internalName];
          builtin.usedBy = explicitUsedByForNames(names, result.games);
        }
        for (const runtime of result.runtimesInstalled) {
          runtime.usedBy = explicitUsedByForNames(
            blocklistMappingNames(runtime.appId),
            result.games,
          );
        }
        pruneFiltersForResult(result);
      }
    },

    /** globaler Standard: nur nicht-explizite Spiele folgen dem neuen Default. */
    applyGlobalDefaultCompatTool(toolName: string | null) {
      const result = this.result;
      if (!result) return;
      result.defaultCompatTool = toolName;
      for (const game of result.games) {
        if (game.compatToolSource === "explicit") continue;
        game.compatTool = "default";
        game.compatToolSource = toolName === null ? "unavailable" : "default";
      }
      pruneFiltersForResult(result);
    },

    /** F6 Prefix-Reset: setzt bekannte Prefix-Metadaten auf missing, damit der
     *  Prefix-Formatstand im Drawer nach dem Verschieben nicht veraltet bleibt. */
    markPrefixMissing(appId: number, library: string) {
      if (this.prefixMetaStatus !== "ready") return;
      this.prefixMetaByAppId = {
        ...this.prefixMetaByAppId,
        [appId]: { appId, library, state: "missing" },
      };
    },
  },
});
