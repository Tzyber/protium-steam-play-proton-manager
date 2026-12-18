// @vitest-environment happy-dom

// T-08: die mock-preamble muss vor jedem src-/store-import geladen werden.
// biome-ignore assist/source/organizeImports: mock-registrierung muss vor den modul-importen laufen (T-08)
import {
  configState,
  footprint,
  measureGameFootprintMock,
  mountDrawer,
  resetDrawerMocks,
  result,
  scanState,
  uiState,
} from "./GameDetailDrawer.preamble";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { nextTick } from "vue";
import type { ProtonCheck } from "../../src/core/protoncheck";
import { setLocale, t } from "../../src/ui/i18n";
import { requireElement } from "../support/dom";
import { game as makeGame, scanResult } from "../support/factories";

describe("GameDetailDrawer Config-Provenienz", () => {
  beforeEach(() => {
    resetDrawerMocks();
  });

  afterEach(() => {
    document.body.innerHTML = "";
    setLocale("en");
  });

  it("zeigt die appid in der metazeile mit einem leerzeichen", () => {
    uiState.selectedAppId = 620;
    const wrapper = mountDrawer(result("available", "default", "default", null, { appId: 620 }));

    expect(wrapper.get(".meta").text()).toBe("100 B · appid - 620");
  });

  it("zeigt den stufenwert am TierBadge ohne doppelte Langbeschreibung im meta-tier", () => {
    // das tier steht im TierBadge; .meta-tier wiederholt es nicht noch einmal
    // (auch keine toten `tier.*`-langbeschreibungen).
    const withTier = (tier: "platinum" | "borked") =>
      scanResult({
        games: [
          makeGame({ protonDb: { tier, confidence: "strong" } }),
          ...result("available", "default", "default", null).games,
        ],
      });

    setLocale("de");
    const de = mountDrawer(withTier("platinum"));
    expect(de.get("[data-testid='tier-badge']").attributes("data-tier")).toBe("platinum");
    expect(de.get(".meta-tier").text()).not.toContain("Platin");
    expect(de.get(".meta-tier").text()).not.toContain("läuft perfekt, out of the box");

    setLocale("en");
    // die abfragen laufen über document.body (Teleport, siehe tests/support/dom.ts):
    // der erste mount muss weg, sonst trifft .meta-tier den alten drawer.
    de.unmount();
    document.body.innerHTML = "";
    const en = mountDrawer(withTier("borked"));
    expect(en.get("[data-testid='tier-badge']").attributes("data-tier")).toBe("borked");
    expect(en.get(".meta-tier").text()).not.toContain("Borked");
  });

  it("zeigt den Startoptionen-Hinweis sichtbar, aber keine dauerhafte Prosa unter Footprint und ProtonDB-Link", () => {
    const wrapper = mountDrawer(result("available", "default", "default", null));
    expect(wrapper.get("#launch-options-hint").text()).toBe(t("drawer.launchOptionsHint"));
    expect(wrapper.get("[data-testid='footprint-section']").find(".hint").exists()).toBe(false);
    expect(wrapper.get(".drawer-footer").find(".hint").exists()).toBe(false);
  });

  it("zeigt ladehinweis für ProtonDB solange protonDb null und nachlauf aktiv ist", () => {
    const pendingScan = scanResult({
      games: [
        makeGame({ appId: 42, protonDb: null }),
        ...result("available", "default", "default", null).games,
      ],
    });
    setLocale("de");
    scanState.protonDbRemaining = 2;
    const de = mountDrawer(pendingScan);
    expect(de.get(".meta-tier").text()).toContain("ProtonDB lädt…");
    de.unmount();
    document.body.innerHTML = "";

    setLocale("en");
    const en = mountDrawer(pendingScan);
    expect(en.get(".meta-tier").text()).toContain("loading ProtonDB…");
    en.unmount();
    document.body.innerHTML = "";

    scanState.protonDbRemaining = 0;
    const done = mountDrawer(pendingScan);
    expect(done.get(".meta-tier").text()).toContain("Unknown");
  });

  it.each([
    {
      label: "explizit",
      scan: result("available", "explicit", "missing-tool", null),
      reasons: ["tool-not-recognized"] as ProtonCheck["reasons"],
      key: "drawer.compatProvenanceExplicit" as const,
      params: { name: "missing-tool" } as Record<string, string>,
      note: true,
    },
    {
      label: "globaler default",
      scan: result("available", "default", "default", "proton_experimental"),
      reasons: [],
      key: "drawer.compatProvenanceDefault" as const,
      params: { name: "proton_experimental" } as Record<string, string>,
      note: false,
    },
    {
      label: "kein globaler default",
      scan: result("available", "unavailable", "default", null),
      reasons: [],
      key: "drawer.compatProvenanceNoDefault" as const,
      params: {} as Record<string, string>,
      note: false,
    },
    {
      label: "fehlende config",
      scan: result("missing", "unavailable", "unknown", null),
      reasons: [],
      key: "drawer.compatProvenanceMissing" as const,
      params: {} as Record<string, string>,
      note: false,
    },
    {
      label: "unlesbare config",
      scan: result("unreadable", "unavailable", "unknown", null),
      reasons: [],
      key: "drawer.compatProvenanceUnreadable" as const,
      params: {} as Record<string, string>,
      note: false,
    },
  ])(
    "zeigt den $label-text und die Erkennung nur bei explizitem Tool",
    ({ scan, reasons, key, params, note }) => {
      const wrapper = mountDrawer(scan, reasons);
      const provenance = wrapper.find("[data-testid='compat-provenance']");
      const unrecognized = wrapper.find("[data-testid='compat-unrecognized']");

      expect(provenance.text()).toBe(t(key, params));
      expect(unrecognized.exists()).toBe(note);
    },
  );

  it("markiert einen abweichenden custom-tool-verzeichnisnamen als unbekannt, nur internalName gilt (C3)", () => {
    const scan = result("available", "explicit", "directory-tool", null);
    scan.compatToolsInstalled = [
      {
        name: "directory-tool",
        internalName: "internal-tool",
        displayName: "Directory Tool",
        sizeBytes: 0,
        usedBy: [],
        source: "user",
        steamUsable: true,
      },
    ];

    const wrapper = mountDrawer(scan, ["tool-not-recognized"]);

    expect(wrapper.findAll(".select-option").map((option) => option.text())).toEqual(
      expect.arrayContaining([
        "Directory Tool",
        t("drawer.notRecognized", { name: "directory-tool" }),
      ]),
    );
    expect(wrapper.find("[data-testid='compat-unrecognized']").exists()).toBe(true);
  });

  it.each(["steamlinuxruntime_sniper", "sniper"])(
    "beschriftet die vorhandene runtime %s mit ihrem label, ohne runtimes anzubieten",
    (tool) => {
      const scan = result("available", "explicit", tool, null);
      scan.blockedAppIds = [1628350, 1391110];

      const wrapper = mountDrawer(scan);
      const labels = wrapper.findAll(".select-option").map((option) => option.text());

      expect(labels).toContain("Steam Linux Runtime 3.0 (sniper)");
      expect(labels).not.toContain("Steam Linux Runtime 2.0 (soldier)");
      expect(wrapper.text()).not.toContain(t("drawer.notRecognized", { name: tool }));
    },
  );

  it("markiert eine runtime ohne manifest weiter als nicht erkannt", () => {
    const scan = result("available", "explicit", "steamlinuxruntime_sniper", null);
    scan.blockedAppIds = [1391110];

    const wrapper = mountDrawer(scan, ["tool-not-recognized"]);

    expect(wrapper.findAll(".select-option").map((option) => option.text())).toContain(
      t("drawer.notRecognized", { name: "steamlinuxruntime_sniper" }),
    );
  });
});

describe("GameDetailDrawer Startoptionen-Hinweise", () => {
  beforeEach(() => {
    resetDrawerMocks();
    uiState.closeGame.mockClear();
    configState.saveLaunchOptions.mockReset();
    configState.saveCompatTool.mockReset();
    configState.saveLaunchOptions.mockResolvedValue("written");
    configState.saveCompatTool.mockResolvedValue("written");
  });

  afterEach(() => {
    document.body.innerHTML = "";
    setLocale("en");
  });

  it.each([
    {
      draft: "gamemoderun",
      expected: "gamemoderun steht ohne %command%-Marker im Entwurf.",
    },
    {
      draft: "%command% A=1",
      expected: "Ein Assignment folgt auf %command% im Entwurf.",
    },
    {
      draft: "PROTON_LOG=1",
      expected: "Ein Assignment steht ohne %command%-Marker im Entwurf.",
    },
    {
      draft: "PROTON_LOG=1 %command%",
      expected: "Proton-Logging im Entwurf aktiv",
    },
  ])("zeigt die konservative Warnung für $draft", async ({ draft, expected }) => {
    const wrapper = mountDrawer(
      result("available", "default", "default", null, { launchOptions: draft }),
    );

    const hints = wrapper.find("[data-testid='launch-hints']");
    expect(hints.attributes("role")).toBe("status");
    expect(hints.text()).toContain(expected);
    expect(hints.classes()).not.toContain("error");
  });

  it("zeigt mehrere Codes in stabiler Reihenfolge und lässt Speichern aktiv", async () => {
    const wrapper = mountDrawer(
      result("available", "default", "default", null, {
        launchOptions: "%command%",
      }),
    );

    const input = wrapper.get("#launch-options");
    await input.setValue("PROTON_LOG=1 gamemoderun %command% A=1");
    const save = input.element.parentElement?.querySelector<HTMLButtonElement>("button");
    const hints = wrapper.get("[data-testid='launch-hints']");
    expect(hints.text()).toContain("Ein Assignment folgt auf %command% im Entwurf.");
    expect(hints.text()).toContain("Proton-Logging im Entwurf aktiv");
    expect(hints.element.textContent?.indexOf("Ein Assignment")).toBeLessThan(
      hints.element.textContent?.indexOf("Proton-Logging") ?? 0,
    );
    expect(save?.disabled).toBe(false);

    await input.setValue("%command%");
    expect(wrapper.find("[data-testid='launch-hints']").exists()).toBe(false);
    expect(save?.disabled).toBe(true);
    expect(configState.saveLaunchOptions).not.toHaveBeenCalled();
  });

  it.each([
    {
      label: "scan läuft",
      status: "scanning" as const,
      launchConfigStatus: "available" as const,
      unavailable: false,
    },
    {
      label: "config fehlt",
      status: "done" as const,
      launchConfigStatus: "missing" as const,
      unavailable: true,
    },
    {
      label: "config nicht lesbar",
      status: "done" as const,
      launchConfigStatus: "unreadable" as const,
      unavailable: true,
    },
    {
      label: "config mehrdeutig",
      status: "done" as const,
      launchConfigStatus: "ambiguous" as const,
      unavailable: true,
    },
  ])(
    "analysiert bei $label keine Entwurfs-Hinweise",
    ({ status, launchConfigStatus, unavailable }) => {
      scanState.status = status;
      const wrapper = mountDrawer(
        result("available", "default", "default", null, {
          launchConfigStatus,
          launchOptions: "gamemoderun",
        }),
      );

      expect(wrapper.find("[data-testid='launch-hints']").exists()).toBe(false);
      expect(wrapper.find("[data-testid='launch-config-unavailable']").exists()).toBe(unavailable);
    },
  );

  it("ändert weder Eingabewert noch Save-Gate durch die Analyse", async () => {
    const wrapper = mountDrawer(
      result("available", "default", "default", null, { launchOptions: "gamemoderun" }),
    );
    const input = wrapper.get<HTMLInputElement>("#launch-options");
    expect(input.element.value).toBe("gamemoderun");

    await input.setValue("gamemoderun %command%");
    expect(input.element.value).toBe("gamemoderun %command%");
    expect(input.element.parentElement?.querySelector("button")?.hasAttribute("disabled")).toBe(
      false,
    );
  });
});

describe("GameDetailDrawer Erklärungen", () => {
  beforeEach(() => {
    resetDrawerMocks();
    uiState.closeGame.mockReset();
  });

  afterEach(() => {
    document.body.innerHTML = "";
    setLocale("en");
  });

  it.each(["de", "en"] as const)(
    "rendert alle kontextuellen Drawer-Erklärungen und isoliert den Parent-Trap in %s",
    async (locale) => {
      setLocale(locale);
      const opener = document.createElement("button");
      opener.type = "button";
      document.body.appendChild(opener);
      opener.focus();
      measureGameFootprintMock.mockResolvedValueOnce(
        footprint({
          compatdata: { status: "not-requested" },
          summary: { status: "partial", sizeBytes: 40 },
          externalCompatdata: true,
        }),
      );
      const wrapper = mountDrawer(
        result("missing", "default", "default", "proton_experimental", {
          launchOptions: "STEAM_COMPAT_DATA_PATH=/secret/user/prefix",
        }),
        ["tool-not-recognized"],
      );

      await wrapper.get("[data-testid='footprint-measure']").trigger("click");
      await nextTick();
      await nextTick();

      const triggers = wrapper.findAll("[data-testid='explain-trigger']");
      expect(triggers).toHaveLength(3);
      expect(triggers.map((trigger) => trigger.attributes("aria-label"))).toEqual([
        t("explain.open", { topic: t("explain.topics.protondb.title") }),
        t("explain.open", { topic: t("drawer.configuration") }),
        t("explain.open", { topic: t("drawer.footprintTitle") }),
      ]);

      const configTrigger = triggers[1];
      if (!configTrigger) throw new Error("erklärungs-trigger für config fehlt");
      await configTrigger.trigger("click");
      await nextTick();
      const dialog = requireElement(".explain-dialog");
      const close = requireElement("[data-testid='explain-close']", dialog);
      expect(dialog.textContent).toContain(t("explain.sourceLabel"));
      expect(dialog.textContent).toContain(t("explain.meaningLabel"));
      for (const title of [
        "explain.topics.compatTool.title",
        "explain.topics.compatSource.title",
        "explain.topics.prefixFormatState.title",
        "explain.topics.configUnavailable.title",
        "explain.topics.globalDefault.title",
        "explain.topics.toolUnrecognized.title",
      ] as const) {
        expect(dialog.textContent).toContain(t(title));
      }

      const tabEvent = new KeyboardEvent("keydown", {
        key: "Tab",
        bubbles: true,
        cancelable: true,
      });
      close.dispatchEvent(tabEvent);
      expect(tabEvent.defaultPrevented).toBe(true);
      expect(uiState.closeGame).not.toHaveBeenCalled();

      const escapeEvent = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      close.dispatchEvent(escapeEvent);
      await nextTick();
      expect(escapeEvent.defaultPrevented).toBe(true);
      expect(uiState.closeGame).not.toHaveBeenCalled();
      expect(document.body.querySelector(".explain-dialog")).toBeNull();
      expect(document.activeElement).toBe(configTrigger.element);

      await configTrigger.trigger("click");
      await nextTick();
      scanState.result = result("available", "default", "default", null, { appId: 43 });
      uiState.selectedAppId = 43;
      await nextTick();
      expect(document.body.querySelector(".explain-dialog")).toBeNull();
    },
  );

  it("zeigt Prefix-Formatstand mit Abweichungshinweis ohne verbotenes Wording (F1)", () => {
    setLocale("de");
    const scan = result("available", "explicit", "GE-Proton10-1", null, { appId: 42 });
    scanState.prefixMetaStatus = "ready";
    scanState.prefixDrifts = {
      42: {
        status: "differs",
        observedLabel: "GE-Proton9-27",
        observedToolId: "GE-Proton9-27",
        reason: "differs",
      },
    };
    const wrapper = mountDrawer(scan);

    expect(wrapper.get("[data-testid='prefix-format-value']").text()).toBe("GE-Proton9-27");
    const notice = wrapper.get("[data-testid='prefix-format-differs']");
    expect(notice.text()).toContain("Prefix-Formatstand");
    expect(notice.text()).not.toMatch(/tatsächlich gestartet|zuletzt sicher ausgeführt/i);
  });

  it("zeigt bei fehlender oder unklarer Messung ehrlich nicht gefunden / unbekannt (Q3)", () => {
    setLocale("de");
    const scan = result("available", "explicit", "GE-Proton10-1", null, { appId: 42 });
    scanState.prefixMetaStatus = "ready";
    scanState.prefixDrifts = {
      42: { status: "unknown", reason: "prefix-missing" },
    };
    const wrapper = mountDrawer(scan);
    expect(wrapper.get("[data-testid='prefix-format-value']").text()).toBe("nicht gefunden");
    expect(wrapper.find("[data-testid='prefix-format-differs']").exists()).toBe(false);
    wrapper.unmount();
    document.body.innerHTML = "";

    scanState.prefixDrifts = {
      42: { status: "unknown", observedLabel: "11.0-100", reason: "unmappable-version" },
    };
    const unmappable = mountDrawer(scan);
    expect(unmappable.get("[data-testid='prefix-format-value']").text()).toContain("11.0-100");
    expect(unmappable.get("[data-testid='prefix-format-value']").text()).toContain("unbekannt");
    expect(unmappable.find("[data-testid='prefix-format-differs']").exists()).toBe(false);
  });
});
