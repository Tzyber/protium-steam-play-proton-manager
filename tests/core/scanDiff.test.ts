import { createHash } from "node:crypto";
import { describe, expect, it, vi } from "vitest";
import type { Cache } from "../../src/core/ports.js";
import {
  compareAndPersistScanSnapshot,
  recordOwnWriteInCache,
  recordOwnWritesInCache,
} from "../../src/core/scanDiff.js";
import { sha256Hex } from "../../src/core/sha256.js";
import type { ScanResult } from "../../src/core/types.js";
import { deferred, game, scanResult } from "../support/factories";
import { memCache } from "../support/fakeSteam";

const SNAPSHOT_KEY = "scan-snapshot:v1";

interface CachedSnapshot {
  v: number;
  scannedAt: number;
  environmentHash: string;
  compatConfigStatus: string;
  launchConfigStatus: string;
  defaultCompatTool: string | null;
  games: Record<
    string,
    { compatTool: string; compatToolSource: string; launchOptionsHash: string }
  >;
}

const expectedLaunchHash = (launchOptions: string | undefined): string =>
  sha256Hex(`protium:launch:v1:${launchOptions ?? ""}`);

const expectedEnvironmentHash = (steamRoot: string, steamUserId: string | null): string =>
  sha256Hex(`protium:env:v1:${steamRoot}\0${steamUserId ?? ""}`);

async function persistedSnapshot(cache: Cache): Promise<CachedSnapshot> {
  const raw = await cache.get(SNAPSHOT_KEY);
  if (raw === null) throw new Error("snapshot fehlt im cache");
  return JSON.parse(raw) as CachedSnapshot;
}

async function baselineCache(scan: ScanResult, now = 1_000): Promise<Cache> {
  const cache = memCache();
  await compareAndPersistScanSnapshot(cache, scan, () => now);
  return cache;
}

describe("sha256Hex", () => {
  it("erfüllt die Standard-FIPS-180-4-Testvektoren (leer, abc, mehrblock, UTF-8)", () => {
    expect(sha256Hex("")).toBe("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    expect(sha256Hex("abc")).toBe(
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    );
    expect(sha256Hex("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")).toBe(
      "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
    );
    expect(sha256Hex("äöü")).toBe(createHash("sha256").update("äöü", "utf8").digest("hex"));
  });
});

describe("scanDiff", () => {
  it("liefert beim ersten Scan eine Baseline ohne Diff-Einträge", async () => {
    const scan = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "proton_9",
          compatToolSource: "explicit",
        }),
      ],
      defaultCompatTool: "proton_experimental",
      steamUserId: "113451388",
    });
    const cache = memCache();

    const diff = await compareAndPersistScanSnapshot(cache, scan, () => 1_000);
    const nextSnapshot = await persistedSnapshot(cache);

    expect(diff).toEqual({ state: "baseline", comparedAt: null, changes: [] });
    expect(nextSnapshot).toEqual({
      v: 1,
      scannedAt: 1_000,
      environmentHash: expectedEnvironmentHash(scan.steamRoot, scan.steamUserId),
      compatConfigStatus: "available",
      launchConfigStatus: "available",
      defaultCompatTool: "proton_experimental",
      games: {
        "620": {
          compatTool: "proton_9",
          compatToolSource: "explicit",
          launchOptionsHash: expectedLaunchHash(undefined),
        },
      },
    });
  });

  it("erkennt geändertes compatTool, geänderte launchOptions (über Hash) und geänderten defaultCompatTool", async () => {
    const baseScan = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "proton_9",
          compatToolSource: "explicit",
          launchOptions: "gamemoderun %command%",
        }),
        game({
          appId: 730,
          name: "CS2",
          compatTool: "default",
          compatToolSource: "default",
        }),
      ],
      defaultCompatTool: "proton_experimental",
      steamUserId: "113451388",
    });
    const cache = await baselineCache(baseScan);

    const nextScan = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
          launchOptions: "MANGOHUD=1 %command%",
        }),
        game({
          appId: 730,
          name: "CS2",
          compatTool: "default",
          compatToolSource: "default",
        }),
      ],
      defaultCompatTool: "proton_10",
      steamUserId: "113451388",
    });

    const diff = await compareAndPersistScanSnapshot(cache, nextScan, () => 2_000);

    expect(diff).toEqual({
      state: "compared",
      comparedAt: 1_000,
      changes: [
        {
          kind: "default-compat-tool",
          before: "proton_experimental",
          after: "proton_10",
        },
        {
          kind: "compat-tool",
          appId: 620,
          gameName: "Portal 2",
          before: "proton_9",
          after: "GE-Proton9-27",
        },
        {
          kind: "launch-options",
          appId: 620,
          gameName: "Portal 2",
        },
      ],
    });
    expect(JSON.stringify(diff)).not.toContain("MANGOHUD");
    expect(JSON.stringify(diff)).not.toContain("gamemoderun");
  });

  it("schließt eigene Protium-Writes aus und erkennt spätere Fremdänderungen danach wieder", async () => {
    const initial = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "proton_9",
          compatToolSource: "explicit",
          launchOptions: "old %command%",
        }),
      ],
      steamUserId: "113451388",
    });
    const cache = await baselineCache(initial);

    await recordOwnWriteInCache(cache, initial.steamRoot, initial.steamUserId, {
      appId: 620,
      compatTool: { value: "GE-Proton9-27", source: "explicit" },
      launchOptions: "own %command%",
    });
    const afterOwnWrite = await persistedSnapshot(cache);
    expect(afterOwnWrite.games["620"]?.compatTool).toBe("GE-Proton9-27");
    expect(afterOwnWrite.games["620"]?.launchOptionsHash).toBe(expectedLaunchHash("own %command%"));

    const scanMatchingOwnWrite = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
          launchOptions: "own %command%",
        }),
      ],
      steamUserId: "113451388",
    });
    const res1 = await compareAndPersistScanSnapshot(cache, scanMatchingOwnWrite, () => 2_000);
    expect(res1).toEqual({ state: "compared", comparedAt: 1_000, changes: [] });

    const externalAfter = scanResult({
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "proton_10",
          compatToolSource: "explicit",
          launchOptions: "steam-changed %command%",
        }),
      ],
      steamUserId: "113451388",
    });
    const res2 = await compareAndPersistScanSnapshot(cache, externalAfter, () => 3_000);
    expect(res2.changes).toEqual([
      {
        kind: "compat-tool",
        appId: 620,
        gameName: "Portal 2",
        before: "GE-Proton9-27",
        after: "proton_10",
      },
      {
        kind: "launch-options",
        appId: 620,
        gameName: "Portal 2",
      },
    ]);
  });

  it("unterdrückt Compat-Diffs wenn compatConfigStatus nicht available ist und Launch-Diffs wenn launchConfigStatus nicht available ist (INV-2)", async () => {
    const prevScan = scanResult({
      games: [
        game({
          appId: 620,
          compatTool: "proton_9",
          compatToolSource: "explicit",
          launchOptions: "a %command%",
        }),
      ],
      defaultCompatTool: "proton_9",
    });

    const compatUnavailable = await compareAndPersistScanSnapshot(
      await baselineCache(prevScan),
      scanResult({
        compatConfigStatus: "unreadable",
        launchConfigStatus: "available",
        defaultCompatTool: null,
        games: [
          game({
            appId: 620,
            compatTool: "unknown",
            compatToolSource: "unavailable",
            launchOptions: "b %command%",
          }),
        ],
      }),
      () => 2_000,
    );
    expect(compatUnavailable.state).toBe("compared");
    expect(compatUnavailable.changes).toEqual([
      { kind: "launch-options", appId: 620, gameName: "Game 620" },
    ]);

    const launchUnavailable = await compareAndPersistScanSnapshot(
      await baselineCache(prevScan),
      scanResult({
        compatConfigStatus: "available",
        launchConfigStatus: "ambiguous",
        defaultCompatTool: "proton_10",
        games: [
          game({
            appId: 620,
            compatTool: "proton_10",
            compatToolSource: "explicit",
            launchOptions: undefined,
          }),
        ],
      }),
      () => 2_000,
    );
    expect(launchUnavailable.state).toBe("compared");
    expect(launchUnavailable.changes).toEqual([
      { kind: "default-compat-tool", before: "proton_9", after: "proton_10" },
      {
        kind: "compat-tool",
        appId: 620,
        gameName: "Game 620",
        before: "proton_9",
        after: "proton_10",
      },
    ]);

    const bothUnavailable = await compareAndPersistScanSnapshot(
      await baselineCache(prevScan),
      scanResult({
        compatConfigStatus: "missing",
        launchConfigStatus: "missing",
        games: [game({ appId: 620 })],
      }),
      () => 2_000,
    );
    expect(bothUnavailable).toEqual({
      state: "config-unavailable",
      comparedAt: 1_000,
      changes: [],
    });
  });

  it("meldet beim Wechsel von environmentHash keine Schein-Diffs", async () => {
    const cache = await baselineCache(
      scanResult({
        steamRoot: "/home/alice/.steam",
        steamUserId: "111",
        games: [game({ appId: 620, compatTool: "proton_9", compatToolSource: "explicit" })],
      }),
    );

    const switched = await compareAndPersistScanSnapshot(
      cache,
      scanResult({
        steamRoot: "/home/alice/.steam",
        steamUserId: "222",
        games: [game({ appId: 620, compatTool: "proton_10", compatToolSource: "explicit" })],
      }),
      () => 2_000,
    );

    expect(switched).toEqual({
      state: "environment-changed",
      comparedAt: null,
      changes: [],
    });
  });

  it("meldet fehlende Spiele bei ausgehängter Library oder defekten Manifesten nicht als geändert", async () => {
    const cache = await baselineCache(
      scanResult({
        games: [
          game({ appId: 620, compatTool: "proton_9", compatToolSource: "explicit" }),
          game({ appId: 730, compatTool: "proton_9", compatToolSource: "explicit" }),
        ],
      }),
    );

    const partial = await compareAndPersistScanSnapshot(
      cache,
      scanResult({
        games: [game({ appId: 620, compatTool: "proton_9", compatToolSource: "explicit" })],
        skippedLibraries: [{ path: "/mnt/external", reason: "path-missing" }],
        manifestCounts: { read: 1, failed: 1 },
      }),
      () => 2_000,
    );

    expect(partial).toEqual({ state: "compared", comparedAt: 1_000, changes: [] });
  });

  it("Datenschutz: serialisierter Cache-String enthält weder Klartext-launchOptions noch steamRoot, steamUserId oder Spielnamen", async () => {
    const cache = memCache();
    const setSpy = vi.spyOn(cache, "set");
    const scan = scanResult({
      steamRoot: "/home/secret-user/.local/share/Steam",
      steamUserId: "76561198999999999",
      games: [
        game({
          appId: 620,
          name: "Top Secret Game Title",
          compatTool: "proton_9",
          compatToolSource: "explicit",
          launchOptions: "MY_SECRET_TOKEN=supersecret123 %command%",
        }),
      ],
    });

    await compareAndPersistScanSnapshot(cache, scan, () => 1_000);
    const serialized = await cache.get(SNAPSHOT_KEY);

    expect(setSpy).toHaveBeenCalledTimes(1);
    expect(setSpy).toHaveBeenCalledWith(SNAPSHOT_KEY, expect.any(String));
    expect(serialized).not.toBeNull();
    if (serialized === null) throw new Error("serialisierter snapshot fehlt");
    expect(serialized).not.toContain("MY_SECRET_TOKEN");
    expect(serialized).not.toContain("supersecret123");
    expect(serialized).not.toContain("/home/secret-user");
    expect(serialized).not.toContain("76561198999999999");
    expect(serialized).not.toContain("Top Secret Game Title");
    expect(serialized).toContain(expectedLaunchHash("MY_SECRET_TOKEN=supersecret123 %command%"));

    const parsed = JSON.parse(serialized) as CachedSnapshot;
    expect(parsed.environmentHash).toBe(expectedEnvironmentHash(scan.steamRoot, scan.steamUserId));
    expect(parsed.games["620"]?.launchOptionsHash).toBe(
      expectedLaunchHash("MY_SECRET_TOKEN=supersecret123 %command%"),
    );
  });

  it("degradiert bei defektem Cache-JSON sicher auf Baseline und bei Cache-IO-Fehler still auf unavailable", async () => {
    for (const raw of [null, "{kaputt", JSON.stringify({ v: 2 })]) {
      const invalidCache = memCache();
      if (raw !== null) await invalidCache.set(SNAPSHOT_KEY, raw);
      const result = await compareAndPersistScanSnapshot(invalidCache, scanResult(), () => 1_000);
      expect(result).toEqual({ state: "baseline", comparedAt: null, changes: [] });
      expect((await persistedSnapshot(invalidCache)).v).toBe(1);
    }

    const brokenCache = {
      async get() {
        throw new Error("read fail");
      },
      async set() {
        throw new Error("write fail");
      },
    };
    const unavailable = await compareAndPersistScanSnapshot(brokenCache, scanResult(), () => 1_000);
    expect(unavailable).toEqual({ state: "unavailable", comparedAt: null, changes: [] });

    await expect(
      recordOwnWriteInCache(brokenCache, "/steam", "123", { appId: 620, launchOptions: "x" }),
    ).resolves.toBeUndefined();
  });

  it("wendet einen globalen Standard-Patch nur auf nicht-explizite Spiele an", async () => {
    const scan = scanResult({
      steamRoot: "/home/alice/.steam",
      steamUserId: "123",
      defaultCompatTool: null,
      games: [
        game({
          appId: 620,
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
        game({ appId: 730, compatTool: "default", compatToolSource: "unavailable" }),
        game({ appId: 570, compatTool: "default", compatToolSource: "unavailable" }),
      ],
    });
    const cache = await baselineCache(scan);
    const setSpy = vi.spyOn(cache, "set");

    await recordOwnWritesInCache(cache, scan.steamRoot, scan.steamUserId, [
      { globalDefaultCompatTool: "proton_experimental" },
    ]);
    expect(setSpy).toHaveBeenCalledTimes(1);
    const snap = await persistedSnapshot(cache);
    expect(snap.defaultCompatTool).toBe("proton_experimental");
    expect(snap.games["620"]?.compatTool).toBe("GE-Proton9-27");
    expect(snap.games["620"]?.compatToolSource).toBe("explicit");
    expect(snap.games["730"]?.compatToolSource).toBe("default");
    expect(snap.games["570"]?.compatToolSource).toBe("default");

    await recordOwnWritesInCache(cache, scan.steamRoot, scan.steamUserId, [
      { globalDefaultCompatTool: null },
    ]);
    const removed = await persistedSnapshot(cache);
    expect(removed.defaultCompatTool).toBeNull();
    expect(removed.games["730"]?.compatToolSource).toBe("unavailable");
    expect(removed.games["620"]?.compatToolSource).toBe("explicit");
  });

  it("schreibt mehrere eigene Writes in genau einem Cache-Schreibvorgang", async () => {
    const scan = scanResult({
      steamRoot: "/home/alice/.steam",
      steamUserId: "123",
      games: [
        game({
          appId: 620,
          compatTool: "proton_9",
          compatToolSource: "explicit",
          launchOptions: "alt %command%",
        }),
        game({ appId: 730, compatTool: "default", compatToolSource: "default" }),
      ],
    });
    const cache = await baselineCache(scan);
    const setSpy = vi.spyOn(cache, "set");

    await recordOwnWritesInCache(cache, scan.steamRoot, scan.steamUserId, [
      { appId: 620, compatTool: { value: "GE-Proton9-27", source: "explicit" } },
      { appId: 730, launchOptions: "-novid" },
      { appId: 999, launchOptions: "unbekanntes Spiel" },
    ]);

    expect(setSpy).toHaveBeenCalledTimes(1);
    const snap = await persistedSnapshot(cache);
    expect(snap.games["620"]?.compatTool).toBe("GE-Proton9-27");
    expect(snap.games["730"]?.launchOptionsHash).toBe(expectedLaunchHash("-novid"));

    // kein Treffer im Snapshot → kein Schreibvorgang
    await recordOwnWritesInCache(cache, scan.steamRoot, scan.steamUserId, [
      { appId: 999, launchOptions: "unbekanntes Spiel" },
    ]);
    expect(setSpy).toHaveBeenCalledTimes(1);
  });

  it("serialisiert parallele recordOwnWritesInCache-Aufrufe ohne Patch-Verlust", async () => {
    const store = new Map<string, string>();
    const cache = {
      async get(k: string) {
        await Promise.resolve();
        return store.get(k) ?? null;
      },
      async set(k: string, v: string) {
        await Promise.resolve();
        store.set(k, v);
      },
    };
    const scan = scanResult({
      steamRoot: "/home/alice/.steam",
      steamUserId: "123",
      games: [
        game({ appId: 620, compatTool: "default", compatToolSource: "default" }),
        game({ appId: 730, launchOptions: undefined }),
      ],
    });
    await compareAndPersistScanSnapshot(cache, scan, () => 1_000);

    await Promise.all([
      recordOwnWriteInCache(cache, scan.steamRoot, scan.steamUserId, {
        appId: 620,
        compatTool: { value: "GE-Proton9-27", source: "explicit" },
      }),
      recordOwnWriteInCache(cache, scan.steamRoot, scan.steamUserId, {
        appId: 730,
        launchOptions: "-novid",
      }),
    ]);

    const snap = await persistedSnapshot(cache);
    expect(snap.games["620"]?.compatTool).toBe("GE-Proton9-27");
    expect(snap.games["730"]?.launchOptionsHash).toBe(expectedLaunchHash("-novid"));
  });

  it("überschreibt bei globalem Standard-Patch keine unbekannten Spiele bei unklarem compatConfigStatus", async () => {
    const scan = scanResult({
      steamRoot: "/home/alice/.steam",
      steamUserId: "123",
      compatConfigStatus: "unreadable",
      defaultCompatTool: null,
      games: [game({ appId: 730, compatTool: "unknown", compatToolSource: "unavailable" })],
    });
    const cache = await baselineCache(scan);

    await recordOwnWritesInCache(cache, scan.steamRoot, scan.steamUserId, [
      { globalDefaultCompatTool: "proton_experimental" },
    ]);

    const snap = await persistedSnapshot(cache);
    expect(snap.defaultCompatTool).toBe("proton_experimental");
    expect(snap.games["730"]?.compatTool).toBe("unknown");
    expect(snap.games["730"]?.compatToolSource).toBe("unavailable");
  });

  it("serialisiert compareAndPersistScanSnapshot mit recordOwnWriteInCache über dieselbe Queue (C7)", async () => {
    const store = new Map<string, string>();
    const holdOwnWrite = deferred<void>();
    let delayNextGet = false;
    const cache = {
      async get(key: string) {
        if (delayNextGet) {
          delayNextGet = false;
          await holdOwnWrite.promise;
        }
        return store.get(key) ?? null;
      },
      async set(key: string, value: string) {
        store.set(key, value);
      },
    };
    const initial = scanResult({
      steamRoot: "/home/alice/.steam",
      steamUserId: "123",
      games: [game({ appId: 620, compatTool: "proton_9", compatToolSource: "explicit" })],
    });
    await compareAndPersistScanSnapshot(cache, initial, () => 1_000);

    delayNextGet = true;
    const ownWrite = recordOwnWriteInCache(cache, initial.steamRoot, initial.steamUserId, {
      appId: 620,
      compatTool: { value: "GE-Proton9-27", source: "explicit" },
    });
    const afterRescan = scanResult({
      steamRoot: "/home/alice/.steam",
      steamUserId: "123",
      games: [game({ appId: 620, compatTool: "GE-Proton9-27", compatToolSource: "explicit" })],
    });
    const compareRun = compareAndPersistScanSnapshot(cache, afterRescan, () => 2_000);

    holdOwnWrite.resolve();
    await ownWrite;
    const diff = await compareRun;

    expect(diff.state).toBe("compared");
    expect(diff.changes).toEqual([]);
  });

  it("überspringt cache.set, wenn shouldPersist false liefert oder während cache.get kippt (C7)", async () => {
    const cache = memCache();
    const setSpy = vi.spyOn(cache, "set");
    const diff = await compareAndPersistScanSnapshot(cache, scanResult(), () => 1_000, {
      shouldPersist: () => false,
    });

    expect(setSpy).not.toHaveBeenCalled();
    expect(diff).toEqual({ state: "unavailable", comparedAt: null, changes: [] });

    let allow = true;
    const delayedCache = {
      async get(key: string) {
        const value = await cache.get(key);
        allow = false;
        return value;
      },
      set: cache.set,
    };
    const delayedDiff = await compareAndPersistScanSnapshot(
      delayedCache,
      scanResult(),
      () => 2_000,
      {
        shouldPersist: () => allow,
      },
    );

    expect(setSpy).not.toHaveBeenCalled();
    expect(delayedDiff).toEqual({ state: "unavailable", comparedAt: null, changes: [] });
  });
});
