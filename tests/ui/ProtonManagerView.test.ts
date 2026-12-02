// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GeRelease } from "../../src/core/geprotonReleases";
import type { CompatTool } from "../../src/core/types";
import { customTool, game, scanResult } from "../support/factories";

vi.mock("../../src/core/adapters/tauri", () => ({
  tauriPorts: {
    fs: {},
    http: {},
    cache: {},
    settings: {},
    system: {
      logDiagnostic: vi.fn(async () => {}),
    },
  },
}));

import { setLocale } from "../../src/ui/i18n";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useProtonStore } from "../../src/ui/stores/protonStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";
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

const mounted: { unmount: () => void }[] = [];
function mountView(options?: Parameters<typeof mount>[1]) {
  const wrapper = mount(ProtonManagerView, options);
  mounted.push(wrapper);
  return wrapper;
}

beforeEach(() => {
  setActivePinia(createPinia());
  vi.spyOn(useProtonStore(), "init").mockResolvedValue(undefined);
});

afterEach(() => {
  for (const wrapper of mounted.splice(0)) wrapper.unmount();
  useUiStore().dismissNotification();
  useConfirmStore().cancel();
  document.body.innerHTML = "";
  setLocale("en");
  vi.restoreAllMocks();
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
    const scan = useScanStore();
    const proton = useProtonStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool(installName)] });
    proton.releases = [makeRelease(tag, installName)];

    const wrapper = mountView();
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
    const scan = useScanStore();
    const confirm = useConfirmStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        makeInstalledTool("GE-Proton9-27"),
        makeInstalledTool("GE-Proton10-1"),
        { ...makeInstalledTool("proton_9"), source: "system" },
      ],
    });
    expect(confirm.reserve()).not.toBeNull();

    const wrapper = mountView();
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
    const scan = useScanStore();
    const confirm = useConfirmStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        makeInstalledTool("GE-Proton9-27"),
        makeInstalledTool("GE-Proton10-1"),
      ],
    });
    expect(confirm.reserve()).not.toBeNull();

    const wrapper = mountView();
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
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        ...sizes.map((sizeBytes, i) => ({
          ...makeInstalledTool(`GE-Proton9-${i + 1}`),
          sizeBytes,
          usedBy: [620],
        })),
        { ...makeInstalledTool("GE-Proton9-99"), sizeBytes: 99999 },
      ],
    });
    const wrapper = mountView();
    const text = wrapper.get('[data-testid="mapping-summary"]').text();
    expect(text).toContain(expected);
    expect(text.includes("teilweise")).toBe(
      sizes.some((size) => size === undefined) && sizes.some((size) => size !== undefined),
    );
  });

  it("aktualisiert die Zusammenfassung aus bestehenden usedBy-Werten", async () => {
    const scan = useScanStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    const wrapper = mountView();
    expect(wrapper.get('[data-testid="mapping-summary"]').text()).toContain("0 · 0 B");
    const tool = useProtonStore().installedTools[0];
    if (!tool) throw new Error("tool fehlt");
    tool.usedBy = [620, 570];
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-testid="mapping-summary"]').text()).toContain("1 · 1 B");
  });

  it("erklärt Quelle und Löschumfang neben der unveränderten Überschrift", async () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        { ...makeInstalledTool("GE-Proton9-27"), usedBy: [620], source: "system" },
      ],
    });
    const wrapper = mountView({ attachTo: document.body });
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
  });
});

describe("ProtonManagerView downloadfortschritt", () => {
  // U-06: ohne bekannte gesamtgröße gibt es keinen echten wert, deshalb läuft
  // der balken indeterminiert statt einen erfundenen füllstand (früher 30 %)
  // vorzutäuschen.
  it("zeigt bei unbekanntem total einen indeterminierten balken ohne prozentwert", () => {
    setLocale("de");
    const proton = useProtonStore();
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    proton.jobs = {
      "GE-Proton11-5": {
        tag: "GE-Proton11-5",
        downloadId: "d1",
        phase: "downloading",
        downloaded: 0,
        total: null,
      },
    };

    const wrapper = mountView();
    const bar = wrapper.get('[role="progressbar"]');
    expect(bar.find(".fill").classes()).toContain("fill--indeterminate");
    expect(bar.attributes("aria-valuenow")).toBeUndefined();
    expect(bar.text()).not.toContain("%");
    expect(bar.text()).not.toContain("30");
  });

  it("rendert bei bekanntem total einen echten wert als scaleX und aria-valuenow", () => {
    setLocale("de");
    const proton = useProtonStore();
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    proton.jobs = {
      "GE-Proton11-5": {
        tag: "GE-Proton11-5",
        downloadId: "d1",
        phase: "downloading",
        downloaded: 30,
        total: 100,
      },
    };

    const wrapper = mountView();
    const bar = wrapper.get('[role="progressbar"]');
    expect(bar.attributes("aria-valuenow")).toBe("30");
    const fill = bar.get(".fill");
    expect(fill.classes()).not.toContain("fill--indeterminate");
    expect(fill.attributes("style")).toContain("scaleX(0.3)");
    expect(bar.text()).toContain("30%");
    // screenreader hören den phasenwechsel, nicht jeden fortschrittstick.
    expect(bar.get('[aria-live="polite"]').text()).not.toContain("30%");
  });
});

describe("ProtonManagerView löschknopf", () => {
  it("benennt das tool im accessible name", () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    const wrapper = mountView();
    const button = wrapper.get("button.rm");
    expect(button.attributes("aria-label")).toBe("GE-Proton9-27 löschen");
    expect(button.attributes("aria-busy")).toBe("false");
  });
});

describe("ProtonManagerView statuszeile", () => {
  it("altert die relative zeitangabe bei offener ansicht", async () => {
    vi.useFakeTimers();
    let wrapper: ReturnType<typeof mountView> | undefined;
    try {
      setLocale("de");
      const proton = useProtonStore();
      proton.lastSource = "cache";
      proton.lastFetchedAt = Date.now();
      wrapper = mount(ProtonManagerView);
      expect(wrapper.text()).toContain("gerade eben");

      await vi.advanceTimersByTimeAsync(3 * 60_000);

      expect(wrapper.text()).not.toContain("gerade eben");
    } finally {
      wrapper?.unmount();
      vi.useRealTimers();
    }
  });

  it("zeigt offline ohne cache als noch nie aktualisiert statt gerade eben", () => {
    setLocale("de");
    const proton = useProtonStore();
    proton.lastSource = "offline";
    proton.lastFetchedAt = null;

    const wrapper = mountView();
    expect(wrapper.text()).toContain("offline · noch nie aktualisiert");
    expect(wrapper.text()).not.toContain("gerade eben");

    setLocale("en");
    const enWrapper = mountView();
    expect(enWrapper.text()).toContain("offline · never updated");
  });
});

describe("ProtonManagerView fehlerzuordnung (A-05)", () => {
  // A-05: der löschfehler eines installierten tools landete im feld des
  // release-ladens und wurde damit unter der release-überschrift gerendert —
  // und von jedem refresh wieder gelöscht. Die beiden fälle prüfen, dass jeder
  // fehler in seinem eigenen abschnitt steht und nicht doppelt erscheint.
  it("zeigt den löschfehler im installiert-block, nicht bei den releases", () => {
    setLocale("de");
    const scan = useScanStore();
    const proton = useProtonStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    proton.removeError = "GE-Proton9-27: unlesbar";

    const wrapper = mountView();

    expect(wrapper.get('[data-testid="remove-error"]').text()).toContain("GE-Proton9-27: unlesbar");
    expect(wrapper.find('[data-testid="releases-error"]').exists()).toBe(false);
    // genau ein alert; der löschfehler wird nicht zusätzlich oben gemeldet.
    expect(wrapper.findAll('[role="alert"]')).toHaveLength(1);
  });

  it("zeigt den release-fehler nicht als löschfehler", () => {
    setLocale("de");
    const scan = useScanStore();
    const proton = useProtonStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    proton.loadError = "keine releases erreichbar";

    const wrapper = mountView();

    expect(wrapper.get('[data-testid="releases-error"]').text()).toContain(
      "keine releases erreichbar",
    );
    expect(wrapper.find('[data-testid="remove-error"]').exists()).toBe(false);
  });

  it("bietet bei extraktionsresten einen entfernen-knopf je rest an", async () => {
    setLocale("de");
    const proton = useProtonStore();
    const removeLeftover = vi.spyOn(proton, "removeLeftover").mockResolvedValue(undefined);
    proton.loadError = "install fehlgeschlagen";
    proton.extractLeftovers = [".protium-extract-123-abc"];

    const wrapper = mountView();
    const btn = wrapper.get('[data-testid="remove-leftover"]');
    expect(btn.text()).toContain(".protium-extract-123-abc");
    await btn.trigger("click");
    expect(removeLeftover).toHaveBeenCalledExactlyOnceWith(".protium-extract-123-abc");
  });
});

describe("ProtonManagerView Valve-Protons und Runtimes (F11)", () => {
  it("bindet BuiltinToolsPanel read-only ein und springt beim Klick gefiltert in die Bibliothek", async () => {
    setLocale("de");
    const scan = useScanStore();
    const ui = useUiStore();
    const showLibraryForTool = vi.spyOn(ui, "showLibraryForTool");
    scan.result = scanResult({
      builtinProtonsInstalled: [
        {
          internalName: "proton_experimental",
          displayName: "Proton Experimental",
          appId: 1493710,
          sizeBytes: 2048,
          usedBy: [620],
        },
      ],
      runtimesInstalled: [
        {
          appId: 1826330,
          displayName: "Proton EasyAntiCheat Runtime",
          sizeBytes: undefined,
          usedBy: [],
        },
      ],
    });

    const wrapper = mountView();
    const panel = wrapper.get('[data-testid="builtin-tools-panel"]');
    expect(panel.text()).toContain("Proton Experimental");
    expect(panel.text()).toContain("2.0 KB");
    expect(panel.text()).toContain("Proton EasyAntiCheat Runtime");
    expect(panel.text()).toContain("nicht gemessen");
    expect(panel.findAll("button.rm")).toHaveLength(0);

    await panel.get("button.used").trigger("click");
    expect(showLibraryForTool).toHaveBeenCalledExactlyOnceWith("proton_experimental");
  });
});

describe("ProtonManagerView Prefix-Formatstand-Beleg (F4)", () => {
  it("zeigt 0 explizite Zuordnungen und 2 Prefixe mit diesem Stand getrennt an", () => {
    setLocale("de");
    const scan = useScanStore();
    const tool = makeInstalledTool("GE-Proton9-27");
    scan.result = scanResult({
      compatToolsInstalled: [tool],
      games: [
        game({ appId: 100, library: "/lib", compatTool: "default", compatToolSource: "default" }),
        game({ appId: 200, library: "/lib", compatTool: "default", compatToolSource: "default" }),
      ],
    });
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      100: { appId: 100, library: "/lib", state: "ok", toolDir: "GE-Proton9-27" },
      200: { appId: 200, library: "/lib", state: "ok", toolDir: "GE-Proton9-27" },
    };

    const wrapper = mountView();
    expect(wrapper.get(".used.muted").text()).toContain("keine bekannte explizite");
    expect(wrapper.get('[data-testid="tool-prefix-count"]').text()).toContain(
      "Prefixes mit diesem Stand: 2",
    );
  });

  it("behauptet ohne geladene Prefix-Metadaten kein stilles 0 (Q3)", () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    scan.prefixMetaStatus = "unavailable";
    scan.prefixMetaByAppId = {};

    const wrapper = mountView();
    const text = wrapper.get('[data-testid="tool-prefix-count"]').text();
    expect(text).toContain("nicht gemessen");
    expect(text).not.toContain(": 0");
  });
});
