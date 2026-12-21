// @vitest-environment happy-dom

import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { nextTick } from "vue";
import { version as packageVersion } from "../../package.json";
import { game, scanResult } from "../support/factories";
import { readRepoFile } from "../support/themeTokens";

const mockCheckForUpdate = vi.hoisted(() => vi.fn());
const mockOpenExternal = vi.hoisted(() => vi.fn());
const mockLogDiagnostic = vi.hoisted(() =>
  vi.fn<(level: string, message: string) => Promise<void>>(async () => {}),
);
const mockSettingsLoad = vi.hoisted(() => vi.fn<() => Promise<string | null>>(async () => null));
const mockSettingsSave = vi.hoisted(() => vi.fn<(value: string) => Promise<void>>(async () => {}));

vi.mock("../../src/ui/components/ProtiumLogo.vue", () => ({
  default: { template: '<span aria-hidden="true" />' },
}));
vi.mock("../../src/ui/views/LibraryView.vue", () => ({
  default: { template: "<div />" },
}));
vi.mock("../../src/ui/views/ProtonManagerView.vue", () => ({
  default: { template: "<div />" },
}));
vi.mock("../../src/ui/views/CleanupView.vue", () => ({
  default: { template: "<div />" },
}));
vi.mock("../../src/ui/i18n", async () => {
  const { shallowRef } = await import("vue");
  const locale = shallowRef<"de" | "en">("en");
  return {
    locale,
    setLocale: (l: "de" | "en") => {
      locale.value = l;
    },
    t: (key: string, params?: Record<string, string | number>) =>
      key === "app.updateAvailable"
        ? `Protium v${params?.version} ist verfügbar (installiert: v${params?.current}).`
        : key,
  };
});
vi.mock("../../src/core/update", () => ({
  checkForUpdate: mockCheckForUpdate,
  UPDATE_RELEASE_URL: "https://github.com/Tzyber/protium-steam-play-proton-manager/releases",
}));
vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({
      settings: { load: mockSettingsLoad, save: mockSettingsSave },
      system: { openExternal: mockOpenExternal, logDiagnostic: mockLogDiagnostic },
    }),
  };
});

import App from "../../src/ui/App.vue";
import { setLocale } from "../../src/ui/i18n";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useLibraryStore } from "../../src/ui/stores/libraryStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";

const mounted: { unmount: () => void }[] = [];
function mountApp(options?: Parameters<typeof mount>[1]) {
  const wrapper = mount(App, options);
  mounted.push(wrapper);
  return wrapper;
}

beforeEach(() => {
  setActivePinia(createPinia());
  setLocale("en");
  vi.spyOn(useScanStore(), "runScan").mockResolvedValue(undefined);
  mockCheckForUpdate.mockResolvedValue(null);
  mockOpenExternal.mockResolvedValue(undefined);
  mockLogDiagnostic.mockResolvedValue(undefined);
  mockSettingsLoad.mockResolvedValue(null);
  mockSettingsSave.mockResolvedValue(undefined);
});

afterEach(() => {
  for (const wrapper of mounted.splice(0)) wrapper.unmount();
  useUiStore().dismissNotification();
  useConfirmStore().cancel();
  document.body.innerHTML = "";
  setLocale("en");
  vi.restoreAllMocks();
  mockCheckForUpdate.mockReset();
  mockOpenExternal.mockReset();
  mockLogDiagnostic.mockReset();
  mockSettingsLoad.mockReset();
  mockSettingsSave.mockReset();
});

describe("App modal background", () => {
  it("zeigt die release-version aus dem paketstand im statusblock", () => {
    const wrapper = mountApp();

    expect(wrapper.get(".readout-version").text()).toContain(`v${packageVersion}`);
  });

  it("gibt dem hauptbereich einen programmatisch fokussierbaren skip-link-anker", () => {
    const wrapper = mountApp();

    expect(wrapper.get("#main-content").attributes("tabindex")).toBe("-1");
  });

  it("setzt inert auf die gesamte shell, wenn ein modal aktiv ist", () => {
    // V2: die sperre wird aus dem zustand abgeleitet, nicht vorab gesetzt.
    // Der Drawer zählt nur, wenn seine Auswahl im Scan auflösbar ist.
    const ui = useUiStore();
    const scan = useScanStore();
    ui.selectedAppId = 620;
    scan.result = scanResult({ games: [game({ appId: 620 })] });
    const wrapper = mountApp();

    expect(ui.inertMain).toBe(true);
    expect(wrapper.get(".app-background").attributes("inert")).toBeDefined();
    expect(wrapper.find(".shell").attributes("inert")).toBeUndefined();
    expect(wrapper.find(".sidebar").attributes("inert")).toBeUndefined();
  });

  it("confirm-dialog setzt inert beim öffnen und räumt beim schließen auf", async () => {
    const ui = useUiStore();
    const confirm = useConfirmStore();
    const wrapper = mountApp();
    await nextTick();
    expect(wrapper.find(".app-background").attributes("inert")).toBeUndefined();

    const token = confirm.reserve();
    if (token === null) throw new Error("reserve lieferte kein token");
    expect(confirm.ask({ title: "löschen?", message: "folge" }, {}, token)).toBe(true);
    await nextTick();
    expect(ui.inertMain).toBe(true);

    confirm.cancel();
    await nextTick();
    expect(ui.inertMain).toBe(false);
  });

  it("rendert den bestätigungsdialog nach ansichtswechsel zwischen reserve und ask", async () => {
    const wrapper = mountApp({ attachTo: document.body });
    const confirm = useConfirmStore();
    await nextTick();
    expect(wrapper.find(".app-background").attributes("inert")).toBeUndefined();

    const token = confirm.reserve();
    if (token === null) throw new Error("reserve lieferte kein token");

    const ui = useUiStore();
    ui.go("proton");
    await nextTick();
    ui.go("library");
    await nextTick();

    expect(confirm.ask({ title: "entfernen?", message: "folge" }, {}, token)).toBe(true);
    await nextTick();
    const dialog = document.querySelector('[role="dialog"]');
    const main = document.getElementById("main-content");
    expect(dialog).not.toBeNull();
    expect(dialog?.closest("[inert]")).toBeNull();
    expect(main?.closest("[inert]")).not.toBeNull();

    dialog?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await nextTick();
    await nextTick();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(main?.closest("[inert]")).toBeNull();
  });

  it("verschachtelte dialoge halten die sperre, bis der letzte schliesst (V2)", async () => {
    // V2: drawer offen + erklär-panel offen. Schliesst das panel, bleibt der
    // hintergrund inert, solange der drawer offen ist.
    mountApp();
    await nextTick();

    const ui = useUiStore();
    const scan = useScanStore();
    ui.selectedAppId = 620;
    scan.result = scanResult({ games: [game({ appId: 620 })] });
    ui.openExplanation();
    await nextTick();
    expect(ui.inertMain).toBe(true);

    ui.closeExplanation();
    await nextTick();
    expect(ui.inertMain).toBe(true);

    ui.selectedAppId = null;
    scan.result = null;
    await nextTick();
    expect(ui.inertMain).toBe(false);

    ui.openModal();
    await nextTick();
    expect(ui.inertMain).toBe(true);
    ui.closeModal();
    await nextTick();
    expect(ui.inertMain).toBe(false);
  });

  it("gibt die sperre frei, wenn die auswahl im scan nicht mehr existiert (Review V2)", async () => {
    // Rescan ohne das offene Spiel: der Drawer rendert nichts, die Sperre darf
    // nicht stehen bleiben (sonst ist die Navigation gesperrt).
    mountApp();
    const ui = useUiStore();
    const scan = useScanStore();
    ui.selectedAppId = 620;
    scan.result = scanResult({ games: [game({ appId: 620 })] });
    await nextTick();
    expect(ui.inertMain).toBe(true);

    scan.result = scanResult({ games: [game({ appId: 999 })] });
    await nextTick();
    expect(ui.inertMain).toBe(false);
  });

  it("gibt die sperre beim ansichtswechsel frei (Review V2)", async () => {
    mountApp();
    const ui = useUiStore();
    const scan = useScanStore();
    ui.selectedAppId = 620;
    scan.result = scanResult({ games: [game({ appId: 620 })] });
    await nextTick();
    expect(ui.inertMain).toBe(true);

    ui.go("cleanup");
    await nextTick();
    expect(ui.selectedAppId).toBeNull();
    expect(ui.inertMain).toBe(false);
  });

  it("hält toast außerhalb des inert-bereichs, solange der drawer offen ist", async () => {
    const ui = useUiStore();
    const scan = useScanStore();
    scan.result = scanResult({ games: [game({ appId: 620 })] });
    ui.selectedAppId = 620;
    mountApp({ attachTo: document.body });
    ui.showNotification("x");
    await nextTick();

    expect(document.querySelector(".app-background")?.hasAttribute("inert")).toBe(true);
    const toast = document.querySelector(".toast");
    expect(toast).not.toBeNull();
    expect(toast?.closest("[inert]")).toBeNull();
  });

  it("legt --z-toast über --z-confirm in tokens.css", () => {
    const css = readRepoFile("src/ui/tokens.css");
    const zToast = Number(css.match(/--z-toast:\s*(\d+)\s*;/)?.[1]);
    const zConfirm = Number(css.match(/--z-confirm:\s*(\d+)\s*;/)?.[1]);
    expect(Number.isFinite(zToast)).toBe(true);
    expect(Number.isFinite(zConfirm)).toBe(true);
    expect(zToast).toBeGreaterThan(zConfirm);
  });
});

describe("App update-hinweis", () => {
  it("zeigt bei neuer version einen schließbaren release-hinweis", async () => {
    mockCheckForUpdate.mockResolvedValue("0.6.11");
    const wrapper = mountApp();
    await flushPromises();

    expect(wrapper.get(".update-notice").text()).toContain(
      `Protium v0.6.11 ist verfügbar (installiert: v${packageVersion}).`,
    );
    await wrapper.get(".update-close").trigger("click");
    expect(wrapper.find(".update-notice").exists()).toBe(false);
  });

  it("öffnet den release-tag der neuen version", async () => {
    mockCheckForUpdate.mockResolvedValue("0.6.11");
    const wrapper = mountApp();
    await flushPromises();

    await wrapper.get(".update-open").trigger("click");
    expect(mockOpenExternal).toHaveBeenCalledWith(
      "https://github.com/Tzyber/protium-steam-play-proton-manager/releases/tag/v0.6.11",
    );
  });

  it("bleibt bei einem unerwarteten update-check-fehler ohne hinweis", async () => {
    mockCheckForUpdate.mockRejectedValue(new Error("offline"));
    const wrapper = mountApp();
    await flushPromises();

    expect(wrapper.find(".update-notice").exists()).toBe(false);
  });

  it("meldet, wenn der release-link nicht geöffnet werden kann", async () => {
    mockCheckForUpdate.mockResolvedValue("0.6.11");
    mockOpenExternal.mockRejectedValueOnce(new Error("handler-unavailable"));
    const ui = useUiStore();
    const showNotification = vi.spyOn(ui, "showNotification");
    const wrapper = mountApp();
    await flushPromises();

    await wrapper.get(".update-open").trigger("click");
    await flushPromises();

    expect(showNotification).toHaveBeenCalledWith("app.openReleaseFailed");
  });
});

describe("App Fehler kopieren", () => {
  it("behält den aktionsnamen und meldet den fehlschlag nur in der live-region (U-14)", async () => {
    const previousClipboard = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: vi.fn().mockRejectedValue(new Error("denied")) },
    });
    try {
      useUiStore().showNotification("kein platz");
      mountApp({ attachTo: document.body });

      const copyButton = document.querySelector<HTMLButtonElement>(".toast .note-copy");
      expect(copyButton).not.toBeNull();
      copyButton?.click();
      await flushPromises();

      // der knopf kopiert weiterhin: name = aktion, nicht der fehlertext
      const button = document.querySelector<HTMLButtonElement>(".toast .note-copy");
      expect(button?.getAttribute("aria-label")).toBe("app.copyError");
      expect(button?.textContent?.trim()).toBe("⚠");
      expect(document.querySelector(".toast .sr-only[role='alert']")?.textContent).toBe(
        "app.copyFailed",
      );
    } finally {
      if (previousClipboard) Object.defineProperty(navigator, "clipboard", previousClipboard);
    }
  });

  it("quittiert ein erfolgreiches kopieren mit häkchen und kopiert-status", async () => {
    const previousClipboard = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: vi.fn().mockResolvedValue(undefined) },
    });
    try {
      useUiStore().showNotification("kein platz");
      mountApp({ attachTo: document.body });

      const copyButton = document.querySelector<HTMLButtonElement>(".toast .note-copy");
      expect(copyButton).not.toBeNull();
      copyButton?.click();
      await flushPromises();

      const button = document.querySelector<HTMLButtonElement>(".toast .note-copy");
      expect(button?.getAttribute("aria-label")).toBe("app.copied");
      expect(button?.textContent?.trim()).toBe("✓");
    } finally {
      if (previousClipboard) Object.defineProperty(navigator, "clipboard", previousClipboard);
    }
  });
});

describe("App Settings-Persistenz", () => {
  it("schreibt beim mount ohne änderung nicht", async () => {
    mountApp();
    await flushPromises();
    expect(mockSettingsSave).not.toHaveBeenCalled();
  });

  it("persistiert änderungen an sprache, ansicht und sortierung über ports.settings.save", async () => {
    mountApp();
    const ui = useUiStore();
    const lib = useLibraryStore();
    await flushPromises();
    expect(mockSettingsSave).not.toHaveBeenCalled();

    ui.go("proton");
    await nextTick();
    expect(mockSettingsSave).toHaveBeenCalledTimes(1);
    expect(JSON.parse(mockSettingsSave.mock.calls[0]?.[0] ?? "")).toEqual({
      language: "en",
      view: "proton",
      sortKey: "name",
      sortDir: "asc",
    });

    lib.setSort("size");
    await nextTick();
    expect(mockSettingsSave).toHaveBeenCalledTimes(2);
    expect(JSON.parse(mockSettingsSave.mock.calls[1]?.[0] ?? "")).toEqual({
      language: "en",
      view: "proton",
      sortKey: "size",
      sortDir: "desc",
    });

    setLocale("de");
    await nextTick();
    expect(mockSettingsSave).toHaveBeenCalledTimes(3);
    expect(JSON.parse(mockSettingsSave.mock.calls[2]?.[0] ?? "")).toEqual({
      language: "de",
      view: "proton",
      sortKey: "size",
      sortDir: "desc",
    });
  });

  it("protokolliert save-fehler via logError ohne toast und ohne unbehandelte rejection", async () => {
    const unhandled: unknown[] = [];
    const onUnhandled = (reason: unknown) => {
      unhandled.push(reason);
    };
    process.on("unhandledRejection", onUnhandled);
    mockSettingsSave.mockRejectedValueOnce(new Error("disk full"));
    mountApp();
    const ui = useUiStore();
    const showNotification = vi.spyOn(ui, "showNotification");
    try {
      await flushPromises();

      ui.go("cleanup");
      await flushPromises();

      expect(mockSettingsSave).toHaveBeenCalledTimes(1);
      expect(mockLogDiagnostic).toHaveBeenCalledWith("error", expect.stringContaining("disk full"));
      expect(showNotification).not.toHaveBeenCalled();
      expect(unhandled).toEqual([]);
    } finally {
      process.off("unhandledRejection", onUnhandled);
    }
  });
});
