import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { EnvironmentSnapshot, PrefixVersion } from "../../src/core/ports";
import type { scanLocal } from "../../src/core/scan/local";
import type { enrichProtondb } from "../../src/core/scan/protondb";
import { setLocale } from "../../src/ui/i18n";
import { deferred, environment, game, scanResult, scanResultWithGame } from "../support/factories";

const {
  mockDiscoverEnvironment,
  mockReadPrefixVersions,
  mockScanLocal,
  mockEnrichProtondb,
  cacheMap,
} = vi.hoisted(() => ({
  mockDiscoverEnvironment: vi.fn<() => Promise<EnvironmentSnapshot>>(async () => environment()),
  mockReadPrefixVersions: vi.fn<() => Promise<PrefixVersion[]>>(async () => []),
  mockScanLocal: vi.fn<typeof scanLocal>(),
  mockEnrichProtondb: vi.fn<typeof enrichProtondb>(async () => {}),
  cacheMap: new Map<string, string>(),
}));

vi.mock("../../src/core/adapters/tauri", () => ({
  tauriPorts: {
    fs: {},
    http: {},
    system: {
      geTargetArch: vi.fn(async () => "x86_64" as const),
      discoverSteamEnvironment: mockDiscoverEnvironment,
      readPrefixVersions: mockReadPrefixVersions,
    },
    cache: {
      get: vi.fn(async (key: string) => cacheMap.get(key) ?? null),
      set: vi.fn(async (key: string, value: string) => {
        cacheMap.set(key, value);
      }),
    },
  },
}));
vi.mock("../../src/core/scan/local", () => ({
  scanLocal: mockScanLocal,
}));
vi.mock("../../src/core/scan/protondb", () => ({
  enrichProtondb: mockEnrichProtondb,
}));

import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { useLibraryStore } from "../../src/ui/stores/libraryStore";
import { useScanStore } from "../../src/ui/stores/scanStore";

function fakeLocalResult(result = scanResultWithGame()): Awaited<ReturnType<typeof scanLocal>> {
  return {
    libraries: result.libraries,
    games: result.games,
    compatToolsInstalled: result.compatToolsInstalled,
    builtinProtonsInstalled: result.builtinProtonsInstalled,
    runtimesInstalled: result.runtimesInstalled,
    defaultCompatTool: result.defaultCompatTool,
    compatConfigStatus: result.compatConfigStatus,
    launchConfigStatus: result.launchConfigStatus,
    manifestCounts: result.manifestCounts,
    compatToolCounts: result.compatToolCounts,
    steamUserId: result.steamUserId,
    warnings: result.warnings,
    skippedLibraries: result.skippedLibraries,
    cleanupUnsafeLibraries: result.cleanupUnsafeLibraries,
    blockedAppIds: [],
  };
}

describe("scanStore.runScan", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    cacheMap.clear();
    mockDiscoverEnvironment.mockReset();
    mockDiscoverEnvironment.mockResolvedValue(environment());
    mockReadPrefixVersions.mockReset();
    mockReadPrefixVersions.mockResolvedValue([]);
    mockScanLocal.mockReset();
    mockScanLocal.mockResolvedValue(fakeLocalResult());
    mockEnrichProtondb.mockReset();
    mockEnrichProtondb.mockResolvedValue();
  });

  it("happy path: scanning → done, result gesetzt, fehler zurückgesetzt", async () => {
    const store = useScanStore();
    store.error = "alter fehler";

    await store.runScan();

    expect(store.status).toBe("done");
    expect(store.result?.games).toHaveLength(1);
    expect(store.error).toBeNull();
    expect(store.elapsedMs).toBeGreaterThanOrEqual(0);
    expect(store.games[0]?.appId).toBe(42);
  });

  it("führt die phase von finding-steam über scanning-library zurück auf idle", async () => {
    const discovery = deferred<EnvironmentSnapshot>();
    const local = deferred<Awaited<ReturnType<typeof scanLocal>>>();
    mockDiscoverEnvironment.mockReturnValueOnce(discovery.promise);
    mockScanLocal.mockReturnValueOnce(local.promise);
    const store = useScanStore();
    expect(store.scanPhase).toBe("idle");

    const run = store.runScan();
    expect(store.scanPhase).toBe("finding-steam");
    expect(store.status).toBe("scanning");

    discovery.resolve(environment());
    await vi.waitFor(() => expect(mockScanLocal).toHaveBeenCalledTimes(1));
    expect(store.scanPhase).toBe("scanning-library");

    local.resolve(fakeLocalResult());
    await run;
    expect(store.status).toBe("done");
    expect(store.scanPhase).toBe("idle");
  });

  it("setzt die phase nach not-found auf idle zurück", async () => {
    mockDiscoverEnvironment.mockRejectedValue("steam-not-found");
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("not-found");
    expect(store.scanPhase).toBe("idle");
  });

  it("setzt die phase nach einem scan-fehler auf idle zurück", async () => {
    mockScanLocal.mockRejectedValue(new Error("unreadable"));
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("error");
    expect(store.scanPhase).toBe("idle");
  });

  it("erfolgreicher scan schneidet die filter-auswahl auf das inventar zu", async () => {
    mockScanLocal.mockResolvedValue(
      fakeLocalResult(scanResult({ games: [game({ library: "/kept", compatTool: "installed" })] })),
    );
    const lib = useLibraryStore();
    lib.libraries = ["/gone", "/kept"];
    lib.compatTools = ["old", "installed"];
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("done");
    expect(lib.libraries).toEqual(["/kept"]);
    expect(lib.compatTools).toEqual(["installed"]);
  });

  it("unvollständiger scan lässt die filter-auswahl stehen", async () => {
    mockScanLocal.mockResolvedValue(
      fakeLocalResult(
        scanResult({
          games: [game({ library: "/kept", compatTool: "installed" })],
          skippedLibraries: [{ path: "/missing", reason: "path-missing" }],
        }),
      ),
    );
    const lib = useLibraryStore();
    lib.libraries = ["/gone", "/kept"];
    lib.compatTools = ["old", "installed"];
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("done");
    // voraussetzung des tests: der scan ist unvollständig, sonst prüfte er den
    // prune-pfad gar nicht.
    expect(store.coverage?.state).toBe("incomplete");
    expect(lib.libraries).toEqual(["/gone", "/kept"]);
    expect(lib.compatTools).toEqual(["old", "installed"]);
  });

  it("begrenzter scan (launch-config ambiguous) schneidet die filter-auswahl zu", async () => {
    // das gate ist "nicht unvollständig": limited läuft mit, weil das inventar
    // aus result.games kommt, derselben quelle wie die chips.
    mockScanLocal.mockResolvedValue(
      fakeLocalResult(
        scanResult({
          games: [game({ library: "/kept", compatTool: "installed" })],
          launchConfigStatus: "ambiguous",
        }),
      ),
    );
    const lib = useLibraryStore();
    lib.libraries = ["/gone", "/kept"];
    lib.compatTools = ["old", "installed"];
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("done");
    expect(store.coverage?.state).toBe("limited");
    expect(lib.libraries).toEqual(["/kept"]);
    expect(lib.compatTools).toEqual(["installed"]);
  });

  it("not-found lässt die filter-auswahl stehen", async () => {
    mockDiscoverEnvironment.mockRejectedValue("steam-not-found");
    const lib = useLibraryStore();
    lib.libraries = ["/gone"];
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("not-found");
    expect(lib.libraries).toEqual(["/gone"]);
  });

  it("leerer vollständiger scan entfernt die filter-auswahl", async () => {
    mockScanLocal.mockResolvedValue(fakeLocalResult(scanResult({ games: [] })));
    const lib = useLibraryStore();
    lib.libraries = ["/gone"];
    lib.compatTools = ["old"];
    const store = useScanStore();

    await store.runScan();

    expect(lib.libraries).toEqual([]);
    expect(lib.compatTools).toEqual([]);
  });

  it("gescheiterter scan lässt die filter-auswahl stehen", async () => {
    mockScanLocal.mockRejectedValue(new Error("unreadable"));
    const lib = useLibraryStore();
    lib.libraries = ["/gone"];
    lib.compatTools = ["old"];
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("error");
    expect(lib.libraries).toEqual(["/gone"]);
    expect(lib.compatTools).toEqual(["old"]);
  });

  it("SteamNotFoundError → status not-found, kein error-text", async () => {
    mockDiscoverEnvironment.mockRejectedValue("steam-not-found");
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("not-found");
    expect(store.error).toBeNull();
    expect(store.result).toBeNull();
    expect(mockScanLocal).not.toHaveBeenCalled();
  });

  it("generischer fehler → status error + meldung", async () => {
    mockScanLocal.mockRejectedValue(new Error("unreadable"));
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("error");
    expect(store.error).toBe("unlesbar");
  });

  it("gescheiterter rescan verwirft das alte ergebnis", async () => {
    mockScanLocal.mockResolvedValue(fakeLocalResult());
    const store = useScanStore();
    await store.runScan();
    expect(store.result).not.toBeNull();

    mockDiscoverEnvironment.mockRejectedValueOnce("steam-not-found");
    await store.runScan();

    expect(store.status).toBe("not-found");
    expect(store.result).toBeNull();
  });

  it("string-rejection (tauri-invoke) landet lesbar in error", async () => {
    // tauri-invoke rejectet mit strings, nicht mit Error-objekten (A3)
    mockDiscoverEnvironment.mockRejectedValue("blocked-location: /home/u");
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("error");
    expect(store.error).toBe("Der Ort ist aus Sicherheitsgründen gesperrt.");
  });

  it("setzt lokales resultat vor dem deferred protondb-nachlauf", async () => {
    const local = deferred<Awaited<ReturnType<typeof scanLocal>>>();
    const enrich = deferred<void>();
    mockScanLocal.mockReturnValue(local.promise);
    mockEnrichProtondb.mockReturnValue(enrich.promise);
    const store = useScanStore();

    const run = store.runScan();
    local.resolve(fakeLocalResult());
    await run;

    expect(store.status).toBe("done");
    expect(store.result?.games).toHaveLength(1);
    expect(store.protonDbRemaining).toBe(1);
    expect(mockEnrichProtondb).toHaveBeenCalledTimes(1);

    enrich.resolve();
    await vi.waitFor(() => expect(store.protonDbRemaining).toBe(0));
  });

  it("stale discovery-erfolg startet keinen lokalen scan", async () => {
    const first = deferred<EnvironmentSnapshot>();
    const second = deferred<EnvironmentSnapshot>();
    mockDiscoverEnvironment.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const store = useScanStore();

    const oldRun = store.runScan();
    const newRun = store.runScan();
    first.resolve(
      environment({
        generation: 1,
        steamRoot: "/old",
        libraries: ["/old"],
      }),
    );
    await oldRun;
    expect(mockScanLocal).not.toHaveBeenCalled();
    // der isCurrent-guard sitzt auch vor dem phasenwechsel: der abgelöste lauf
    // darf die phase des neuen nicht auf scanning-library schieben.
    expect(store.scanPhase).toBe("finding-steam");

    second.resolve(
      environment({
        generation: 2,
        steamRoot: "/new",
        libraries: ["/new"],
      }),
    );
    await newRun;

    expect(mockScanLocal).toHaveBeenCalledTimes(1);
    expect(store.result?.steamRoot).toBe("/new");
  });

  it("stale scan beschneidet die filter nicht", async () => {
    const first = deferred<EnvironmentSnapshot>();
    const second = deferred<EnvironmentSnapshot>();
    mockDiscoverEnvironment.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const lib = useLibraryStore();
    lib.libraries = ["/gone", "/kept"];
    lib.compatTools = ["old", "installed"];
    const store = useScanStore();

    const oldRun = store.runScan();
    const newRun = store.runScan();
    first.resolve(
      environment({
        generation: 1,
        steamRoot: "/old",
        libraries: ["/old"],
      }),
    );
    await oldRun;

    // der prune sitzt hinter dem isCurrent()-guard: der abgelöste lauf darf die
    // auswahl nicht gegen sein eigenes inventar beschneiden.
    expect(lib.libraries).toEqual(["/gone", "/kept"]);
    expect(lib.compatTools).toEqual(["old", "installed"]);

    second.resolve(
      environment({
        generation: 2,
        steamRoot: "/new",
        libraries: ["/new"],
      }),
    );
    await newRun;
    // gegenprobe: der aktuelle lauf beschneidet sehr wohl (inventar: /home/u/.steam, default).
    expect(lib.libraries).toEqual([]);
    expect(lib.compatTools).toEqual([]);
  });

  it("stale discovery-fehler mutiert status, error, elapsed und notification nicht", async () => {
    const first = deferred<EnvironmentSnapshot>();
    const second = deferred<EnvironmentSnapshot>();
    mockDiscoverEnvironment.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const store = useScanStore();
    store.elapsedMs = 123;

    const oldRun = store.runScan();
    const newRun = store.runScan();
    first.reject("alter discovery-fehler");
    await oldRun;

    expect(store.status).toBe("scanning");
    expect(store.error).toBeNull();
    expect(store.elapsedMs).toBe(0);
    // der abgelöste lauf darf die phase des neuen nicht zurücksetzen.
    expect(store.scanPhase).toBe("finding-steam");

    second.resolve(
      environment({
        generation: 2,
        steamRoot: "/new",
        libraries: ["/new"],
      }),
    );
    await newRun;
  });

  it("stale local-erfolg ersetzt kein neues resultat", async () => {
    const oldLocal = deferred<Awaited<ReturnType<typeof scanLocal>>>();
    const newLocal = deferred<Awaited<ReturnType<typeof scanLocal>>>();
    mockScanLocal.mockReturnValueOnce(oldLocal.promise).mockReturnValueOnce(newLocal.promise);
    const store = useScanStore();

    const oldRun = store.runScan();
    await vi.waitFor(() => expect(mockScanLocal).toHaveBeenCalledTimes(1));
    const newRun = store.runScan();
    oldLocal.resolve(fakeLocalResult(scanResultWithGame({ steamRoot: "/old" })));
    await oldRun;

    expect(store.result).toBeNull();
    expect(store.status).toBe("scanning");

    newLocal.resolve(fakeLocalResult(scanResultWithGame({ steamRoot: "/new" })));
    await newRun;
    expect(store.result?.steamRoot).toBe("/home/u/.steam");
  });

  it("stale local-fehler mutiert keinen laufenden neuen status oder finally-wert", async () => {
    const oldLocal = deferred<Awaited<ReturnType<typeof scanLocal>>>();
    const newLocal = deferred<Awaited<ReturnType<typeof scanLocal>>>();
    mockScanLocal.mockReturnValueOnce(oldLocal.promise).mockReturnValueOnce(newLocal.promise);
    const store = useScanStore();
    store.elapsedMs = 321;

    const oldRun = store.runScan();
    await vi.waitFor(() => expect(mockScanLocal).toHaveBeenCalledTimes(1));
    const newRun = store.runScan();
    oldLocal.reject(new Error("alter lokaler fehler"));
    await oldRun;

    expect(store.status).toBe("scanning");
    expect(store.error).toBeNull();
    expect(store.elapsedMs).toBe(0);

    newLocal.resolve(fakeLocalResult());
    await newRun;
  });

  it("stale enrich-callbacks und finalisierung mutieren neues resultat nicht", async () => {
    const oldEnrich = deferred<void>();
    const newEnrich = deferred<void>();
    let oldOptions: Parameters<typeof enrichProtondb>[3] | undefined;
    let newOptions: Parameters<typeof enrichProtondb>[3] | undefined;
    mockEnrichProtondb
      .mockImplementationOnce(async (_ports, _games, _delay, options) => {
        oldOptions = options;
        await oldEnrich.promise;
      })
      .mockImplementationOnce(async (_ports, _games, _delay, options) => {
        newOptions = options;
        await newEnrich.promise;
      });
    const store = useScanStore();

    const oldRun = store.runScan();
    await oldRun;
    const oldResult = store.result;
    expect(oldResult).not.toBeNull();
    expect(store.protonDbRemaining).toBe(1);

    const newRun = store.runScan();
    await newRun;
    const newResult = store.result;
    expect(newResult).not.toBe(oldResult);
    expect(store.protonDbRemaining).toBe(1);

    oldOptions?.onSettled?.(oldResult?.games[0] as NonNullable<typeof oldResult>["games"][number]);
    oldEnrich.resolve();
    await vi.waitFor(() => expect(mockEnrichProtondb).toHaveBeenCalledTimes(2));
    expect(store.result).toBe(newResult);
    expect(store.protonDbRemaining).toBe(1);

    newOptions?.onSettled?.(newResult?.games[0] as NonNullable<typeof newResult>["games"][number]);
    expect(store.protonDbRemaining).toBe(0);
    newEnrich.resolve();
    await vi.waitFor(() => expect(store.protonDbRemaining).toBe(0));
  });

  it("resultatidentität schützt den nachlauf auch innerhalb derselben generation", async () => {
    const enrich = deferred<void>();
    let options: Parameters<typeof enrichProtondb>[3] | undefined;
    mockEnrichProtondb.mockImplementation(async (_ports, _games, _delay, receivedOptions) => {
      options = receivedOptions;
      await enrich.promise;
    });
    const store = useScanStore();
    await store.runScan();
    const original = store.result;
    store.result = scanResultWithGame();
    const replacement = store.result;

    expect(options?.shouldApply?.()).toBe(false);
    options?.onSettled?.(replacement.games[0] as (typeof replacement.games)[number]);
    enrich.resolve();
    await vi.waitFor(() => expect(store.protonDbRemaining).toBe(1));
    expect(store.result).toBe(replacement);
    expect(store.result).not.toBe(original);
  });

  it("protondb-fortschritt zählt callbacks und offline unknown ohne globalen fehler", async () => {
    mockEnrichProtondb.mockImplementation(async (_ports, games, _delay, options) => {
      for (const game of games) {
        game.protonDb = { tier: "unknown", confidence: "unknown" };
        options?.onSettled?.(game);
      }
    });
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("done");
    expect(store.error).toBeNull();
    expect(store.protonDbRemaining).toBe(0);
    expect(store.result?.games[0]?.protonDb).toEqual({ tier: "unknown", confidence: "unknown" });
  });

  it("null spiele starten keinen nachlauf und schließen reststatus sofort", async () => {
    const empty = scanResultWithGame();
    empty.games = [];
    mockScanLocal.mockResolvedValue(fakeLocalResult(empty));
    const store = useScanStore();

    await store.runScan();

    expect(store.status).toBe("done");
    expect(store.protonDbRemaining).toBe(0);
    expect(mockEnrichProtondb).not.toHaveBeenCalled();
  });

  it("unerwarteter background-reject bleibt lokal done und wird abgefangen", async () => {
    mockEnrichProtondb.mockRejectedValue(new Error("protondb kaputt"));
    const store = useScanStore();

    await store.runScan();
    await vi.waitFor(() => expect(store.protonDbRemaining).toBe(0));

    expect(store.status).toBe("done");
    expect(store.error).toBeNull();
    expect(store.result?.games).toHaveLength(1);
  });

  it("berechnet scanDiff über aufeinanderfolgende Scans aus ports.cache", async () => {
    const store = useScanStore();
    const first = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "proton_9",
          compatToolSource: "explicit",
        }),
      ],
    });
    mockScanLocal.mockResolvedValueOnce(fakeLocalResult(first));
    await store.runScan();
    expect(store.scanDiff?.state).toBe("baseline");
    expect(store.scanDiff?.changes).toEqual([]);

    const second = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "proton_10",
          compatToolSource: "explicit",
        }),
      ],
    });
    mockScanLocal.mockResolvedValueOnce(fakeLocalResult(second));
    await store.runScan();
    expect(store.scanDiff?.state).toBe("compared");
    expect(store.scanDiff?.changes).toEqual([
      {
        kind: "compat-tool",
        appId: 620,
        gameName: "Portal 2",
        before: "proton_9",
        after: "proton_10",
      },
    ]);
  });

  it("laedt Prefix-Metadaten mit Generations-Guard und schliesst externe Prefixe aus", async () => {
    const firstMeta = deferred<PrefixVersion[]>();
    const secondMeta = deferred<PrefixVersion[]>();
    mockReadPrefixVersions
      .mockReturnValueOnce(firstMeta.promise)
      .mockReturnValueOnce(secondMeta.promise);
    mockScanLocal.mockResolvedValue(
      fakeLocalResult(
        scanResult({
          games: [
            game({
              appId: 620,
              compatTool: "GE-Proton10-1",
              compatToolSource: "explicit",
            }),
            game({
              appId: 730,
              compatTool: "GE-Proton10-1",
              compatToolSource: "explicit",
              launchOptions: "STEAM_COMPAT_DATA_PATH=/ext/pfx %command%",
            }),
          ],
          compatToolsInstalled: [
            {
              name: "GE-Proton9-27",
              internalName: "GE-Proton9-27",
              displayName: "GE-Proton9-27",
              usedBy: [],
              source: "user",
              steamUsable: true,
            },
            {
              name: "GE-Proton10-1",
              internalName: "GE-Proton10-1",
              displayName: "GE-Proton10-1",
              usedBy: [620, 730],
              source: "user",
              steamUsable: true,
            },
          ],
        }),
      ),
    );
    const store = useScanStore();

    await store.runScan();
    expect(mockReadPrefixVersions).toHaveBeenCalledWith([
      { appId: 620, library: "/home/u/.steam" },
    ]);
    expect(store.prefixMetaStatus).toBe("loading");

    // Zweiter Scan loest den ersten ab: stale Antwort darf nicht ueberschreiben.
    await store.runScan();
    firstMeta.resolve([
      { appId: 620, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton10-1" },
    ]);
    await Promise.resolve();
    expect(store.prefixMetaStatus).toBe("loading");

    secondMeta.resolve([
      { appId: 620, library: "/home/u/.steam", state: "ok", toolDir: "GE-Proton9-27" },
    ]);
    await vi.waitFor(() => expect(store.prefixMetaStatus).toBe("ready"));
    expect(store.prefixDrifts[620]?.status).toBe("differs");
    expect(store.prefixDrifts[730]?.status).toBe("unknown");
    expect(store.prefixDiffersAppIds).toEqual(new Set([620]));
  });

  it("degradiert Prefix-Metadaten bei IPC-Fehler oder unklarer Launch-Config auf unavailable", async () => {
    mockReadPrefixVersions.mockRejectedValueOnce(new Error("unreadable"));
    const store = useScanStore();

    await store.runScan();
    await vi.waitFor(() => expect(store.prefixMetaStatus).toBe("unavailable"));
    expect(store.status).toBe("done");
    expect(store.prefixDiffersAppIds.size).toBe(0);

    mockReadPrefixVersions.mockClear();
    mockScanLocal.mockResolvedValueOnce(
      fakeLocalResult(
        scanResult({
          games: [game({ appId: 42 })],
          launchConfigStatus: "ambiguous",
        }),
      ),
    );
    await store.runScan();
    expect(mockReadPrefixVersions).not.toHaveBeenCalled();
    expect(store.prefixMetaStatus).toBe("unavailable");
  });

  it("behält vorhandene ProtonDB-Tiers über Rescans bei, bis Enrichment sie ersetzt", async () => {
    mockScanLocal.mockResolvedValueOnce(
      fakeLocalResult(scanResult({ games: [game({ appId: 620, protonDb: null })] })),
    );
    mockEnrichProtondb.mockImplementationOnce(async (_ports, games) => {
      if (games[0]) games[0].protonDb = { tier: "gold", confidence: "strong" };
    });

    const store = useScanStore();
    await store.runScan();
    expect(store.result?.games.find((g) => g.appId === 620)?.protonDb?.tier).toBe("gold");

    const pendingEnrich = deferred<void>();
    mockScanLocal.mockResolvedValueOnce(
      fakeLocalResult(scanResult({ games: [game({ appId: 620, protonDb: null })] })),
    );
    mockEnrichProtondb.mockReturnValueOnce(pendingEnrich.promise);

    await store.runScan();
    expect(store.result?.games.find((g) => g.appId === 620)?.protonDb?.tier).toBe("gold");

    pendingEnrich.resolve();
    await Promise.resolve();
  });

  it("lässt ein im Rescan neu erschienenes Spiel bis zum Enrichment unbekannt", async () => {
    mockScanLocal.mockResolvedValueOnce(
      fakeLocalResult(scanResult({ games: [game({ appId: 620, protonDb: null })] })),
    );
    mockEnrichProtondb.mockImplementationOnce(async (_ports, games) => {
      if (games[0]) games[0].protonDb = { tier: "gold", confidence: "strong" };
    });

    const store = useScanStore();
    await store.runScan();

    const pendingEnrich = deferred<void>();
    mockScanLocal.mockResolvedValueOnce(
      fakeLocalResult(
        scanResult({
          games: [game({ appId: 620, protonDb: null }), game({ appId: 730, protonDb: null })],
        }),
      ),
    );
    mockEnrichProtondb.mockReturnValueOnce(pendingEnrich.promise);

    await store.runScan();
    expect(store.result?.games.find((g) => g.appId === 620)?.protonDb?.tier).toBe("gold");
    expect(store.result?.games.find((g) => g.appId === 730)?.protonDb).toBeNull();

    pendingEnrich.resolve();
    await Promise.resolve();
  });

  it("setzt veraltete Cleanup-Flags beim neuen Library-Scan auf unchecked zurück", async () => {
    const cleanup = useCleanupStore();
    cleanup.orphanScanCompleted = true;
    cleanup.shortcutUnreadable = true;
    expect(cleanup.coverageState).toBe("blocked");

    const store = useScanStore();
    await store.runScan();

    expect(cleanup.shortcutUnreadable).toBe(false);
    expect(cleanup.coverageState).toBe("unchecked");
  });

  it("führt protonDbBreakerTripped nur für aktuellen Scan und setzt Flag beim Rescan zurück (C6)", async () => {
    let firstOptions: Parameters<typeof enrichProtondb>[3] | undefined;
    let secondOptions: Parameters<typeof enrichProtondb>[3] | undefined;
    mockEnrichProtondb
      .mockImplementationOnce(async (_ports, _games, _delay, options) => {
        firstOptions = options;
      })
      .mockImplementationOnce(async (_ports, _games, _delay, options) => {
        secondOptions = options;
      });
    const store = useScanStore();
    expect(store.protonDbBreakerTripped).toBe(false);

    await store.runScan();
    firstOptions?.onBreakerTripped?.();
    expect(store.protonDbBreakerTripped).toBe(true);

    await store.runScan();
    expect(store.protonDbBreakerTripped).toBe(false);

    firstOptions?.onBreakerTripped?.();
    expect(store.protonDbBreakerTripped).toBe(false);

    secondOptions?.onBreakerTripped?.();
    expect(store.protonDbBreakerTripped).toBe(true);
  });

  it("überholter Scan persistiert seinen Snapshot nicht in den Cache (C7)", async () => {
    const { SCAN_SNAPSHOT_CACHE_KEY } = await import("../../src/core/scanDiff");
    const store = useScanStore();
    const firstHold = deferred<string | null>();
    const cacheAdapter = (await import("../../src/core/adapters/tauri")).tauriPorts.cache;
    const getSpy = vi.spyOn(cacheAdapter, "get").mockClear();
    const setSpy = vi.spyOn(cacheAdapter, "set").mockClear();

    getSpy.mockImplementationOnce(() => firstHold.promise);
    mockScanLocal
      .mockResolvedValueOnce(
        fakeLocalResult(
          scanResult({
            steamRoot: "/stale-root",
            games: [game({ appId: 100, name: "Stale" })],
          }),
        ),
      )
      .mockResolvedValueOnce(
        fakeLocalResult(
          scanResult({
            steamRoot: "/fresh-root",
            games: [game({ appId: 200, name: "Fresh" })],
          }),
        ),
      );

    try {
      const staleRun = store.runScan();
      await vi.waitFor(() => expect(getSpy).toHaveBeenCalledTimes(1));

      const freshRun = store.runScan();
      await vi.waitFor(() => expect(mockScanLocal).toHaveBeenCalledTimes(2));

      firstHold.resolve(null);
      await Promise.all([staleRun, freshRun]);

      expect(store.result?.games.map((entry) => entry.appId)).toEqual([200]);
      expect(setSpy).toHaveBeenCalledTimes(1);
      const persisted = cacheMap.get(SCAN_SNAPSHOT_CACHE_KEY) ?? "";
      expect(persisted).toContain('"200"');
      expect(persisted).not.toContain('"100"');
    } finally {
      getSpy.mockRestore();
      setSpy.mockRestore();
    }
  });
});
