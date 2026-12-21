// @vitest-environment happy-dom

import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeleteResult, PendingDeleteInfo, PrepareDeleteRequest } from "../../src/core/ports";
import { routeQueriesToBody } from "../support/dom";

const { prepareDeleteMock, executeDeleteMock, cancelDeleteMock, openExternalMock, openPrefixMock } =
  vi.hoisted(() => ({
    prepareDeleteMock: vi.fn<(req: PrepareDeleteRequest) => Promise<PendingDeleteInfo>>(),
    executeDeleteMock: vi.fn<(token: string) => Promise<DeleteResult>>(),
    cancelDeleteMock: vi.fn<(token: string) => Promise<void>>(),
    openExternalMock: vi.fn(async () => {}),
    openPrefixMock: vi.fn(async () => {}),
  }));

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({
      system: {
        openExternal: openExternalMock,
        openPrefixFolder: openPrefixMock,
        prepareDelete: prepareDeleteMock,
        executeDelete: executeDeleteMock,
        cancelDelete: cancelDeleteMock,
      },
    }),
  };
});
vi.mock("../../src/core/footprint", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../src/core/footprint")>();
  return { ...actual, measureGameFootprint: vi.fn() };
});
vi.mock("../../src/ui/composables/useCover", async () => ({
  useCover: (await import("./GameDetailDrawer.stubs")).useCoverStub,
}));
vi.mock("../../src/ui/components/PlayButton.vue", async () => ({
  default: (await import("./GameDetailDrawer.stubs")).playButtonStub,
}));
vi.mock("../../src/ui/components/SelectBox.vue", async () => ({
  default: (await import("./GameDetailDrawer.stubs")).selectBoxStub,
}));
vi.mock("../../src/ui/components/TierBadge.vue", async () => ({
  default: (await import("./GameDetailDrawer.stubs")).tierBadgeStub,
}));

import ConfirmDialogHost from "../../src/ui/components/ConfirmDialogHost.vue";
import GameDetailDrawer from "../../src/ui/components/GameDetailDrawer.vue";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";
import { deferred, game as makeGame, scanResult } from "../support/factories";

beforeEach(() => {
  setActivePinia(createPinia());
  setLocale("de");
  document.body.innerHTML = "";
  prepareDeleteMock.mockReset().mockResolvedValue({
    token: "tok-620",
    expiresAt: Date.now() + 300_000,
    targetType: "gamePrefix",
    targetPath: "/lib/steamapps/compatdata/620",
    consequences: [
      {
        path: "/lib/steamapps/compatdata/620",
        action: "trash",
        description: "backend text",
        affectedAppIds: [620],
      },
    ],
  });
  executeDeleteMock.mockReset().mockResolvedValue({ deletedPath: "/lib/steamapps/compatdata/620" });
  cancelDeleteMock.mockReset().mockResolvedValue(undefined);
});

afterEach(() => {
  document.body.innerHTML = "";
});

describe("GameDetailDrawer Prefix-Reset UI (F6)", () => {
  it("sperrt Reset-Button bei STEAM_COMPAT_DATA_PATH und bestätigt/aktualisiert im Happy-Path", async () => {
    const scan = useScanStore();
    const ui = useUiStore();
    const cleanup = useCleanupStore();
    const scanTrashSpy = vi.spyOn(cleanup, "scanTrash").mockResolvedValue(undefined);
    scan.status = "done";
    scan.result = scanResult({
      steamRoot: "/steam",
      libraries: ["/lib"],
      launchConfigStatus: "available",
      games: [
        makeGame({
          appId: 620,
          name: "Portal 2",
          library: "/lib",
          launchOptions: "STEAM_COMPAT_DATA_PATH=/custom %command%",
        }),
      ],
    });
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = { 620: { appId: 620, library: "/lib", state: "ok", version: "9.0" } };
    ui.selectedAppId = 620;

    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    routeQueriesToBody(host);
    const drawer = mount(GameDetailDrawer, { attachTo: document.body });
    routeQueriesToBody(drawer);
    await flushPromises();

    // Gesperrt bei externem Compatdata-Pfad + klare Button-Gewichtung
    expect(drawer.get('[data-testid="prefix-open"]').classes()).toContain("save--ghost");
    expect(drawer.get('[data-testid="prefix-reset"]').classes()).toContain("save--danger");
    expect(drawer.get('[data-testid="prefix-reset"]').attributes("disabled")).toBe("");
    await drawer.get('[data-testid="prefix-reset"]').trigger("click");
    expect(prepareDeleteMock).not.toHaveBeenCalled();

    // Startoption bereinigen -> Reset freigegeben
    scan.result = scanResult({
      steamRoot: "/steam",
      libraries: ["/lib"],
      launchConfigStatus: "available",
      games: [makeGame({ appId: 620, name: "Portal 2", library: "/lib", launchOptions: "" })],
    });
    await flushPromises();
    expect(drawer.get('[data-testid="prefix-reset"]').attributes("disabled")).toBeUndefined();

    await drawer.get('[data-testid="prefix-reset"]').trigger("click");
    await flushPromises();

    expect(prepareDeleteMock).toHaveBeenCalledWith({
      targetType: "gamePrefix",
      path: "/lib/steamapps/compatdata/620",
      steamRoot: "/steam",
    });
    expect(useConfirmStore().pending).not.toBeNull();
    expect(host.get(".dialog").text()).toContain("Steam Cloud");

    await host.get(".dialog .actions .btn:not(.ghost)").trigger("click");
    await flushPromises();

    expect(executeDeleteMock).toHaveBeenCalledWith("tok-620");
    expect(scan.prefixMetaByAppId[620]?.state).toBe("missing");
    expect(scanTrashSpy).toHaveBeenCalledTimes(1);
    expect(drawer.get('[data-testid="prefix-reset-status"]').text()).toBe(
      t("drawer.prefixResetDone"),
    );

    drawer.unmount();
    host.unmount();
  });

  it("zeigt übersetzten alert-fehler bei prepare/execute, unterstützt abbrechen und respektiert gates/busy", async () => {
    const scan = useScanStore();
    const ui = useUiStore();
    const cleanup = useCleanupStore();
    const confirm = useConfirmStore();
    const scanTrashSpy = vi.spyOn(cleanup, "scanTrash").mockResolvedValue(undefined);
    scan.status = "done";
    scan.result = scanResult({
      steamRoot: "/steam",
      libraries: ["/lib"],
      launchConfigStatus: "unreadable",
      games: [makeGame({ appId: 620, name: "Portal 2", library: "/lib", launchOptions: "" })],
    });
    ui.selectedAppId = 620;

    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    routeQueriesToBody(host);
    const drawer = mount(GameDetailDrawer, { attachTo: document.body });
    routeQueriesToBody(drawer);
    await flushPromises();

    // 1. Gates: unlesbare launch-config und laufender Scan sperren den Button
    expect(drawer.get('[data-testid="prefix-reset"]').attributes("disabled")).toBe("");
    scan.result = scanResult({
      steamRoot: "/steam",
      libraries: ["/lib"],
      launchConfigStatus: "available",
      games: [makeGame({ appId: 620, name: "Portal 2", library: "/lib", launchOptions: "" })],
    });
    scan.status = "scanning";
    await flushPromises();
    expect(drawer.get('[data-testid="prefix-reset"]').attributes("disabled")).toBe("");

    // 2. Confirm-Dialog bereits busy/reserviert -> Button gesperrt
    scan.status = "done";
    confirm.busy = true;
    await flushPromises();
    expect(drawer.get('[data-testid="prefix-reset"]').attributes("disabled")).toBe("");
    confirm.busy = false;
    await flushPromises();
    expect(drawer.get('[data-testid="prefix-reset"]').attributes("disabled")).toBeUndefined();

    // 3. Abbruch im Dialog -> cancelDelete, kein executeDelete, Status idle
    await drawer.get('[data-testid="prefix-reset"]').trigger("click");
    await flushPromises();
    expect(useConfirmStore().pending).not.toBeNull();
    await host.get(".dialog .actions .btn.ghost").trigger("click");
    await flushPromises();
    expect(cancelDeleteMock).toHaveBeenCalledWith("tok-620");
    expect(executeDeleteMock).not.toHaveBeenCalled();
    expect(scanTrashSpy).not.toHaveBeenCalled();
    expect(drawer.find('[data-testid="prefix-reset-status"]').exists()).toBe(false);

    // 4. Prepare-Fehler -> role="alert" ohne rohen Pfad
    prepareDeleteMock.mockRejectedValueOnce({ code: "steam-running", detail: "/secret/raw-prep" });
    await drawer.get('[data-testid="prefix-reset"]').trigger("click");
    await flushPromises();
    const prepAlert = drawer.get('[data-testid="prefix-reset-status"]');
    expect(prepAlert.attributes("role")).toBe("alert");
    expect(prepAlert.text()).toBe(formatError("steam-running"));
    expect(prepAlert.text()).not.toContain("/secret/raw-prep");

    // 5. Execute-Fehler -> role="alert" ohne rohen Pfad
    executeDeleteMock.mockRejectedValueOnce({ code: "blocked", detail: "/secret/raw-exec" });
    await drawer.get('[data-testid="prefix-reset"]').trigger("click");
    await flushPromises();
    await host.get(".dialog .actions .btn:not(.ghost)").trigger("click");
    await flushPromises();
    const execAlert = drawer.get('[data-testid="prefix-reset-status"]');
    expect(execAlert.attributes("role")).toBe("alert");
    expect(execAlert.text()).toBe(formatError("blocked"));
    expect(execAlert.text()).not.toContain("/secret/raw-exec");

    drawer.unmount();
    host.unmount();
  });

  it("bricht laufendes prepareDelete beim unmount des drawers ab ohne dialog zu öffnen", async () => {
    const scan = useScanStore();
    const ui = useUiStore();
    scan.status = "done";
    scan.result = scanResult({
      steamRoot: "/steam",
      libraries: ["/lib"],
      launchConfigStatus: "available",
      games: [makeGame({ appId: 620, name: "Portal 2", library: "/lib", launchOptions: "" })],
    });
    ui.selectedAppId = 620;

    const pendingPrepare = deferred<PendingDeleteInfo>();
    prepareDeleteMock.mockReturnValueOnce(pendingPrepare.promise);

    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    routeQueriesToBody(host);
    const drawer = mount(GameDetailDrawer, { attachTo: document.body });
    routeQueriesToBody(drawer);
    await flushPromises();

    await drawer.get('[data-testid="prefix-reset"]').trigger("click");
    drawer.unmount();
    pendingPrepare.resolve({
      token: "tok-unmounted-drawer",
      expiresAt: Date.now() + 300_000,
      targetType: "gamePrefix",
      targetPath: "/lib/steamapps/compatdata/620",
      consequences: [],
    });
    await flushPromises();

    expect(cancelDeleteMock).toHaveBeenCalledWith("tok-unmounted-drawer");
    expect(useConfirmStore().pending).toBeNull();
    expect(host.find(".dialog").exists()).toBe(false);

    host.unmount();
  });
});
