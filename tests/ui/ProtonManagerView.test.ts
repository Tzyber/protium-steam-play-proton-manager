// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { VNode } from "vue";
import type { GeRelease } from "../../src/core/geprotonReleases";
import type { CompatTool } from "../../src/core/types";
import { customTool, game, scanResult } from "../support/factories";

const saveGlobalDefaultCompatTool = vi.hoisted(() => vi.fn(async () => "written" as const));
const prepareDelete = vi.hoisted(() => vi.fn());

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({
      system: {
        saveGlobalDefaultCompatTool,
        prepareDelete,
      },
    }),
  };
});

import { setLocale, t } from "../../src/ui/i18n";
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

/** child-vnodes eines knotens; ein ul mit v-for trägt seine zeilen in einem
 *  fragment, deshalb läuft die suche rekursiv über children und sub-tree. */
function childVNodes(vnode: VNode): VNode[] {
  const out: VNode[] = [];
  const children = vnode.children;
  if (Array.isArray(children)) {
    for (const child of children) {
      if (child !== null && typeof child === "object" && "type" in child) out.push(child as VNode);
    }
  }
  const subTree = vnode.component?.subTree;
  if (subTree) out.push(subTree);
  return out;
}

function findInstalledList(vnode: VNode): VNode | null {
  if (vnode.type === "ul" && String(vnode.props?.class ?? "").includes("list")) return vnode;
  for (const child of childVNodes(vnode)) {
    const found = findInstalledList(child);
    if (found) return found;
  }
  return null;
}

/** die keys der gezeichneten listenzeilen: im DOM sind sie nicht sichtbar,
 *  doppelte keys würden dort still die falsche zeile wiederverwenden. */
function installedListKeys(wrapper: ReturnType<typeof mountView>): unknown[] {
  const list = findInstalledList(wrapper.vm.$.subTree);
  const keys: unknown[] = [];
  const collect = (nodes: unknown): void => {
    if (nodes === null || nodes === undefined) return;
    if (Array.isArray(nodes)) {
      for (const node of nodes) collect(node);
      return;
    }
    if (typeof nodes !== "object" || !("type" in nodes)) return;
    const node = nodes as VNode;
    if (node.type === "li") keys.push(node.key);
    collect(node.children);
  };
  collect(list?.children);
  return keys;
}

beforeEach(() => {
  setActivePinia(createPinia());
  vi.spyOn(useProtonStore(), "init").mockResolvedValue(undefined);
  saveGlobalDefaultCompatTool.mockReset();
  saveGlobalDefaultCompatTool.mockResolvedValue("written");
  prepareDelete.mockReset();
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
  it("übersetzt die checksummen-warnung im releases-tab bei sprachwechsel (de -> en)", async () => {
    setLocale("de");
    useProtonStore()._warningTag = "GE-Proton9-27";
    const wrapper = mountView();

    const german = wrapper.get(".hint--warning").text();
    expect(german).toContain(
      "GE-Proton9-27 ohne Verifikation installiert (Prüfsumme nicht abrufbar)",
    );

    setLocale("en");
    await wrapper.vm.$nextTick();
    expect(wrapper.get(".hint--warning").text()).toContain(
      "GE-Proton9-27 installed without verification (checksum unavailable)",
    );
  });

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
    expect(releaseRow.findAll(".tag.ok")).toHaveLength(1);
    expect(releaseRow.find(".used.muted").exists()).toBe(false);
    expect(releaseRow.find(".install").exists()).toBe(false);
  });

  it("wiederholt identische displayName und internalName nicht und nutzt SVG-Schloss statt Emoji", () => {
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        makeInstalledTool("GE-Proton11-16"),
        {
          ...makeInstalledTool("proton-cachyos-slr"),
          displayName: "proton-cachyos-11.0",
          internalName: "proton-cachyos-slr",
          source: "system",
        },
      ],
    });

    const wrapper = mountView();
    const rows = wrapper.findAll("ul.list")[0]?.findAll("li") ?? [];
    expect(rows).toHaveLength(2);

    expect(rows[0]?.get(".rname").text()).toBe("GE-Proton11-16");
    expect(rows[0]?.get(".rsub").text()).not.toContain("GE-Proton11-16");

    expect(rows[1]?.get(".rname").text()).toContain("proton-cachyos-11.0");
    expect(rows[1]?.get(".rsub").text()).toContain("proton-cachyos-slr");
    const lock = rows[1]?.get(".rm-lock");
    expect(lock?.find("svg").exists()).toBe(true);
    expect(lock?.text()).not.toContain("🔒");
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

  it("listet Ordner ohne brauchbare VDF weiterhin mit Größe, Löschen und Hinweis auf Steam-Ignorierung", () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        { ...makeInstalledTool("GE-Proton9-27"), sizeBytes: 2048, steamUsable: false },
      ],
    });

    const wrapper = mountView();
    const row = wrapper.get(".list li");
    expect(row.get('[data-testid="tool-unusable"]').text()).toBe(t("proton.unusableVdf"));
    expect(row.text()).toContain("2.0 KB");
    expect(row.find("button.rm").exists()).toBe(true);
  });

  it("unterscheidet gleichnamige nutzer- und system-tools im listen-key", () => {
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        { ...makeInstalledTool("Proton Gleicher Name"), source: "user" },
        { ...makeInstalledTool("Proton Gleicher Name"), source: "system" },
      ],
    });

    const wrapper = mountView();
    const keys = installedListKeys(wrapper);

    expect(keys).toHaveLength(2);
    expect(new Set(keys).size).toBe(2);
  });

  it("unterscheidet doppelte system-ordnernamen im listen-key", () => {
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        { ...makeInstalledTool("Proton System"), source: "system", steamUsable: false },
        { ...makeInstalledTool("Proton System"), source: "system", steamUsable: false },
      ],
    });

    const wrapper = mountView();
    const keys = installedListKeys(wrapper);

    expect(keys).toHaveLength(2);
    expect(new Set(keys).size).toBe(2);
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

  it("erklärt Quelle und Löschumfang im Installiert-Tab", async () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        { ...makeInstalledTool("GE-Proton9-27"), usedBy: [620], source: "system" },
      ],
    });
    const wrapper = mountView({ attachTo: document.body });
    expect(wrapper.get("#pm-tab-installed").text()).toContain("installiert");
    expect(wrapper.get("#pm-tab-installed").text()).toContain("1");
    const installedHeading = wrapper.get(".installed-heading");
    expect(wrapper.get(".used").attributes("title")).toBeUndefined();
    expect(wrapper.find("button.rm").exists()).toBe(false);
    const trigger = installedHeading.get('[data-testid="explain-trigger"]');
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
  // ohne bekannte gesamtgröße gibt es keinen echten wert, deshalb läuft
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
  // der löschfehler eines installierten tools landete im feld des
  // release-ladens und wurde damit unter der release-überschrift gerendert —
  // und von jedem refresh wieder gelöscht. Die beiden fälle prüfen, dass jeder
  // fehler in seinem eigenen abschnitt steht und nicht doppelt erscheint.
  it("zeigt den löschfehler im installiert-block, nicht bei den releases", () => {
    setLocale("de");
    const scan = useScanStore();
    const proton = useProtonStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    proton._removeErrorSource = { error: "unreadable" };

    const wrapper = mountView();

    expect(wrapper.get('[data-testid="remove-error"]').text()).toContain(
      "löschen fehlgeschlagen: unlesbar",
    );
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
    proton._loadErrorSource = { kind: "no-releases" };

    const wrapper = mountView();

    expect(wrapper.get('[data-testid="releases-error"]').text()).toContain(t("proton.noReleases"));
    expect(wrapper.find('[data-testid="remove-error"]').exists()).toBe(false);
  });

  it("bietet bei extraktionsresten einen entfernen-knopf je rest an", async () => {
    setLocale("de");
    const proton = useProtonStore();
    const removeLeftover = vi.spyOn(proton, "removeLeftover").mockResolvedValue(undefined);
    proton._loadErrorSource = {
      kind: "install-failed",
      tag: "GE-Proton9-27",
      error: "unreadable",
    };
    proton.extractLeftovers = [".protium-extract-123-abc"];

    const wrapper = mountView();
    const btn = wrapper.get('[data-testid="remove-leftover"]');
    expect(btn.text()).toContain(".protium-extract-123-abc");
    await btn.trigger("click");
    expect(removeLeftover).toHaveBeenCalledExactlyOnceWith(".protium-extract-123-abc");
  });

  it("schaltet removeError und loadError bei Sprachwechsel von de auf en um", async () => {
    setLocale("de");
    const scan = useScanStore();
    const proton = useProtonStore();
    scan.result = scanResult({ compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")] });
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
    proton._removeErrorSource = { error: "steam-running" };
    proton._loadErrorSource = { kind: "no-releases" };

    const wrapper = mountView();
    expect(wrapper.get('[data-testid="remove-error"]').text()).toContain(
      "löschen abgelehnt: steam läuft. steam beenden und erneut versuchen.",
    );
    expect(wrapper.get('[data-testid="releases-error"]').text()).toContain(
      "keine releases (offline oder rate-limit?)",
    );

    setLocale("en");
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-testid="remove-error"]').text()).toContain(
      "delete refused: Steam is running. Quit Steam and retry.",
    );
    expect(wrapper.get('[data-testid="releases-error"]').text()).toContain(
      "no releases (offline or rate-limit?)",
    );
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
    expect(wrapper.get(".used.muted").text()).toContain(
      "keine bekannte explizite zuordnung installierter spiele",
    );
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

  it("ignoriert unbrauchbare Ordner beim Prefix-Zählen für gleichnamige nutzbare Tools", () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = scanResult({
      compatToolsInstalled: [
        { ...makeInstalledTool("CustomProton"), source: "user", steamUsable: false },
        {
          ...makeInstalledTool("CustomProton"),
          internalName: "Custom-1",
          displayName: "Custom 1",
          source: "system",
          steamUsable: true,
        },
      ],
      games: [
        game({ appId: 100, library: "/lib", compatTool: "default", compatToolSource: "default" }),
      ],
    });
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      100: { appId: 100, library: "/lib", state: "ok", version: "CustomProton" },
    };

    const wrapper = mountView();
    const systemRow = wrapper
      .findAll("#pm-panel-installed .list li")
      .find((row) => row.text().includes("Custom 1"));
    if (!systemRow) throw new Error("System-Tool-Zeile fehlt");
    expect(systemRow.get('[data-testid="tool-prefix-count"]').text()).toContain(
      "Prefixes mit diesem Stand: 1",
    );
  });
});

describe("ProtonManagerView globaler Standard (F3 Teil 2)", () => {
  function globalDefaultScan() {
    return scanResult({
      defaultCompatTool: "GE-Proton9-27",
      compatToolsInstalled: [
        makeInstalledTool("GE-Proton9-27"),
        makeInstalledTool("GE-Proton9-28"),
      ],
      games: [
        game({
          appId: 620,
          compatTool: "default",
          compatToolSource: "default",
        }),
      ],
      steamUserId: "12345",
    });
  }

  async function chooseTool(wrapper: ReturnType<typeof mountView>, label: string) {
    await wrapper.get("#global-default-tool").trigger("click");
    const option = wrapper.findAll('[role="option"]').find((el) => el.text().trim() === label);
    if (!option) throw new Error(`Option ${label} fehlt`);
    await option.trigger("click");
  }

  it("bestätigt den Wechsel mit Warntext und schreibt den globalen Standard", async () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = globalDefaultScan();
    const confirm = useConfirmStore();
    const ui = useUiStore();
    const wrapper = mountView();

    const saveButton = wrapper.get('[data-testid="global-default-save"]');
    expect(saveButton.attributes("disabled")).toBeDefined();

    await chooseTool(wrapper, "GE-Proton9-28");
    expect(saveButton.attributes("disabled")).toBeUndefined();
    await saveButton.trigger("click");

    expect(confirm.pending?.title).toBe("globalen proton-standard setzen");
    expect(confirm.pending?.message).toContain("ohne eigene explizite Zuordnung");
    expect(confirm.pending?.message).toContain("config-default-<Zeitstempel>.vdf");

    await confirm.confirm();

    expect(saveGlobalDefaultCompatTool).toHaveBeenCalledExactlyOnceWith(
      "/home/u/.steam",
      "GE-Proton9-28",
    );
    expect(scan.result?.defaultCompatTool).toBe("GE-Proton9-28");
    expect(scan.result?.games[0]?.compatToolSource).toBe("default");
    expect(ui.notification?.message).toBe("globaler standard gespeichert");
    expect(ui.notification?.kind).toBe("success");
  });

  it("gibt die Bestätigungsreservierung beim Abbruch frei", async () => {
    setLocale("de");
    useScanStore().result = globalDefaultScan();
    const confirm = useConfirmStore();
    const wrapper = mountView();

    await chooseTool(wrapper, "GE-Proton9-28");
    await wrapper.get('[data-testid="global-default-save"]').trigger("click");
    expect(confirm.reserved).toBe(true);

    confirm.cancel();

    expect(confirm.reserved).toBe(false);
    expect(saveGlobalDefaultCompatTool).not.toHaveBeenCalled();
  });

  it("zeigt einen Schreibfehler im Panel statt einer Erfolgsmeldung", async () => {
    setLocale("de");
    useScanStore().result = globalDefaultScan();
    const confirm = useConfirmStore();
    const ui = useUiStore();
    saveGlobalDefaultCompatTool.mockRejectedValueOnce({ code: "steam-running" });
    const wrapper = mountView();

    await chooseTool(wrapper, "GE-Proton9-28");
    await wrapper.get('[data-testid="global-default-save"]').trigger("click");
    await confirm.confirm();

    expect(wrapper.get('[data-testid="global-default-error"]').text()).toBe(
      "Steam läuft gerade. Bitte Steam beenden, um Änderungen vorzunehmen.",
    );
    expect(ui.notification).toBeNull();
  });

  it("übersetzt den Schreibfehler im Panel bei sprachwechsel (de -> en)", async () => {
    setLocale("de");
    useScanStore().result = globalDefaultScan();
    const confirm = useConfirmStore();
    saveGlobalDefaultCompatTool.mockRejectedValueOnce({ code: "steam-running" });
    const wrapper = mountView();

    await chooseTool(wrapper, "GE-Proton9-28");
    await wrapper.get('[data-testid="global-default-save"]').trigger("click");
    await confirm.confirm();

    const german = wrapper.get('[data-testid="global-default-error"]').text();
    expect(german).toBe("Steam läuft gerade. Bitte Steam beenden, um Änderungen vorzunehmen.");

    setLocale("en");
    await wrapper.vm.$nextTick();
    const english = wrapper.get('[data-testid="global-default-error"]').text();
    expect(english).toBe("Steam is currently running. Please close Steam before making changes.");
    expect(english).not.toBe(german);
  });

  it("trägt barrierefreies Label am SelectBox-Trigger, sperrt bei confirm.reserved und setzt Standard auf null zurück", async () => {
    setLocale("de");
    const scan = useScanStore();
    scan.result = globalDefaultScan();
    const confirm = useConfirmStore();
    const wrapper = mountView();

    expect(wrapper.get("#global-default-tool").attributes("aria-label")).toBe(
      t("proton.defaultTitle"),
    );

    await chooseTool(wrapper, t("drawer.compatDefault"));
    const saveButton = wrapper.get('[data-testid="global-default-save"]');
    expect(saveButton.attributes("disabled")).toBeUndefined();

    const foreignToken = confirm.reserve();
    if (foreignToken === null) throw new Error("reserve fehlgeschlagen");
    await wrapper.vm.$nextTick();
    expect(saveButton.attributes("disabled")).toBeDefined();
    confirm.release(foreignToken);
    await wrapper.vm.$nextTick();
    expect(saveButton.attributes("disabled")).toBeUndefined();

    await saveButton.trigger("click");
    await confirm.confirm();

    expect(saveGlobalDefaultCompatTool).toHaveBeenCalledExactlyOnceWith("/home/u/.steam", null);
    expect(scan.result?.defaultCompatTool).toBeNull();
  });
});

describe("ProtonManagerView Tab-Navigation", () => {
  function setupThreeTabs() {
    const scan = useScanStore();
    const proton = useProtonStore();
    scan.result = scanResult({
      compatToolsInstalled: [makeInstalledTool("GE-Proton9-27")],
      builtinProtonsInstalled: [
        {
          internalName: "proton_experimental",
          displayName: "Proton Experimental",
          appId: 1493710,
          sizeBytes: 2048,
          usedBy: [],
        },
      ],
    });
    proton.releases = [makeRelease("GE-Proton11-5", "GE-Proton11-5-x86_64")];
  }

  it("wechselt zwischen installiert, GE-Releases und Valve-Protons per Klick und Tastatur und behält den Tab über Remount", async () => {
    setLocale("de");
    setupThreeTabs();

    const wrapper = mountView({ attachTo: document.body });
    const tablist = wrapper.get('[role="tablist"]');
    const installedTab = wrapper.get("#pm-tab-installed");
    const releasesTab = wrapper.get("#pm-tab-releases");
    const builtinTab = wrapper.get("#pm-tab-builtin");
    const installedPanel = wrapper.get("#pm-panel-installed");
    const releasesPanel = wrapper.get("#pm-panel-releases");
    const builtinPanel = wrapper.get("#pm-panel-builtin");

    expect(tablist.attributes("aria-label")).toBe(t("proton.tabsLabel"));
    expect(installedTab.attributes("role")).toBe("tab");
    expect(releasesTab.attributes("role")).toBe("tab");
    expect(builtinTab.attributes("role")).toBe("tab");
    expect(installedTab.attributes("aria-selected")).toBe("true");
    expect(releasesTab.attributes("aria-selected")).toBe("false");
    expect(builtinTab.attributes("aria-selected")).toBe("false");
    expect(installedTab.attributes("tabindex")).toBe("0");
    expect(releasesTab.attributes("tabindex")).toBe("-1");
    expect(builtinTab.attributes("tabindex")).toBe("-1");
    expect(installedTab.attributes("aria-controls")).toBe("pm-panel-installed");
    expect(releasesTab.attributes("aria-controls")).toBe("pm-panel-releases");
    expect(builtinTab.attributes("aria-controls")).toBe("pm-panel-builtin");
    expect(installedPanel.attributes("role")).toBe("tabpanel");
    expect(installedPanel.attributes("aria-labelledby")).toBe("pm-tab-installed");
    expect(releasesPanel.attributes("aria-labelledby")).toBe("pm-tab-releases");
    expect(builtinPanel.attributes("aria-labelledby")).toBe("pm-tab-builtin");

    expect(installedPanel.isVisible()).toBe(true);
    expect(releasesPanel.isVisible()).toBe(false);
    expect(builtinPanel.isVisible()).toBe(false);
    expect(releasesTab.text()).toContain("1");

    await releasesTab.trigger("click");
    expect(releasesTab.attributes("aria-selected")).toBe("true");
    expect(releasesTab.attributes("tabindex")).toBe("0");
    expect(installedTab.attributes("tabindex")).toBe("-1");
    expect(releasesPanel.isVisible()).toBe(true);
    expect(installedPanel.isVisible()).toBe(false);
    expect(builtinPanel.isVisible()).toBe(false);

    await releasesTab.trigger("keydown", { key: "ArrowRight" });
    await wrapper.vm.$nextTick();
    expect(builtinTab.attributes("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(builtinTab.element);
    expect(builtinPanel.isVisible()).toBe(true);
    expect(releasesPanel.isVisible()).toBe(false);

    // Wrap-Around über ArrowLeft von installed -> builtin
    await builtinTab.trigger("keydown", { key: "Home" });
    await wrapper.vm.$nextTick();
    expect(installedTab.attributes("aria-selected")).toBe("true");
    await installedTab.trigger("keydown", { key: "ArrowLeft" });
    await wrapper.vm.$nextTick();
    expect(builtinTab.attributes("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(builtinTab.element);

    await builtinTab.trigger("keydown", { key: "Home" });
    await wrapper.vm.$nextTick();
    expect(installedTab.attributes("aria-selected")).toBe("true");

    await installedTab.trigger("keydown", { key: "End" });
    await wrapper.vm.$nextTick();
    expect(builtinTab.attributes("aria-selected")).toBe("true");

    wrapper.unmount();
    const remounted = mountView({ attachTo: document.body });
    expect(remounted.get("#pm-tab-builtin").attributes("aria-selected")).toBe("true");
    expect(remounted.get("#pm-panel-builtin").isVisible()).toBe(true);
    expect(remounted.get("#pm-panel-installed").isVisible()).toBe(false);
  });

  it("zeigt verständliche Leerzustände für leere Installiert- und Builtin-Tabs", () => {
    setLocale("de");
    useScanStore().result = scanResult({
      compatToolsInstalled: [],
      builtinProtonsInstalled: [],
      runtimesInstalled: [],
    });

    const wrapper = mountView();
    expect(wrapper.get("#pm-panel-installed").text()).toContain(t("proton.installedEmpty"));
    expect(wrapper.get("#pm-panel-builtin").text()).toContain(t("proton.builtinEmpty"));
  });

  it("trennt aktive Fehlermeldungen sauber nach ihrem jeweiligen Tab-Panel", async () => {
    setLocale("de");
    setupThreeTabs();
    const proton = useProtonStore();
    proton._removeErrorSource = { error: "unreadable" };
    proton._loadErrorSource = { kind: "no-releases" };

    const wrapper = mountView({ attachTo: document.body });
    const installedPanel = wrapper.get("#pm-panel-installed");
    const releasesPanel = wrapper.get("#pm-panel-releases");
    const removeError = wrapper.get('[data-testid="remove-error"]');
    const releasesError = wrapper.get('[data-testid="releases-error"]');

    expect(installedPanel.element.contains(removeError.element)).toBe(true);
    expect(releasesPanel.element.contains(releasesError.element)).toBe(true);
    expect(installedPanel.element.contains(releasesError.element)).toBe(false);
    expect(releasesPanel.element.contains(removeError.element)).toBe(false);
    expect(removeError.isVisible()).toBe(true);
    expect(releasesError.isVisible()).toBe(false);
  });

  it("leftover removal error is visible on the releases tab", async () => {
    setLocale("de");
    const scan = useScanStore();
    const proton = useProtonStore();
    const ui = useUiStore();
    scan.result = scanResult();
    ui.setProtonTab("releases");
    proton.extractLeftovers = [".protium-extract-123-abc"];
    prepareDelete.mockRejectedValueOnce({ code: "steam-running" });

    const wrapper = mountView({ attachTo: document.body });
    await wrapper.get('[data-testid="remove-leftover"]').trigger("click");
    await vi.waitFor(() => {
      expect(proton.removeError).not.toBeNull();
    });
    await wrapper.vm.$nextTick();

    const err = wrapper.get('[data-testid="leftover-remove-error"]');
    expect(err.isVisible()).toBe(true);
    expect(err.text()).toContain("steam läuft");
    expect(wrapper.find('[data-testid="remove-error"]').exists()).toBe(false);
  });

  it("tab with an unseen error carries a marker", () => {
    setLocale("de");
    const proton = useProtonStore();
    const ui = useUiStore();
    ui.setProtonTab("installed");
    proton._loadErrorSource = { kind: "no-releases" };

    const wrapper = mountView();
    const releasesTab = wrapper.get("#pm-tab-releases");
    const describedBy = releasesTab.attributes("aria-describedby");
    expect(describedBy).toBeTruthy();
    expect(releasesTab.find(".tab-error-dot").exists()).toBe(true);
    expect(releasesTab.get(`#${describedBy}`).text()).toBeTruthy();
  });
});
