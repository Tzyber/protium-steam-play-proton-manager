import { describe, expect, it } from "vitest";
import { BLOCKLIST } from "../../src/core/blocklist.js";
import { projectSupportFacts } from "../../src/core/support.js";
import type { Game, ScanResult } from "../../src/core/types.js";
import { customTool, portal2, scanResult } from "../support/factories.js";

function result(overrides: Partial<ScanResult> = {}): ScanResult {
  return scanResult({
    steamRoot: "/steam",
    libraries: ["/steam/library", "/steam/other-library"],
    steamUserId: "76561198012345678",
    manifestCounts: { read: 1, failed: 0 },
    compatToolCounts: { read: 1, failed: 0 },
    ...overrides,
  });
}

describe("projectSupportFacts", () => {
  it("projiziert erlaubte Fakten für ein explizit zugeordnetes Custom-Tool", () => {
    const currentGame = portal2({
      launchOptions: "STEAM_COMPAT_DATA_PATH=/home/private/prefix %command%",
    });
    const scan = result({
      games: [currentGame],
      compatToolsInstalled: [customTool("directory-name", { internalName: "proton_experimental" })],
    });

    expect(
      projectSupportFacts({
        game: currentGame,
        result: scan,
        footprint: { summary: { status: "complete", sizeBytes: 4096 } },
        cleanup: {
          scanning: false,
          trashScanning: false,
          prefixUnavailable: false,
          shaderUnavailable: false,
          trashUnavailable: false,
          incompleteDeletionsCount: 0,
          incompleteDeletionsUnreadable: false,
        },
      }),
    ).toEqual({
      appId: 620,
      library: "<steam-library-1>",
      scanCoverage: "complete",
      scanCoverageCounts: null,
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      compatToolSource: "explicit",
      compatToolAlias: "Proton Experimental",
      compatToolAvailability: "available",
      protonDbTier: "gold",
      footprint: { status: "complete", sizeBytes: 4096 },
      prefixPresence: "unknown",
      shaderCachePresence: "unknown",
      externalCompatdata: "detected",
      cleanup: {
        scanInProgress: false,
        coverageState: "unchecked",
        prefixUnavailable: false,
        shaderUnavailable: false,
        trashUnavailable: false,
        incompleteDeletionsCount: 0,
        incompleteDeletionsUnreadable: false,
      },
    });
  });

  it("belegt die Abdeckungszahlen nur bei gestörtem Scan", () => {
    const currentGame = portal2();
    const scan = result({
      games: [currentGame],
      skippedLibraries: [{ path: "/steam/other-library", reason: "path-missing" }],
      manifestCounts: { read: 4, failed: 2 },
      compatToolCounts: { read: 3, failed: 1 },
    });

    expect(projectSupportFacts({ game: currentGame, result: scan }).scanCoverageCounts).toEqual({
      librariesRead: 1,
      librariesTotal: 2,
      manifestsFailed: 2,
      toolsFailed: 1,
    });
  });

  it("projiziert Existenz von Wine-Prefix und Shadercache aus dem Footprint", () => {
    const currentGame = portal2();
    const scan = result({ games: [currentGame] });
    const present = projectSupportFacts({
      game: currentGame,
      result: scan,
      footprint: {
        summary: { status: "complete", sizeBytes: 4096 },
        compatdata: { status: "measured", sizeBytes: 2048 },
        shadercache: { status: "missing" },
        compatdataNotChecked: false,
      },
    });
    expect(present.prefixPresence).toBe("present");
    expect(present.shaderCachePresence).toBe("missing");

    const unchecked = projectSupportFacts({
      game: currentGame,
      result: scan,
      footprint: {
        summary: { status: "partial", sizeBytes: 1024 },
        compatdata: { status: "missing" },
        shadercache: { status: "failed" },
        compatdataNotChecked: true,
      },
    });
    expect(unchecked.prefixPresence).toBe("unknown");
    expect(unchecked.shaderCachePresence).toBe("unknown");
  });

  it.each(["manifestCounts", "compatToolCounts"] as const)(
    "verwirft bei ungültigem %s alle Abdeckungszahlen",
    (field) => {
      const currentGame = portal2();
      const overrides: Partial<ScanResult> =
        field === "manifestCounts"
          ? { manifestCounts: { read: 1, failed: -1 } }
          : { compatToolCounts: { read: 1, failed: -1 } };
      const scan = result({ games: [currentGame], compatConfigStatus: "missing", ...overrides });

      expect(
        projectSupportFacts({ game: currentGame, result: scan }).scanCoverageCounts,
      ).toBeNull();
    },
  );

  it.each([
    ["detected", "available", "STEAM_COMPAT_DATA_PATH=/home/private/prefix %command%"],
    ["not-detected", "available", undefined],
    ["unknown", "ambiguous", "STEAM_COMPAT_DATA_PATH=/home/private/prefix %command%"],
  ] as const)(
    "trennt den externen Compatdata-Hinweis als %s bei %s",
    (expected, launchConfigStatus, launchOptions) => {
      const currentGame = portal2(launchOptions === undefined ? {} : { launchOptions });

      expect(
        projectSupportFacts({ game: currentGame, result: result({ launchConfigStatus }) })
          .externalCompatdata,
      ).toBe(expected);
    },
  );

  it("verwendet beim globalen Standard das Default-Tool und dessen Inventar", () => {
    const currentGame = portal2({ compatTool: "default", compatToolSource: "default" });
    const scan = result({
      games: [currentGame],
      defaultCompatTool: "proton_experimental",
      compatToolsInstalled: [customTool("directory-name", { internalName: "proton_experimental" })],
    });

    expect(projectSupportFacts({ game: currentGame, result: scan })).toMatchObject({
      compatToolSource: "default",
      compatToolAlias: "Proton Experimental",
      compatToolAvailability: "available",
    });
  });

  it("gibt bei fehlender oder unlesbarer Config weder alten Alias noch Toolstatus aus", () => {
    const currentGame = portal2({ compatTool: "old-private-tool", compatToolSource: "explicit" });
    const scan = result({
      games: [currentGame],
      compatConfigStatus: "unreadable",
      compatToolsInstalled: [customTool("old-private-tool")],
    });

    expect(projectSupportFacts({ game: currentGame, result: scan })).toMatchObject({
      compatConfigStatus: "unreadable",
      compatToolSource: "unavailable",
      compatToolAlias: null,
      compatToolAvailability: "unknown",
    });
  });

  it.each([
    ["explizit nicht erkannt", "explicit", "missing-tool", "not-recognized", false],
    ["explizit bei unlesbarem Tool-Scan unbekannt", "explicit", "missing-tool", "unknown", true],
    ["globaler Standard ohne Inventarbeleg unbekannt", "default", "missing-tool", "unknown", false],
  ] as const)("trennt Toolstatus: %s", (_label, source, toolName, expected, unreadable) => {
    const currentGame = portal2({
      compatTool: source === "default" ? "default" : toolName,
      compatToolSource: source,
    });
    const scan = result({
      games: [currentGame],
      defaultCompatTool: source === "default" ? toolName : null,
      warnings: unreadable
        ? [{ type: "compat-tool", directory: "/steam/tools", reason: "directory-unreadable" }]
        : [],
    });

    expect(projectSupportFacts({ game: currentGame, result: scan }).compatToolAvailability).toBe(
      expected,
    );
  });

  it("erkennt ein Builtin nur über dessen internalName", () => {
    const currentGame = portal2({ compatTool: "proton_experimental" });
    const scan = result({
      games: [currentGame],
      builtinProtonsInstalled: [
        { internalName: "proton_experimental", displayName: "Proton Experimental" },
      ],
    });

    expect(projectSupportFacts({ game: currentGame, result: scan }).compatToolAvailability).toBe(
      "available",
    );
  });

  it("begrenzt Library auf exakten ersten Match und lässt fehlende Pfade unbekannt", () => {
    const currentGame = portal2({ library: "/not-in-scan" });
    const scan = result({ games: [currentGame] });
    expect(projectSupportFacts({ game: currentGame, result: scan }).library).toBeNull();

    const duplicateScan = result({ libraries: ["/steam/library", "/steam/library"] });
    expect(projectSupportFacts({ game: portal2(), result: duplicateScan }).library).toBe(
      "<steam-library-1>",
    );
  });

  it("validiert AppID, Tier und Footprint statt ungültige Zahlen zu exportieren", () => {
    const currentGame = portal2({
      appId: Number.MAX_SAFE_INTEGER,
    });
    currentGame.protonDb = {
      tier: "not-a-tier",
      confidence: "fixture",
    } as unknown as NonNullable<Game["protonDb"]>;
    const scan = result({ games: [currentGame] });
    const facts = projectSupportFacts({
      game: currentGame,
      result: scan,
      footprint: { summary: { status: "complete", sizeBytes: Number.MAX_SAFE_INTEGER + 1 } },
    });

    expect(facts.appId).toBeNull();
    expect(facts.protonDbTier).toBe("unknown");
    expect(facts.footprint).toEqual({ status: "not-measured" });
  });

  it.each([
    ["fehlend", undefined],
    ["nicht gemessen", { status: "not-measured" }],
    ["fehlerhafte Größe", { status: "partial", sizeBytes: -1 }],
  ] as const)("behandelt Footprint %s als nicht gemessen", (_label, summary) => {
    const currentGame = portal2();
    const facts = projectSupportFacts({
      game: currentGame,
      result: result({ games: [currentGame] }),
      footprint: summary === undefined ? undefined : { summary },
    });
    expect(facts.footprint).toEqual({ status: "not-measured" });
  });

  it("verwendet Game.sizeBytes nie als Mess-Fallback", () => {
    const currentGame = portal2({ sizeBytes: 987654 });
    const facts = projectSupportFacts({
      game: currentGame,
      result: result({ games: [currentGame] }),
    });
    expect(facts.footprint).toEqual({ status: "not-measured" });
  });

  it("bewahrt positive Cleanup-Beobachtungen, markiert laufende Prüfung und validiert Claims", () => {
    const currentGame = portal2();
    const facts = projectSupportFacts({
      game: currentGame,
      result: result({ games: [currentGame] }),
      cleanup: {
        scanning: true,
        trashScanning: false,
        prefixUnavailable: true,
        shaderUnavailable: false,
        trashUnavailable: true,
        incompleteDeletionsCount: 3,
        incompleteDeletionsUnreadable: true,
      },
    });

    expect(facts.cleanup).toEqual({
      scanInProgress: true,
      coverageState: "unchecked",
      prefixUnavailable: true,
      shaderUnavailable: false,
      trashUnavailable: true,
      incompleteDeletionsCount: 3,
      incompleteDeletionsUnreadable: true,
    });
  });

  it("bildet coverageState vollständig und fail-closed ab", () => {
    const currentGame = portal2();
    const scan = result({ games: [currentGame] });

    expect(projectSupportFacts({ game: currentGame, result: scan })).toMatchObject({
      scanCoverage: "complete",
      cleanup: { coverageState: "unchecked" },
    });
    expect(
      projectSupportFacts({
        game: currentGame,
        result: scan,
        cleanup: { coverageState: "unchecked" },
      }),
    ).toMatchObject({ scanCoverage: "complete", cleanup: { coverageState: "unchecked" } });
    expect(
      projectSupportFacts({
        game: currentGame,
        result: scan,
        cleanup: { coverageState: "complete" },
      }),
    ).toMatchObject({ scanCoverage: "complete", cleanup: { coverageState: "complete" } });
    expect(
      projectSupportFacts({
        game: currentGame,
        result: scan,
        cleanup: { coverageState: "blocked" },
      }),
    ).toMatchObject({ scanCoverage: "complete", cleanup: { coverageState: "blocked" } });
    expect(
      projectSupportFacts({
        game: currentGame,
        result: scan,
        cleanup: { coverageState: "invalid" as unknown as "unchecked" },
      }),
    ).toMatchObject({ scanCoverage: "complete", cleanup: { coverageState: "unchecked" } });
  });

  it("verwirft unvalidierte Claim-Zahlen und gibt keine Cleanup-Pfade weiter", () => {
    const currentGame = portal2();
    const facts = projectSupportFacts({
      game: currentGame,
      result: result({ games: [currentGame], steamRoot: "/home/fixture-private-user/.steam" }),
      cleanup: { incompleteDeletionsCount: Number.NaN },
    });

    expect(facts.cleanup.incompleteDeletionsCount).toBeNull();
    expect(JSON.stringify(facts)).not.toContain("fixture-private-user");
  });

  it("führt die vollständige Privacy-Projektion ohne untrusted Freitext aus", () => {
    const marker = "fixture-secret-934";
    const privatePath = "/home/fixture-private-user/.steam/userdata/76561198012345678";
    const currentGame = portal2({
      name: `Game ${marker}`,
      library: `${privatePath}/steamapps/common/Game`,
      compatTool: marker,
      protonDb: { tier: "gold", confidence: marker },
      localHeader: `https://${marker}/header.png`,
      headerImage: `https://${marker}/fallback.png`,
      launchOptions: `STEAM_COMPAT_DATA_PATH=${privatePath}/${marker} %command%`,
    });
    const scan = result({
      steamRoot: privatePath,
      libraries: [currentGame.library],
      games: [currentGame],
      compatToolsInstalled: [customTool(marker)],
      defaultCompatTool: marker,
      skippedLibraries: [{ path: `${privatePath}/missing`, reason: "read-failed" }],
      cleanupUnsafeLibraries: [`${privatePath}/unsafe`],
      warnings: [
        {
          type: "manifest",
          library: marker,
          manifestName: marker,
          appId: 620,
          reason: "invalid-content",
          detail: marker,
        },
        {
          type: "compat-tool",
          directory: privatePath,
          toolName: marker,
          reason: "vdf-invalid",
          detail: marker,
        },
      ],
    });
    const facts = projectSupportFacts({
      game: currentGame,
      result: scan,
      footprint: { summary: { status: "partial", sizeBytes: 1024 } },
      cleanup: {
        prefixUnavailable: true,
        incompleteDeletionsCount: 2,
        incompleteDeletionsUnreadable: true,
      },
    });

    expect(JSON.stringify(facts)).not.toContain(marker);
    expect(JSON.stringify(facts)).not.toContain(privatePath);
    expect(facts.appId).toBe(620);
    expect(facts.library).toBe("<steam-library-1>");
    expect(facts.compatToolAlias).toBe("<compat-tool-1>");
  });
});

describe.each(["explicit", "default"] as const)("Toolnamen-Freigabe bei %s", (source) => {
  function project(name: string, overrides: Partial<ScanResult> = {}) {
    const currentGame = portal2({
      compatToolSource: source,
      compatTool: source === "explicit" ? name : "proton_hotfix",
    });
    return projectSupportFacts({
      game: currentGame,
      result: result({
        games: [currentGame],
        defaultCompatTool: source === "default" ? name : "GE-Proton9-27",
        ...overrides,
      }),
    });
  }

  it.each([
    "my-custom-proton",
    "GE-Proton",
    "GE-Proton10",
    "GE-Proton10-12-foo",
    "../etc/passwd",
    "/home/fixture-private-user/GE-Proton10-12",
    "GE-Proton10-12-fixture-private-user",
    "private-GE-Proton10-12",
    " GE-Proton10-12",
    "GE-Proton10-12 ",
    "GE-Proton10-12\t",
    "GE-Proton10-12\n",
    "GE-Proton10-12\r",
    "GE-Proton10-12\r\n",
    "GE-Proton10-12\u2028",
    "GE-Proton10-12\u2029",
    "GE-Proton10-12\0",
    "GE-Proton１０-12",
    "ge-Proton10-12",
    "GE-Proton10-12-X86_64",
    " proton_experimental",
    "proton_experimental\n",
    "Proton_Experimental",
  ])("aliasiert den nicht freigegebenen Namen %j", (name) => {
    expect(project(name).compatToolAlias).toBe("<compat-tool-1>");
  });

  it("verwendet weder Anzeigenamen noch Verzeichnisnamen als Ersatzquelle", () => {
    expect(
      project("private-tool", {
        compatToolsInstalled: [
          {
            ...customTool("GE-Proton10-12", { internalName: "private-tool" }),
            displayName: "Proton Experimental",
          },
        ],
      }),
    ).toMatchObject({ compatToolAlias: "<compat-tool-1>", compatToolAvailability: "available" });
  });

  it.each(["missing", "unreadable", undefined] as const)(
    "unterdrückt alte freigegebene Namen bei Configstatus %s",
    (compatConfigStatus) => {
      expect(project("proton_experimental", { compatConfigStatus })).toMatchObject({
        compatToolSource: "unavailable",
        compatToolAlias: null,
        compatToolAvailability: "unknown",
      });
    },
  );

  it.each(["", "default", "unknown"])("bewahrt unbekannte Zuordnung für %j", (name) => {
    expect(project(name)).toMatchObject({
      compatToolSource: source === "default" ? "unavailable" : "explicit",
      compatToolAlias: null,
      compatToolAvailability: "unknown",
    });
  });

  it("liefert für jeden unterschiedlichen Valve-Namen das erste feste Label", () => {
    const checked = new Set<string>();
    for (const entry of BLOCKLIST) {
      if (entry.category !== "proton-builtin" || !entry.toolName || checked.has(entry.toolName)) {
        continue;
      }
      checked.add(entry.toolName);
      expect(project(entry.toolName).compatToolAlias).toBe(entry.label);
    }
    expect(checked.size).toBeGreaterThan(0);
  });

  it("leitet aus proton_11 keine ARM64-Architektur ab", () => {
    expect(project("proton_11").compatToolAlias).toBe("Proton 11.0");
  });

  it("gibt Runtime- und Redistributable-Labels nicht als Toolnamen frei", () => {
    for (const entry of BLOCKLIST) {
      if (entry.category === "proton-builtin") continue;
      expect(project(entry.label).compatToolAlias).toBe("<compat-tool-1>");
    }
  });

  it.each([
    "GE-Proton10-12",
    "GE-Proton9-27",
    "GE-Proton10-12-x86_64",
    "GE-Proton11-3-aarch64",
    "GE-Proton76561198012345678-1",
  ])("gibt die Namensform %s ohne Release- oder Herkunftsbeleg frei", (name) => {
    expect(project(name).compatToolAlias).toBe(name);
  });

  it.each([
    ["proton_experimental", "Proton Experimental"],
    ["GE-Proton10-12", "GE-Proton10-12"],
    ["private-tool", "<compat-tool-1>"],
  ])("trennt Namensfreigabe und Inventarstatus für %s", (name, expected) => {
    const installed = {
      compatToolsInstalled: [
        {
          ...customTool("private-directory", { internalName: name }),
          displayName: "fixture-private-display",
        },
      ],
    };
    expect(project(name, installed)).toMatchObject({
      compatToolSource: source,
      compatToolAlias: expected,
      compatToolAvailability: "available",
    });
    expect(project(name)).toMatchObject({
      compatToolAlias: expected,
      compatToolAvailability: source === "explicit" ? "not-recognized" : "unknown",
    });
    expect(
      project(name, {
        warnings: [
          { type: "compat-tool", directory: "/steam/tools", reason: "directory-unreadable" },
        ],
      }),
    ).toMatchObject({ compatToolAlias: expected, compatToolAvailability: "unknown" });
  });
});

it("exportiert bei nicht verfügbarer Quelle keine bekannte alte Zuordnung", () => {
  expect(
    projectSupportFacts({
      game: portal2({ compatToolSource: "unavailable" }),
      result: result({ defaultCompatTool: "GE-Proton10-12" }),
    }),
  ).toMatchObject({
    compatToolSource: "unavailable",
    compatToolAlias: null,
    compatToolAvailability: "unknown",
  });
});

it.each(["explicit", "default"] as const)("bewahrt fehlende Namen bei %s als null", (source) => {
  const currentGame = portal2({ compatToolSource: source });
  Reflect.deleteProperty(currentGame, "compatTool");
  expect(
    projectSupportFacts({ game: currentGame, result: result({ defaultCompatTool: null }) }),
  ).toMatchObject({ compatToolAlias: null, compatToolAvailability: "unknown" });
});
