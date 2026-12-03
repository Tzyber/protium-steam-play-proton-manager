// @vitest-environment happy-dom

import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { tauriPorts } from "../../src/core/adapters/tauri";
import ConfirmDialogHost from "../../src/ui/components/ConfirmDialogHost.vue";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";
import CleanupView from "../../src/ui/views/CleanupView.vue";
import { routeQueriesToBody, settleView } from "../support/dom";
import { deferred, trashEntry as makeTrashEntry, scanResult } from "../support/factories";
import { stubDeletePorts } from "./CleanupView.helpers";

describe("CleanupView papierkorb-restore", () => {
  let restorePorts: (() => void) | undefined;

  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    document.body.innerHTML = "";
    restorePorts = stubDeletePorts();
  });

  afterEach(() => {
    restorePorts?.();
    useUiStore().dismissNotification();
    document.body.innerHTML = "";
  });

  it("öffnet bestätigung über den restore-button in TrashPanel und räumt auswahl auf", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });

    const entry = makeTrashEntry({
      appId: 620,
      library: "/lib",
      name: "compatdata_620_1700000000",
      path: "/lib/steamapps/.protium-trash/compatdata_620_1700000000",
      sizeBytes: 4096,
    });
    const otherEntry = makeTrashEntry({
      appId: 730,
      library: "/lib",
      name: "compatdata_730_1700000001",
      path: "/lib/steamapps/.protium-trash/compatdata_730_1700000001",
      sizeBytes: 2048,
    });
    const restoreSpy = vi.spyOn(tauriPorts.system, "restoreTrashEntry");
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.trash = [entry, otherEntry];

    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    routeQueriesToBody(host);
    const wrapper = mount(CleanupView, { attachTo: document.body });
    await settleView();

    await wrapper.get("#cv-tab-trash").trigger("click");
    await wrapper.get("#cv-panel-trash .row").trigger("click");
    expect(wrapper.get("[data-testid='trash-selected-info']").text()).toContain("1");

    await wrapper.get("#cv-panel-trash [data-testid='trash-restore']").trigger("click");
    expect(useConfirmStore().pending).not.toBeNull();

    const confirmBtn = host.get(".dialog .actions .btn:not(.ghost)");
    expect(confirmBtn.text()).toBe("wiederherstellen");
    await confirmBtn.trigger("click");
    await settleView();

    expect(restoreSpy).toHaveBeenCalledExactlyOnceWith("/lib", "compatdata_620_1700000000");
    expect(store.trash).toEqual([otherEntry]);
    expect(wrapper.get("[data-testid='trash-selected-info']").text()).toContain(
      t("cleanup.selectedInfo", { n: 0, size: "0 B" }),
    );

    wrapper.unmount();
    host.unmount();
  });

  it("zeigt übersetztes [role=alert] bei target-already-exists, steam-running und write-may-have-applied", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    const entry = makeTrashEntry({
      appId: 620,
      library: "/lib",
      name: "compatdata_620_1700000000",
      path: "/lib/steamapps/.protium-trash/compatdata_620_1700000000",
      sizeBytes: 4096,
    });
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    const scanTrashSpy = vi.spyOn(store, "scanTrash").mockImplementation(async () => {
      store._trashScanGeneration += 1;
    });
    const restoreSpy = vi.spyOn(tauriPorts.system, "restoreTrashEntry");
    store.trash = [entry];

    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    routeQueriesToBody(host);
    const wrapper = mount(CleanupView, { attachTo: document.body });
    await settleView();
    scanTrashSpy.mockClear();
    await wrapper.get("#cv-tab-trash").trigger("click");

    for (const code of [
      "target-already-exists",
      "steam-running",
      "write-may-have-applied",
    ] as const) {
      restoreSpy.mockRejectedValueOnce({ code, detail: "/secret/raw-trash-path" });
      await wrapper.get("#cv-panel-trash [data-testid='trash-restore']").trigger("click");
      await host.get(".dialog .actions .btn:not(.ghost)").trigger("click");
      await flushPromises();
      await settleView();

      expect(store.trashError).toContain(formatError(code));
      const alert = wrapper.get("[role='alert']");
      expect(alert.text()).toContain(formatError(code));
      expect(alert.text()).not.toContain("/secret/raw-trash-path");
      expect(store.trash).toEqual([entry]);
    }
    expect(scanTrashSpy).toHaveBeenCalledTimes(1);

    wrapper.unmount();
    host.unmount();
  });

  it("zeigt während laufendem restore trashRestoring und sperrt restore-, scan- und trash-löschbuttons", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    const first = makeTrashEntry({
      appId: 620,
      library: "/lib",
      name: "compatdata_620_1700000000",
      path: "/lib/steamapps/.protium-trash/compatdata_620_1700000000",
      sizeBytes: 4096,
    });
    const second = makeTrashEntry({
      appId: 730,
      library: "/lib",
      name: "compatdata_730_1700000001",
      path: "/lib/steamapps/.protium-trash/compatdata_730_1700000001",
      sizeBytes: 2048,
    });
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const gate = deferred<{ restoredPath: string; appId: number }>();
    vi.spyOn(tauriPorts.system, "restoreTrashEntry").mockReturnValueOnce(gate.promise);
    store.trash = [first, second];

    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    routeQueriesToBody(host);
    const wrapper = mount(CleanupView, { attachTo: document.body });
    await settleView();
    await wrapper.get("#cv-tab-trash").trigger("click");
    await wrapper.get("#cv-panel-trash .row").trigger("click");

    const restoreBtns = wrapper.findAll("#cv-panel-trash [data-testid='trash-restore']");
    expect(restoreBtns).toHaveLength(2);
    await restoreBtns[0]?.trigger("click");
    const confirming = host.get(".dialog .actions .btn:not(.ghost)").trigger("click");
    await settleView();

    const busyRestoreBtns = wrapper.findAll("#cv-panel-trash [data-testid='trash-restore']");
    expect(busyRestoreBtns[0]?.text()).toBe(t("cleanup.trashRestoring"));
    expect(busyRestoreBtns[0]?.attributes("disabled")).toBe("");
    expect(busyRestoreBtns[1]?.attributes("disabled")).toBe("");
    const scanTrashBtn = wrapper
      .findAll("#cv-panel-trash .section-actions button")
      .find((btn) => btn.text() === t("cleanup.trashSearchButton"));
    expect(scanTrashBtn?.attributes("disabled")).toBe("");
    const deleteTrashBtns = wrapper.findAll(".actionbar-btns button");
    expect(deleteTrashBtns).toHaveLength(2);
    for (const btn of deleteTrashBtns) {
      expect(btn.attributes("disabled")).toBe("");
    }

    gate.resolve({ restoredPath: "/lib/steamapps/compatdata/620", appId: 620 });
    await confirming;
    await settleView();

    expect(store.restoring.size).toBe(0);
    expect(store.trash).toEqual([second]);

    wrapper.unmount();
    host.unmount();
  });
});
