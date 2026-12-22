// biome-ignore assist/source/organizeImports: mock-registrierung muss vor dem store-import laufen
import {
  fakeScan,
  fakeTrashEntry,
  mockIsSteamRunning,
  mockRestoreTrashEntry,
  resetCleanupMocks,
  seedTrashEntries,
  STEAM_ROOT,
  TRASH_DIR,
} from "../support/cleanupStoreMocks";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { paths } from "../../src/core/paths";
import * as diagnostics from "../../src/ui/diagnostics";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";
import { deferred } from "../support/factories";

describe("cleanupStore papierkorb-restore (F5)", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    resetCleanupMocks();
  });

  afterEach(() => {
    useUiStore().dismissNotification();
  });

  it("stellt nach bestätigung compatdata wieder her, aktualisiert trash + orphans und meldet erfolg", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    seedTrashEntries([entry]);
    await store.scanTrash();

    // Nach dem Restore liefert der neue Trash-Scan leer.
    seedTrashEntries([]);
    const scanOrphansSpy = vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    const onRestored = vi.fn();

    await store.restoreTrashEntry(entry, onRestored);
    const pending = useConfirmStore().pending;
    expect(pending?.title).toBe(t("cleanup.trashRestoreConfirmTitle", { appId: 620 }));
    expect(pending?.message).toContain(entry.name);
    expect(pending?.message).toContain(paths.compatdataPath(STEAM_ROOT, 620));

    await useConfirmStore().confirm();

    expect(mockRestoreTrashEntry).toHaveBeenCalledExactlyOnceWith(STEAM_ROOT, entry.name);
    expect(onRestored).toHaveBeenCalledExactlyOnceWith(entry.path);
    expect(store.trash).toEqual([]);
    expect(store.restoring.size).toBe(0);
    expect(scanOrphansSpy).toHaveBeenCalledTimes(1);
    expect(useUiStore().notification?.message).toBe(t("cleanup.trashRestored", { appId: 620 }));
    expect(useUiStore().notification?.kind).toBe("success");
  });

  it("bricht ohne backend-aufruf ab, wenn der bestätigungsdialog verworfen wird", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    store.trash = [entry];

    await store.restoreTrashEntry(entry);
    expect(useConfirmStore().pending).not.toBeNull();
    useConfirmStore().cancel();

    expect(mockRestoreTrashEntry).not.toHaveBeenCalled();
    expect(store.trash).toEqual([entry]);
    expect(store.restoring.size).toBe(0);
  });

  it("zeigt übersetzte konflikte (target-already-exists) und steam-sperre ohne eintrag zu löschen", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    store.trash = [entry];

    mockRestoreTrashEntry.mockRejectedValueOnce({
      code: "target-already-exists",
      detail: "/home/u/.steam/steamapps/compatdata/620",
    });
    await store.restoreTrashEntry(entry);
    await useConfirmStore().confirm();

    expect(store.trash).toEqual([entry]);
    expect(store.trashError).toContain(formatError("target-already-exists"));
    expect(store.trashError).not.toContain("/home/u/.steam");
    expect(store.restoring.size).toBe(0);

    mockRestoreTrashEntry.mockRejectedValueOnce({ code: "steam-running", detail: "" });
    await store.restoreTrashEntry(entry);
    await useConfirmStore().confirm();
    expect(store.trashError).toContain(formatError("steam-running"));
  });

  it("lädt trash bei write-may-have-applied neu und protokolliert den fehler", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    store.trash = [entry];
    seedTrashEntries([]);
    const logSpy = vi.spyOn(diagnostics, "logError");
    const err = { code: "write-may-have-applied", detail: "sync failed" };
    mockRestoreTrashEntry.mockRejectedValueOnce(err);

    await store.restoreTrashEntry(entry);
    await useConfirmStore().confirm();

    expect(logSpy).toHaveBeenCalled();
    expect(store.trash).toEqual([]);
    expect(store.trashError).toContain(formatError("write-may-have-applied"));
    expect(mockIsSteamRunning).not.toHaveBeenCalled();
    logSpy.mockRestore();
  });

  it("lehnt restore ab wenn kein scan-ergebnis vorhanden ist oder typ != compatdata", async () => {
    const store = useCleanupStore();
    const compat = fakeTrashEntry({ appId: 620 });
    await store.restoreTrashEntry(compat);
    expect(store.trashError).toBe(t("errors.noScanResult"));
    expect(useConfirmStore().pending).toBeNull();

    store.setTrashError(null);
    useScanStore().result = fakeScan();
    const shader = fakeTrashEntry({
      appId: 620,
      type: "shadercache",
      name: "shadercache_620_100",
      path: `${TRASH_DIR}/shadercache_620_100`,
    });
    await store.restoreTrashEntry(shader);
    expect(useConfirmStore().pending).toBeNull();
  });

  it("verwirft veralteten dialog und laufenden restore bei resetForLibraryScan ohne mutation", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    store.trash = [entry];

    await store.restoreTrashEntry(entry);
    store.resetForLibraryScan();
    await useConfirmStore().confirm();
    expect(mockRestoreTrashEntry).not.toHaveBeenCalled();

    // Jetzt während laufendem Restore neu starten
    useScanStore().result = fakeScan();
    store.trash = [entry];
    const gate = deferred<{ restoredPath: string; appId: number }>();
    mockRestoreTrashEntry.mockReturnValueOnce(gate.promise);
    const onRestored = vi.fn();

    await store.restoreTrashEntry(entry, onRestored);
    const confirming = useConfirmStore().confirm();
    const freshEntry = fakeTrashEntry({ appId: 730, name: "compatdata_730_1700000000999" });
    store.resetForLibraryScan();
    store.trash = [freshEntry];

    gate.resolve({ restoredPath: "/lib/steamapps/compatdata/620", appId: 620 });
    await confirming;

    expect(onRestored).not.toHaveBeenCalled();
    expect(store.trash).toEqual([freshEntry]);
    expect(store.restoring.size).toBe(0);
  });

  it("führt restoring.size > 0 während des restores und blockt parallele restores sowie confirm.reserved/busy", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const first = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    const second = fakeTrashEntry({ appId: 730, name: "compatdata_730_1700000000124" });
    store.trash = [first, second];
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);

    const confirm = useConfirmStore();
    const held = confirm.reserve();
    expect(held).not.toBeNull();
    await store.restoreTrashEntry(first);
    expect(confirm.pending).toBeNull();
    if (held !== null) confirm.release(held);

    confirm.busy = true;
    await store.restoreTrashEntry(first);
    expect(confirm.pending).toBeNull();
    confirm.busy = false;

    const gate = deferred<{ restoredPath: string; appId: number }>();
    mockRestoreTrashEntry.mockReturnValueOnce(gate.promise);
    await store.restoreTrashEntry(first);
    const confirming = confirm.confirm();

    expect(store.restoring.has(first.path)).toBe(true);
    expect(store.restoring.size).toBe(1);

    await store.restoreTrashEntry(second);
    expect(mockRestoreTrashEntry).toHaveBeenCalledTimes(1);

    gate.resolve({ restoredPath: `${STEAM_ROOT}/steamapps/compatdata/620`, appId: 620 });
    await confirming;
    expect(store.restoring.size).toBe(0);
  });

  it("blockiert restore allein über restoring.size > 0 auch bei freiem confirmStore", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const confirm = useConfirmStore();
    const first = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    const second = fakeTrashEntry({ appId: 730, name: "compatdata_730_1700000000124" });
    store.trash = [first, second];
    store.restoring.add(first.path);

    expect(confirm.reserved).toBe(false);
    expect(confirm.busy).toBe(false);

    await store.restoreTrashEntry(second);

    expect(confirm.pending).toBeNull();
    expect(mockRestoreTrashEntry).not.toHaveBeenCalled();
  });

  it("übersetzt target-already-exists bei sprachwechsel (de -> en) in trashError und error", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    store.trash = [entry];
    mockRestoreTrashEntry.mockRejectedValueOnce({
      code: "target-already-exists",
      detail: "/home/u/.steam/steamapps/compatdata/620",
    });

    await store.restoreTrashEntry(entry);
    await useConfirmStore().confirm();

    const german = store.trashError;
    expect(german).toBe(`${entry.name}: ${formatError("target-already-exists")}`);
    expect(store.error).toBe(german);

    setLocale("en");
    expect(store.trashError).toBe(`${entry.name}: ${formatError("target-already-exists")}`);
    expect(store.trashError).toContain("Target prefix already exists.");
    expect(store.error).toBe(store.trashError);
    expect(store.trashError).not.toBe(german);
  });

  it("übersetzt write-may-have-applied bei sprachwechsel (de -> en) in trashError und error", async () => {
    useScanStore().result = fakeScan();
    const store = useCleanupStore();
    const entry = fakeTrashEntry({ appId: 620, name: "compatdata_620_1700000000123" });
    store.trash = [entry];
    seedTrashEntries([]);
    mockRestoreTrashEntry.mockRejectedValueOnce({
      code: "write-may-have-applied",
      detail: "sync failed",
    });

    await store.restoreTrashEntry(entry);
    await useConfirmStore().confirm();

    const german = store.trashError;
    expect(german).toContain(formatError("write-may-have-applied"));
    expect(german).toContain(entry.name);
    expect(store.error).toBe(german);

    setLocale("en");
    expect(store.trashError).toContain("The change may have been applied");
    expect(store.trashError).toContain(formatError("write-may-have-applied"));
    expect(store.error).toBe(store.trashError);
    expect(store.trashError).not.toBe(german);
  });
});
