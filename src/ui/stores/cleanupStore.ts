import { defineStore } from "pinia";
import type { IncompleteDeletion, OrphanUnreadable, SteamOwnedPrefix } from "../../core/cleanup";
import {
  type CleanupBlockedFlags,
  cleanupBlockedFlags,
  hasUnreadableOrphanType,
} from "../../core/cleanupGate";
import type { OrphanSaveHint } from "../../core/ports";
import type { CleanupCoverageState } from "../../core/scan/coverage";
import type { TrashEntry, TrashLibraryStatus } from "../../core/trash";
import type { OrphanEntry, ScanResult } from "../../core/types";
import { formatDetail, formatError } from "../formatError";
import { type Key, t } from "../i18n";
import { ports } from "../ports";
import { combineErrors, formatTrashErrors } from "./cleanupHelpers";
import { deleteOrphans, readOrphanNames, scanOrphans } from "./cleanupOrphans";
import { deleteTrashEntries, restoreTrashEntry, scanTrash } from "./cleanupTrash";

export type CleanupErrorSource =
  | { key: Key; params?: Record<string, string | number> }
  | { error: unknown }
  | { prefix: string; inner: CleanupErrorSource }
  | { parts: CleanupErrorSource[] }
  | { kind: "trash-batch"; prepare: CleanupErrorSource[]; execute: CleanupErrorSource[] };

export type OrphanErrorSource = CleanupErrorSource;

function renderCleanupError(source: CleanupErrorSource | null): string | null {
  if (source === null) return null;
  if ("key" in source) return t(source.key, source.params);
  if ("error" in source) return formatError(source.error);
  if ("prefix" in source) {
    const inner = renderCleanupError(source.inner);
    return inner !== null ? `${source.prefix}${inner}` : null;
  }
  if ("kind" in source) {
    const prepare = source.prepare
      .map(renderCleanupError)
      .filter((message): message is string => message !== null);
    const execute = source.execute
      .map(renderCleanupError)
      .filter((message): message is string => message !== null);
    return formatTrashErrors(prepare, execute);
  }
  return combineErrors(source.parts.map(renderCleanupError));
}

export function combineErrorSources(
  sources: readonly (CleanupErrorSource | null)[],
): CleanupErrorSource | null {
  const present = sources.filter((source): source is CleanupErrorSource => source !== null);
  if (present.length === 0) return null;
  if (present.length === 1) return present[0] ?? null;
  return { parts: present };
}

/** cache-key für die dauerhaft ignorierten toten library-pfade */
const IGNORED_MISSING_KEY = "cleanup:ignored-missing-libs";

export const MAX_PENDING_DELETES = 32;

export const useCleanupStore = defineStore("cleanup", {
  state: () => ({
    orphans: [] as OrphanEntry[],
    /** compatdata/shadercache-verzeichnisse, die vorhanden, aber nicht lesbar
     *  waren – typ-genau, weil ein unlesbares compatdata nur die
     *  Prefix-Löschung sperrt und ein unlesbares shadercache nur die
     *  Shader-Löschung. Eine leere Orphan-liste ist damit kein vollständiger
     *  Scan; die Sperre trägt `hasUnreadableOrphanType`. */
    orphanUnreadable: [] as OrphanUnreadable[],
    /** spielnamen je orphan-pfad aus steams localconfig (kosmetik; fehlt der
     *  name, zeigt die view die app-id). */
    orphanNames: {} as Record<string, string>,
    /** spielstands-hinweis je compatdata-orphan-pfad (fehlend = unbekannt). */
    orphanSaveHints: {} as Record<string, OrphanSaveHint>,
    /** prefixes von steam-eigenen paketen (proton-builtins, runtimes): nur
     *  gemeldet (zahl + größe), nie als löschkandidaten angeboten. */
    steamOwnedPrefixes: [] as SteamOwnedPrefix[],
    /** liegengebliebene claim-verzeichnisse aus abgebrochenen löschungen.
     *  werden nur gemeldet, nie als löschkandidaten angeboten. */
    incompleteDeletions: [] as IncompleteDeletion[],
    /** claim-parent, die nicht gelesen werden konnten. Eine leere Claim-Liste
     *  ist mit diesem Zustand kein vollständiger Scan. */
    incompleteDeletionsUnreadable: [] as string[],
    scanning: false,
    orphanScanCompleted: false,
    deleting: new Set<string>(),
    restoring: new Set<string>(),
    _orphanErrorSource: null as OrphanErrorSource | null,
    _trashErrorSource: null as CleanupErrorSource | null,
    blockedBySkipped: false,
    pathMissingLibs: [] as string[],
    /** vom nutzer dauerhaft ignorierte, nicht existierende library-pfade.
     *  liegt im cache, damit die rückfrage nicht bei jedem ansichtswechsel
     *  wiederkommt. bewusst als LISTE und nicht als bool: taucht später ein
     *  NEUER toter pfad auf, wird wieder gefragt statt still zu ignorieren. */
    ignoredMissingLibs: [] as string[],
    ignoredLoaded: false,
    shortcutUnreadable: false,
    shortcutUnreadablePaths: [] as string[],
    shortcutUnreadableDetail: null as string | null,
    trash: [] as TrashEntry[],
    trashUnknown: [] as string[],
    trashLibraries: [] as TrashLibraryStatus[],
    trashScanning: false,
    trashScanCompleted: false,
    /** fehler des letzten orphan-scans; trägt die löschsperre
     *  (`orphanDeleteBlocked`), anders als löschfehler in `orphanError`. */
    _orphanScanErrorSource: null as OrphanErrorSource | null,
    /** fehler des letzten papierkorb-scans. ein löschversuch fällt darauf
     *  zurück statt auf null, sonst verschwände „nicht lesbar“ nach einem
     *  abgebrochenen dialog. */
    _trashScanErrorSource: null as CleanupErrorSource | null,
    _orphanScanGeneration: 0,
    _trashScanGeneration: 0,
  }),
  getters: {
    compatdataOrphans: (s) => s.orphans.filter((o) => o.type === "compatdata"),
    shadercacheOrphans: (s) => s.orphans.filter((o) => o.type === "shadercache"),
    orphanError: (s): string | null => renderCleanupError(s._orphanErrorSource),
    _orphanScanError: (s): string | null => renderCleanupError(s._orphanScanErrorSource),
    trashError: (s): string | null => renderCleanupError(s._trashErrorSource),
    _trashScanError: (s): string | null => renderCleanupError(s._trashScanErrorSource),
    incompleteDeletionsError: (s) =>
      s.incompleteDeletionsUnreadable.length > 0
        ? t("errors.incompleteDeletionsUnreadable", {
            paths: s.incompleteDeletionsUnreadable.join(", "),
          })
        : null,
    // Der Detailwert kommt als kanonischer Code aus dem Core; ein unbekannter
    // Rohtext faellt weg, die Klassifikation bleibt sichtbar.
    error(s): string | null {
      const shortcutDetail = formatDetail(s.shortcutUnreadableDetail ?? undefined);
      const shortcutError = s.shortcutUnreadable
        ? shortcutDetail
          ? t("errors.userdataUnreadableWithDetail", { detail: shortcutDetail })
          : t("errors.shortcutsUnreadable")
        : null;
      const orphan = this.orphanError;
      const src = s._orphanErrorSource;
      // CleanupNotices zeigt Claim-Hinweise und Claim-Lesefehler bereits dediziert;
      // trägt orphanError denselben Key, wird er hier ausgelassen.
      const duplicatesClaimKey =
        src !== null &&
        "key" in src &&
        ((src.key === "errors.incompleteDeletionsUnreadable" &&
          s.incompleteDeletionsUnreadable.length > 0 &&
          orphan === this.incompleteDeletionsError) ||
          (src.key === "cleanup.incompleteDeletionsTitle" && s.incompleteDeletions.length > 0));
      return combineErrors([duplicatesClaimKey ? null : orphan, shortcutError, this.trashError]);
    },
    /** Alle Bereichssperren kommen einmal aus `cleanupBlockedFlags`; sonst
     *  widersprechen sich Coverage und Löschdialog. */
    blockedFlags(s): CleanupBlockedFlags {
      return cleanupBlockedFlags({
        orphanScanError: this._orphanScanError,
        blockedBySkipped: s.blockedBySkipped,
        pathMissingLibs: s.pathMissingLibs,
        incompleteDeletionsUnreadable: s.incompleteDeletionsUnreadable,
        shortcutUnreadable: s.shortcutUnreadable,
        orphanUnreadable: s.orphanUnreadable,
        incompleteDeletions: s.incompleteDeletions,
        trashScanError: this._trashScanError,
        trashUnknown: s.trashUnknown,
        trashLibraries: s.trashLibraries,
      });
    },
    shaderUnavailable(): boolean {
      return this.blockedFlags.shader;
    },
    prefixUnavailable(): boolean {
      return this.blockedFlags.prefix;
    },
    trashUnavailable(): boolean {
      return this.blockedFlags.trash;
    },
    /** Sprachunabhängiger Sperrfakt des Papierkorbs. */
    trashDeleteBlocked(): boolean {
      return this.blockedFlags.trashDelete;
    },
    /** dreiwertiger cleanup-abdeckungszustand für panel und support-bericht. */
    coverageState(): CleanupCoverageState {
      if (this.blockedFlags.any) return "blocked";
      return this.orphanScanCompleted && this.trashScanCompleted ? "complete" : "unchecked";
    },
    /** Löschsperre je Orphan-Bereich: gemeinsame Basis plus typ-genauer Beleg. */
    orphanDeleteBlocked(s): (type: OrphanEntry["type"]) => boolean {
      return (type: OrphanEntry["type"]) =>
        this.blockedFlags.base ||
        hasUnreadableOrphanType(s, type) ||
        s.incompleteDeletions.some((deletion) => deletion.type === type);
    },
  },
  actions: {
    setOrphanError(message: OrphanErrorSource | null) {
      this._orphanErrorSource = message;
    },

    setTrashError(source: CleanupErrorSource | null) {
      this._trashErrorSource = source;
    },

    setOrphanScanError(message: OrphanErrorSource) {
      this._orphanScanErrorSource = message;
      this._orphanErrorSource = message;
    },

    setTrashScanError(source: CleanupErrorSource) {
      this._trashScanErrorSource = source;
      this.setTrashError(source);
    },

    clearOrphanState() {
      this.orphans = [];
      this.orphanUnreadable = [];
      this.orphanNames = {};
      this.orphanSaveHints = {};
      this.steamOwnedPrefixes = [];
      this.incompleteDeletions = [];
      this.incompleteDeletionsUnreadable = [];
      this.blockedBySkipped = false;
      this.pathMissingLibs = [];
      this.shortcutUnreadable = false;
      this.shortcutUnreadablePaths = [];
      this.shortcutUnreadableDetail = null;
      this.scanning = false;
      this.orphanScanCompleted = false;
      this._orphanErrorSource = null;
      this._orphanScanErrorSource = null;
    },

    clearTrashState() {
      this.trash = [];
      this.trashUnknown = [];
      this.trashLibraries = [];
      this.trashScanning = false;
      this.trashScanCompleted = false;
      this._trashErrorSource = null;
      this._trashScanErrorSource = null;
    },

    resetForLibraryScan() {
      this._orphanScanGeneration += 1;
      this._trashScanGeneration += 1;
      this.restoring.clear();
      this.clearOrphanState();
      this.clearTrashState();
    },

    /** spielnamen für die orphan-liste aus steams localconfig; fehler oder
     *  fehlende einträge → id-fallback in der view. */
    readOrphanNames(result: ScanResult): Promise<Record<string, string>> {
      return readOrphanNames(this, result);
    },

    scanOrphans() {
      return scanOrphans(this);
    },

    deleteOrphans(entries: OrphanEntry[], remainder = 0, onConfirmed?: (paths: string[]) => void) {
      return deleteOrphans(this, entries, remainder, onConfirmed);
    },

    async loadIgnoredMissing(isCurrent: () => boolean) {
      if (this.ignoredLoaded) return;
      try {
        const raw = await ports.cache.get(IGNORED_MISSING_KEY);
        if (!isCurrent()) return;
        this.ignoredLoaded = true;
        if (!raw) return;
        const parsed: unknown = JSON.parse(raw);
        // defensiv: fremder/alter cache-inhalt darf den cleanup nicht kippen
        if (Array.isArray(parsed)) {
          this.ignoredMissingLibs = parsed.filter((p): p is string => typeof p === "string");
        }
      } catch {
        if (isCurrent()) this.ignoredLoaded = true;
        // Fehlender oder defekter Cache darf keine Einträge ausblenden.
      }
    },

    async persistIgnoredMissing() {
      try {
        await ports.cache.set(IGNORED_MISSING_KEY, JSON.stringify(this.ignoredMissingLibs));
      } catch {
        // schreibfehler nie fatal: die entscheidung gilt dann nur für diese sitzung
      }
    },

    async dismissPathMissing() {
      this.ignoredLoaded = true;
      this.ignoredMissingLibs = [...new Set([...this.ignoredMissingLibs, ...this.pathMissingLibs])];
      await this.persistIgnoredMissing();
      await this.scanOrphans();
    },

    /** ignorierte pfade wieder berücksichtigen, die rückfrage kommt dann erneut. */
    async unignoreMissingLibs() {
      this.ignoredMissingLibs = [];
      await this.persistIgnoredMissing();
      await this.scanOrphans();
    },

    scanTrash() {
      return scanTrash(this);
    },

    /** verarbeitet höchstens MAX_PENDING_DELETES einträge je bestätigung
     *  (ein backend-token je batch); `remainder` ist die zahl der einträge des
     *  snapshots, die dieser durchgang nicht anfasst, und wird im dialog
     *  genannt. */
    deleteTrashEntries(
      entries: TrashEntry[],
      remainder = 0,
      onConfirmed?: (paths: string[]) => void,
    ) {
      return deleteTrashEntries(this, entries, remainder, onConfirmed);
    },

    restoreTrashEntry(entry: TrashEntry, onRestored?: (path: string) => void) {
      return restoreTrashEntry(this, entry, onRestored);
    },

    async emptyTrash(onConfirmed?: (paths: string[]) => void) {
      const snapshot = this.trash.slice();
      const batch = snapshot.slice(0, MAX_PENDING_DELETES);
      await this.deleteTrashEntries(batch, snapshot.length - batch.length, onConfirmed);
    },

    async deleteOrphansAll(entries: OrphanEntry[]) {
      const batch = entries.slice(0, MAX_PENDING_DELETES);
      await this.deleteOrphans(batch, entries.length - batch.length);
    },
  },
});
