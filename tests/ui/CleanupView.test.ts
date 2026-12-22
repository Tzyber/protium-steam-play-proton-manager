// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { TrashEntry } from "../../src/core/trash";
import type { OrphanEntry } from "../../src/core/types";
import ConfirmDialogHost from "../../src/ui/components/ConfirmDialogHost.vue";
import { formatBytes } from "../../src/ui/format";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import CleanupView from "../../src/ui/views/CleanupView.vue";
import { buttonWithText, settleView } from "../support/dom";
import {
  orphan as makeOrphan,
  trashEntry as makeTrashEntry,
  scanResult,
} from "../support/factories";

const mounted: { unmount: () => void }[] = [];

function mountCleanup(options?: Parameters<typeof mount>[1]) {
  const wrapper = mount(CleanupView, options);
  mounted.push(wrapper);
  return wrapper;
}

describe("CleanupView incomplete deletions", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  afterEach(() => {
    for (const wrapper of mounted.splice(0)) wrapper.unmount();
    document.body.innerHTML = "";
  });

  it("zeigt exakte summen für listen, auswahl, steam-owned und papierkorb", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const orphan = (appId: number, type: OrphanEntry["type"], sizeBytes: number): OrphanEntry =>
      makeOrphan(appId, type, sizeBytes);
    const trash = (appId: number, sizeBytes: number): TrashEntry =>
      makeTrashEntry({ appId, sizeBytes });
    store.orphans = [
      orphan(1, "shadercache", 1024),
      orphan(2, "shadercache", 2048),
      orphan(3, "compatdata", 4096),
      orphan(4, "compatdata", 8192),
    ];
    store.steamOwnedPrefixes = [
      { appId: 5, path: "/lib/compatdata/5", library: "/lib", sizeBytes: 16384 },
      { appId: 6, path: "/lib/compatdata/6", library: "/lib", sizeBytes: 32768 },
    ];
    store.trash = [trash(7, 65536), trash(8, 131072)];
    store.trashLibraries = [{ library: "/lib", dir: "/lib/trash", present: true, count: 2 }];

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();

    expect(wrapper.get("[data-testid='shader-total']").text()).toBe(
      t("cleanup.total", { size: formatBytes(3072) }),
    );
    expect(wrapper.get("[data-testid='prefix-total']").text()).toBe(
      t("cleanup.total", { size: formatBytes(12288) }),
    );
    expect(wrapper.get("[data-testid='steam-owned-total']").text()).toContain(
      t("cleanup.steamOwnedHint", { n: 2, size: formatBytes(49152) }),
    );
    expect(wrapper.get("[data-testid='trash-total']").text()).toBe(
      t("cleanup.total", { size: formatBytes(196608) }),
    );

    for (const row of wrapper.findAll("#cv-panel-shaders .row")) await row.trigger("click");
    expect(wrapper.get("[data-testid='orphan-selected-info']").text()).toBe(
      t("cleanup.selectedInfo", { n: 2, size: formatBytes(3072) }),
    );

    await wrapper.get("#cv-tab-prefixes").trigger("click");
    for (const row of wrapper.findAll("#cv-panel-prefixes .row")) await row.trigger("click");
    expect(wrapper.get("[data-testid='orphan-selected-info']").text()).toBe(
      t("cleanup.selectedInfo", { n: 2, size: formatBytes(12288) }),
    );

    await wrapper.get("#cv-tab-trash").trigger("click");
    for (const row of wrapper.findAll("#cv-panel-trash .row")) await row.trigger("click");
    expect(wrapper.get("[data-testid='trash-selected-info']").text()).toBe(
      t("cleanup.selectedInfo", { n: 2, size: formatBytes(196608) }),
    );
  });

  it("klick auf 'alle shader-caches bereinigen' ruft deleteOrphansAll mit der vollen liste", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const orphans: OrphanEntry[] = [
      { appId: 1, type: "shadercache", path: "/lib/shadercache/1", library: "/lib" },
      { appId: 2, type: "shadercache", path: "/lib/shadercache/2", library: "/lib" },
      { appId: 3, type: "shadercache", path: "/lib/shadercache/3", library: "/lib" },
    ];
    store.orphans = orphans;
    const deleteAll = vi.spyOn(store, "deleteOrphansAll").mockResolvedValue(undefined);

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();

    const button = wrapper
      .findAll("button")
      .find((candidate) => candidate.text() === t("cleanup.cleanAllShaders"));
    expect(button).toBeDefined();
    await button?.trigger("click");

    expect(deleteAll).toHaveBeenCalledTimes(1);
    expect(deleteAll.mock.calls[0]?.[0]).toEqual(orphans);
  });

  it("sperrt die orphan-löschknöpfe nach einem scan-fehler, die liste bleibt sichtbar", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.orphans = [
      { appId: 1, type: "shadercache", path: "/lib/shadercache/1", library: "/lib" },
      { appId: 2, type: "compatdata", path: "/lib/compatdata/2", library: "/lib" },
    ];
    store.setOrphanScanError({ error: "größenmessung fehlgeschlagen" });

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();
    await wrapper.get("#cv-panel-shaders .row").trigger("click");

    expect(
      buttonWithText(wrapper, t("cleanup.cleanAllShaders"))?.attributes("disabled"),
    ).toBeDefined();
    expect(
      buttonWithText(wrapper, t("cleanup.deleteSelected", { n: 1 }))?.attributes("disabled"),
    ).toBeDefined();

    await wrapper.get("#cv-tab-prefixes").trigger("click");
    await wrapper.get("#cv-panel-prefixes .row").trigger("click");
    expect(
      buttonWithText(wrapper, t("cleanup.deleteSelected", { n: 1 }))?.attributes("disabled"),
    ).toBeDefined();
  });

  it("rendert das confirmLabel des offenen dialogs am bestätigen-knopf", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const confirm = useConfirmStore();
    const moveToken = confirm.reserve();
    if (moveToken === null) throw new Error("reserve lieferte kein token");
    confirm.ask(
      {
        title: "verschieben?",
        message: "folge",
        confirmLabel: t("cleanup.moveToTrash"),
      },
      {},
      moveToken,
    );

    const wrapper = mountCleanup({ attachTo: document.body });
    const host = mount(ConfirmDialogHost, { attachTo: document.body });
    await wrapper.vm.$nextTick();
    const confirmButton = () =>
      document.body.querySelectorAll("[role='dialog'] .actions button")[1]?.textContent?.trim();

    expect(confirmButton()).toBe(t("cleanup.moveToTrash"));

    confirm.cancel();
    const deleteToken = confirm.reserve();
    if (deleteToken === null) throw new Error("reserve lieferte kein token");
    confirm.ask({ title: "löschen?", message: "folge" }, {}, deleteToken);
    await wrapper.vm.$nextTick();
    expect(confirmButton()).toBe(t("common.delete"));

    wrapper.unmount();
    host.unmount();
    document.body.innerHTML = "";
  });

  it("kennzeichnet exakte und teilweise größen in allen cleanup-bereichen", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const orphan = (appId: number, type: OrphanEntry["type"], sizeBytes?: number): OrphanEntry =>
      makeOrphan(appId, type, sizeBytes);
    const trash = (appId: number, sizeBytes?: number): TrashEntry =>
      makeTrashEntry({ appId, sizeBytes });
    store.orphans = [orphan(1, "shadercache", 1024), orphan(2, "shadercache")];
    store.orphans.push(orphan(3, "compatdata", 2048), orphan(4, "compatdata"));
    store.steamOwnedPrefixes = [
      { appId: 5, path: "/lib/compatdata/5", library: "/lib", sizeBytes: 4096 },
      { appId: 6, path: "/lib/compatdata/6", library: "/lib" },
    ];
    store.trash = [trash(7, 8192), trash(8)];
    store.trashLibraries = [{ library: "/lib", dir: "/lib/trash", present: true, count: 2 }];

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();

    expect(wrapper.get("[data-testid='shader-total']").text()).toContain(
      t("cleanup.partialSize", { size: formatBytes(1024) }),
    );
    expect(wrapper.get("[data-testid='prefix-total']").text()).toContain(
      t("cleanup.partialSize", { size: formatBytes(2048) }),
    );
    expect(wrapper.get("[data-testid='steam-owned-total']").text()).toContain(
      t("cleanup.partialSize", { size: formatBytes(4096) }),
    );
    expect(wrapper.get("[data-testid='trash-total']").text()).toContain(
      t("cleanup.partialSize", { size: formatBytes(8192) }),
    );

    const shaderRows = wrapper.findAll("#cv-panel-shaders .row");
    await shaderRows[0]?.trigger("click");
    await shaderRows[1]?.trigger("click");
    expect(wrapper.get("[data-testid='orphan-selected-info']").text()).toContain(
      t("cleanup.partialSize", { size: formatBytes(1024) }),
    );

    await wrapper.get("#cv-tab-trash").trigger("click");
    const trashRows = wrapper.findAll("#cv-panel-trash .row");
    await trashRows[0]?.trigger("click");
    await trashRows[1]?.trigger("click");
    expect(wrapper.get("[data-testid='trash-selected-info']").text()).toContain(
      t("cleanup.partialSize", { size: formatBytes(8192) }),
    );
  });

  it("zeigt bei vollständig unbekannten größen nicht gemessen", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.orphans = [
      { appId: 1, type: "shadercache", path: "/shader/1", library: "/lib" },
      { appId: 2, type: "compatdata", path: "/prefix/2", library: "/lib" },
    ];
    store.steamOwnedPrefixes = [{ appId: 3, path: "/owned/3", library: "/lib" }];
    store.trash = [
      {
        appId: 4,
        type: "compatdata",
        path: "/trash/4",
        library: "/lib",
        name: "compatdata_4_1000",
        trashedAt: 1000,
      },
    ];

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();

    expect(wrapper.get("[data-testid='shader-total']").text()).toContain(t("common.notMeasured"));
    expect(wrapper.get("[data-testid='prefix-total']").text()).toContain(t("common.notMeasured"));
    expect(wrapper.get("[data-testid='steam-owned-total']").text()).toContain(
      t("common.notMeasured"),
    );
    expect(wrapper.get("[data-testid='trash-total']").text()).toContain(t("common.notMeasured"));
  });

  it("sperrt destruktive aktionen während der gemeinsamen confirm-reservierung", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.orphans = [
      { appId: 1, type: "shadercache", path: "/shader/1", library: "/lib", sizeBytes: 1024 },
    ];
    store.trash = [
      {
        appId: 2,
        type: "compatdata",
        path: "/trash/2",
        library: "/lib",
        name: "compatdata_2_1000",
        trashedAt: 1000,
        sizeBytes: 1024,
      },
    ];
    const reservation = useConfirmStore().reserve();
    expect(reservation).not.toBeNull();

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();
    expect(
      wrapper
        .findAll("button.action")
        .every((button) => button.attributes("disabled") !== undefined),
    ).toBe(true);

    await wrapper.get("#cv-tab-trash").trigger("click");
    expect(
      wrapper
        .findAll("button.action")
        .every((button) => button.attributes("disabled") !== undefined),
    ).toBe(true);
  });

  it("sperrt die papierkorb-löschknöpfe bei einem scan-fehler und nennt den grund", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.trash = [makeTrashEntry({ appId: 2, sizeBytes: 1024 })];
    store.setTrashScanError({ key: "cleanup.trashUnreadable", params: { paths: "/lib" } });

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();
    await wrapper.get("#cv-tab-trash").trigger("click");
    // auswahl setzen: sonst wäre der eintragsknopf schon wegen leerer auswahl gesperrt
    await wrapper.get("#cv-panel-trash .row").trigger("click");

    const deleteEntry = buttonWithText(wrapper, t("cleanup.trashDeleteEntry"));
    const emptyTrash = buttonWithText(wrapper, t("cleanup.trashEmpty"));
    expect(deleteEntry?.attributes("disabled")).toBeDefined();
    expect(emptyTrash?.attributes("disabled")).toBeDefined();
    expect(deleteEntry?.attributes("title")).toBe(t("cleanup.trashDeleteBlocked"));
    expect(emptyTrash?.attributes("title")).toBe(t("cleanup.trashDeleteBlocked"));
    // der grund steht sichtbar in der aktionsleiste
    expect(wrapper.get("[data-testid='trash-delete-blocked']").text()).toBe(
      t("cleanup.trashDeleteBlocked"),
    );
  });

  it("übersetzt den papierkorb-sperrgrund bei einem sprachwechsel neu", async () => {
    setLocale("de");
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.trash = [makeTrashEntry({ appId: 2, sizeBytes: 1024 })];
    store.setTrashScanError({ key: "cleanup.trashUnreadable", params: { paths: "/lib" } });

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();
    await wrapper.get("#cv-tab-trash").trigger("click");
    const german = wrapper.get("[data-testid='trash-delete-blocked']").text();
    expect(german).toBe(t("cleanup.trashDeleteBlocked"));

    setLocale("en");
    wrapper.vm.$forceUpdate();
    await wrapper.vm.$nextTick();
    const english = wrapper.get("[data-testid='trash-delete-blocked']").text();
    expect(english).toBe(t("cleanup.trashDeleteBlocked"));
    expect(english).not.toBe(german);
    setLocale("de");
  });

  it("zeigt titel, erklärung, hinweis und pfade statt internem claim-text", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    store.incompleteDeletions = [
      {
        path: "/steam/steamapps/compatdata/.protium-delete-claim-abc",
        library: "/steam",
        type: "compatdata",
        name: ".protium-delete-claim-abc",
      },
    ];

    const wrapper = mountCleanup();
    await vi.waitFor(() => expect(wrapper.text()).toContain(t("cleanup.incompleteDeletionsTitle")));

    const text = wrapper.text();
    expect(text).toContain(t("cleanup.incompleteDeletionsTitle"));
    expect(text).toContain(t("cleanup.incompleteDeletionsBody"));
    expect(text).toContain(t("cleanup.incompleteDeletionsHint"));
    expect(text).toContain(".protium-delete-claim-abc");
    expect(text).not.toContain("löschmarkierungen");
    expect(text).not.toContain("leftover deletion claims");
  });

  it("zeigt claim-lesefehler trotz steam-gate und blockiertem leerzustand", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const unreadablePath = "/steam/steamapps/shadercache";
    store.incompleteDeletionsUnreadable = [unreadablePath];
    store.setOrphanError({ key: "errors.steamRunningCleanup" });
    store.blockedBySkipped = true;

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();

    expect(wrapper.text()).toContain(
      t("errors.incompleteDeletionsUnreadable", { paths: unreadablePath }),
    );
    expect(wrapper.text()).toContain(t("errors.steamRunningCleanup"));
    expect(wrapper.get("#cv-panel-shaders").text()).toContain(t("cleanup.unavailable"));
    expect(wrapper.get("#cv-panel-shaders").text()).not.toContain(t("cleanup.empty"));
  });

  it("rendert die claim-lesefehlermeldung nur einmal, auch wenn orphanError sie zusätzlich trägt (A-07)", async () => {
    const store = useCleanupStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    const unreadablePath = "/steam/steamapps/compatdata";
    const claimMessage = t("errors.incompleteDeletionsUnreadable", { paths: unreadablePath });
    store.incompleteDeletionsUnreadable = [unreadablePath];
    store.setOrphanError({
      key: "errors.incompleteDeletionsUnreadable",
      params: { paths: unreadablePath },
    });

    const wrapper = mountCleanup();
    await wrapper.vm.$nextTick();

    const alerts = wrapper
      .findAll("[role='alert']")
      .filter((el) => el.text().includes(claimMessage));
    expect(alerts).toHaveLength(1);
    expect(wrapper.text().split(claimMessage)).toHaveLength(2);
  });

  it("holt cleanup-scans nach, wenn die view vor dem scan-ergebnis gemountet wurde", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    scan.status = "scanning";
    scan.result = null;

    const calls: string[] = [];
    vi.spyOn(store, "scanOrphans").mockImplementation(async () => {
      calls.push("orphans");
    });
    vi.spyOn(store, "scanTrash").mockImplementation(async () => {
      calls.push("trash");
    });

    mountCleanup();
    await settleView();
    expect(store.error).toBeNull();
    expect(calls).toEqual([]);

    // scan liefert das ergebnis nach: der watch holt genau einmal nach
    scan.result = scanResult({ steamRoot: "/steam", libraries: ["/steam"] });
    scan.status = "done";

    await vi.waitFor(() => expect(calls).toEqual(["orphans", "trash"]));
    expect(store.error).toBeNull();

    // kein endlos-watcher: weitere ticks lösen keinen weiteren scan aus
    await settleView();
    expect(calls).toEqual(["orphans", "trash"]);
  });

  it("verwirft den alten cleanup-snapshot während eines library-rescans und lädt danach einmal nach", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/old", libraries: ["/old"] });
    store.orphans = [
      {
        appId: 1,
        type: "shadercache",
        path: "/old/shadercache/1",
        library: "/old",
      },
    ];
    store.trash = [
      {
        appId: 2,
        type: "compatdata",
        path: "/old/.protium-trash/compatdata_2_1000",
        library: "/old",
        name: "compatdata_2_1000",
        trashedAt: 1000,
      },
    ];
    const calls: string[] = [];
    vi.spyOn(store, "scanOrphans").mockImplementation(async () => {
      calls.push("orphans");
    });
    vi.spyOn(store, "scanTrash").mockImplementation(async () => {
      calls.push("trash");
    });

    mountCleanup();
    await vi.waitFor(() => expect(calls).toEqual(["orphans", "trash"]));

    scan.scanGeneration = 2;
    scan.status = "scanning";
    await vi.waitFor(() => expect(store.orphans).toEqual([]));
    expect(store.trash).toEqual([]);

    scan.result = {
      ...scan.result,
      steamRoot: "/new",
      libraries: ["/new"],
    };
    scan.status = "done";
    await vi.waitFor(() => expect(calls).toEqual(["orphans", "trash", "orphans", "trash"]));

    await settleView();
    expect(calls).toEqual(["orphans", "trash", "orphans", "trash"]);
  });

  it.each([
    {
      name: "prefixes, wenn der shadercache leer ist und compatdata einträge hat",
      orphans: [makeOrphan(1, "compatdata")],
      trash: [] as TrashEntry[],
      expected: "prefixes",
    },
    {
      name: "trash, wenn shadercache und compatdata leer sind",
      orphans: [] as OrphanEntry[],
      trash: [makeTrashEntry({ appId: 2, sizeBytes: 1024 })],
      expected: "trash",
    },
    {
      name: "shaders, wenn alle listen leer sind",
      orphans: [] as OrphanEntry[],
      trash: [] as TrashEntry[],
      expected: "shaders",
    },
  ])("wählt beim mount vor: $name", async ({ orphans, trash, expected }) => {
    const store = useCleanupStore();
    const scan = useScanStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    store.orphans = orphans;
    store.trash = trash;

    const wrapper = mountCleanup({ attachTo: document.body });
    await settleView();

    expect(wrapper.get(`#cv-tab-${expected}`).attributes("aria-selected")).toBe("true");
    for (const panel of ["shaders", "prefixes", "trash"] as const) {
      expect(wrapper.get(`#cv-panel-${panel}`).isVisible()).toBe(panel === expected);
    }
    wrapper.unmount();
  });

  it("wechselt nach einem rescan auf den prefix-tab, wenn der shadercache leer wird", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    store.orphans = [makeOrphan(1, "shadercache"), makeOrphan(2, "compatdata")];

    const wrapper = mountCleanup({ attachTo: document.body });
    await settleView();
    // der mount-scan findet shader-caches: der shadertab bleibt stehen
    expect(wrapper.get("#cv-tab-shaders").attributes("aria-selected")).toBe("true");
    expect(wrapper.get("#cv-panel-shaders").isVisible()).toBe(true);
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(false);

    // rescan: der shadercache ist danach leer, compatdata bleibt bestehen
    scan.scanGeneration = 2;
    scan.status = "scanning";
    await settleView();
    store.orphans = [makeOrphan(2, "compatdata")];
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    scan.status = "done";

    await vi.waitFor(() =>
      expect(wrapper.get("#cv-tab-prefixes").attributes("aria-selected")).toBe("true"),
    );
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(true);
    expect(wrapper.get("#cv-panel-shaders").isVisible()).toBe(false);
    wrapper.unmount();
  });

  it("wechselt vom leeren prefix-tab auf trash, wenn nach dem rescan nur trash gefüllt ist", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    vi.spyOn(store, "scanTrash").mockResolvedValue(undefined);
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    store.orphans = [makeOrphan(1, "compatdata")];
    store.trash = [makeTrashEntry({ appId: 2, sizeBytes: 1024 })];

    const wrapper = mountCleanup({ attachTo: document.body });
    await settleView();
    expect(wrapper.get("#cv-tab-prefixes").attributes("aria-selected")).toBe("true");
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(true);
    expect(wrapper.get("#cv-panel-trash").isVisible()).toBe(false);

    scan.scanGeneration = 2;
    scan.status = "scanning";
    await settleView();
    store.orphans = [];
    store.trash = [makeTrashEntry({ appId: 3, sizeBytes: 2048 })];
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    scan.status = "done";

    await vi.waitFor(() =>
      expect(wrapper.get("#cv-tab-trash").attributes("aria-selected")).toBe("true"),
    );
    expect(wrapper.get("#cv-panel-trash").isVisible()).toBe(true);
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(false);
    wrapper.unmount();
  });

  it("leert den cleanup-stand bei einem fehlerstatus", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    scan.status = "error";
    store.orphans = [makeOrphan(1, "shadercache")];
    store.trash = [makeTrashEntry({ appId: 2, sizeBytes: 1024 })];

    mountCleanup();
    await settleView();

    expect(store.orphans).toEqual([]);
    expect(store.trash).toEqual([]);
  });

  it("lässt einen vom nutzer gewählten, nicht-leeren tab nach dem rescan stehen", async () => {
    const store = useCleanupStore();
    const scan = useScanStore();
    vi.spyOn(store, "scanOrphans").mockResolvedValue(undefined);
    const calls: string[] = [];
    vi.spyOn(store, "scanTrash").mockImplementation(async () => {
      calls.push("trash");
    });
    scan.status = "done";
    scan.scanGeneration = 1;
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    store.orphans = [makeOrphan(1, "compatdata")];
    store.trash = [makeTrashEntry({ appId: 2, sizeBytes: 1024 })];

    const wrapper = mountCleanup({ attachTo: document.body });
    await settleView();
    expect(wrapper.get("#cv-tab-prefixes").attributes("aria-selected")).toBe("true");
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(true);
    await wrapper.get("#cv-tab-trash").trigger("click");
    expect(wrapper.get("#cv-panel-trash").isVisible()).toBe(true);
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(false);

    scan.scanGeneration = 2;
    scan.status = "scanning";
    await settleView();
    store.orphans = [makeOrphan(1, "compatdata")];
    store.trash = [makeTrashEntry({ appId: 2, sizeBytes: 1024 })];
    scan.result = scanResult({ steamRoot: "/lib", libraries: ["/lib"] });
    scan.status = "done";

    await vi.waitFor(() => expect(calls).toEqual(["trash", "trash"]));
    await settleView();
    expect(wrapper.get("#cv-tab-trash").attributes("aria-selected")).toBe("true");
    expect(wrapper.get("#cv-panel-trash").isVisible()).toBe(true);
    expect(wrapper.get("#cv-panel-prefixes").isVisible()).toBe(false);
    wrapper.unmount();
  });
});
