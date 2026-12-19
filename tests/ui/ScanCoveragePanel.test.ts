// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it } from "vitest";
import ScanCoveragePanel from "../../src/ui/components/ScanCoveragePanel.vue";
import { formatLibraryReason } from "../../src/ui/coverageText";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { scanResult } from "../support/factories";

/** P17a/FR-2 (4.14): die vier Karten kommen aus einer computed-Gruppenliste.
 *  Texte, Reihenfolge und Aufmerksamkeits-Markierung bleiben wie zuvor. */
function seedScan(): void {
  const scan = useScanStore();
  scan.result = scanResult({
    libraries: ["/home/u/.steam"],
    skippedLibraries: [{ path: "/mnt/games", reason: "path-missing" }],
    compatConfigStatus: "missing",
    launchConfigStatus: "available",
    manifestCounts: { read: 2, failed: 1 },
    compatToolCounts: { read: 1, failed: 0 },
    warnings: [
      {
        type: "manifest",
        library: "/home/u/.steam",
        manifestName: "appmanifest_42.acf",
        reason: "unreadable",
      },
    ],
  });
  scan.status = "done";
}

async function mountOpen() {
  const wrapper = mount(ScanCoveragePanel);
  await wrapper.get(".coverage-toggle").trigger("click");
  return wrapper;
}

describe("ScanCoveragePanel: Karten aus der Gruppenliste", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("en");
    seedScan();
  });

  it("rendert die vier Karten in fester Reihenfolge", async () => {
    const wrapper = await mountOpen();
    const cards = wrapper.findAll(".coverage-card");
    expect(cards).toHaveLength(4);
    expect(cards.map((card) => card.get("h2").text())).toEqual([
      t("library.coverageLibraries"),
      t("library.coverageConfiguration"),
      t("library.coverageManifests"),
      t("library.coverageTools"),
    ]);
  });

  it("zeigt die Zusammenfassungen und Zeilen der Gruppen", async () => {
    const wrapper = await mountOpen();
    const [libraries, configuration, manifests, tools] = wrapper.findAll(".coverage-card");

    expect(libraries?.get(".coverage-card-summary").text()).toBe(
      t("library.coverageLibrariesSummary", { read: 1, unavailable: 1 }),
    );
    expect(libraries?.text()).toContain(
      t("library.coverageLibraryUnavailable", { path: "/mnt/games" }),
    );
    expect(libraries?.text()).toContain(formatLibraryReason("path-missing"));

    expect(configuration?.get(".coverage-card-summary").text()).toBe(
      t("library.coverageConfigStatus", {
        source: t("library.coverageCompatConfig"),
        status: t("library.coverageStatusMissing"),
      }),
    );
    expect(configuration?.text()).toContain(
      t("library.coverageConfigStatus", {
        source: t("library.coverageLaunchConfig"),
        status: t("library.coverageStatusAvailable"),
      }),
    );

    expect(manifests?.get(".coverage-card-summary").text()).toBe(
      t("library.coverageCounts", { read: 2, failed: 1 }),
    );
    expect(tools?.get(".coverage-card-summary").text()).toBe(
      t("library.coverageCounts", { read: 1, failed: 0 }),
    );

    expect(manifests?.findAll("li").map((item) => item.text())).toEqual([
      t("library.coverageWarningManifest", {
        name: "appmanifest_42.acf",
        reason: t("library.coverageReasonUnreadable"),
      }),
    ]);
  });

  it("markiert Aufmerksamkeit je Gruppe (fehlende Konfiguration, Bibliothek, Manifest)", async () => {
    const wrapper = await mountOpen();
    expect(wrapper.findAll(".coverage-card--attention")).toHaveLength(3);
    expect(wrapper.findAll(".coverage-card--complete")).toHaveLength(1);
    expect(wrapper.get(".coverage-card").classes()).toContain("coverage-card--attention");
  });

  it("entfernt redundante library-Warnungen und behält kanonische Details an der Zeile", async () => {
    const scan = useScanStore();
    scan.result = scanResult({
      libraries: ["/home/u/.steam"],
      skippedLibraries: [{ path: "/mnt/games", reason: "scope-failed" }],
      warnings: [
        {
          type: "library",
          path: "/mnt/games",
          reason: "scope-failed",
          detail: "symlink-rejected",
        },
        {
          type: "library",
          path: "/mnt/unmapped",
          reason: "unverified",
        },
      ],
    });
    const wrapper = await mountOpen();
    const libraries = wrapper.findAll(".coverage-card")[0];
    const items = libraries?.findAll("li").map((item) => item.text()) ?? [];

    expect(items).toHaveLength(3);
    expect(items[1]).toContain(t("library.coverageLibraryUnavailable", { path: "/mnt/games" }));
    expect(items[1]).toContain(formatLibraryReason("scope-failed"));
    expect(items[1]).toContain(t("errors.codes.symlinkRejected"));
    expect(items.some((text) => text.includes("/mnt/games: library skipped"))).toBe(false);
    expect(items[2]).toContain("/mnt/unmapped");
  });

  it("gruppiert mehrfache gleichartige Warnungen je (type, reason) mit Zähler und Details", async () => {
    const scan = useScanStore();
    scan.result = scanResult({
      libraries: ["/home/u/.steam"],
      compatConfigStatus: "unreadable",
      launchConfigStatus: "unreadable",
      manifestCounts: { read: 2, failed: 2 },
      compatToolCounts: { read: 1, failed: 2 },
      warnings: [
        {
          type: "compat-config",
          reason: "unreadable",
          detail: "permission-denied",
        },
        {
          type: "launch-config",
          reason: "unreadable",
          steamUserId: "42",
          detail: "symlink-rejected",
        },
        {
          type: "manifest",
          library: "/home/u/.steam",
          manifestName: "appmanifest_10.acf",
          reason: "invalid-content",
          detail: "manifest-missing-appstate",
        },
        {
          type: "manifest",
          library: "/home/u/.steam",
          manifestName: "appmanifest_20.acf",
          reason: "invalid-content",
          detail: "manifest-invalid-appid",
        },
        {
          type: "compat-tool",
          directory: "/home/u/.steam/compatibilitytools.d",
          toolName: "GE-A",
          reason: "vdf-invalid",
        },
        {
          type: "compat-tool",
          directory: "/home/u/.steam/compatibilitytools.d",
          toolName: "GE-B",
          reason: "vdf-invalid",
        },
      ],
    });

    const wrapper = await mountOpen();
    const [, configuration, manifests, tools] = wrapper.findAll(".coverage-card");

    expect(configuration?.findAll(".coverage-warning-group")).toHaveLength(0);
    expect(configuration?.findAll("li")).toHaveLength(2);

    const manifestGroup = manifests?.find(".coverage-warning-group");
    expect(manifestGroup?.exists()).toBe(true);
    expect(manifestGroup?.get("summary").text()).toContain("(2)");
    expect(manifestGroup?.text()).toContain("appmanifest_10.acf");
    expect(manifestGroup?.text()).toContain("appmanifest_20.acf");
    expect(manifestGroup?.text()).toContain(t("errors.codes.manifestMissingAppstate"));
    expect(manifestGroup?.text()).toContain(t("errors.codes.manifestInvalidAppid"));

    const toolGroup = tools?.find(".coverage-warning-group");
    expect(toolGroup?.exists()).toBe(true);
    expect(toolGroup?.get("summary").text()).toContain("(2)");
    expect(toolGroup?.text()).toContain("GE-A");
    expect(toolGroup?.text()).toContain("GE-B");
  });

  it("behält abweichenden reason am selben library-Pfad und dedupliziert nur passende Details", async () => {
    const scan = useScanStore();
    scan.result = scanResult({
      libraries: ["/home/u/.steam"],
      skippedLibraries: [{ path: "/mnt/games", reason: "scope-failed" }],
      warnings: [
        {
          type: "library",
          path: "/mnt/games",
          reason: "scope-failed",
          detail: "symlink-rejected",
        },
        {
          type: "library",
          path: "/mnt/games",
          reason: "scope-failed",
          detail: "symlink-rejected",
        },
        {
          type: "library",
          path: "/mnt/games",
          reason: "scope-failed",
          detail: "blocked-location",
        },
        {
          type: "library",
          path: "/mnt/games",
          reason: "scope-failed",
          detail: "raw internal permission text",
        },
        {
          type: "library",
          path: "/mnt/games",
          reason: "read-failed",
          detail: "permission-denied",
        },
      ],
    });
    const wrapper = await mountOpen();
    const libraries = wrapper.findAll(".coverage-card")[0];
    const items = libraries?.findAll("li").map((item) => item.text()) ?? [];

    expect(items).toHaveLength(3);
    const row = items[1] ?? "";
    expect(row.split(t("errors.codes.symlinkRejected"))).toHaveLength(2);
    expect(row).toContain(t("errors.codes.blockedLocation"));
    expect(row).not.toContain("raw internal permission text");
    expect(items[2]).toContain(formatLibraryReason("read-failed"));
  });

  it("zeigt ohne Cleanup-Lauf 'not checked' bei unverändertem Library-Verdict complete", async () => {
    const scan = useScanStore();
    scan.result = scanResult({
      libraries: ["/home/u/.steam"],
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      manifestCounts: { read: 2, failed: 0 },
      compatToolCounts: { read: 1, failed: 0 },
    });
    scan.status = "done";

    const wrapper = mount(ScanCoveragePanel);
    expect(wrapper.get(".coverage").classes()).toContain("coverage--complete");
    expect(wrapper.get('[data-testid="coverage-cleanup"]').text()).toBe(
      t("library.coverageCleanupUnchecked"),
    );

    const cleanup = useCleanupStore();
    cleanup.orphanScanCompleted = true;
    await wrapper.vm.$nextTick();
    expect(wrapper.get(".coverage").classes()).toContain("coverage--complete");
    expect(wrapper.get('[data-testid="coverage-cleanup"]').text()).toBe(
      t("library.coverageCleanupUnchecked"),
    );

    cleanup.trashScanCompleted = true;
    await wrapper.vm.$nextTick();
    expect(wrapper.get(".coverage").classes()).toContain("coverage--complete");
    expect(wrapper.get('[data-testid="coverage-cleanup"]').text()).toBe(
      t("library.coverageCleanupComplete"),
    );
  });

  it.each([
    ["de", "cleanup: gesperrt"],
    ["en", "cleanup: blocked"],
  ] as const)(
    "zeigt die cleanup-sperre als eigene zeile in %s, ohne das library-verdict zu ändern",
    (locale, blockedLabel) => {
      setLocale(locale);
      const scan = useScanStore();
      scan.result = scanResult({
        libraries: ["/home/u/.steam"],
        compatConfigStatus: "available",
        launchConfigStatus: "available",
        manifestCounts: { read: 2, failed: 0 },
        compatToolCounts: { read: 1, failed: 0 },
      });
      scan.status = "done";
      useCleanupStore().shortcutUnreadable = true;

      const wrapper = mount(ScanCoveragePanel);
      expect(wrapper.get(".coverage").classes()).toContain("coverage--complete");
      expect(wrapper.get(".coverage-summary").text()).toBe(
        t("library.coverageComplete", { libraries: 1, games: 0 }),
      );
      expect(wrapper.get('[data-testid="coverage-cleanup"]').text()).toBe(blockedLabel);
      expect(wrapper.find(".coverage-alert").exists()).toBe(false);
    },
  );

  it("wiederholt die cleanup-sperre nicht in den library-gruppen", () => {
    useCleanupStore().shortcutUnreadable = true;

    const wrapper = mount(ScanCoveragePanel);
    expect(wrapper.get(".coverage-summary").text()).toBe(
      t("library.coverageIncomplete", {
        groups: [
          t("library.coverageLibraries"),
          t("library.coverageConfiguration"),
          t("library.coverageManifests"),
        ].join(", "),
      }),
    );
  });

  it("meldet ein unbrauchbares system-compat-verzeichnis als unvollständig", async () => {
    const scan = useScanStore();
    const directory = "/usr/local/share/steam/compatibilitytools.d";
    scan.result = scanResult({
      libraries: ["/home/u/.steam"],
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      manifestCounts: { read: 1, failed: 0 },
      compatToolCounts: { read: 1, failed: 1 },
      warnings: [
        {
          type: "compat-tool",
          directory,
          reason: "directory-unreadable",
          detail: "symlink-rejected",
        },
      ],
    });
    scan.status = "done";

    const wrapper = await mountOpen();
    expect(wrapper.get(".coverage").classes()).toContain("coverage--incomplete");
    const tools = wrapper.findAll(".coverage-card")[3];
    expect(tools?.classes()).toContain("coverage-card--attention");
    const line = tools?.findAll("li")[0]?.text() ?? "";
    expect(line).toContain(directory);
    expect(line).toContain(t("library.coverageReasonDirectoryUnreadable"));
    expect(line).toContain(t("errors.codes.symlinkRejected"));
  });

  it("zeigt den ProtonDB-Abbruchhinweis auch bei eingeklappten Details sichtbar an (C6)", () => {
    const scan = useScanStore();
    scan.protonDbBreakerTripped = true;

    const wrapper = mount(ScanCoveragePanel);
    const notice = wrapper.get('[data-testid="protondb-breaker-notice"]');
    expect(notice.isVisible()).toBe(true);
    expect(notice.element.closest(".coverage-details")).toBeNull();
    expect(notice.text()).toBeTruthy();
  });
});
