// @vitest-environment happy-dom

import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { nextTick } from "vue";
import type {
  CompatToolBulkEntry,
  LaunchOptionsBulkEntry,
  WriteResult,
} from "../../src/core/ports";
import type { ScanResult } from "../../src/core/types";
import { declarationValue, ruleBlock } from "../support/cssRules";
import { customTool, deferred, game, scanResult } from "../support/factories";
import { readRepoFile } from "../support/themeTokens";

const mockIsSteamRunning = vi.hoisted(() => vi.fn<() => Promise<boolean>>(async () => false));
const mockSaveCompatToolsBulk = vi.hoisted(() =>
  vi.fn<(steamRoot: string, entries: CompatToolBulkEntry[]) => Promise<WriteResult>>(
    async () => "written",
  ),
);
const mockSaveLaunchOptionsBulk = vi.hoisted(() =>
  vi.fn<
    (
      steamRoot: string,
      accountId: string,
      entries: LaunchOptionsBulkEntry[],
    ) => Promise<WriteResult>
  >(async () => "written"),
);
const mockLogDiagnostic = vi.hoisted(() => vi.fn(async () => {}));

vi.mock("../../src/core/adapters/tauri", () => ({
  tauriPorts: {
    fs: {},
    http: {},
    settings: {},
    cache: {
      get: vi.fn(async () => null),
      set: vi.fn(async () => {}),
    },
    system: {
      isSteamRunning: mockIsSteamRunning,
      saveCompatToolsBulk: mockSaveCompatToolsBulk,
      saveLaunchOptionsBulk: mockSaveLaunchOptionsBulk,
      logDiagnostic: mockLogDiagnostic,
    },
  },
}));
vi.mock("../../src/ui/components/FilterBar.vue", () => ({
  default: { template: '<div data-testid="filter-bar"><slot name="actions" /></div>' },
}));
vi.mock("../../src/ui/components/GameDetailDrawer.vue", () => ({
  default: { template: '<div data-testid="game-drawer" />' },
}));
vi.mock("../../src/ui/components/GameCard.vue", () => ({
  default: {
    props: ["game"],
    template: '<article class="mock-card">{{ game.name }}</article>',
  },
}));

import { setLocale, t } from "../../src/ui/i18n";
import { useConfigStore } from "../../src/ui/stores/configStore";
import { useLibraryStore } from "../../src/ui/stores/libraryStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import LibraryView from "../../src/ui/views/LibraryView.vue";

function bulkScanResult(overrides: Partial<ScanResult> = {}): ScanResult {
  return scanResult({
    games: [
      game({
        appId: 620,
        name: "Portal 2",
        compatTool: "default",
        compatToolSource: "default",
        launchOptions: "gamemoderun %command%",
      }),
      game({
        appId: 730,
        name: "Counter-Strike 2",
        compatTool: "proton_9",
        compatToolSource: "explicit",
        launchOptions: undefined,
      }),
    ],
    compatToolsInstalled: [customTool("GE-Proton9-27")],
    steamUserId: "12345",
    ...overrides,
  });
}

const mounted: { unmount: () => void }[] = [];
function mountView() {
  const wrapper = mount(LibraryView, { attachTo: document.body });
  mounted.push(wrapper);
  return wrapper;
}

async function enterSelectionMode(wrapper: ReturnType<typeof mountView>) {
  await wrapper.get('[data-testid="bulk-mode-toggle"]').trigger("click");
}

beforeEach(() => {
  setActivePinia(createPinia());
  setLocale("de");
  mockIsSteamRunning.mockReset();
  mockIsSteamRunning.mockResolvedValue(false);
  mockSaveCompatToolsBulk.mockReset();
  mockSaveCompatToolsBulk.mockResolvedValue("written");
  mockSaveLaunchOptionsBulk.mockReset();
  mockSaveLaunchOptionsBulk.mockResolvedValue("written");
  mockLogDiagnostic.mockReset();
  mockLogDiagnostic.mockResolvedValue(undefined);
  const scan = useScanStore();
  scan.result = bulkScanResult();
  scan.status = "done";
});

afterEach(() => {
  for (const wrapper of mounted.splice(0)) wrapper.unmount();
  document.body.innerHTML = "";
  setLocale("en");
});

describe("LibraryView Mehrfachauswahl und Bulk-Aktionen (F3)", () => {
  it("blendet Bulk-Leiste und Cover-Checkboxen standardmäßig aus und zeigt sie erst im Auswahlmodus", async () => {
    const wrapper = mountView();

    const modeBtn = wrapper.get('[data-testid="bulk-mode-toggle"]');
    expect(modeBtn.attributes("aria-pressed")).toBe("false");
    expect(modeBtn.text()).toBe(t("bulk.enterMode"));
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-testid="game-select-checkbox"]')).toHaveLength(0);

    await enterSelectionMode(wrapper);
    expect(modeBtn.attributes("aria-pressed")).toBe("true");
    expect(modeBtn.text()).toBe(t("bulk.exitMode"));
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(true);
    expect(wrapper.findAll('[data-testid="game-select-checkbox"]')).toHaveLength(2);

    await wrapper.findAll('[data-testid="game-select-checkbox"]')[0]?.trigger("change");
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 1 }),
    );

    await modeBtn.trigger("click");
    expect(modeBtn.attributes("aria-pressed")).toBe("false");
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-testid="game-select-checkbox"]')).toHaveLength(0);

    // Beim erneuten Aktivieren ist die frühere Auswahl geleert
    await enterSelectionMode(wrapper);
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 0 }),
    );
  });

  it("beendet den Auswahlmodus automatisch und leert die Auswahl, wenn Filter 0 Treffer liefern", async () => {
    const wrapper = mountView();
    const lib = useLibraryStore();

    await enterSelectionMode(wrapper);
    await wrapper.findAll('[data-testid="game-select-checkbox"]')[0]?.trigger("change");
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 1 }),
    );

    lib.search = "nicht-vorhandenes-spiel-xyz";
    await nextTick();
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="bulk-mode-toggle"]').exists()).toBe(false);

    lib.search = "";
    await nextTick();
    await enterSelectionMode(wrapper);
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 0 }),
    );
  });

  it("wählt Spiele einzeln oder komplett aus und aktiviert die Aktionsleiste entsprechend", async () => {
    const wrapper = mountView();
    await enterSelectionMode(wrapper);

    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-launch-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 0 }),
    );

    const boxes = wrapper.findAll('[data-testid="game-select-checkbox"]');
    expect(boxes).toHaveLength(2);
    await boxes[0]?.trigger("change");
    await flushPromises();

    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 1 }),
    );
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeUndefined();
    expect(wrapper.get('[data-testid="bulk-launch-btn"]').attributes("disabled")).toBeUndefined();

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 2 }),
    );

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 0 }),
    );
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();
  });

  it("sperrt Startoptionen ohne steamUserId, aber lässt Proton-Bulk aktiv", async () => {
    useScanStore().result = bulkScanResult({ steamUserId: null });
    const wrapper = mountView();
    await enterSelectionMode(wrapper);

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();

    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeUndefined();
    expect(wrapper.get('[data-testid="bulk-launch-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-action-bar"]').text()).toContain(
      t("bulk.noSteamAccountHint"),
    );
  });

  it("sperrt beide Bulk-Aktionen, wenn Steam läuft oder ein Schreibvorgang aktiv ist", async () => {
    mockIsSteamRunning.mockResolvedValue(true);
    const wrapper = mountView();
    await enterSelectionMode(wrapper);

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();

    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-launch-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-action-bar"]').text()).toContain(
      t("errors.codes.steamRunning"),
    );

    mockIsSteamRunning.mockResolvedValue(false);
    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeUndefined();

    useConfigStore().bulkWriting = true;
    await nextTick();
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-launch-btn"]').attributes("disabled")).toBeDefined();
  });

  it("prüft Steam-Status nach Rescan bei aktiver Auswahl neu und blockiert veraltete Antworten ohne Fehlerblitz", async () => {
    const firstCheck = deferred<boolean>();
    const secondCheck = deferred<boolean>();
    mockIsSteamRunning
      .mockReturnValueOnce(firstCheck.promise)
      .mockReturnValueOnce(secondCheck.promise);
    const wrapper = mountView();
    await enterSelectionMode(wrapper);

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await nextTick();
    // Während der erste Check noch läuft, sperren die Buttons ohne Fehlertext.
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-action-bar"]').text()).not.toContain(
      t("errors.codes.steamCheckUnavailable"),
    );

    // Abwählen und neu auswählen: die alte Antwort darf den neuen Check nicht freischalten.
    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    firstCheck.resolve(false);
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();

    secondCheck.resolve(false);
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeUndefined();

    // Rescan mit aktiver Auswahl prüft Steam erneut statt dauerhaft zu sperren.
    mockIsSteamRunning.mockResolvedValueOnce(false);
    useScanStore().scanGeneration += 1;
    await flushPromises();
    expect(mockIsSteamRunning).toHaveBeenCalledTimes(3);
    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeUndefined();
  });

  it("sperrt Bulk-Aktionen fail-closed, wenn der Steam-Status nicht prüfbar ist", async () => {
    mockIsSteamRunning.mockRejectedValue(new Error("proc unreadable"));
    const wrapper = mountView();
    await enterSelectionMode(wrapper);

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();

    expect(wrapper.get('[data-testid="bulk-compat-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-launch-btn"]').attributes("disabled")).toBeDefined();
    expect(wrapper.get('[data-testid="bulk-action-bar"]').text()).toContain(
      t("errors.codes.steamCheckUnavailable"),
    );
    expect(mockLogDiagnostic).toHaveBeenCalled();
  });

  it("führt Bulk-Compat-Änderung nach Vorschau-Bestätigung aus und räumt die Auswahl auf", async () => {
    const wrapper = mountView();
    const scan = useScanStore();
    await enterSelectionMode(wrapper);

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-testid="bulk-compat-btn"]').trigger("click");
    await nextTick();

    const trigger = document.body.querySelector<HTMLButtonElement>("#bulk-compat-tool");
    if (!trigger) throw new Error("SelectBox fehlt");
    trigger.click();
    await nextTick();
    const geOption = Array.from(
      document.body.querySelectorAll<HTMLElement>('[role="option"]'),
    ).find((el) => el.textContent?.trim() === "GE-Proton9-27");
    if (!geOption) throw new Error("GE-Option fehlt");
    geOption.click();
    await nextTick();

    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    if (!confirmBtn) throw new Error("Confirm-Knopf fehlt");
    confirmBtn.click();
    await flushPromises();

    expect(mockSaveCompatToolsBulk).toHaveBeenCalledExactlyOnceWith("/home/u/.steam", [
      { appId: 730, toolName: "GE-Proton9-27" },
      { appId: 620, toolName: "GE-Proton9-27" },
    ]);
    expect(document.body.querySelector('[role="dialog"]')).toBeNull();
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);
    expect(wrapper.get('[data-testid="bulk-mode-toggle"]').attributes("aria-pressed")).toBe(
      "false",
    );
    expect(scan.result?.games.every((entry) => entry.compatTool === "GE-Proton9-27")).toBe(true);
  });

  it("führt Bulk-Startoptionen im append-Modus nach Vorschau-Bestätigung aus", async () => {
    const wrapper = mountView();
    await enterSelectionMode(wrapper);

    await wrapper.get('[data-testid="bulk-select-all"]').trigger("click");
    await flushPromises();
    await wrapper.get('[data-testid="bulk-launch-btn"]').trigger("click");
    await nextTick();

    const appendBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-mode-append"]',
    );
    const input = document.body.querySelector<HTMLInputElement>("#bulk-launch-input");
    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    if (!appendBtn || !input || !confirmBtn) throw new Error("Dialog-Controls fehlen");

    appendBtn.click();
    await nextTick();
    input.value = "-novid";
    input.dispatchEvent(new Event("input"));
    await nextTick();

    confirmBtn.click();
    await flushPromises();

    expect(mockSaveLaunchOptionsBulk).toHaveBeenCalledExactlyOnceWith("/home/u/.steam", "12345", [
      { appId: 730, launchOptions: "-novid" },
      { appId: 620, launchOptions: "gamemoderun %command% -novid" },
    ]);
    expect(document.body.querySelector('[role="dialog"]')).toBeNull();
  });

  it("rendert eine zugängliche SVG-Checkbox je Karte mit ausgewähltem Status am Listenelement", async () => {
    const wrapper = mountView();
    await enterSelectionMode(wrapper);
    const items = wrapper.findAll("li.grid-item");
    expect(items).toHaveLength(2);

    for (const item of items) {
      const label = item.get("label.card-select");
      const input = label.get<HTMLInputElement>('input.card-select-input[type="checkbox"]');
      expect(input.attributes("data-testid")).toBe("game-select-checkbox");
      expect(input.attributes("aria-label")).toBeTruthy();

      const box = label.get('span.card-select-box[aria-hidden="true"]');
      expect(box.find("svg.card-select-check path").exists()).toBe(true);
      expect(item.classes()).not.toContain("selected");
    }

    const firstItem = items[0];
    if (!firstItem) throw new Error("erstes grid-item fehlt");
    const firstInput = firstItem.get<HTMLInputElement>("input.card-select-input");
    await firstInput.trigger("change");
    await flushPromises();

    expect(firstInput.element.checked).toBe(true);
    expect(firstItem.classes()).toContain("selected");
  });

  it("sichert Kontrast auf hellen und dunklen Covern sowie stabilen Scroll-Container per CSS", () => {
    const source = readRepoFile("src/ui/views/LibraryView.vue");

    const libraryBlock = ruleBlock(source, ".library");
    expect(declarationValue(libraryBlock, "overflow-y")).toBe("auto");
    expect(declarationValue(libraryBlock, "overflow-x")).toBe("hidden");

    const boxBlock = ruleBlock(source, ".card-select-box");
    expect(declarationValue(boxBlock, "background")).toContain("var(--bg-0)");
    expect(declarationValue(boxBlock, "border")).toContain("var(--fg-1)");
    expect(declarationValue(boxBlock, "color")).toBe("var(--on-signal)");
    expect(declarationValue(boxBlock, "box-shadow")).toContain("var(--bg-0)");
    const transition = declarationValue(boxBlock, "transition") ?? "";
    expect(transition).not.toContain("transform");
    expect(transition).not.toContain("opacity");

    const checkedBoxBlock = ruleBlock(source, ".card-select-input:checked + .card-select-box");
    expect(declarationValue(checkedBoxBlock, "background")).toBe("var(--signal)");
    expect(declarationValue(checkedBoxBlock, "border-color")).toBe("var(--signal)");

    const focusBoxBlock = ruleBlock(source, ".card-select-input:focus-visible + .card-select-box");
    expect(declarationValue(focusBoxBlock, "outline")).toContain("var(--signal)");
  });

  it("behält Auswahlmodus und Auswahl bei aktivem prefixDiffers-Filter während eines Rescans (U8)", async () => {
    const scan = useScanStore();
    const lib = useLibraryStore();
    scan.result = bulkScanResult();
    scan.status = "done";
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      730: { appId: 730, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton9-27" },
    };
    lib.prefixDiffers = true;

    const wrapper = mountView();
    await nextTick();
    await enterSelectionMode(wrapper);

    const boxes = wrapper.findAll('[data-testid="game-select-checkbox"]');
    expect(boxes).toHaveLength(1);
    await boxes[0]?.trigger("change");
    await flushPromises();
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 1 }),
    );

    // Rescan beginnt: prefixMeta wird zunächst geleert -> sichtbare Treffer werden 0.
    // Die Bulk-Leiste ist bei 0 Treffern ausgeblendet, selectionMode + Auswahl bleiben aber erhalten.
    scan.status = "scanning";
    scan.prefixMetaStatus = "idle";
    scan.prefixMetaByAppId = {};
    await nextTick();
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);

    // Scan fertig, Prefix-Metadaten laden noch asynchron.
    scan.status = "done";
    scan.prefixMetaStatus = "loading";
    await nextTick();
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);

    // Metadaten wieder da mit demselben Abweichler -> Leiste und Auswahl erscheinen wieder unverändert.
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      730: { appId: 730, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton9-27" },
    };
    await nextTick();
    expect(wrapper.get('[data-testid="bulk-mode-toggle"]').attributes("aria-pressed")).toBe("true");
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(true);
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 1 }),
    );

    // Wenn die fertigen Prefix-Daten dann tatsächlich keine Treffer liefern -> zurücksetzen.
    scan.prefixMetaByAppId = {};
    await nextTick();
    expect(wrapper.find('[data-testid="bulk-action-bar"]').exists()).toBe(false);

    // Bei erneuten Treffern ist selectionMode beendet und die frühere Auswahl geleert.
    scan.prefixMetaByAppId = {
      730: { appId: 730, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton9-27" },
    };
    await nextTick();
    expect(wrapper.get('[data-testid="bulk-mode-toggle"]').attributes("aria-pressed")).toBe(
      "false",
    );
    await enterSelectionMode(wrapper);
    expect(wrapper.get('[data-testid="bulk-selected-count"]').text()).toBe(
      t("bulk.selectedCount", { n: 0 }),
    );
  });
});
