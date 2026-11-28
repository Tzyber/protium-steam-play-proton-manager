import { describe, expect, it } from "vitest";
import { readCompatTools } from "../../../src/core/scan/tools.js";
import type { Game } from "../../../src/core/types.js";
import { buildFakeSteam, fakeSystem, nodeFs } from "../../support/fakeSteam";

describe("readCompatTools", () => {
  it("liefert default, installierte built-in-protons und usedBy nur für installierte spiele", async () => {
    const { root, systemCompat } = await buildFakeSteam();
    const games: Game[] = [
      {
        appId: 620,
        name: "Portal 2",
        library: root,
        sizeBytes: 0,
        compatTool: "GE-Proton9-27",
        compatToolSource: "explicit",
        protonDb: null,
        localHeader: null,
        headerImage: null,
      },
      {
        appId: 730,
        name: "Counter-Strike 2",
        library: root,
        sizeBytes: 0,
        compatTool: "proton-cachyos-slr",
        compatToolSource: "explicit",
        protonDb: null,
        localHeader: null,
        headerImage: null,
      },
    ];

    const result = await readCompatTools(
      nodeFs(),
      fakeSystem(),
      root,
      new Map([
        [0, "proton-cachyos-slr"],
        [620, "GE-Proton9-27"],
        [730, "proton-cachyos-slr"],
        [999999, "proton-cachyos-slr"],
      ]),
      new Set([1493710]),
      games,
      [systemCompat],
    );

    expect(result.defaultCompatTool).toBe("proton-cachyos-slr");
    expect(result.compatToolCounts).toEqual({ read: 3, failed: 0 });
    expect(result.builtinProtonsInstalled).toEqual([
      {
        internalName: "proton_experimental",
        displayName: "Proton Experimental",
        appId: 1493710,
        usedBy: [],
      },
    ]);
    expect(result.runtimesInstalled).toEqual([]);

    expect(result.compatToolsInstalled).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ name: "GE-Proton9-27", usedBy: [620] }),
        expect.objectContaining({ internalName: "proton-cachyos-slr", usedBy: [730] }),
      ]),
    );
  });

  it("behält ein tool mit fehlgeschlagener größenmessung im inventar", async () => {
    const { root, systemCompat } = await buildFakeSteam();
    const system = {
      ...fakeSystem(),
      dirSize: async () => {
        throw new Error("disk error");
      },
    };

    const result = await readCompatTools(
      nodeFs(),
      system,
      root,
      new Map(),
      new Set(),
      [],
      [systemCompat],
    );

    // fixture hat 3 tools; alle bleiben im inventar, alle mit unbekannter größe.
    expect(result.compatToolCounts).toEqual({ read: 3, failed: 3 });
    expect(result.compatToolsInstalled).toHaveLength(3);
    expect(result.compatToolsInstalled.every((tool) => tool.sizeBytes === undefined)).toBe(true);
    expect(result.warnings.some((warning) => warning.reason === "size-unreadable")).toBe(true);
  });

  it("misst Valve-Protons und Runtimes per batchDirSizes über paths.gameInstallPath und zählt nur explizite Zuordnungen inkl. Aliase", async () => {
    const { root, lib2, systemCompat } = await buildFakeSteam();
    const batchCalls: string[][] = [];
    const protonPath = `${root}/steamapps/common/Proton - Experimental`;
    const sniperPath = `${lib2}/steamapps/common/SteamLinuxRuntime_sniper`;
    const eacPath = `${lib2}/steamapps/common/Proton EasyAntiCheat Runtime`;
    const system = {
      ...fakeSystem(),
      batchDirSizes: async (targetPaths: string[]) => {
        batchCalls.push(targetPaths);
        return {
          [protonPath]: { status: "measured" as const, sizeBytes: 512_000 },
          [sniperPath]: { status: "measured" as const, sizeBytes: 256_000 },
          [eacPath]: { status: "measured" as const, sizeBytes: 64_000 },
        };
      },
    };
    const games: Game[] = [
      {
        appId: 730,
        name: "CS2",
        library: root,
        sizeBytes: 0,
        compatTool: "sniper",
        compatToolSource: "explicit",
        protonDb: null,
        localHeader: null,
        headerImage: null,
      },
      {
        appId: 620,
        name: "Portal 2",
        library: root,
        sizeBytes: 0,
        compatTool: "steamlinuxruntime_sniper",
        compatToolSource: "explicit",
        protonDb: null,
        localHeader: null,
        headerImage: null,
      },
      {
        appId: 570,
        name: "Dota 2",
        library: root,
        sizeBytes: 0,
        compatTool: "proton_experimental",
        compatToolSource: "explicit",
        protonDb: null,
        localHeader: null,
        headerImage: null,
      },
      {
        // globaler Standard darf NICHT als explizite Zuordnung zählen
        appId: 440,
        name: "TF2",
        library: root,
        sizeBytes: 0,
        compatTool: "proton_experimental",
        compatToolSource: "default",
        protonDb: null,
        localHeader: null,
        headerImage: null,
      },
    ];

    const result = await readCompatTools(
      nodeFs(),
      system,
      root,
      new Map([
        [0, "proton_experimental"],
        [570, "proton_experimental"],
        [620, "steamlinuxruntime_sniper"],
        [730, "sniper"],
      ]),
      new Set([1493710, 1628350, 1826330]),
      games,
      [systemCompat],
      new Map([
        [1493710, { library: root, installdir: "Proton - Experimental" }],
        [1628350, { library: lib2, installdir: "SteamLinuxRuntime_sniper" }],
        [1826330, { library: lib2, installdir: "Proton EasyAntiCheat Runtime" }],
      ]),
    );

    expect(batchCalls).toHaveLength(1);
    expect(batchCalls[0]).toEqual([protonPath, eacPath, sniperPath]);
    expect(result.builtinProtonsInstalled).toEqual([
      {
        internalName: "proton_experimental",
        displayName: "Proton Experimental",
        appId: 1493710,
        installdir: "Proton - Experimental",
        sizeBytes: 512_000,
        usedBy: [570],
      },
    ]);
    expect(result.runtimesInstalled).toEqual([
      {
        appId: 1826330,
        displayName: "Proton EasyAntiCheat Runtime",
        installdir: "Proton EasyAntiCheat Runtime",
        sizeBytes: 64_000,
        usedBy: [],
      },
      {
        appId: 1628350,
        displayName: "Steam Linux Runtime 3.0 (sniper)",
        internalName: "steamlinuxruntime_sniper",
        installdir: "SteamLinuxRuntime_sniper",
        sizeBytes: 256_000,
        usedBy: [620, 730],
      },
    ]);
  });

  it("lässt sizeBytes bei missing, failed, fehlendem Key, Exception und unsicherem installdir strikt undefined (nie 0)", async () => {
    const { root, systemCompat } = await buildFakeSteam();
    const missingPath = `${root}/steamapps/common/Proton - Experimental`;
    const failedPath = `${root}/steamapps/common/Proton 10.0`;
    const absentKeyPath = `${root}/steamapps/common/SteamLinuxRuntime_sniper`;
    const batchCalls: string[][] = [];
    const system = {
      ...fakeSystem(),
      batchDirSizes: async (targetPaths: string[]) => {
        batchCalls.push(targetPaths);
        return {
          [missingPath]: { status: "missing" as const },
          [failedPath]: { status: "failed" as const, detail: "permission denied" },
        };
      },
    };

    const result = await readCompatTools(
      nodeFs(),
      system,
      root,
      new Map(),
      new Set([1493710, 3658110, 2805730, 1628350]),
      [],
      [systemCompat],
      new Map([
        [1493710, { library: root, installdir: "Proton - Experimental" }],
        [3658110, { library: root, installdir: "Proton 10.0" }],
        [2805730, { library: root, installdir: "../evil" }],
        [1628350, { library: root, installdir: "SteamLinuxRuntime_sniper" }],
      ]),
    );

    expect(batchCalls).toEqual([[failedPath, missingPath, absentKeyPath]]);
    expect(result.builtinProtonsInstalled.every((p) => p.sizeBytes === undefined)).toBe(true);
    expect(
      result.builtinProtonsInstalled.find((p) => p.appId === 2805730)?.installdir,
    ).toBeUndefined();
    expect(result.runtimesInstalled[0]?.sizeBytes).toBeUndefined();

    const throwingSystem = {
      ...fakeSystem(),
      batchDirSizes: async () => {
        throw new Error("boom");
      },
    };
    const afterThrow = await readCompatTools(
      nodeFs(),
      throwingSystem,
      root,
      new Map(),
      new Set([1493710]),
      [],
      [systemCompat],
      new Map([[1493710, { library: root, installdir: "Proton - Experimental" }]]),
    );
    expect(afterThrow.builtinProtonsInstalled[0]?.sizeBytes).toBeUndefined();
  });
});
