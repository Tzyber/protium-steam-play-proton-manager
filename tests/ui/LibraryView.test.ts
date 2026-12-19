// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { nextTick } from "vue";
import type { ScanResult } from "../../src/core/types";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useLibraryStore } from "../../src/ui/stores/libraryStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { requireElement } from "../support/dom";
import { game, scanResult } from "../support/factories";

// Zwei spiele: 42 braucht einen proton-check, 43 ist sauber.
function result(overrides: Partial<ScanResult> = {}): ScanResult {
  return scanResult({
    games: [
      game({
        appId: 42,
        name: "Needs Check",
        protonDb: { tier: "bronze", confidence: "strong" },
      }),
      game({
        appId: 43,
        name: "Clean Game",
        sizeBytes: 50,
        protonDb: { tier: "gold", confidence: "strong" },
      }),
    ],
    defaultCompatTool: "proton_experimental",
    ...overrides,
  });
}

// Die View-Tests fokussieren Filterung und Nachlaufstatus; die Kindflächen
// werden deshalb auf ihre übergebenen Daten reduziert.
vi.mock("../../src/ui/components/FilterBar.vue", () => ({
  default: { template: '<div data-testid="filter-bar" />' },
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

import LibraryView from "../../src/ui/views/LibraryView.vue";

describe("LibraryView proton-check und ProtonDB-Nachlauf", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("en");
    const scan = useScanStore();
    scan.result = result();
    scan.status = "done";
    scan.protonDbRemaining = 2;
  });

  afterEach(() => setLocale("en"));

  it("zeigt lokale Karten und live Reststatus ohne globales aria-busy", async () => {
    const wrapper = mount(LibraryView);
    const scan = useScanStore();

    expect(wrapper.findAll(".mock-card")).toHaveLength(2);
    expect(wrapper.find("ul.grid").attributes("aria-busy")).toBeUndefined();
    expect(wrapper.get(".status").text()).toBe(t("library.protonDbRemaining", { n: 2 }));
    // die live-region bleibt beim basisstatus: der nachlaufzähler ist fortschritt,
    // kein statuswechsel.
    expect(wrapper.get(".right .sr-only").text()).toBe(t("status.ready"));
    expect(wrapper.get("button.rescan").attributes("disabled")).toBeUndefined();

    scan.protonDbRemaining = 1;
    await nextTick();
    expect(wrapper.get(".status").text()).toBe(t("library.protonDbRemaining", { n: 1 }));

    scan.protonDbRemaining = 0;
    await nextTick();
    expect(wrapper.get(".status").text()).toBe(t("status.ready"));
  });

  it.each([
    ["done", "bereit"],
    ["not-found", "keine steam-installation"],
    ["error", "fehler"],
  ] as const)("mappt status %s auf den sichtbaren statustext", (status, label) => {
    const scan = useScanStore();
    scan.status = status;
    scan.protonDbRemaining = 0;
    setLocale("de");

    const wrapper = mount(LibraryView);

    expect(wrapper.get(".status").text()).toBe(label);
    expect(wrapper.get(".right .sr-only").text()).toBe(label);
  });

  it.each([
    ["finding-steam", "suche steam-installation…"],
    ["scanning-library", "scanne library…"],
  ] as const)("zeigt während des scans die phase %s", (phase, label) => {
    const scan = useScanStore();
    scan.status = "scanning";
    scan.scanPhase = phase;
    scan.protonDbRemaining = 0;
    setLocale("de");

    const wrapper = mount(LibraryView);

    expect(wrapper.get(".status").text()).toBe(label);
    expect(wrapper.get(".right .sr-only").text()).toBe(label);
  });

  it("zeigt den status in der sprache beim rendern, nicht in der des scan-zeitpunkts", () => {
    const scan = useScanStore();
    // der store entsteht unter en; die anzeige muss trotzdem der beim rendern
    // aktiven sprache folgen, sonst bleibt der scan-text eingefroren.
    scan.protonDbRemaining = 0;
    setLocale("de");

    const wrapper = mount(LibraryView);

    expect(wrapper.get(".status").text()).toBe("bereit");
    expect(wrapper.get(".right .sr-only").text()).toBe("bereit");
  });

  it("zeigt mit aktivem proton-check nur abgeleitete treffer", () => {
    const lib = useLibraryStore();
    lib.protonCheck = true;

    const wrapper = mount(LibraryView);

    expect(wrapper.findAll(".mock-card").map((card) => card.text())).toEqual(["Needs Check"]);
  });

  it("zeigt mit aktivem Filter Prefix weicht ab nur differs-Spiele und niemals unknown (Q3)", () => {
    const scan = useScanStore();
    scan.result = scanResult({
      games: [
        game({
          appId: 42,
          name: "Differs Game",
          compatTool: "GE-Proton10-1",
          compatToolSource: "explicit",
        }),
        game({
          appId: 43,
          name: "Unknown Game",
          compatTool: "GE-Proton10-1",
          compatToolSource: "explicit",
        }),
        game({
          appId: 44,
          name: "Match Game",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
      ],
      compatToolsInstalled: [
        {
          name: "GE-Proton9-27",
          internalName: "GE-Proton9-27",
          displayName: "GE-Proton9-27",
          usedBy: [44],
          source: "user",
          steamUsable: true,
        },
        {
          name: "GE-Proton10-1",
          internalName: "GE-Proton10-1",
          displayName: "GE-Proton10-1",
          usedBy: [42, 43],
          source: "user",
          steamUsable: true,
        },
      ],
    });
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      42: { appId: 42, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton9-27" },
      43: { appId: 43, library: "/home/u/.steam", state: "ok", version: "11.0-100" },
      44: { appId: 44, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton9-27" },
    };
    const lib = useLibraryStore();
    lib.prefixDiffers = true;

    const wrapper = mount(LibraryView);
    expect(wrapper.findAll(".mock-card").map((card) => card.text())).toEqual(["Differs Game"]);
  });

  it("filtert die karten über die quelle der proton-zuordnung", () => {
    const scan = useScanStore();
    const [first, second] = scan.result?.games ?? [];
    if (!first || !second) throw new Error("fixture erwartet zwei spiele");
    scan.result = result({
      games: [
        { ...first, compatTool: "unknown", compatToolSource: "unavailable" },
        { ...second, compatToolSource: "default" },
      ],
    });
    const lib = useLibraryStore();
    lib.cycleCompatSource(); // null → unavailable

    const wrapper = mount(LibraryView);

    expect(wrapper.findAll(".mock-card").map((card) => card.text())).toEqual(["Needs Check"]);
  });

  it.each([
    ["de", "scan vollständig · 1 libraries · 2 spiele"],
    ["en", "scan complete · 1 libraries · 2 games"],
  ] as const)("zeigt vollständige coverage lokalisiert (%s)", (locale, label) => {
    setLocale(locale);
    const wrapper = mount(LibraryView);

    expect(wrapper.get(".coverage-summary").text()).toBe(label);
    expect(wrapper.findAll(".coverage-toggle")).toHaveLength(1);
    expect(wrapper.get(".coverage").classes()).toContain("coverage--complete");
    expect(wrapper.find(".coverage-context").exists()).toBe(false);
    expect(wrapper.get(".coverage-toggle").attributes("aria-expanded")).toBe("false");
    expect(wrapper.get(".coverage-toggle").attributes("aria-labelledby")).toBeUndefined();
    expect(wrapper.get(".coverage-toggle").attributes("aria-label")).toBeUndefined();
    expect(wrapper.get(".coverage-toggle").attributes("aria-controls")).toBe(
      "library-coverage-details",
    );
  });

  it("lässt vollständige coverage bei blockiertem cleanup vollständig und nennt die sperre separat", async () => {
    // der library-befund hängt nur am library-scan; der cleanup hat eine
    // eigene zeile und darf das verdict nicht auf limited drücken.
    useCleanupStore().shortcutUnreadable = true;
    const wrapper = mount(LibraryView);

    expect(wrapper.get(".coverage").classes()).toContain("coverage--complete");
    expect(wrapper.get(".coverage-summary").text()).toBe(
      t("library.coverageComplete", { libraries: 1, games: 2 }),
    );
    expect(wrapper.get('[data-testid="coverage-cleanup"]').text()).toBe(
      t("library.coverageCleanupBlocked"),
    );

    await wrapper.get(".coverage-toggle").trigger("click");
    // die sperre ist keine fünfte karte
    expect(wrapper.findAll(".coverage-card")).toHaveLength(4);
  });

  it("zeigt eine mehrdeutige accountauswahl als eingeschränkt statt vollständig", async () => {
    const scan = useScanStore();
    scan.result = result({
      launchConfigStatus: "ambiguous",
      warnings: [
        {
          type: "launch-config",
          reason: "selection-ambiguous",
          steamUserId: "123",
          detail: "mehrere accounts",
        },
      ],
    });
    const wrapper = mount(LibraryView);

    expect(wrapper.get(".coverage").classes()).toContain("coverage--limited");
    expect(wrapper.get(".coverage-summary").text()).toBe(
      t("library.coverageLimited", { groups: t("library.coverageConfiguration") }),
    );
    await wrapper.get(".coverage-toggle").trigger("click");
    expect(wrapper.get(".coverage-card:nth-child(2)").classes()).toContain(
      "coverage-card--attention",
    );
  });

  it.each([
    [
      "de",
      "scan eingeschränkt · steam-konfiguration prüfen",
      "zeigt nur den stand dieses lokalen scans",
    ],
    ["en", "scan limited · review steam configuration", "shows only this local scan"],
  ] as const)("zeigt eingeschränkte coverage lokalisiert (%s)", (locale, label, context) => {
    setLocale(locale);
    const scan = useScanStore();
    scan.result = result({ compatConfigStatus: "missing" });
    const wrapper = mount(LibraryView);

    expect(wrapper.get(".coverage-summary").text()).toBe(label);
    expect(wrapper.get(".coverage").classes()).toContain("coverage--limited");
    expect(wrapper.get(".coverage-context").text()).toBe(context);
    expect(wrapper.find(".coverage-alert").exists()).toBe(true);
    expect(wrapper.get('.coverage [role="status"]').text()).toContain(label);
  });

  it.each([
    ["de", "scan unvollständig · manifeste prüfen", "zeigt nur den stand dieses lokalen scans"],
    ["en", "scan incomplete · review manifests", "shows only this local scan"],
  ] as const)("zeigt unvollständige coverage lokalisiert (%s)", (locale, label, context) => {
    setLocale(locale);
    const scan = useScanStore();
    scan.result = result({ manifestCounts: { read: 1, failed: 1 } });
    const wrapper = mount(LibraryView);

    expect(wrapper.get(".coverage-summary").text()).toBe(label);
    expect(wrapper.get(".coverage").classes()).toContain("coverage--incomplete");
    expect(wrapper.get(".coverage-context").text()).toBe(context);
    expect(wrapper.find(".coverage-alert").exists()).toBe(true);
    expect(wrapper.get('.coverage [role="status"]').text()).toContain(label);
  });

  it("öffnet einen einzigen gruppierten detailbereich mit typisierten fakten", async () => {
    const scan = useScanStore();
    scan.result = result({
      libraries: ["/home/u/.steam", "/mnt/games"],
      skippedLibraries: [{ path: "/mnt/games", reason: "path-missing" }],
      warnings: [
        {
          type: "library",
          path: "/mnt/games",
          reason: "path-missing",
          detail: "steamapps fehlt",
        },
        {
          type: "manifest",
          library: "/home/u/.steam",
          manifestName: "appmanifest_42.acf",
          reason: "invalid-content",
          detail: "VDF defekt",
        },
        {
          type: "compat-tool",
          directory: "/home/u/.steam/compatibilitytools.d",
          toolName: "Broken-Proton",
          reason: "vdf-invalid",
          detail: "VDF defekt",
        },
      ],
      manifestCounts: { read: 1, failed: 1 },
      compatToolCounts: { read: 0, failed: 1 },
    });
    const wrapper = mount(LibraryView);
    const button = wrapper.get(".coverage-toggle");

    await nextTick();
    expect(wrapper.get("#library-coverage-details").attributes("style")).toContain("display: none");
    await button.trigger("click");

    expect(button.attributes("aria-expanded")).toBe("true");
    expect(button.attributes("aria-labelledby")).toBeUndefined();
    expect(wrapper.findAll(".coverage-details")).toHaveLength(1);
    expect(wrapper.get("#library-coverage-details").attributes("role")).toBe("region");
    expect(wrapper.get("#library-coverage-details").attributes("aria-labelledby")).toBe(
      "library-coverage-title",
    );
    expect(wrapper.get("#library-coverage-details").attributes("style")).toBeUndefined();
    expect(wrapper.find(".coverage-details").text()).toContain("/mnt/games");
    expect(wrapper.find(".coverage-details").text()).not.toContain("read: /mnt/games");
    expect(wrapper.find(".coverage-details").text()).toContain("appmanifest_42.acf");
    expect(wrapper.find(".coverage-details").text()).toContain("Broken-Proton");
    expect(wrapper.findAll(".coverage-card")).toHaveLength(4);
    expect(wrapper.find(".coverage-card").classes()).toContain("coverage-card--attention");
    expect(wrapper.findAll(".coverage-card--attention")).toHaveLength(3);
    expect(wrapper.findAll(".coverage-card--complete")).toHaveLength(1);
    expect(wrapper.get(".coverage-chevron").text()).toBe("⌃");
    expect(wrapper.find(".warnings").exists()).toBe(false);

    await button.trigger("click");
    expect(button.attributes("aria-expanded")).toBe("false");
    expect(wrapper.get(".coverage-chevron").text()).toBe("⌄");
    expect(wrapper.find("#library-coverage-details").exists()).toBe(true);
    expect(wrapper.get("#library-coverage-details").attributes("style")).toContain("display: none");
  });

  it("zeigt eine übersprungene library mit warning nicht als gelesen", async () => {
    const scan = useScanStore();
    scan.result = result({
      libraries: ["/mnt/games"],
      skippedLibraries: [{ path: "/mnt/games", reason: "read-failed" }],
      warnings: [
        {
          type: "library",
          path: "/mnt/games",
          reason: "read-failed",
          detail: "permission denied",
        },
      ],
    });
    const wrapper = mount(LibraryView);

    await wrapper.get(".coverage-toggle").trigger("click");

    const details = wrapper.get(".coverage-details").text();
    expect(details).toContain("unavailable: /mnt/games");
    expect(details).not.toContain("read: /mnt/games");
  });

  it("zeigt bei leerem scan den scan-hinweis statt des filter-hinweises", () => {
    const scan = useScanStore();
    scan.result = result({ games: [] });
    scan.status = "done";

    const wrapper = mount(LibraryView);

    expect(wrapper.get(".empty").text()).toBe(t("library.noGames"));
    expect(wrapper.text()).not.toContain(t("library.nothingFound"));
  });

  it("bietet bei einem scan-hartfehler einen erneuten scan an", async () => {
    const scan = useScanStore();
    scan.status = "error";
    scan._errorSource = { error: "blocked-location" };
    const runScan = vi.spyOn(scan, "runScan").mockResolvedValue(undefined);

    const wrapper = mount(LibraryView);
    expect(wrapper.get('[role="alert"]').text()).toContain(formatError("blocked-location"));
    await wrapper.get("button.linklike").trigger("click");

    expect(runScan).toHaveBeenCalledTimes(1);
    runScan.mockRestore();
  });

  it("schaltet die scan-fehlermeldung bei sprachwechsel reaktiv von de auf en um", async () => {
    setLocale("de");
    const scan = useScanStore();
    scan.status = "error";
    scan._errorSource = { error: "blocked-location: /home/u" };

    const wrapper = mount(LibraryView);
    expect(wrapper.get('[role="alert"]').text()).toContain(
      "Der Ort ist aus Sicherheitsgründen gesperrt.",
    );

    setLocale("en");
    await nextTick();
    expect(wrapper.get('[role="alert"]').text()).toContain("The location is blocked for safety.");
  });

  it.each(["scanning", "error"] as const)("zeigt bei status %s keine coverage", (status) => {
    const scan = useScanStore();
    scan.status = status;
    const wrapper = mount(LibraryView);

    expect(wrapper.find(".coverage-summary").exists()).toBe(false);
    expect(wrapper.find(".coverage-toggle").exists()).toBe(false);
  });
});

describe("LibraryView Coverage-Erklärung", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("en");
    const scan = useScanStore();
    scan.result = result();
    scan.status = "done";
  });

  afterEach(() => {
    document.body.innerHTML = "";
    setLocale("en");
  });

  it.each(["de", "en"] as const)(
    "bindet den scan-coverage-topic als eigenen Trigger neben der Coverage-Zeile in %s",
    async (locale) => {
      setLocale(locale);
      const wrapper = mount(LibraryView, { attachTo: document.body });
      const trigger = wrapper.get("[data-testid='explain-trigger']");
      const toggle = wrapper.get(".coverage-toggle");
      const head = wrapper.get(".coverage-head");

      expect(trigger.attributes("aria-label")).toBe(
        t("explain.open", { topic: t("explain.topics.scanCoverage.title") }),
      );
      expect(head.element.contains(trigger.element)).toBe(true);
      expect(toggle.element.contains(trigger.element)).toBe(false);
      expect(toggle.element.compareDocumentPosition(trigger.element)).toBe(
        Node.DOCUMENT_POSITION_FOLLOWING,
      );
    },
  );

  it.each(["de", "en"] as const)(
    "öffnet Quelle, Bedeutung und Grenze und schließt per Escape mit Fokusrückkehr in %s",
    async (locale) => {
      setLocale(locale);
      const wrapper = mount(LibraryView, { attachTo: document.body });
      const trigger = wrapper.get("[data-testid='explain-trigger']");
      await trigger.trigger("click");
      await nextTick();

      const dialog = requireElement("[role='dialog']");
      expect(dialog.textContent).toContain(t("explain.topics.scanCoverage.source"));
      expect(dialog.textContent).toContain(t("explain.topics.scanCoverage.meaning"));
      expect(dialog.getAttribute("aria-labelledby")).toMatch(/^explain-dialog-title-/);
      expect(dialog.getAttribute("aria-describedby")).toMatch(/^explain-dialog-description-/);

      const escapeEvent = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      dialog.dispatchEvent(escapeEvent);
      await nextTick();
      expect(document.body.querySelector("[role='dialog']")).toBeNull();
      expect(document.activeElement).toBe(trigger.element);
    },
  );

  it("zeigt ohne Coverage keinen Erklär-Trigger", () => {
    const scan = useScanStore();
    scan.status = "scanning";
    const wrapper = mount(LibraryView);

    expect(wrapper.find("[data-testid='explain-trigger']").exists()).toBe(false);
  });

  it("lässt die Detail-Umschaltung unverändert neben dem Trigger funktionieren", async () => {
    const wrapper = mount(LibraryView);
    const toggle = wrapper.get(".coverage-toggle");

    await toggle.trigger("click");
    expect(toggle.attributes("aria-expanded")).toBe("true");
    expect(wrapper.findAll(".coverage-card")).toHaveLength(4);
    await toggle.trigger("click");
    expect(toggle.attributes("aria-expanded")).toBe("false");
  });
});
