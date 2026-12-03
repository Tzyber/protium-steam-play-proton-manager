import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ScanResult } from "../../src/core/types";
import { setLocale, t } from "../../src/ui/i18n";

const cacheMap = new Map<string, string>();

// mocks: tauri-adapter system ports
vi.mock("../../src/core/adapters/tauri", async () => {
  const tauriPorts = {
    fs: {},
    http: {},
    system: {
      saveLaunchOptions: vi.fn(async () => "written" as const),
      saveCompatTool: vi.fn(async () => "written" as const),
      saveGlobalDefaultCompatTool: vi.fn(async () => "written" as const),
      saveCompatToolsBulk: vi.fn(async () => "written" as const),
      saveLaunchOptionsBulk: vi.fn(async () => "written" as const),
      logDiagnostic: vi.fn(async (_level: string, _message: string) => {}),
    },
    cache: {
      get: vi.fn(async (key: string) => cacheMap.get(key) ?? null),
      set: vi.fn(async (key: string, value: string) => {
        cacheMap.set(key, value);
      }),
    },
  };
  return { tauriPorts };
});

import { tauriPorts } from "../../src/core/adapters/tauri";
import { SteamRunningError } from "../../src/core/errors";
import { parseError } from "../../src/core/errtext";
import {
  buildScanSnapshot,
  hashLaunchOptions,
  parseScanSnapshot,
  SCAN_SNAPSHOT_CACHE_KEY,
} from "../../src/core/scanDiff";
import { formatError } from "../../src/ui/formatError";
import { useConfigStore } from "../../src/ui/stores/configStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { deferred, game, scanResult } from "../support/factories";

function fakeScanResult(): ScanResult {
  return scanResult({
    games: [
      game({
        appId: 730,
        name: "Test",
        sizeBytes: 0,
        compatTool: "OldTool",
        compatToolSource: "explicit",
        protonDb: { tier: "unknown", confidence: "unknown" },
      }),
    ],
    // bewusst != "default", regressionstest für Befund 1
    defaultCompatTool: "proton-cachyos-slr",
    steamUserId: "12345",
  });
}

describe("configStore.saveCompatTool", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("null (= standard) setzt game.compatTool auf 'default', NICHT auf defaultCompatTool", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const config = useConfigStore();

    const r = await config.saveCompatTool(730, null);

    expect(r).toBe("written");
    const game = scanStore.result?.games[0];
    expect(game?.compatTool).toBe("default"); // nicht "proton-cachyos-slr"
  });

  it("specific tool setzt game.compatTool auf den internen namen", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const config = useConfigStore();

    const r = await config.saveCompatTool(730, "GE-Proton9-27");

    expect(r).toBe("written");
    const game = scanStore.result?.games[0];
    expect(game?.compatTool).toBe("GE-Proton9-27");
  });

  it("wirft weiter, wenn kein scan vorliegt", async () => {
    setLocale("de"); // fehlertexte sind jetzt lokalisiert (i18n)
    const config = useConfigStore();
    await expect(config.saveCompatTool(1, "x")).rejects.toThrow(/kein scan/);
  });

  it("wirft lokalisiert, wenn kein steam-account vorliegt", async () => {
    setLocale("de"); // fehlertexte sind jetzt lokalisiert (i18n)
    const scanStore = useScanStore();
    scanStore.result = { ...fakeScanResult(), steamUserId: null };
    const config = useConfigStore();

    await expect(config.saveLaunchOptions(730, "x")).rejects.toThrow("kein steam-account");
  });

  it("codiert und protokolliert den absichtsfehler statt ihn zu verschlucken (N-3)", async () => {
    setLocale("de");
    const config = useConfigStore();

    const error: unknown = await config.saveCompatTool(1, "x").then(
      () => null,
      (e: unknown) => e,
    );

    // code bleibt am fehler, die anzeige bekommt den gepflegten text
    // (nicht "unbekannt") und der fall landet im protokoll.
    expect(parseError(error).code).toBe("no-scan-result");
    expect(formatError(error)).toBe(t("errors.noScanResult"));
    expect(tauriPorts.system.logDiagnostic).toHaveBeenCalled();
  });
});

describe("scanStore.applyGameConfig", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("setzt launchOptions am spiel im scanStore", () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();

    scanStore.applyGameConfig(730, { launchOptions: "PROTON_USE_WINED3D=1 %command%" });

    const game = scanStore.result?.games[0];
    expect(game?.launchOptions).toBe("PROTON_USE_WINED3D=1 %command%");
  });

  it("setzt compatTool am spiel im scanStore", () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();

    scanStore.applyGameConfig(730, { compatTool: "GE-Proton9-27" });

    const game = scanStore.result?.games[0];
    expect(game?.compatTool).toBe("GE-Proton9-27");
  });

  it("ignoriert unbekannte appId still (kein throw)", () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();

    expect(() => scanStore.applyGameConfig(999999, { launchOptions: "x" })).not.toThrow();
  });

  it("setzt beide felder in einem aufruf", () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();

    scanStore.applyGameConfig(730, { launchOptions: "-dx11", compatTool: "Proton-9" });

    const game = scanStore.result?.games[0];
    expect(game?.launchOptions).toBe("-dx11");
    expect(game?.compatTool).toBe("Proton-9");
  });
});

describe("configStore.saveLaunchOptions", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("schreibt via scanStore.applyGameConfig statt direkt auf result.games", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const config = useConfigStore();

    const r = await config.saveLaunchOptions(730, "-console");

    expect(r).toBe("written");
    const game = scanStore.result?.games[0];
    expect(game?.launchOptions).toBe("-console");
  });

  it("wendet den wert nach rescan an, wenn steamRoot und steamUserId gleich blieben", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();
    const config = useConfigStore();
    const { tauriPorts } = await import("../../src/core/adapters/tauri");

    // der write läuft noch, als ein rescan dasselbe environment neu lädt
    vi.mocked(tauriPorts.system.saveLaunchOptions).mockImplementationOnce(async () => {
      scanStore.result = scanResult({
        games: [game({ appId: 730, launchOptions: "frischer-wert" })],
        steamUserId: "12345",
      });
      scanStore.scanGeneration += 1;
      return "written";
    });

    const r = await config.saveLaunchOptions(730, "gamemoderun %command%");

    expect(r).toBe("written");
    expect(scanStore.result?.games[0]?.launchOptions).toBe("gamemoderun %command%");
    expect(runScanSpy).not.toHaveBeenCalled();
  });

  it("stößt nach snapshot-wechsel von root oder account einen rescan an", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();
    const config = useConfigStore();
    const { tauriPorts } = await import("../../src/core/adapters/tauri");

    vi.mocked(tauriPorts.system.saveLaunchOptions).mockImplementationOnce(async () => {
      scanStore.result = scanResult({
        steamRoot: "/other-steam",
        games: [game({ appId: 730, launchOptions: "frischer-wert" })],
        steamUserId: "12345",
      });
      scanStore.scanGeneration += 1;
      return "written";
    });

    await config.saveLaunchOptions(730, "gamemoderun %command%");
    expect(runScanSpy).toHaveBeenCalledTimes(1);

    runScanSpy.mockClear();
    vi.mocked(tauriPorts.system.saveCompatTool).mockImplementationOnce(async () => {
      scanStore.result = scanResult({
        steamRoot: "/other-steam",
        games: [game({ appId: 730, compatTool: "default" })],
        steamUserId: "99999",
      });
      scanStore.scanGeneration += 1;
      return "written";
    });

    await config.saveCompatTool(730, "GE-Proton9-27");
    expect(runScanSpy).toHaveBeenCalledTimes(1);
  });

  it("stößt rescan an, wenn während des writes bereits ein neuer scan läuft", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();
    const config = useConfigStore();
    const { tauriPorts } = await import("../../src/core/adapters/tauri");

    vi.mocked(tauriPorts.system.saveLaunchOptions).mockImplementationOnce(async () => {
      // runScan() hat scanGeneration und status="scanning" gesetzt, aber scan.result
      // zeigt noch auf denselben alten Snapshot bis scanLocal() zurückkehrt.
      scanStore.status = "scanning";
      scanStore.scanGeneration += 1;
      return "written";
    });

    await config.saveLaunchOptions(730, "gamemoderun %command%");
    expect(runScanSpy).toHaveBeenCalledTimes(1);
  });

  it("stößt rescan auch an, wenn der Scan bereits vor dem Write gestartet wurde", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    scanStore.status = "scanning";
    scanStore.scanGeneration = 2;
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();
    const config = useConfigStore();

    await config.saveCompatTool(730, "GE-Proton9-27");
    expect(runScanSpy).toHaveBeenCalledTimes(1);
    expect(scanStore.result?.games[0]?.compatTool).toBe("OldTool");
  });

  it("bewahrt strukturierte Rust-AppErrors (ohne steam-running) mit Code und Formatierung", async () => {
    setLocale("de");
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const config = useConfigStore();
    const { tauriPorts } = await import("../../src/core/adapters/tauri");

    for (const [wireErr, expectedCode] of [
      [{ code: "unknown-tool", detail: "" }, "unknown-tool"],
      [{ code: "write-may-have-applied", detail: "fsync" }, "write-may-have-applied"],
      [{ code: "steam-check-unavailable", detail: "/proc" }, "steam-check-unavailable"],
    ] as const) {
      vi.mocked(tauriPorts.system.saveCompatTool).mockRejectedValueOnce(wireErr);
      const caught: unknown = await config.saveCompatTool(730, "GE-Proton9-27").then(
        () => null,
        (err: unknown) => err,
      );
      expect(parseError(caught).code).toBe(expectedCode);
      expect(formatError(caught)).not.toBe(t("errors.kinds.unknown"));
    }
  });

  it("wendet den wert bei unverändertem snapshot weiterhin an", async () => {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    const config = useConfigStore();

    await config.saveCompatTool(730, "GE-Proton9-27");

    expect(scanStore.result?.games[0]?.compatTool).toBe("GE-Proton9-27");
  });

  it("aktualisiert den scan-snapshot nur bei WriteResult 'written', nicht bei 'unchanged'", async () => {
    cacheMap.clear();
    const scanStore = useScanStore();
    const base = fakeScanResult();
    scanStore.result = base;
    cacheMap.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(buildScanSnapshot(base, 1_000)));
    const config = useConfigStore();

    vi.mocked(tauriPorts.system.saveCompatTool).mockResolvedValueOnce("unchanged");
    await config.saveCompatTool(730, "GE-Proton9-27");
    expect(scanStore.result?.games[0]?.compatTool).toBe("OldTool");
    expect(
      parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null)?.games["730"]?.compatTool,
    ).toBe("OldTool");

    vi.mocked(tauriPorts.system.saveCompatTool).mockResolvedValueOnce("written");
    await config.saveCompatTool(730, "GE-Proton9-27");
    expect(
      parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null)?.games["730"]?.compatTool,
    ).toBe("GE-Proton9-27");

    vi.mocked(tauriPorts.system.saveLaunchOptions).mockResolvedValueOnce("unchanged");
    await config.saveLaunchOptions(730, "SECRET=1 %command%");
    expect(scanStore.result?.games[0]?.launchOptions).toBeUndefined();
    expect(
      parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null)?.games["730"]
        ?.launchOptionsHash,
    ).toBe(hashLaunchOptions(undefined));

    vi.mocked(tauriPorts.system.saveLaunchOptions).mockResolvedValueOnce("written");
    await config.saveLaunchOptions(730, "SECRET=1 %command%");
    expect(
      parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null)?.games["730"]
        ?.launchOptionsHash,
    ).toBe(hashLaunchOptions("SECRET=1 %command%"));
    expect(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY)).not.toContain("SECRET=1");
  });
});

describe("configStore bulk writes (F3)", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    cacheMap.clear();
    vi.mocked(tauriPorts.cache.set).mockClear();
    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockReset();
    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockResolvedValue("written");
    vi.mocked(tauriPorts.system.saveLaunchOptionsBulk).mockReset();
    vi.mocked(tauriPorts.system.saveLaunchOptionsBulk).mockResolvedValue("written");
  });

  function twoGamesScan(): ScanResult {
    return scanResult({
      games: [
        game({ appId: 620, name: "Portal 2", compatTool: "default", compatToolSource: "default" }),
        game({
          appId: 730,
          name: "CS2",
          compatTool: "OldTool",
          compatToolSource: "explicit",
          launchOptions: "-novid",
        }),
      ],
      defaultCompatTool: "proton_experimental",
      steamUserId: "12345",
    });
  }

  it("saveCompatToolsBulk aktualisiert Scan und F8-Cache genau einmal bei 'written', nicht bei 'unchanged'", async () => {
    const scanStore = useScanStore();
    const base = twoGamesScan();
    scanStore.result = base;
    cacheMap.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(buildScanSnapshot(base, 1_000)));
    const config = useConfigStore();

    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockResolvedValueOnce("unchanged");
    const unchanged = await config.saveCompatToolsBulk([
      { appId: 620, toolName: "GE-Proton9-27" },
      { appId: 730, toolName: null },
    ]);
    expect(unchanged).toBe("unchanged");
    expect(scanStore.result?.games[0]?.compatTool).toBe("default");
    expect(scanStore.result?.games[1]?.compatTool).toBe("OldTool");
    expect(tauriPorts.cache.set).not.toHaveBeenCalled();

    vi.mocked(tauriPorts.system.saveLaunchOptionsBulk).mockResolvedValueOnce("unchanged");
    expect(await config.saveLaunchOptionsBulk([{ appId: 620, launchOptions: "-novid" }])).toBe(
      "unchanged",
    );
    expect(scanStore.result?.games[0]?.launchOptions).toBeUndefined();
    expect(tauriPorts.cache.set).not.toHaveBeenCalled();

    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockResolvedValueOnce("written");
    const written = await config.saveCompatToolsBulk([
      { appId: 620, toolName: "GE-Proton9-27" },
      { appId: 730, toolName: null },
    ]);
    expect(written).toBe("written");
    expect(tauriPorts.system.saveCompatToolsBulk).toHaveBeenLastCalledWith("/home/u/.steam", [
      { appId: 620, toolName: "GE-Proton9-27" },
      { appId: 730, toolName: null },
    ]);
    expect(scanStore.result?.games[0]?.compatTool).toBe("GE-Proton9-27");
    expect(scanStore.result?.games[1]?.compatTool).toBe("default");
    expect(tauriPorts.cache.set).toHaveBeenCalledTimes(1);
    const snap = parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null);
    expect(snap?.games["620"]?.compatTool).toBe("GE-Proton9-27");
    expect(snap?.games["620"]?.compatToolSource).toBe("explicit");
    expect(snap?.games["730"]?.compatTool).toBe("default");
    expect(snap?.games["730"]?.compatToolSource).toBe("default");
  });

  it("saveLaunchOptionsBulk schreibt gehashten F8-Cache ohne Klartext und prüft Account", async () => {
    setLocale("de");
    const scanStore = useScanStore();
    const base = twoGamesScan();
    scanStore.result = base;
    cacheMap.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(buildScanSnapshot(base, 1_000)));
    const config = useConfigStore();

    const r = await config.saveLaunchOptionsBulk([
      { appId: 620, launchOptions: "SECRET=42 %command%" },
      { appId: 730, launchOptions: "-novid -dx11" },
    ]);

    expect(r).toBe("written");
    expect(tauriPorts.system.saveLaunchOptionsBulk).toHaveBeenCalledExactlyOnceWith(
      "/home/u/.steam",
      "12345",
      [
        { appId: 620, launchOptions: "SECRET=42 %command%" },
        { appId: 730, launchOptions: "-novid -dx11" },
      ],
    );
    expect(scanStore.result?.games[0]?.launchOptions).toBe("SECRET=42 %command%");
    expect(scanStore.result?.games[1]?.launchOptions).toBe("-novid -dx11");
    expect(tauriPorts.cache.set).toHaveBeenCalledTimes(1);
    expect(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY)).not.toContain("SECRET=42");
    const snap = parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null);
    expect(snap?.games["620"]?.launchOptionsHash).toBe(hashLaunchOptions("SECRET=42 %command%"));
    expect(snap?.games["730"]?.launchOptionsHash).toBe(hashLaunchOptions("-novid -dx11"));

    scanStore.result = { ...twoGamesScan(), steamUserId: null };
    await expect(
      config.saveLaunchOptionsBulk([{ appId: 620, launchOptions: "-novid" }]),
    ).rejects.toThrow("kein steam-account");
  });

  it("leere Bulk-Liste liefert 'unchanged' ohne IPC, sperrt bei laufendem Write und mappt steam-running", async () => {
    const scanStore = useScanStore();
    scanStore.result = twoGamesScan();
    const config = useConfigStore();

    expect(await config.saveCompatToolsBulk([])).toBe("unchanged");
    expect(await config.saveLaunchOptionsBulk([])).toBe("unchanged");
    expect(tauriPorts.system.saveCompatToolsBulk).not.toHaveBeenCalled();
    expect(tauriPorts.system.saveLaunchOptionsBulk).not.toHaveBeenCalled();

    const gate = deferred<"written" | "unchanged">();
    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockReturnValueOnce(gate.promise);
    const pending = config.saveCompatToolsBulk([{ appId: 620, toolName: "GE-Proton9-27" }]);
    expect(config.bulkWriting).toBe(true);
    await expect(
      config.saveLaunchOptionsBulk([{ appId: 620, launchOptions: "-novid" }]),
    ).rejects.toMatchObject({ kind: "blocked", code: "bulk-busy" });
    expect(config.bulkWriting).toBe(true);
    gate.resolve("written");
    await pending;
    expect(config.bulkWriting).toBe(false);

    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockRejectedValueOnce("steam-running");
    await expect(
      config.saveCompatToolsBulk([{ appId: 620, toolName: "GE-Proton9-27" }]),
    ).rejects.toBeInstanceOf(SteamRunningError);
    expect(config.bulkWriting).toBe(false);
  });

  it("stößt nach Environment-Wechsel während Bulk-Write genau einen Rescan an", async () => {
    const scanStore = useScanStore();
    scanStore.result = twoGamesScan();
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();
    const config = useConfigStore();

    vi.mocked(tauriPorts.system.saveCompatToolsBulk).mockImplementationOnce(async () => {
      scanStore.result = scanResult({ steamRoot: "/other-steam", steamUserId: "12345" });
      scanStore.scanGeneration += 1;
      return "written";
    });

    await config.saveCompatToolsBulk([
      { appId: 620, toolName: "GE-Proton9-27" },
      { appId: 730, toolName: "GE-Proton9-27" },
    ]);
    expect(runScanSpy).toHaveBeenCalledTimes(1);
  });
});

describe("configStore global default (F3 Teil 2)", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    cacheMap.clear();
    vi.mocked(tauriPorts.cache.set).mockClear();
    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockReset();
    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockResolvedValue("written");
  });

  function globalScan(overrides: Partial<ScanResult> = {}): ScanResult {
    return scanResult({
      games: [
        game({
          appId: 620,
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
        game({ appId: 730, compatTool: "default", compatToolSource: "unavailable" }),
      ],
      defaultCompatTool: null,
      steamUserId: "12345",
      ...overrides,
    });
  }

  it("schreibt den Standard, aktualisiert nicht-explizite Spiele und den F8-Cache genau einmal", async () => {
    const scanStore = useScanStore();
    const base = globalScan();
    scanStore.result = base;
    cacheMap.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(buildScanSnapshot(base, 1_000)));
    const config = useConfigStore();

    const r = await config.saveGlobalDefaultCompatTool("GE-Proton9-27");

    expect(r).toBe("written");
    expect(tauriPorts.system.saveGlobalDefaultCompatTool).toHaveBeenCalledExactlyOnceWith(
      "/home/u/.steam",
      "GE-Proton9-27",
    );
    expect(scanStore.result?.defaultCompatTool).toBe("GE-Proton9-27");
    expect(scanStore.result?.games[0]?.compatToolSource).toBe("explicit");
    expect(scanStore.result?.games[1]?.compatToolSource).toBe("default");
    expect(tauriPorts.cache.set).toHaveBeenCalledTimes(1);
    const snap = parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null);
    expect(snap?.defaultCompatTool).toBe("GE-Proton9-27");
    expect(snap?.games["730"]?.compatToolSource).toBe("default");
  });

  it("schreibt bei unchanged keinen Cache und stößt bei unklarem compat-stand einen Rescan an", async () => {
    const scanStore = useScanStore();
    const base = globalScan({ defaultCompatTool: "proton_experimental" });
    scanStore.result = base;
    cacheMap.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(buildScanSnapshot(base, 1_000)));
    const config = useConfigStore();
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();

    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockResolvedValueOnce("unchanged");
    expect(await config.saveGlobalDefaultCompatTool(null)).toBe("unchanged");
    expect(scanStore.result?.defaultCompatTool).toBe("proton_experimental");
    expect(tauriPorts.cache.set).not.toHaveBeenCalled();
    expect(runScanSpy).not.toHaveBeenCalled();

    scanStore.result = globalScan({ compatConfigStatus: "unreadable" });
    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockResolvedValueOnce("unchanged");
    expect(await config.saveGlobalDefaultCompatTool("GE-Proton9-27")).toBe("unchanged");
    expect(runScanSpy).not.toHaveBeenCalled();

    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockResolvedValueOnce("written");
    expect(await config.saveGlobalDefaultCompatTool("GE-Proton9-27")).toBe("written");
    expect(runScanSpy).toHaveBeenCalledTimes(1);
  });

  it("sperrt parallele Writes mit globalem Standard, prüft current.compatConfigStatus und normalisiert 'default'", async () => {
    const scanStore = useScanStore();
    const base = globalScan({ compatConfigStatus: "available" });
    scanStore.result = base;
    cacheMap.set(SCAN_SNAPSHOT_CACHE_KEY, JSON.stringify(buildScanSnapshot(base, 1_000)));
    const config = useConfigStore();

    const gate = deferred<"written" | "unchanged">();
    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockReturnValueOnce(gate.promise);
    const pending = config.saveGlobalDefaultCompatTool("GE-Proton9-27");
    expect(config.bulkWriting).toBe(true);
    await expect(
      config.saveCompatToolsBulk([{ appId: 620, toolName: "GE-Proton9-27" }]),
    ).rejects.toMatchObject({ kind: "blocked", code: "bulk-busy" });
    gate.resolve("written");
    await pending;
    expect(config.bulkWriting).toBe(false);

    // Während des Writes liefert ein Zwischen-Rescan dasselbe Environment, aber compatConfigStatus="unreadable".
    const runScanSpy = vi.spyOn(scanStore, "runScan").mockResolvedValue();
    vi.mocked(tauriPorts.system.saveGlobalDefaultCompatTool).mockImplementationOnce(async () => {
      scanStore.result = globalScan({ compatConfigStatus: "unreadable" });
      scanStore.scanGeneration += 1;
      return "written";
    });
    await config.saveGlobalDefaultCompatTool("GE-Proton9-27");
    expect(runScanSpy).toHaveBeenCalledTimes(1);

    // "default" wird auf null normalisiert für Backend, Scan und F8-Cache.
    scanStore.result = globalScan({ defaultCompatTool: "GE-Proton9-27" });
    cacheMap.set(
      SCAN_SNAPSHOT_CACHE_KEY,
      JSON.stringify(buildScanSnapshot(scanStore.result, 2_000)),
    );
    await config.saveGlobalDefaultCompatTool("default");
    expect(tauriPorts.system.saveGlobalDefaultCompatTool).toHaveBeenLastCalledWith(
      "/home/u/.steam",
      null,
    );
    expect(scanStore.result?.defaultCompatTool).toBeNull();
    expect(
      parseScanSnapshot(cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? null)?.defaultCompatTool,
    ).toBeNull();
  });
});
