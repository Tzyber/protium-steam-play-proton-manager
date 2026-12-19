import { describe, expect, it } from "vitest";
import type { PrefixVersion } from "../../src/core/ports.js";
import { countPrefixesForTool, evaluatePrefixDrift } from "../../src/core/prefixDrift.js";
import type { BuiltinProton, CompatTool } from "../../src/core/types.js";
import { customTool, game } from "../support/factories.js";

const GE_9_27: CompatTool = customTool("GE-Proton9-27", {
  internalName: "GE-Proton9-27",
  displayName: "GE-Proton9-27",
});

const CACHY_SLR: CompatTool = customTool("proton-cachyos-slr", {
  internalName: "proton-cachyos-slr",
  displayName: "Proton CachyOS SLR",
  source: "system",
});

const PROTON_EXP: BuiltinProton = {
  internalName: "proton_experimental",
  displayName: "Proton Experimental",
  appId: 1493710,
  installdir: "Proton - Experimental",
};

const PROTON_9: BuiltinProton = {
  internalName: "proton_9",
  displayName: "Proton 9.0",
  appId: 2805730,
  installdir: "Proton 9.0",
};

function meta(overrides: Partial<PrefixVersion> = {}): PrefixVersion {
  return {
    appId: 620,
    library: "/home/u/.steam",
    state: "ok",
    ...overrides,
  };
}

describe("evaluatePrefixDrift", () => {
  it("liefert match bei exaktem GE-Proton toolDir-Treffer gegen explizite Zuordnung", () => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "GE-Proton9-27", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "GE-Proton9-27", toolDir: "GE-Proton9-27" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [PROTON_EXP],
    });

    expect(res).toEqual({
      status: "match",
      observedLabel: "GE-Proton9-27",
      observedToolId: "GE-Proton9-27",
      reason: "matched",
    });
  });

  it("liefert differs bei abweichendem GE-Proton toolDir (auch wenn altes GE entfernt wurde)", () => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "GE-Proton9-27", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "GE-Proton11-3", toolDir: "GE-Proton11-3" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [],
    });

    expect(res).toEqual({
      status: "differs",
      observedLabel: "GE-Proton11-3",
      observedToolId: "GE-Proton11-3",
      reason: "differs",
    });
  });

  it("loest Valve BuiltinProton ueber installdir fuer match und differs auf", () => {
    const matchRes = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "proton_experimental", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "11.0-100", toolDir: "Proton - Experimental" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [],
      builtinProtonsInstalled: [PROTON_EXP, PROTON_9],
    });
    expect(matchRes).toEqual({
      status: "match",
      observedLabel: "Proton Experimental",
      observedToolId: "proton_experimental",
      reason: "matched",
    });

    const differsRes = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "proton_9", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "11.0-100", toolDir: "Proton - Experimental" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [],
      builtinProtonsInstalled: [PROTON_EXP, PROTON_9],
    });
    expect(differsRes).toEqual({
      status: "differs",
      observedLabel: "Proton Experimental",
      observedToolId: "proton_experimental",
      reason: "differs",
    });
  });

  it("vergleicht bei compatToolSource default gegen defaultCompatTool", () => {
    const matchRes = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "default", compatToolSource: "default" }),
      prefixMeta: meta({ toolDir: "proton-cachyos-slr" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: "proton-cachyos-slr",
      compatToolsInstalled: [CACHY_SLR],
      builtinProtonsInstalled: [],
    });
    expect(matchRes.status).toBe("match");
    expect(matchRes.observedLabel).toBe("Proton CachyOS SLR");

    const differsRes = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "default", compatToolSource: "default" }),
      prefixMeta: meta({ toolDir: "GE-Proton9-27" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: "proton_experimental",
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [PROTON_EXP],
    });
    expect(differsRes.status).toBe("differs");
    expect(differsRes.reason).toBe("differs");
  });

  it("loest version ohne toolDir nur bei exaktem Treffer auf CompatTool.name oder internalName auf", () => {
    const byName = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "GE-Proton9-27", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "GE-Proton9-27" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [],
    });
    expect(byName.status).toBe("match");

    const customAlias = customTool("custom-dir", {
      internalName: "custom-internal",
      displayName: "Custom Display",
    });
    const byInternal = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "custom-internal", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "custom-internal" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [customAlias],
      builtinProtonsInstalled: [],
    });
    expect(byInternal).toEqual({
      status: "match",
      observedLabel: "Custom Display",
      observedToolId: "custom-internal",
      reason: "matched",
    });
  });

  it("raet numerische Migrationsstrings ohne toolDir niemals (Roadmap Abschnitt P)", () => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "proton_experimental", compatToolSource: "explicit" }),
      prefixMeta: meta({ version: "11.0-100" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [PROTON_EXP, PROTON_9],
    });

    expect(res).toEqual({
      status: "unknown",
      observedLabel: "11.0-100",
      reason: "unmappable-version",
    });
  });

  it("liefert unknown fuer unbekanntes nicht-GE toolDir ohne zu raten", () => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "proton_9", compatToolSource: "explicit" }),
      prefixMeta: meta({ toolDir: "SomeRemovedCustomProton" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [PROTON_9],
    });

    expect(res).toEqual({
      status: "unknown",
      observedLabel: "SomeRemovedCustomProton",
      reason: "unmappable-version",
    });
  });

  it("liefert bei externem STEAM_COMPAT_DATA_PATH immer unknown", () => {
    const res = evaluatePrefixDrift({
      game: game({
        appId: 620,
        compatTool: "GE-Proton9-27",
        compatToolSource: "explicit",
        launchOptions: "STEAM_COMPAT_DATA_PATH=/mnt/ext/pfx %command%",
      }),
      prefixMeta: meta({ toolDir: "Proton - Experimental" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [PROTON_EXP],
    });

    expect(res).toEqual({ status: "unknown", reason: "external-compatdata" });
  });

  it("liefert unknown wenn Startoptionen nicht eindeutig verfuegbar sind", () => {
    for (const launchConfigStatus of ["missing", "unreadable", "ambiguous"] as const) {
      const res = evaluatePrefixDrift({
        game: game({ appId: 620, compatTool: "GE-Proton9-27", compatToolSource: "explicit" }),
        prefixMeta: meta({ toolDir: "Proton - Experimental" }),
        compatConfigStatus: "available",
        launchConfigStatus,
        defaultCompatTool: null,
        compatToolsInstalled: [GE_9_27],
        builtinProtonsInstalled: [PROTON_EXP],
      });
      expect(res).toEqual({ status: "unknown", reason: "launch-config-unavailable" });
    }
  });

  it("liefert unknown wenn compatConfig nicht verfuegbar ist", () => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "unknown", compatToolSource: "unavailable" }),
      prefixMeta: meta({ toolDir: "GE-Proton9-27" }),
      compatConfigStatus: "unreadable",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [],
    });

    expect(res).toEqual({ status: "unknown", reason: "config-unavailable" });
  });

  it.each([
    { state: "missing" as const, reason: "prefix-missing" as const },
    { state: "unreadable" as const, reason: "prefix-unreadable" as const },
    { state: "unclear" as const, reason: "prefix-unclear" as const },
  ])("mappt prefixMeta.state=$state auf unknown ($reason)", ({ state, reason }) => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "GE-Proton9-27", compatToolSource: "explicit" }),
      prefixMeta: meta({ state }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [],
    });

    expect(res).toEqual({ status: "unknown", reason });
  });

  it("weist unbekannten prefixMeta.state trotz gueltiger version/toolDir als prefix-unclear ab", () => {
    const unknownState = "future-state" as unknown as PrefixVersion["state"];
    const baseMeta = meta({
      state: unknownState,
      version: "GE-Proton9-27",
      toolDir: "GE-Proton9-27",
    });

    for (const compatTool of ["GE-Proton9-27", "proton_9"]) {
      const res = evaluatePrefixDrift({
        game: game({ appId: 620, compatTool, compatToolSource: "explicit" }),
        prefixMeta: baseMeta,
        compatConfigStatus: "available",
        launchConfigStatus: "available",
        defaultCompatTool: null,
        compatToolsInstalled: [GE_9_27],
        builtinProtonsInstalled: [PROTON_9],
      });

      expect(res).toEqual({ status: "unknown", reason: "prefix-unclear" });
    }
  });

  it("liefert unknown mit beobachtetem Label wenn kein effektives Ziel-Tool existiert", () => {
    const res = evaluatePrefixDrift({
      game: game({ appId: 620, compatTool: "default", compatToolSource: "default" }),
      prefixMeta: meta({ toolDir: "GE-Proton9-27" }),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: null,
      compatToolsInstalled: [GE_9_27],
      builtinProtonsInstalled: [],
    });

    expect(res).toEqual({
      status: "unknown",
      observedLabel: "GE-Proton9-27",
      observedToolId: "GE-Proton9-27",
      reason: "effective-tool-unknown",
    });
  });

  it.each(["default", "unknown"] as const)(
    "liefert unknown wenn defaultCompatTool Sentinel %s ist",
    (defaultCompatTool) => {
      const res = evaluatePrefixDrift({
        game: game({ appId: 620, compatTool: "default", compatToolSource: "default" }),
        prefixMeta: meta({ toolDir: "GE-Proton9-27" }),
        compatConfigStatus: "available",
        launchConfigStatus: "available",
        defaultCompatTool,
        compatToolsInstalled: [GE_9_27],
        builtinProtonsInstalled: [],
      });

      expect(res).toEqual({
        status: "unknown",
        observedLabel: "GE-Proton9-27",
        observedToolId: "GE-Proton9-27",
        reason: "effective-tool-unknown",
      });
    },
  );

  it.each([
    { compatTool: "", compatToolSource: "explicit" as const, defaultCompatTool: null },
    { compatTool: "default", compatToolSource: "explicit" as const, defaultCompatTool: null },
    { compatTool: "unknown", compatToolSource: "explicit" as const, defaultCompatTool: null },
    { compatTool: "default", compatToolSource: "default" as const, defaultCompatTool: "" },
    {
      compatTool: "unknown",
      compatToolSource: "unavailable" as const,
      defaultCompatTool: "GE-Proton9-27",
    },
  ])(
    "liefert unknown fuer leere oder nicht wirksame Tool-Konfiguration ($compatToolSource / $compatTool / $defaultCompatTool)",
    ({ compatTool, compatToolSource, defaultCompatTool }) => {
      const res = evaluatePrefixDrift({
        game: game({ appId: 620, compatTool, compatToolSource }),
        prefixMeta: meta({ toolDir: "GE-Proton9-27" }),
        compatConfigStatus: "available",
        launchConfigStatus: "available",
        defaultCompatTool,
        compatToolsInstalled: [GE_9_27],
        builtinProtonsInstalled: [],
      });

      expect(res).toEqual({
        status: "unknown",
        observedLabel: "GE-Proton9-27",
        observedToolId: "GE-Proton9-27",
        reason: "effective-tool-unknown",
      });
    },
  );
});

describe("countPrefixesForTool (F4)", () => {
  it("zaehlt eindeutig passende Prefixe getrennt von unbekannten und externen", () => {
    const games = [
      game({ appId: 1 }),
      game({ appId: 2 }),
      game({ appId: 3, launchOptions: "STEAM_COMPAT_DATA_PATH=/ext %command%" }),
      game({ appId: 4 }),
      game({ appId: 5 }),
      game({ appId: 6 }),
    ];
    const prefixMeta: Record<number, PrefixVersion> = {
      1: meta({ appId: 1, toolDir: "GE-Proton9-27" }),
      2: meta({ appId: 2, version: "GE-Proton9-27" }),
      3: meta({ appId: 3, toolDir: "GE-Proton9-27" }),
      4: meta({ appId: 4, version: "11.0-100" }),
      5: meta({ appId: 5, state: "missing" }),
      6: meta({ appId: 6, state: "unreadable" }),
    };

    const result = countPrefixesForTool(games, prefixMeta, [GE_9_27], [PROTON_EXP], GE_9_27, true);

    expect(result).toEqual({
      matched: 2,
      unknownCount: 3,
      measured: true,
    });
  });

  it("behauptet kein stilles 0 wenn Metadaten nicht gemessen wurden (Q3)", () => {
    const result = countPrefixesForTool(
      [game({ appId: 1 }), game({ appId: 2 })],
      {},
      [GE_9_27],
      [],
      GE_9_27,
      false,
    );

    expect(result).toEqual({
      matched: 0,
      unknownCount: 2,
      measured: false,
    });
  });
});
