import { afterEach, describe, expect, it, vi } from "vitest";
import { enrichProtondb } from "../../../src/core/scan/protondb.js";
import type { Game } from "../../../src/core/types.js";
import { game as fixtureGame } from "../../support/factories";
import { buildFakeSteam, memCache } from "../../support/fakeSteam";

/** kurzform für die spiele dieses tests; die feldliste kommt aus der geteilten
 *  fabrik, damit neue pflichtfelder nicht hier nachgezogen werden. */
const game = (appId: number, library: string): Game => fixtureGame({ appId, library });

describe("enrichProtondb", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("mutiert Spiele seriell und setzt bei fehlendem Report unknown", async () => {
    const { root } = await buildFakeSteam();
    const games = [game(620, root), game(570, root)];
    const calls: number[] = [];
    const ports = {
      cache: memCache(),
      http: {
        async get(url: string) {
          const appId = Number(url.split("/").at(-1)?.replace(".json", ""));
          calls.push(appId);
          if (appId === 620) {
            return {
              status: 200,
              ok: true,
              text: JSON.stringify({
                tier: "gold",
                confidence: "strong",
                total: 120,
                trendingTier: "platinum",
              }),
              headers: {},
            };
          }
          return { status: 404, ok: false, text: "", headers: {} };
        },
      },
    };

    await enrichProtondb(ports, games, 0);

    expect(calls).toEqual([620, 570]);
    expect(games.map((candidate) => candidate.protonDb)).toEqual([
      { tier: "gold", confidence: "strong", total: 120, trendingTier: "platinum" },
      { tier: "unknown", confidence: "unknown" },
    ]);
  });

  it("schläft bei einem reinen Cache-Treffer nicht", async () => {
    const { root } = await buildFakeSteam();
    const games = [game(620, root), game(570, root), game(730, root)];
    const calls: number[] = [];
    const settled: number[] = [];
    const sleep = vi.fn(async (_ms: number) => {});
    const cache = memCache();
    for (const appId of [620, 570, 730]) {
      await cache.set(
        `protondb:${appId}`,
        JSON.stringify({ v: 2, tier: "gold", confidence: "strong", fetchedAt: Date.now() }),
      );
    }
    const ports = {
      cache,
      http: {
        async get(url: string) {
          calls.push(Number(url.split("/").at(-1)?.replace(".json", "")));
          return { status: 404, ok: false, text: "", headers: {} };
        },
      },
    };

    await enrichProtondb(ports, games, 150, {
      sleep,
      onSettled: (candidate) => settled.push(candidate.appId),
    });

    expect(calls).toEqual([]);
    expect(sleep).not.toHaveBeenCalled();
    expect(settled).toEqual([620, 570, 730]);
    expect(games.map((candidate) => candidate.protonDb)).toEqual([
      { tier: "gold", confidence: "strong" },
      { tier: "gold", confidence: "strong" },
      { tier: "gold", confidence: "strong" },
    ]);
  });

  it("schläft nach einem echten HTTP-Abruf weiter", async () => {
    const { root } = await buildFakeSteam();
    const games = [game(620, root), game(570, root), game(730, root)];
    const calls: number[] = [];
    const sleep = vi.fn(async (_ms: number) => {});
    const ports = {
      cache: memCache(),
      http: {
        async get(url: string) {
          const appId = Number(url.split("/").at(-1)?.replace(".json", ""));
          calls.push(appId);
          if (appId === 570) {
            return { status: 404, ok: false, text: "", headers: {} };
          }
          return {
            status: 200,
            ok: true,
            text: JSON.stringify({ tier: "silver", confidence: "strong" }),
            headers: {},
          };
        },
      },
    };

    await enrichProtondb(ports, games, 150, { sleep });

    expect(calls).toEqual([620, 570, 730]);
    expect(sleep.mock.calls).toEqual([[150], [150]]);
    expect(games.map((candidate) => candidate.protonDb)).toEqual([
      { tier: "silver", confidence: "strong" },
      { tier: "unknown", confidence: "unknown" },
      { tier: "silver", confidence: "strong" },
    ]);
  });

  it("stoppt vor dem ersten request, wenn der lauf stale ist", async () => {
    const { root } = await buildFakeSteam();
    const games = [game(620, root)];
    let calls = 0;
    let settled = 0;
    await enrichProtondb(
      {
        cache: memCache(),
        http: {
          async get() {
            calls++;
            return { status: 404, ok: false, text: "", headers: {} };
          },
        },
      },
      games,
      150,
      { shouldApply: () => false, onSettled: () => settled++ },
    );

    expect(calls).toBe(0);
    expect(settled).toBe(0);
    expect(games[0]?.protonDb).toBeNull();
  });

  it("stoppt nach der pause ohne zweiten request oder callback", async () => {
    vi.useFakeTimers();
    const { root } = await buildFakeSteam();
    const games = [game(620, root), game(570, root)];
    const calls: number[] = [];
    let active = true;
    const run = enrichProtondb(
      {
        cache: memCache(),
        http: {
          async get(url: string) {
            calls.push(Number(url.split("/").at(-1)?.replace(".json", "")));
            return { status: 404, ok: false, text: "", headers: {} };
          },
        },
      },
      games,
      150,
      { shouldApply: () => active, onSettled: () => (active = false) },
    );

    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(150);
    await run;

    expect(calls).toEqual([620]);
    expect(games[0]?.protonDb).toEqual({ tier: "unknown", confidence: "unknown" });
    expect(games[1]?.protonDb).toBeNull();
  });

  it("prüft den guard nach der antwort vor tiermutation", async () => {
    const { root } = await buildFakeSteam();
    const games = [game(620, root)];
    let checks = 0;
    let settled = 0;
    await enrichProtondb(
      {
        cache: memCache(),
        http: {
          async get() {
            return {
              status: 200,
              ok: true,
              text: JSON.stringify({ tier: "gold", confidence: "strong" }),
              headers: {},
            };
          },
        },
      },
      games,
      0,
      { shouldApply: () => checks++ === 0, onSettled: () => settled++ },
    );

    expect(games[0]?.protonDb).toBeNull();
    expect(settled).toBe(0);
    expect(checks).toBe(2);
  });

  it("überspringt lücken eines sparse-arrays statt die anreicherung abzubrechen (K-12)", async () => {
    const { root } = await buildFakeSteam();
    const games = new Array<Game>(3);
    games[1] = game(620, root);
    const settled: number[] = [];
    await enrichProtondb(
      {
        cache: memCache(),
        http: {
          async get() {
            return {
              status: 200,
              ok: true,
              text: JSON.stringify({ tier: "gold", confidence: "strong" }),
              headers: {},
            };
          },
        },
      },
      games,
      0,
      { onSettled: (candidate) => settled.push(candidate.appId) },
    );

    // alt: `return` an der lücke brach die ganze schleife ab, spiel 620 blieb leer.
    expect(settled).toEqual([620]);
    expect(games[1]?.protonDb).toEqual({ tier: "gold", confidence: "strong" });
  });

  it("überschreibt bei einzelnem Netzwerkfehler einen gesetzten Tier-Seed nicht mit unknown, bei no-report schon (C6)", async () => {
    const { root } = await buildFakeSteam();
    const seeded = fixtureGame({
      appId: 620,
      library: root,
      protonDb: { tier: "gold", confidence: "strong" },
    });
    const freshNull = game(570, root);
    const seededNoReport = fixtureGame({
      appId: 730,
      library: root,
      protonDb: { tier: "silver", confidence: "strong" },
    });
    await enrichProtondb(
      {
        cache: memCache(),
        http: {
          async get(url: string) {
            if (url.endsWith("/730.json")) return { status: 404, ok: false, text: "", headers: {} };
            return { status: 500, ok: false, text: "", headers: {} };
          },
        },
      },
      [seeded, freshNull, seededNoReport],
      0,
    );

    expect(seeded.protonDb).toEqual({ tier: "gold", confidence: "strong" });
    expect(freshNull.protonDb).toEqual({ tier: "unknown", confidence: "unknown" });
    expect(seededNoReport.protonDb).toEqual({ tier: "unknown", confidence: "unknown" });
  });

  it("stoppt HTTP nach 5 Fehlern in Folge, meldet Breaker einmalig und liest Rest nur noch aus Cache (C6)", async () => {
    const { root } = await buildFakeSteam();
    const games = [
      game(1, root),
      game(2, root),
      game(3, root),
      game(4, root),
      game(5, root),
      game(6, root),
      fixtureGame({
        appId: 7,
        library: root,
        protonDb: { tier: "silver", confidence: "strong" },
      }),
      game(8, root),
    ];
    const cache = memCache();
    await cache.set(
      "protondb:6",
      JSON.stringify({ v: 2, tier: "platinum", confidence: "strong", fetchedAt: Date.now() }),
    );
    const calls: number[] = [];
    const sleep = vi.fn(async (_ms: number) => {});
    let breakerCount = 0;

    await enrichProtondb(
      {
        cache,
        http: {
          async get(url: string) {
            calls.push(Number(url.split("/").at(-1)?.replace(".json", "")));
            throw new Error("offline");
          },
        },
      },
      games,
      150,
      {
        sleep,
        onBreakerTripped: () => {
          breakerCount += 1;
        },
      },
    );

    expect(calls).toEqual([1, 2, 3, 4, 5]);
    expect(breakerCount).toBe(1);
    expect(sleep).toHaveBeenCalledTimes(4);
    expect(games[5]?.protonDb).toEqual({ tier: "platinum", confidence: "strong" });
    expect(games[6]?.protonDb).toEqual({ tier: "silver", confidence: "strong" });
    expect(games[7]?.protonDb).toEqual({ tier: "unknown", confidence: "unknown" });
  });

  it("setzt Fehlerzähler bei Netzwerkerfolg zurück, aber NICHT bei reinem Cache-Treffer (C6)", async () => {
    const { root } = await buildFakeSteam();
    const games = [
      game(1, root),
      game(2, root),
      game(3, root),
      game(4, root), // Cache-Treffer -> darf Zähler 3 nicht zurücksetzen
      game(5, root),
      game(6, root), // HTTP-Fehler #5 -> Breaker muss auslösen
      game(7, root),
    ];
    const cache = memCache();
    await cache.set(
      "protondb:4",
      JSON.stringify({ v: 2, tier: "gold", confidence: "strong", fetchedAt: Date.now() }),
    );
    const calls: number[] = [];
    let tripped = 0;

    await enrichProtondb(
      {
        cache,
        http: {
          async get(url: string) {
            calls.push(Number(url.split("/").at(-1)?.replace(".json", "")));
            return { status: 500, ok: false, text: "", headers: {} };
          },
        },
      },
      games,
      0,
      { onBreakerTripped: () => (tripped += 1) },
    );

    expect(calls).toEqual([1, 2, 3, 5, 6]);
    expect(tripped).toBe(1);

    // Gegenprobe: echter HTTP-Erfolg (200 oder 404) setzt Zähler auf 0 zurück.
    const resetGames = [
      game(11, root),
      game(12, root),
      game(13, root),
      game(14, root), // 200 -> reset
      game(15, root),
      game(16, root),
      game(17, root),
      game(18, root), // 404 -> reset
      game(19, root),
    ];
    const resetCalls: number[] = [];
    let resetTripped = 0;
    await enrichProtondb(
      {
        cache: memCache(),
        http: {
          async get(url: string) {
            const id = Number(url.split("/").at(-1)?.replace(".json", ""));
            resetCalls.push(id);
            if (id === 14) {
              return {
                status: 200,
                ok: true,
                text: JSON.stringify({ tier: "gold", confidence: "strong" }),
                headers: {},
              };
            }
            if (id === 18) return { status: 404, ok: false, text: "", headers: {} };
            return { status: 502, ok: false, text: "", headers: {} };
          },
        },
      },
      resetGames,
      0,
      { onBreakerTripped: () => (resetTripped += 1) },
    );

    expect(resetCalls).toEqual([11, 12, 13, 14, 15, 16, 17, 18, 19]);
    expect(resetTripped).toBe(0);
  });
});
