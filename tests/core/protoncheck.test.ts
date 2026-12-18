import { describe, expect, it } from "vitest";
import { deriveProtonCheck } from "../../src/core/protoncheck.js";
import type { CompatTool, Game, ScanResult } from "../../src/core/types.js";
import {
  customTool as makeCustomTool,
  game as makeGame,
  scanResult as makeScanResult,
} from "../support/factories.js";

const game = (
  appId: number,
  protonDb: Game["protonDb"],
  compatTool: string,
  compatToolSource: Game["compatToolSource"] = "unavailable",
): Game =>
  makeGame({
    appId,
    name: `game-${appId}`,
    library: "/steam",
    sizeBytes: 0,
    compatTool,
    compatToolSource,
    protonDb,
  });

const customTool = (name: string, internalName = name): CompatTool =>
  makeCustomTool(name, { internalName, sizeBytes: 0 });

const result = (
  games: Game[],
  compatToolsInstalled: CompatTool[] = [],
  builtinProtonsInstalled: ScanResult["builtinProtonsInstalled"] = [],
  warnings: ScanResult["warnings"] = [],
  blockedAppIds: number[] = [],
): ScanResult =>
  makeScanResult({
    games,
    compatToolsInstalled,
    builtinProtonsInstalled,
    warnings,
    blockedAppIds,
  });

describe("deriveProtonCheck", () => {
  it("liefert nur bronze, borked und explizit unbekannte tools", () => {
    const checks = deriveProtonCheck(
      result([
        game(1, { tier: "bronze", confidence: "strong" }, "default"),
        game(2, { tier: "borked", confidence: "strong" }, "unknown"),
        game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit"),
        game(4, { tier: "gold", confidence: "strong" }, "default", "default"),
        game(5, { tier: "unknown", confidence: "unknown" }, "unknown"),
      ]),
    );

    expect(checks).toEqual([
      { appId: 1, reasons: ["tier-bronze"] },
      { appId: 2, reasons: ["tier-borked"] },
      { appId: 3, reasons: ["tool-not-recognized"] },
    ]);
  });

  it("erkennt custom-tools nur über internalName, nicht über den verzeichnisnamen (C3)", () => {
    const checks = deriveProtonCheck(
      result(
        [
          game(1, null, "internal-tool", "explicit"),
          game(2, null, "directory-tool", "explicit"),
          game(3, null, "other-tool", "explicit"),
        ],
        [customTool("directory-tool", "internal-tool")],
      ),
    );

    expect(checks).toEqual([
      { appId: 2, reasons: ["tool-not-recognized"] },
      { appId: 3, reasons: ["tool-not-recognized"] },
    ]);
  });

  it("meldet unbrauchbares tool (steamUsable: false) als tool-not-recognized und unterdrückt nicht bei vdf-missing", () => {
    const unusable = { ...customTool("no-vdf", "no-vdf"), steamUsable: false };
    const checks = deriveProtonCheck(
      result(
        [game(1, null, "no-vdf", "explicit")],
        [unusable],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            toolName: "no-vdf",
            reason: "vdf-missing",
          },
        ],
      ),
    );

    expect(checks).toEqual([{ appId: 1, reasons: ["tool-not-recognized"] }]);
  });

  it("erkennt built-in protons nur über internalName", () => {
    const checks = deriveProtonCheck(
      result(
        [
          game(1, null, "proton_experimental", "explicit"),
          game(2, null, "Proton Experimental", "explicit"),
        ],
        [],
        [{ internalName: "proton_experimental", displayName: "Proton Experimental" }],
      ),
    );

    expect(checks).toEqual([{ appId: 2, reasons: ["tool-not-recognized"] }]);
  });

  it("fügt mehrere gründe deterministisch zusammen", () => {
    const checks = deriveProtonCheck(
      result([game(1, { tier: "borked", confidence: "strong" }, "gone", "explicit")]),
    );

    expect(checks).toEqual([{ appId: 1, reasons: ["tier-borked", "tool-not-recognized"] }]);
  });

  it("unterdrückt tool-not-recognized bei unlesbarem tool-verzeichnis", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            reason: "directory-unreadable",
          },
        ],
      ),
    );

    expect(checks).toEqual([]);
  });

  it("unterdrückt tool-not-recognized bei vdf-fehler eines eintrags", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            toolName: "other-tool",
            reason: "vdf-invalid",
          },
        ],
      ),
    );

    expect(checks).toEqual([]);
  });

  it("unterdrückt tool-not-recognized bei unlesbarer tool-vdf", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            toolName: "other-tool",
            reason: "vdf-unreadable",
          },
        ],
      ),
    );

    expect(checks).toEqual([]);
  });

  it("unterdrückt tool-not-recognized bei nicht lesbarer pfadidentität", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            reason: "path-identity",
          },
        ],
      ),
    );

    expect(checks).toEqual([]);
  });

  it("unterdrückt tool-not-recognized, wenn das gemappte tool als symlink vorliegt", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            toolName: "missing-tool",
            reason: "symlink",
          },
        ],
      ),
    );

    expect(checks).toEqual([]);
  });

  it("erlaubt tool-not-recognized trotz size-unreadable-warning eines anderen tools", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            toolName: "other-tool",
            reason: "size-unreadable",
          },
        ],
      ),
    );

    expect(checks).toEqual([{ appId: 3, reasons: ["tool-not-recognized"] }]);
  });

  it("unterdrückt tool-not-recognized bei symlink-warning mit fremdem verzeichnisnamen", () => {
    const checks = deriveProtonCheck(
      result(
        [game(3, { tier: "unknown", confidence: "unknown" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            toolName: "unrelated-link",
            reason: "symlink",
          },
        ],
      ),
    );

    expect(checks).toEqual([]);
  });

  it("erkennt ein tool trotz unbekannter größe weiterhin", () => {
    const checks = deriveProtonCheck(
      result(
        [game(1, null, "internal-tool", "explicit")],
        [{ ...customTool("directory-tool", "internal-tool"), sizeBytes: undefined }],
      ),
    );

    expect(checks).toEqual([]);
  });

  it.each<ScanResult["warnings"][number]>([
    { type: "library", path: "/mnt/sd", reason: "path-missing" },
    { type: "library", path: "/mnt/sd", reason: "read-failed" },
    { type: "library", path: "/mnt/sd", reason: "scope-failed" },
    { type: "library", path: "/steam", reason: "unverified" },
    ...(["unreadable", "invalid-content", "appid-mismatch", "invalid-filename"] as const).map(
      (reason) => ({
        type: "manifest" as const,
        library: "/steam",
        manifestName: "appmanifest_2805730.acf",
        reason,
      }),
    ),
  ])(
    "behauptet bei unvollständigem manifest-scan ($type/$reason) keine abwesenheit von builtin oder runtime",
    (warning) => {
      const checks = deriveProtonCheck(
        result(
          [
            game(1, null, "proton_9", "explicit"),
            game(2, null, "steamlinuxruntime_sniper", "explicit"),
            game(3, null, "sniper", "explicit"),
            game(4, null, "GE-Proton9-27", "explicit"),
          ],
          [],
          [],
          [warning],
        ),
      );

      expect(checks).toEqual([{ appId: 4, reasons: ["tool-not-recognized"] }]);
    },
  );

  it("wertet einen namens-heuristik-treffer nicht als unvollständigen manifest-scan", () => {
    const checks = deriveProtonCheck(
      result(
        [game(1, null, "proton_9", "explicit")],
        [],
        [],
        [
          {
            type: "manifest",
            library: "/steam",
            manifestName: "appmanifest_4242.acf",
            appId: 4242,
            reason: "name-heuristic",
          },
        ],
      ),
    );

    expect(checks).toEqual([{ appId: 1, reasons: ["tool-not-recognized"] }]);
  });

  it("lässt bronze/borked auch bei unvollständigem tool-scan bestehen", () => {
    const checks = deriveProtonCheck(
      result(
        [game(1, { tier: "bronze", confidence: "strong" }, "missing-tool", "explicit")],
        [],
        [],
        [
          {
            type: "compat-tool",
            directory: "/steam/compatibilitytools.d",
            reason: "directory-unreadable",
          },
        ],
      ),
    );

    expect(checks).toEqual([{ appId: 1, reasons: ["tier-bronze"] }]);
  });

  it.each([
    ["steamlinuxruntime", 1070560],
    ["steamlinuxruntime_soldier", 1391110],
    ["steamlinuxruntime_sniper", 1628350],
    ["steamlinuxruntime_4", 4183110],
    ["legacysteamruntime", 4690330],
  ])("erkennt %s, wenn manifest %i vorliegt", (tool, appId) => {
    const checks = deriveProtonCheck(
      result([game(1, null, tool, "explicit")], [], [], [], [appId]),
    );

    expect(checks).toEqual([]);
  });

  it.each([
    ["native", 1070560],
    ["scout", 1070560],
    ["SteamLinuxRuntime_scout", 1070560],
    ["soldier", 1391110],
    ["sniper", 1628350],
    ["steamrt4", 4183110],
    ["steamrt4-any", 4183110],
    ["scout_legacy", 4690330],
    ["legacy_steam_runtime", 4690330],
  ])("erkennt den alias %s, wenn manifest %i vorliegt", (alias, appId) => {
    const checks = deriveProtonCheck(
      result([game(1, null, alias, "explicit")], [], [], [], [appId]),
    );

    expect(checks).toEqual([]);
  });

  it("meldet einen alias ohne sein manifest als tool-not-recognized", () => {
    const checks = deriveProtonCheck(
      result(
        [game(1, null, "sniper", "explicit"), game(2, null, "native", "explicit")],
        [],
        [],
        [],
        [1391110],
      ),
    );

    expect(checks).toEqual([
      { appId: 1, reasons: ["tool-not-recognized"] },
      { appId: 2, reasons: ["tool-not-recognized"] },
    ]);
  });

  it("erkennt steamlinuxruntime nicht, wenn nur soldier 1391110 vorliegt", () => {
    const checks = deriveProtonCheck(
      result([game(1, null, "steamlinuxruntime", "explicit")], [], [], [], [1391110]),
    );

    expect(checks).toEqual([{ appId: 1, reasons: ["tool-not-recognized"] }]);
  });

  it("meldet runtime-mappings ohne manifest als tool-not-recognized", () => {
    const checks = deriveProtonCheck(
      result([
        game(1, null, "steamlinuxruntime_sniper", "explicit"),
        game(2, null, "steamlinuxruntime", "explicit"),
      ]),
    );

    expect(checks).toEqual([
      { appId: 1, reasons: ["tool-not-recognized"] },
      { appId: 2, reasons: ["tool-not-recognized"] },
    ]);
  });

  it("lässt ein unbekanntes tool unrecognized, auch neben installierten runtimes", () => {
    const checks = deriveProtonCheck(
      result(
        [
          game(1, null, "not-a-runtime", "explicit"),
          game(2, null, "steamlinuxruntime_custom", "explicit"),
          game(3, null, "steamrt4-fixture", "explicit"),
        ],
        [],
        [],
        [],
        [1070560, 1628350, 4183110],
      ),
    );

    expect(checks).toEqual([
      { appId: 1, reasons: ["tool-not-recognized"] },
      { appId: 2, reasons: ["tool-not-recognized"] },
      { appId: 3, reasons: ["tool-not-recognized"] },
    ]);
  });
});
