// Papierkorb-Actions des cleanup-Stores: aus `cleanupStore.ts`
// herausgelöst, damit der Store kleiner wird. Die Actions bleiben
// Options-Store-Methoden; hier stehen sie als Funktionen mit dem Store als
// erstem Parameter und rufen einander über `store.` auf, damit die
// `vi.spyOn`-Spies der Tests weiter greifen.

import { cleanupTurn } from "../../core/cleanupGate";
import { parseError } from "../../core/errtext.js";
import { paths } from "../../core/paths.js";
import { findTrashEntries, type TrashEntry, type TrashLibraryStatus } from "../../core/trash";
import { localizeConsequences } from "../consequences";
import { logError } from "../diagnostics";
import { formatKnownBytes } from "../format";
import { t } from "../i18n";
import { ports } from "../ports";
import { formatSizeSummary } from "../sizeSummary";
import { attachSizes, batchInfoLines, confirmTitle } from "./cleanupHelpers";
import { type CleanupErrorSource, combineErrorSources, MAX_PENDING_DELETES } from "./cleanupStore";
import { useConfirmStore } from "./confirmStore";
import { runDeleteFlow } from "./deleteFlow";
import { useScanStore } from "./scanStore";
import { useUiStore } from "./uiStore";

/** genau die Store-teile, die diese beiden Actions über `store.` nutzen.
 *  Bewusst kein `ReturnType<typeof useCleanupStore>`: das erzeugt einen
 *  zirkulären Typ (TS7022), weil cleanupStore diese Datei importiert. */
interface TrashStore {
  trash: TrashEntry[];
  trashUnknown: string[];
  trashLibraries: TrashLibraryStatus[];
  trashScanning: boolean;
  trashScanCompleted: boolean;
  _trashErrorSource: CleanupErrorSource | null;
  restoring: Set<string>;
  /** true, solange ein Scanfehler oder ein Löschrest das Löschen sperrt
   *  (dieselben Terme wie `cleanupBlockedFlags(...).trashDelete`). Der sichtbare
   *  Grund wird erst beim render übersetzt. */
  trashDeleteBlocked: boolean;
  _trashScanErrorSource: CleanupErrorSource | null;
  _trashScanGeneration: number;
  clearTrashState(): void;
  setTrashError(source: CleanupErrorSource | null): void;
  setTrashScanError(source: CleanupErrorSource): void;
  scanTrash(): Promise<void>;
  /** Nach einem fehlgeschlagenen Execute kann ein Claim-Rest entstanden sein;
   *  der Orphan-Scan macht ihn sichtbar und sperrt den Papierkorb. */
  scanOrphans(): Promise<void>;
}

export async function scanTrash(store: TrashStore): Promise<void> {
  const generation = store._trashScanGeneration + 1;
  store._trashScanGeneration = generation;
  store.clearTrashState();

  const { result, isCurrent } = cleanupTurn(
    useScanStore(),
    generation,
    () => store._trashScanGeneration,
  );
  if (!result) {
    store.setTrashScanError({ key: "errors.noScanResult" });
    return;
  }

  store.trashScanning = true;
  store.setTrashError(null);

  try {
    const { entries, unknown, unreadable, libraries } = await findTrashEntries(
      result.libraries,
      ports.system,
    );
    if (!isCurrent()) return;
    store.trash = entries;
    store.trashUnknown = unknown;
    store.trashLibraries = libraries;

    // ein nicht lesbarer papierkorb darf nicht als "leer" durchgehen
    if (unreadable.length) {
      store.setTrashScanError({
        key: "cleanup.trashUnreadable",
        params: { paths: unreadable.join(", ") },
      });
    }

    if (entries.length === 0) {
      // Bei unreadable gewinnt blockedFlags.any; leerer Papierkorb zählt als geprüft.
      store.trashScanCompleted = true;
      return;
    }

    const paths = entries.map((e) => e.path);
    const sizes = await ports.system.batchDirSizes(paths);
    if (!isCurrent()) return;
    attachSizes(store.trash, sizes);
    if (isCurrent()) store.trashScanCompleted = true;
  } catch (e) {
    logError("Papierkorb-Scan fehlgeschlagen", e);
    if (isCurrent()) store.setTrashScanError({ error: e });
  } finally {
    if (isCurrent()) store.trashScanning = false;
  }
}

function trashBatchSource(
  prepare: readonly CleanupErrorSource[],
  execute: readonly CleanupErrorSource[],
): CleanupErrorSource | null {
  return prepare.length > 0 || execute.length > 0
    ? { kind: "trash-batch", prepare: [...prepare], execute: [...execute] }
    : null;
}

/** verarbeitet höchstens MAX_PENDING_DELETES einträge je bestätigung
 *  (ein backend-token je batch); `remainder` ist die zahl der einträge des
 *  snapshots, die dieser durchgang nicht anfasst, und wird im dialog
 *  genannt. */
export async function deleteTrashEntries(
  store: TrashStore,
  entries: TrashEntry[],
  remainder = 0,
  onConfirmed?: (paths: string[]) => void,
): Promise<void> {
  if (entries.length > MAX_PENDING_DELETES) {
    store.setTrashError(
      combineErrorSources([
        store._trashScanErrorSource,
        {
          key: "errors.deleteBatchTooLarge",
          params: { n: entries.length, max: MAX_PENDING_DELETES },
        },
      ]),
    );
    return;
  }
  // Position wie deleteOrphans: das 32er-Gate bleibt zuerst, danach die Sperre.
  // Ein Scanfehler oder ein Löschrest macht die Vorschau unvollständig; ein
  // Löschversuch würde nur einen Teil der Ziele sehen. Der vorhandene
  // Fehlertext wird dabei nicht überschrieben, sondern ergänzt.
  if (store.trashDeleteBlocked) {
    store.setTrashError(
      combineErrorSources([store._trashScanErrorSource, { key: "cleanup.trashDeleteBlocked" }]),
    );
    return;
  }
  const { result, isCurrent } = cleanupTurn(
    useScanStore(),
    store._trashScanGeneration,
    () => store._trashScanGeneration,
  );
  // fail-closed wie deleteOrphans: ohne scan-snapshot gibt es kein steamRoot,
  // und mit leerem root lief der pfad als irreführender prepare-fehler weiter
  // statt als noScanResult abzubrechen.
  if (!result) {
    store.setTrashError({ key: "errors.noScanResult" });
    return;
  }
  const steamRoot = result.steamRoot;
  const prepareErrors: CleanupErrorSource[] = [];
  const executeErrors: CleanupErrorSource[] = [];
  let deleted = false;
  let mayHaveClaimRest = false;

  await runDeleteFlow({
    items: entries,
    isCurrent,
    onReserve: () => {
      if (isCurrent()) store.setTrashError(store._trashScanErrorSource);
    },
    prepareItem: async (entry) => {
      const pending = await ports.system.prepareDelete({
        targetType: "trash",
        path: entry.path,
        steamRoot,
      });
      return {
        token: pending.token,
        path: entry.path,
        name: entry.name,
        descriptions: localizeConsequences(pending),
      };
    },
    onPrepareError: (entry, e) => {
      prepareErrors.push({ prefix: `${entry.name}: `, inner: { error: e } });
    },
    beforeConfirm: () => {
      store.setTrashError(
        combineErrorSources([
          store._trashScanErrorSource,
          trashBatchSource(prepareErrors, executeErrors),
        ]),
      );
    },
    buildDialog: (prepared) => {
      const partialPrepareMessage =
        prepareErrors.length > 0
          ? t("cleanup.trashPrepareWarning", { n: prepareErrors.length })
          : null;
      const batchInfo = batchInfoLines("cleanup.trashBatchInfo", MAX_PENDING_DELETES, remainder);
      const preparedPaths = new Set(prepared.map((p) => p.path));
      const preparedEntries = entries.filter((entry) => preparedPaths.has(entry.path));
      const summaryText = formatSizeSummary(preparedEntries, formatKnownBytes);
      return {
        title: confirmTitle(
          "cleanup.trashDeleteConfirmSingle",
          "cleanup.trashDeleteConfirmTitle",
          prepared.length,
        ),
        message: [
          t("cleanup.trashDeleteWarning", { size: summaryText }),
          partialPrepareMessage,
          ...batchInfo,
          ...prepared.flatMap((p) => p.descriptions),
        ]
          .filter((line): line is string => line !== null)
          .join("\n"),
      };
    },
    onConfirmed: (prepared) => {
      onConfirmed?.(prepared.map((p) => p.path));
    },
    onExecuted: (p) => {
      store.trash = store.trash.filter((e) => e.path !== p.path);
      deleted = true;
    },
    onExecuteError: (p, e) => {
      logError(`Papierkorb-Eintrag löschen fehlgeschlagen (${p.name})`, e);
      if (parseError(e).code === "write-may-have-applied") mayHaveClaimRest = true;
      if (isCurrent()) {
        executeErrors.push({ prefix: `${p.name}: `, inner: { error: e } });
      }
    },
    afterExecute: async () => {
      if (mayHaveClaimRest) {
        let steamRunning = true;
        try {
          steamRunning = await ports.system.isSteamRunning();
        } catch (e) {
          logError("Steam-Status nach Papierkorb-Löschung nicht prüfbar", e);
        }
        if (!isCurrent()) return;
        if (!steamRunning) {
          await store.scanOrphans();
          if (!isCurrent()) return;
        }
      }
      if (deleted) {
        const refresh = store._trashScanGeneration + 1;
        await store.scanTrash();
        if (store._trashScanGeneration !== refresh) return;
      }
      if (prepareErrors.length > 0 || executeErrors.length > 0) {
        store.setTrashError(
          combineErrorSources([
            deleted ? store._trashErrorSource : store._trashScanErrorSource,
            trashBatchSource(prepareErrors, executeErrors),
          ]),
        );
      }
    },
    onUnexpectedError: (e) => {
      logError("Papierkorb leeren fehlgeschlagen", e);
      executeErrors.push({ error: e });
      store.setTrashError(
        combineErrorSources([
          store._trashScanErrorSource,
          trashBatchSource(prepareErrors, executeErrors),
        ]),
      );
    },
  });
}

/** Stellt genau einen compatdata-Eintrag atomar aus `.protium-trash` wieder
 *  her. Ein vorhandenes Ziel-Prefix bricht mit `target-already-exists` ab. */
export async function restoreTrashEntry(
  store: TrashStore,
  entry: TrashEntry,
  onRestored?: (path: string) => void,
): Promise<void> {
  if (entry.type !== "compatdata" || store.restoring.size > 0) return;

  const { result, isCurrent } = cleanupTurn(
    useScanStore(),
    store._trashScanGeneration,
    () => store._trashScanGeneration,
  );
  if (!result) {
    store.setTrashError({ key: "errors.noScanResult" });
    return;
  }

  const confirm = useConfirmStore();
  const reservation = confirm.reserve();
  if (reservation === null) return;

  const targetPath = paths.compatdataPath(entry.library, entry.appId);
  const accepted = confirm.ask(
    {
      title: t("cleanup.trashRestoreConfirmTitle", { appId: entry.appId }),
      message: t("cleanup.trashRestoreConfirmMessage", {
        name: entry.name,
        target: targetPath,
      }),
      confirmLabel: t("cleanup.trashRestoreConfirmAction"),
    },
    {
      onSuccess: async () => {
        if (!isCurrent()) return;
        store.setTrashError(store._trashScanErrorSource);
        store.restoring.add(entry.path);
        try {
          await ports.system.restoreTrashEntry(entry.library, entry.name);
          if (!isCurrent()) return;
          onRestored?.(entry.path);
          store.trash = store.trash.filter((e) => e.path !== entry.path);
          useUiStore().showNotification(
            t("cleanup.trashRestored", { appId: entry.appId }),
            "success",
          );
          const refresh = store._trashScanGeneration + 1;
          await store.scanTrash();
          if (store._trashScanGeneration !== refresh) return;
          await store.scanOrphans();
        } catch (e) {
          logError(`Papierkorb-Eintrag wiederherstellen fehlgeschlagen (${entry.name})`, e);
          if (!isCurrent()) return;
          if (parseError(e).code === "write-may-have-applied") {
            const refresh = store._trashScanGeneration + 1;
            await store.scanTrash();
            if (store._trashScanGeneration !== refresh) return;
            store.setTrashError(
              combineErrorSources([
                store._trashErrorSource,
                { prefix: `${entry.name}: `, inner: { error: e } },
              ]),
            );
          } else {
            store.setTrashError(
              combineErrorSources([
                store._trashScanErrorSource,
                { prefix: `${entry.name}: `, inner: { error: e } },
              ]),
            );
          }
        } finally {
          store.restoring.delete(entry.path);
        }
      },
      onCancel: () => {},
    },
    reservation,
  );

  if (!accepted) {
    confirm.release(reservation);
  }
}
