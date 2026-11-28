// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it, vi } from "vitest";
import { reactive } from "vue";
import type { GeRelease } from "../../src/core/geprotonReleases";
import type { PrefixVersion } from "../../src/core/ports";
import type { BuiltinProton, CompatTool, Game, InstalledRuntime } from "../../src/core/types";
import { setLocale } from "../../src/ui/i18n";
import { useProtonStore } from "../../src/ui/stores/protonStore";
import type { PrefixMetaLoadStatus } from "../../src/ui/stores/scanStore";
import { customTool } from "../support/factories";

const { protonState, scanState, uiState, confirmState } = vi.hoisted(() => ({
  protonState: {
    installedTools: [] as CompatTool[],
    releases: [] as GeRelease[],
    loading: false,
    loadError: null as string | null,
    removeError: null as string | null,
    lastFetchedAt: null as number | null,
    lastSource: null as string | null,
    jobs: {},
    activeTag: null as string | null,
    busyRemove: null as string | null,
    extractLeftovers: [] as string[],
    warning: null,
    init: vi.fn(async () => {}),
    loadReleases: vi.fn(async () => {}),
    clearWarning: vi.fn(),
    queueInstall: vi.fn(),
    cancel: vi.fn(async () => {}),
    remove: vi.fn(),
    removeLeftover: vi.fn(),
  },
  scanState: {
    games: [] as Pick<Game, "appId" | "library" | "compatTool" | "compatToolSource">[],
    builtinProtons: [] as BuiltinProton[],
    runtimes: [] as InstalledRuntime[],
    prefixMetaStatus: "idle" as PrefixMetaLoadStatus,
    prefixMetaByAppId: {} as Record<number, PrefixVersion>,
  },
  uiState: {
    inertMain: false,
    explanationCount: 0,
    openExplanation: vi.fn(),
    closeExplanation: vi.fn(),
    showLibraryForTool: vi.fn(),
  },
  confirmState: {
    pending: null,
    reserved: false,
    busy: false,
    error: null,
    ask: vi.fn(),
    cancel: vi.fn(),
    confirm: vi.fn(),
  },
}));

vi.mock("../../src/ui/stores/protonStore", () => ({
  useProtonStore: () => reactive(protonState),
}));
vi.mock("../../src/ui/stores/scanStore", () => ({
  useScanStore: () => scanState,
}));
vi.mock("../../src/ui/stores/uiStore", () => ({
  useUiStore: () => uiState,
}));
vi.mock("../../src/ui/stores/confirmStore", () => ({
  useConfirmStore: () => confirmState,
}));

import ProtonManagerView from "../../src/ui/views/ProtonManagerView.vue";

function makeRelease(tag: string, installName: string): GeRelease {
  return {
    tag,
    name: tag,
    publishedAt: "",
    notes: "",
    installName,
    tarball: {
      name: `${installName}.tar.gz`,
      url: `https://github.com/GloriousEggroll/proton-ge-custom/releases/download/${tag}/${installName}.tar.gz`,
      size: 508 * 1024 * 1024,
    },
    sha512Url: null,
  };
}

function makeInstalledTool(name: string): CompatTool {
  return customTool(name, { sizeBytes: 1 });
}

afterEach(() => {
  document.body.innerHTML = "";
});

describe("ProtonManagerView release install status", () => {
  it.each([
    {
      label: "modern x86_64 asset",
      tag: "GE-Proton11-5",
      installName: "GE-Proton11-5-x86_64",
    },
    {
      label: "legacy asset",
      tag: "GE-Proton9-27",
      installName: "GE-Proton9-27",
    },
  ])("markiert $label als installiert", ({ tag, installName }) => {
    protonState.installedTools = [makeInstalledTool(installName)];
    protonState.releases = [makeRelease(tag, installName)];

    const wrapper = mount(ProtonManagerView);
    const lists = wrapper.findAll("ul.list");
    expect(lists).toHaveLength(2);
    const releaseList = lists[1];
    if (releaseList === undefined) throw new Error("release list fehlt");
    const releaseRow = releaseList.find("li");

    expect(releaseRow.text()).toContain(tag);
    expect(releaseRow.find(".tag.ok").exists()).toBe(true);
    expect(releaseRow.find(".install").exists()).toBe(false);
  });

  it("gibt jedem Sperrgrund eine eigene id und zeigt ihn nur am entfernbaren Knopf", () => {
    // mehrere gesperrte Zeilen dürfen keine doppelte id erzeugen
    protonState.installedTools = [
      makeInstalledTool("GE-Proton9-27"),
      makeInstalledTool("GE-Proton10-1"),
      { ...makeInstalledTool("proton_9"), source: "system" as const },
    ];
    confirmState.reserved = true;

    const wrapper = mount(ProtonManagerView);
    const reasons = wrapper
      .findAll("span.sr-only")
      .filter((span) => span.attributes("id") !== undefined);
    const ids = reasons.map((span) => span.attributes("id"));
    expect(ids).toHaveLength(2);
    expect(new Set(ids).size).toBe(2);

    // jede beschreibung zeigt auf einen vorhandenen grund
    const described = wrapper
      .findAll("button.rm")
      .map((button) => button.attributes("aria-describedby"));
    expect(described.every((value) => value !== undefined && ids.includes(value))).toBe(true);

    // das nicht entfernbare tool trägt das Schloss, nicht die Begründung
    const installedRow = wrapper.findAll("ul.list")[0]?.findAll("li").at(-1);
    if (!installedRow) throw new Error("zeile fehlt");
    const notManageable = installedRow;
    expect(notManageable.find(".rm-lock").exists()).toBe(true);
    expect(notManageable.find("button.rm").exists()).toBe(false);
  });

  it("sperrt alle GE-entfernungen bei einer offenen dialog-reservierung", () => {
    protonState.installedTools = [
      makeInstalledTool("GE-Proton9-27"),
      makeInstalledTool("GE-Proton10-1"),
    ];
    confirmState.reserved = true;

    const wrapper = mount(ProtonManagerView);
    const removeButtons = wrapper.findAll("button.rm");

    expect(removeButtons).toHaveLength(2);
    expect(removeButtons.every((button) => button.attributes("disabled") !== undefined)).toBe(true);
  });
});

describe("bekannte explizite Zuordnungen", () => {
  it.each([
    { sizes: [], expected: "0 · 0 B" },
    { sizes: [1024], expected: "1 · 1.0 KB" },
    { sizes: [1024, 2048], expected: "2 · 3.0 KB" },
    { sizes: [1024, undefined], expected: "2 · 1.0 KB" },
    { sizes: [undefined], expected: "1 · nicht gemessen" },
    { sizes: [0], expected: "1 · 0 B" },
  ])("summiert nur zugeordnete Tools: $expected", ({ sizes, expected }) => {
    setLocale("de");
    protonState.installedTools = sizes.map((sizeBytes, i) => ({
      ...makeInstalledTool(`GE-Proton9-${i + 1}`),
      sizeBytes,
      usedBy: [620],
    }));
    protonState.installedTools.push({ ...makeInstalledTool("GE-Proton9-99"), sizeBytes: 99999 });
    const wrapper = mount(ProtonManagerView);
    const text = wrapper.get('[data-testid="mapping-summary"]').text();
    expect(text).toContain(expected);
    expect(text.includes("teilweise")).toBe(
      sizes.some((size) => size === undefined) && sizes.some((size) => size !== undefined),
    );
    wrapper.unmount();
  });

  it("aktualisiert die Zusammenfassung aus bestehenden usedBy-Werten", async () => {
    protonState.installedTools = [makeInstalledTool("GE-Proton9-27")];
    const wrapper = mount(ProtonManagerView);
    expect(wrapper.get('[data-testid="mapping-summary"]').text()).toContain("0 · 0 B");
    const tool = useProtonStore().installedTools[0];
    if (!tool) throw new Error("tool fehlt");
    tool.usedBy = [620, 570];
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-testid="mapping-summary"]').text()).toContain("1 · 1 B");
    wrapper.unmount();
  });

  it("erklärt Quelle und Löschumfang neben der unveränderten Überschrift", async () => {
    setLocale("de");
    protonState.installedTools = [
      { ...makeInstalledTool("GE-Proton9-27"), usedBy: [620], source: "system" },
    ];
    const wrapper = mount(ProtonManagerView, { attachTo: document.body });
    expect(wrapper.get("h3").text()).toBe("installiert 1");
    expect(wrapper.get("h3").find("button").exists()).toBe(false);
    expect(wrapper.get(".used").attributes("title")).toBeUndefined();
    expect(wrapper.find("button.rm").exists()).toBe(false);
    const trigger = wrapper.get('[data-testid="explain-trigger"]');
    expect(trigger.attributes("aria-label")).toContain("installiert");
    expect(trigger.attributes("tabindex")).not.toBe("-1");
    await trigger.trigger("click");
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog?.textContent).toContain("CompatToolMapping");
    expect(dialog?.textContent).toContain("globaler Standard");
    expect(dialog?.textContent).toContain("Prefix-Ordner der Spiele bleiben");
    wrapper.unmount();
  });
});

describe("ProtonManagerView downloadfortschritt", () => {
  // U-06: ohne bekannte gesamtgröße gibt es keinen echten wert, deshalb läuft
  // der balken indeterminiert statt einen erfundenen füllstand (früher 30 %)
  // vorzutäuschen.
  it("zeigt bei unbekanntem total einen indeterminierten balken ohne prozentwert", () => {
    setLocale("de");
    protonState.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    protonState.jobs = {
      "GE-Proton11-5": {
        tag: "GE-Proton11-5",
        downloadId: "d1",
        phase: "downloading",
        downloaded: 0,
        total: null,
      },
    };

    const wrapper = mount(ProtonManagerView);
    const bar = wrapper.get('[role="progressbar"]');
    expect(bar.find(".fill").classes()).toContain("fill--indeterminate");
    expect(bar.attributes("aria-valuenow")).toBeUndefined();
    expect(bar.text()).not.toContain("%");
    expect(bar.text()).not.toContain("30");
    wrapper.unmount();
  });

  it("rendert bei bekanntem total einen echten wert als scaleX und aria-valuenow", () => {
    setLocale("de");
    protonState.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    protonState.jobs = {
      "GE-Proton11-5": {
        tag: "GE-Proton11-5",
        downloadId: "d1",
        phase: "downloading",
        downloaded: 30,
        total: 100,
      },
    };

    const wrapper = mount(ProtonManagerView);
    const bar = wrapper.get('[role="progressbar"]');
    expect(bar.attributes("aria-valuenow")).toBe("30");
    const fill = bar.get(".fill");
    expect(fill.classes()).not.toContain("fill--indeterminate");
    expect(fill.attributes("style")).toContain("scaleX(0.3)");
    expect(bar.text()).toContain("30%");
    // screenreader hören den phasenwechsel, nicht jeden fortschrittstick.
    expect(bar.get('[aria-live="polite"]').text()).not.toContain("30%");
    wrapper.unmount();
  });
});

describe("ProtonManagerView löschknopf", () => {
  it("benennt das tool im accessible name", () => {
    setLocale("de");
    protonState.installedTools = [makeInstalledTool("GE-Proton9-27")];
    protonState.releases = [];
    const wrapper = mount(ProtonManagerView);
    const button = wrapper.get("button.rm");
    expect(button.attributes("aria-label")).toBe("GE-Proton9-27 löschen");
    expect(button.attributes("aria-busy")).toBe("false");
    wrapper.unmount();
  });
});

describe("ProtonManagerView statuszeile", () => {
  it("altert die relative zeitangabe bei offener ansicht", async () => {
    vi.useFakeTimers();
    setLocale("de");
    protonState.lastSource = "cache";
    protonState.lastFetchedAt = Date.now();
    try {
      const wrapper = mount(ProtonManagerView);
      expect(wrapper.text()).toContain("gerade eben");

      await vi.advanceTimersByTimeAsync(3 * 60_000);

      expect(wrapper.text()).not.toContain("gerade eben");
      wrapper.unmount();
    } finally {
      protonState.lastSource = null;
      protonState.lastFetchedAt = null;
      vi.useRealTimers();
    }
  });

  it("zeigt offline ohne cache als noch nie aktualisiert statt gerade eben", () => {
    setLocale("de");
    protonState.lastSource = "offline";
    protonState.lastFetchedAt = null;
    try {
      const wrapper = mount(ProtonManagerView);
      expect(wrapper.text()).toContain("offline · noch nie aktualisiert");
      expect(wrapper.text()).not.toContain("gerade eben");
      wrapper.unmount();

      setLocale("en");
      const enWrapper = mount(ProtonManagerView);
      expect(enWrapper.text()).toContain("offline · never updated");
      enWrapper.unmount();
    } finally {
      protonState.lastSource = null;
      protonState.lastFetchedAt = null;
    }
  });
});

describe("ProtonManagerView fehlerzuordnung (A-05)", () => {
  // A-05: der löschfehler eines installierten tools landete im feld des
  // release-ladens und wurde damit unter der release-überschrift gerendert —
  // und von jedem refresh wieder gelöscht. Die beiden fälle prüfen, dass jeder
  // fehler in seinem eigenen abschnitt steht und nicht doppelt erscheint.
  it("zeigt den löschfehler im installiert-block, nicht bei den releases", () => {
    setLocale("de");
    protonState.installedTools = [makeInstalledTool("GE-Proton9-27")];
    protonState.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    protonState.jobs = {};
    protonState.warning = null;
    protonState.loadError = null;
    protonState.removeError = "GE-Proton9-27: unlesbar";

    const wrapper = mount(ProtonManagerView);

    expect(wrapper.get('[data-testid="remove-error"]').text()).toContain("GE-Proton9-27: unlesbar");
    expect(wrapper.find('[data-testid="releases-error"]').exists()).toBe(false);
    // genau ein alert; der löschfehler wird nicht zusätzlich oben gemeldet.
    expect(wrapper.findAll('[role="alert"]')).toHaveLength(1);
    wrapper.unmount();
  });

  it("zeigt den release-fehler nicht als löschfehler", () => {
    setLocale("de");
    protonState.installedTools = [makeInstalledTool("GE-Proton9-27")];
    protonState.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    protonState.jobs = {};
    protonState.warning = null;
    protonState.removeError = null;
    protonState.loadError = "keine releases erreichbar";

    const wrapper = mount(ProtonManagerView);

    expect(wrapper.get('[data-testid="releases-error"]').text()).toContain(
      "keine releases erreichbar",
    );
    expect(wrapper.find('[data-testid="remove-error"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("bietet bei extraktionsresten einen entfernen-knopf je rest an", async () => {
    setLocale("de");
    const prevReserved = confirmState.reserved;
    confirmState.reserved = false;
    protonState.loadError = "install fehlgeschlagen";
    protonState.extractLeftovers = [".protium-extract-123-abc"];
    protonState.removeLeftover.mockClear();

    const wrapper = mount(ProtonManagerView);
    const btn = wrapper.get('[data-testid="remove-leftover"]');
    expect(btn.text()).toContain(".protium-extract-123-abc");
    await btn.trigger("click");
    expect(protonState.removeLeftover).toHaveBeenCalledExactlyOnceWith(".protium-extract-123-abc");

    confirmState.reserved = prevReserved;
    protonState.extractLeftovers = [];
    protonState.loadError = null;
    wrapper.unmount();
  });
});

describe("ProtonManagerView Valve-Protons und Runtimes (F11)", () => {
  it("bindet BuiltinToolsPanel read-only ein und springt beim Klick gefiltert in die Bibliothek", async () => {
    setLocale("de");
    scanState.builtinProtons = [
      {
        internalName: "proton_experimental",
        displayName: "Proton Experimental",
        appId: 1493710,
        sizeBytes: 2048,
        usedBy: [620],
      },
    ];
    scanState.runtimes = [
      {
        appId: 1826330,
        displayName: "Proton EasyAntiCheat Runtime",
        sizeBytes: undefined,
        usedBy: [],
      },
    ];
    uiState.showLibraryForTool.mockClear();

    try {
      const wrapper = mount(ProtonManagerView);
      const panel = wrapper.get('[data-testid="builtin-tools-panel"]');
      expect(panel.text()).toContain("Proton Experimental");
      expect(panel.text()).toContain("2.0 KB");
      expect(panel.text()).toContain("Proton EasyAntiCheat Runtime");
      expect(panel.text()).toContain("nicht gemessen");
      expect(panel.findAll("button.rm")).toHaveLength(0);

      await panel.get("button.used").trigger("click");
      expect(uiState.showLibraryForTool).toHaveBeenCalledExactlyOnceWith("proton_experimental");
      wrapper.unmount();
    } finally {
      scanState.builtinProtons = [];
      scanState.runtimes = [];
    }
  });
});

describe("ProtonManagerView Prefix-Formatstand-Beleg (F4)", () => {
  it("zeigt 0 explizite Zuordnungen und 2 Prefixe mit diesem Stand getrennt an", () => {
    setLocale("de");
    const tool = makeInstalledTool("GE-Proton9-27");
    protonState.installedTools = [tool];
    scanState.games = [
      { appId: 100, library: "/lib", compatTool: "default", compatToolSource: "default" },
      { appId: 200, library: "/lib", compatTool: "default", compatToolSource: "default" },
    ];
    scanState.prefixMetaStatus = "ready";
    scanState.prefixMetaByAppId = {
      100: { appId: 100, library: "/lib", state: "ok", toolDir: "GE-Proton9-27" },
      200: { appId: 200, library: "/lib", state: "ok", toolDir: "GE-Proton9-27" },
    };
    try {
      const wrapper = mount(ProtonManagerView);
      expect(wrapper.get(".used.muted").text()).toContain("keine bekannte explizite");
      expect(wrapper.get('[data-testid="tool-prefix-count"]').text()).toContain(
        "Prefixes mit diesem Stand: 2",
      );
      wrapper.unmount();
    } finally {
      scanState.games = [];
      scanState.prefixMetaStatus = "idle";
      scanState.prefixMetaByAppId = {};
    }
  });

  it("behauptet ohne geladene Prefix-Metadaten kein stilles 0 (Q3)", () => {
    setLocale("de");
    protonState.installedTools = [makeInstalledTool("GE-Proton9-27")];
    scanState.prefixMetaStatus = "unavailable";
    scanState.prefixMetaByAppId = {};
    try {
      const wrapper = mount(ProtonManagerView);
      const text = wrapper.get('[data-testid="tool-prefix-count"]').text();
      expect(text).toContain("nicht gemessen");
      expect(text).not.toContain(": 0");
      wrapper.unmount();
    } finally {
      scanState.prefixMetaStatus = "idle";
    }
  });
});
