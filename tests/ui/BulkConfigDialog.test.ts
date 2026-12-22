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
import { deferred, game, scanResult } from "../support/factories";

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

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({
      system: {
        saveCompatToolsBulk: mockSaveCompatToolsBulk,
        saveLaunchOptionsBulk: mockSaveLaunchOptionsBulk,
        logDiagnostic: mockLogDiagnostic,
      },
    }),
  };
});

import BulkConfigDialog from "../../src/ui/components/BulkConfigDialog.vue";
import { setLocale, t } from "../../src/ui/i18n";
import { useConfigStore } from "../../src/ui/stores/configStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";

const mounted: { unmount: () => void }[] = [];
function mountDialog(props: InstanceType<typeof BulkConfigDialog>["$props"]) {
  const wrapper = mount(BulkConfigDialog, { props, attachTo: document.body });
  mounted.push(wrapper);
  return wrapper;
}

const sampleGames = () => [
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
    compatTool: "GE-Proton9-27",
    compatToolSource: "explicit",
    launchOptions: undefined,
  }),
];

const compatOptions = [
  { value: "__default__", label: "Steam default" },
  { value: "GE-Proton9-27", label: "GE-Proton9-27" },
  { value: "proton_experimental", label: "Proton Experimental" },
];

beforeEach(() => {
  setActivePinia(createPinia());
  setLocale("de");
  mockSaveCompatToolsBulk.mockReset();
  mockSaveCompatToolsBulk.mockResolvedValue("written");
  mockSaveLaunchOptionsBulk.mockReset();
  mockSaveLaunchOptionsBulk.mockResolvedValue("written");
  mockLogDiagnostic.mockReset();
  mockLogDiagnostic.mockResolvedValue(undefined);
  const scan = useScanStore();
  scan.result = scanResult({
    games: sampleGames(),
    steamUserId: "12345",
  });
});

afterEach(() => {
  for (const wrapper of mounted.splice(0)) wrapper.unmount();
  document.body.innerHTML = "";
  setLocale("en");
});

describe("BulkConfigDialog", () => {
  it("rendert barrierefreien Dialog, sperrt den Hintergrund über uiStore und sendet exakten Compat-Diff", async () => {
    const ui = useUiStore();
    const wrapper = mountDialog({
      mode: "compat",
      games: sampleGames(),
      compatOptions,
    });
    await nextTick();

    const dialog = document.body.querySelector<HTMLElement>('[role="dialog"]');
    expect(dialog).not.toBeNull();
    expect(dialog?.getAttribute("aria-modal")).toBe("true");
    expect(dialog?.getAttribute("aria-labelledby")).toBeTruthy();
    expect(dialog?.getAttribute("aria-describedby")).toBeTruthy();
    expect(ui.modalCount).toBe(1);
    expect(ui.explanationCount).toBe(0);

    // Wähle GE-Proton9-27 in SelectBox
    const trigger = document.body.querySelector<HTMLButtonElement>("#bulk-compat-tool");
    if (!trigger) throw new Error("SelectBox-Trigger fehlt");
    trigger.click();
    await nextTick();
    const option = Array.from(document.body.querySelectorAll<HTMLElement>('[role="option"]')).find(
      (el) => el.textContent?.trim() === "GE-Proton9-27",
    );
    if (!option) throw new Error("GE-Proton9-27 Option fehlt");
    option.click();
    await nextTick();

    const rows = Array.from(document.body.querySelectorAll('[data-testid="bulk-preview-row"]'));
    expect(rows).toHaveLength(2);
    expect(rows[0]?.textContent).toContain("Portal 2");
    expect(rows[0]?.textContent).toContain("GE-Proton9-27");
    expect(rows[1]?.textContent).toContain("Counter-Strike 2");
    expect(rows[1]?.classList.contains("unchanged")).toBe(true);

    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    if (!confirmBtn) throw new Error("Confirm-Knopf fehlt");
    expect(confirmBtn.disabled).toBe(false);
    confirmBtn.click();
    await flushPromises();

    // Nur das tatsächlich geänderte Spiel (620) wird gesendet (Vorschau === Payload)
    expect(mockSaveCompatToolsBulk).toHaveBeenCalledExactlyOnceWith("/home/u/.steam", [
      { appId: 620, toolName: "GE-Proton9-27" },
    ]);
    expect(wrapper.emitted("applied")).toEqual([["written"]]);

    wrapper.unmount();
    expect(ui.modalCount).toBe(0);
  });

  it("deaktiviert Anwenden bei 0 geänderten Spielen", async () => {
    mountDialog({
      mode: "compat",
      games: [game({ appId: 620, name: "Portal 2", compatTool: "default" })],
      compatOptions,
    });
    await nextTick();

    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    expect(confirmBtn?.disabled).toBe(true);
    expect(document.body.textContent).toContain(t("bulk.previewEmpty"));
  });

  it("unterstützt replace und append bei Startoptionen und sendet exakte Vorschau-Payload", async () => {
    const wrapper = mountDialog({
      mode: "launch",
      games: sampleGames(),
      compatOptions,
    });
    await nextTick();

    const appendBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-mode-append"]',
    );
    const input = document.body.querySelector<HTMLInputElement>("#bulk-launch-input");
    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    if (!appendBtn || !input || !confirmBtn) throw new Error("Launch-Controls fehlen");

    // Append mit leerem Input -> keine Änderung -> deaktiviert
    appendBtn.click();
    await nextTick();
    expect(confirmBtn.disabled).toBe(true);

    // Eingabe setzen -> beide Spiele ändern sich sauber mit Leerzeichen getrennt
    input.value = "-novid";
    input.dispatchEvent(new Event("input"));
    await nextTick();

    const rows = Array.from(document.body.querySelectorAll('[data-testid="bulk-preview-row"]'));
    expect(rows[0]?.textContent).toContain("gamemoderun %command% -novid");
    expect(rows[1]?.textContent).toContain("-novid");
    expect(confirmBtn.disabled).toBe(false);

    confirmBtn.click();
    await flushPromises();

    expect(mockSaveLaunchOptionsBulk).toHaveBeenCalledExactlyOnceWith("/home/u/.steam", "12345", [
      { appId: 620, launchOptions: "gamemoderun %command% -novid" },
      { appId: 730, launchOptions: "-novid" },
    ]);
    expect(wrapper.emitted("applied")).toEqual([["written"]]);
  });

  it("schließt per Escape, stellt Fokus wieder her und hält Tab im Dialog", async () => {
    const opener = document.createElement("button");
    opener.textContent = "open";
    document.body.appendChild(opener);
    opener.focus();

    const wrapper = mountDialog({
      mode: "launch",
      games: sampleGames(),
      compatOptions,
    });
    await nextTick();

    const dialog = document.body.querySelector<HTMLElement>('[role="dialog"]');
    if (!dialog) throw new Error("Dialog fehlt");

    // Tab am letzten fokussierbaren Button (bei Änderung: confirmBtn) springt zum ersten fokussierbaren Element.
    const input = document.body.querySelector<HTMLInputElement>("#bulk-launch-input");
    const modeReplace = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-mode-replace"]',
    );
    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    if (!input || !modeReplace || !confirmBtn) throw new Error("Launch-Controls fehlen");
    input.value = "-novid";
    input.dispatchEvent(new Event("input"));
    await nextTick();
    expect(confirmBtn.disabled).toBe(false);

    confirmBtn.focus();
    const tabEvent = new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true });
    dialog.dispatchEvent(tabEvent);
    expect(tabEvent.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(modeReplace);

    // Escape emittiert close
    dialog.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
    expect(wrapper.emitted("close")).toHaveLength(1);

    wrapper.unmount();
    expect(document.activeElement).toBe(opener);
  });

  it("meldet steam-running im Dialog, sperrt während Write und blockiert > 500 Einträge", async () => {
    const gate = deferred<WriteResult>();
    mockSaveCompatToolsBulk.mockReturnValueOnce(gate.promise);
    const wrapper = mountDialog({
      mode: "compat",
      games: sampleGames(),
      compatOptions,
    });
    await nextTick();

    // Standard (__default__) ändert Spiel 730 (von GE-Proton9-27 auf default)
    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    const cancelBtn = document.body.querySelector<HTMLButtonElement>('[data-testid="bulk-cancel"]');
    const selectTrigger = document.body.querySelector<HTMLButtonElement>("#bulk-compat-tool");
    const dialog = document.body.querySelector<HTMLElement>('[role="dialog"]');
    const backdrop = document.body.querySelector<HTMLElement>(".backdrop");
    if (!confirmBtn || !cancelBtn || !selectTrigger || !dialog || !backdrop) {
      throw new Error("Buttons fehlen");
    }

    confirmBtn.click();
    await nextTick();
    expect(useConfigStore().bulkWriting).toBe(true);
    expect(confirmBtn.disabled).toBe(true);
    expect(cancelBtn.disabled).toBe(true);
    expect(selectTrigger.disabled).toBe(true);

    dialog.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
    backdrop.click();
    expect(wrapper.emitted("close")).toBeUndefined();

    gate.reject("steam-running");
    await flushPromises();

    expect(useConfigStore().bulkWriting).toBe(false);
    expect(document.body.querySelector('[data-testid="bulk-error"]')?.textContent).toContain(
      t("errors.codes.steamRunning"),
    );
    expect(wrapper.emitted("applied")).toBeUndefined();
    expect(wrapper.emitted("steam-running")).toHaveLength(1);

    // 501 geänderte Einträge blockieren Anwenden, exakt 500 bleiben erlaubt.
    wrapper.unmount();
    const bulkGames = (count: number) =>
      Array.from({ length: count }, (_, i) =>
        game({ appId: i + 1, name: `Game ${i + 1}`, compatTool: "GE-Proton9-27" }),
      );
    setLocale("en");
    const overWrapper = mountDialog({
      mode: "compat",
      games: bulkGames(501),
      compatOptions,
    });
    await nextTick();
    const overBtn = document.body.querySelector<HTMLButtonElement>('[data-testid="bulk-confirm"]');
    expect(overBtn?.disabled).toBe(true);
    expect(document.body.textContent).toContain(t("bulk.tooManyEntries", { n: 501, max: 500 }));

    overWrapper.unmount();
    mountDialog({
      mode: "compat",
      games: bulkGames(500),
      compatOptions,
    });
    await nextTick();
    const boundaryBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    expect(boundaryBtn?.disabled).toBe(false);
    expect(document.body.textContent).not.toContain(t("bulk.tooManyEntries", { n: 500, max: 500 }));
  });

  it("übersetzt einen Schreibfehler bei sprachwechsel (de -> en)", async () => {
    mockSaveCompatToolsBulk.mockRejectedValueOnce({ code: "steam-running" });
    mountDialog({
      mode: "compat",
      games: sampleGames(),
      compatOptions,
    });
    await nextTick();

    const confirmBtn = document.body.querySelector<HTMLButtonElement>(
      '[data-testid="bulk-confirm"]',
    );
    if (!confirmBtn) throw new Error("Confirm-Knopf fehlt");
    confirmBtn.click();
    await flushPromises();

    const error = () => document.body.querySelector<HTMLElement>('[data-testid="bulk-error"]');
    const german = error()?.textContent;
    expect(german).toBe(t("errors.codes.steamRunning"));

    setLocale("en");
    await nextTick();
    const english = error()?.textContent;
    expect(english).toBe("Steam is currently running. Please close Steam before making changes.");
    expect(english).not.toBe(german);
  });
});
