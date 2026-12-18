import { describe, expect, it } from "vitest";
import { ProtonDbClient } from "../../src/core/protondb.js";
import { fakeHttp, memCache } from "../support/fakeSteam";

const summary = (tier: string, confidence = "strong", extra: Record<string, unknown> = {}) => ({
  status: 200,
  ok: true,
  text: JSON.stringify({ tier, confidence, ...extra }),
  headers: {},
});

const url = (id: number) => `https://www.protondb.com/api/v1/reports/summaries/${id}.json`;

describe("ProtonDbClient", () => {
  it("mappt gültigen tier + confidence", async () => {
    const c = new ProtonDbClient(fakeHttp({ [url(620)]: summary("gold") }), memCache());
    expect(await c.getSummary(620)).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "strong",
        fromCache: false,
      },
    });
  });

  it("cache-schreibfehler verwirft frischen report nicht", async () => {
    const cache = memCache();
    cache.set = async () => {
      throw new Error("disk voll");
    };
    const c = new ProtonDbClient(fakeHttp({ [url(620)]: summary("gold") }), cache);
    expect(await c.getSummary(620)).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "strong",
        fromCache: false,
      },
    });
  });

  it("kaputter cache → refetch statt fehler", async () => {
    let calls = 0;
    const cache = memCache();
    await cache.set("protondb:620", "{kaputt");
    const http = {
      async get() {
        calls++;
        return summary("gold");
      },
    };
    const c = new ProtonDbClient(http, cache);

    expect(await c.getSummary(620)).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "strong",
        fromCache: false,
      },
    });
    expect(calls).toBe(1);
  });

  it("404 → negativ gecacht für 24h und nach ablauf neu angefragt", async () => {
    let calls = 0;
    let now = 0;
    const http = {
      async get() {
        calls++;
        return { status: 404, ok: false, text: "", headers: {} };
      },
    };
    const c = new ProtonDbClient(http, memCache(), () => now);

    expect(await c.getSummary(1)).toEqual({ kind: "no-report", fromCache: false });
    expect(calls).toBe(1);

    now = 23 * 60 * 60 * 1000;
    expect(await c.getSummary(1)).toEqual({ kind: "no-report", fromCache: true });
    expect(calls).toBe(1);

    now = 25 * 60 * 60 * 1000;
    expect(await c.getSummary(1)).toEqual({ kind: "no-report", fromCache: false });
    expect(calls).toBe(2);
  });

  it("5xx und netzwerkfehler liefern failed und werden nicht negativ gecacht", async () => {
    let serverCalls = 0;
    const serverErrClient = new ProtonDbClient(
      {
        async get() {
          serverCalls++;
          return { status: 500, ok: false, text: "", headers: {} };
        },
      },
      memCache(),
    );
    expect(await serverErrClient.getSummary(620)).toEqual({ kind: "failed" });
    expect(await serverErrClient.getSummary(620)).toEqual({ kind: "failed" });
    expect(serverCalls).toBe(2);

    let throwCalls = 0;
    const throwClient = new ProtonDbClient(
      {
        async get() {
          throwCalls++;
          throw new Error("offline");
        },
      },
      memCache(),
    );
    expect(await throwClient.getSummary(620)).toEqual({ kind: "failed" });
    expect(await throwClient.getSummary(620)).toEqual({ kind: "failed" });
    expect(throwCalls).toBe(2);
  });

  it("werfender HTTP-Aufruf → failed (offline, INV-3)", async () => {
    const c = new ProtonDbClient(
      {
        async get() {
          throw new Error("offline");
        },
      },
      memCache(),
    );
    expect(await c.getSummary(620)).toEqual({ kind: "failed" });
  });

  it("ungültiges Antwort-JSON → failed (INV-3)", async () => {
    const c = new ProtonDbClient(
      fakeHttp({ [url(620)]: { status: 200, ok: true, text: "{kaputt", headers: {} } }),
      memCache(),
    );
    expect(await c.getSummary(620)).toEqual({ kind: "failed" });
  });

  it("JSON-array als antwort → failed (Nicht-Objekt zählt wie defekte daten, INV-3)", async () => {
    const c = new ProtonDbClient(
      fakeHttp({
        [url(620)]: {
          status: 200,
          ok: true,
          text: JSON.stringify([{ tier: "gold" }]),
          headers: {},
        },
      }),
      memCache(),
    );
    expect(await c.getSummary(620)).toEqual({ kind: "failed" });
  });

  it("JSON-zahl als antwort → failed (Nicht-Objekt zählt wie defekte daten, INV-3)", async () => {
    const c = new ProtonDbClient(
      fakeHttp({ [url(620)]: { status: 200, ok: true, text: "42", headers: {} } }),
      memCache(),
    );
    expect(await c.getSummary(620)).toEqual({ kind: "failed" });
  });

  it("nicht-string confidence → unknown", async () => {
    const c = new ProtonDbClient(
      fakeHttp({
        [url(620)]: {
          status: 200,
          ok: true,
          text: JSON.stringify({ tier: "gold", confidence: 42 }),
          headers: {},
        },
      }),
      memCache(),
    );
    expect(await c.getSummary(620)).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "unknown",
        fromCache: false,
      },
    });
  });

  it("unbekannter tier-string → 'unknown'", async () => {
    const c = new ProtonDbClient(fakeHttp({ [url(9)]: summary("diamond") }), memCache());
    const res = await c.getSummary(9);
    expect(res.kind === "summary" ? res.summary.tier : null).toBe("unknown");
  });

  it("cache-hit vermeidet zweiten http-call innerhalb TTL", async () => {
    let calls = 0;
    const http = {
      async get(_u: string) {
        calls++;
        return summary("platinum");
      },
    };
    const c = new ProtonDbClient(http, memCache());
    const first = await c.getSummary(570);
    const second = await c.getSummary(570);
    expect(first).toEqual({
      kind: "summary",
      summary: { tier: "platinum", confidence: "strong", fromCache: false },
    });
    expect(second).toEqual({
      kind: "summary",
      summary: { tier: "platinum", confidence: "strong", fromCache: true },
    });
    expect(calls).toBe(1);
  });

  it("vergifteter cache (tier evil) → normalizeTier → unknown (M4.2)", async () => {
    let calls = 0;
    const http = {
      async get() {
        calls++;
        return summary("platinum");
      },
    };
    const cache = memCache();
    await cache.set(
      "protondb:620",
      JSON.stringify({ v: 2, tier: "evil", confidence: "x", fetchedAt: 0 }),
    );
    const c = new ProtonDbClient(http, cache, () => 0); // TTL frisch

    const res = await c.getSummary(620);

    expect(res).toEqual({
      kind: "summary",
      summary: { tier: "unknown", confidence: "x", fromCache: true },
    });
    expect(calls).toBe(0); // cache-hit, aber validiert
  });

  it("übernimmt total und trendingTier und speichert Cache v2", async () => {
    const cache = memCache();
    let calls = 0;
    const http = {
      async get() {
        calls++;
        return summary("gold", "strong", { total: 42, trendingTier: "platinum" });
      },
    };
    const c = new ProtonDbClient(http, cache, () => 1_000);

    const fresh = await c.getSummary(620);
    expect(fresh).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "strong",
        total: 42,
        trendingTier: "platinum",
        fromCache: false,
      },
    });

    const raw = await cache.get("protondb:620");
    expect(raw).not.toBeNull();
    const parsed: unknown = JSON.parse(raw ?? "{}");
    expect(parsed).toMatchObject({
      v: 2,
      tier: "gold",
      confidence: "strong",
      total: 42,
      trendingTier: "platinum",
      fetchedAt: 1_000,
    });

    const cached = await c.getSummary(620);
    expect(cached).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "strong",
        total: 42,
        trendingTier: "platinum",
        fromCache: true,
      },
    });
    expect(calls).toBe(1);
  });

  it("lässt fehlendes oder ungültiges total strikt undefined (nie 0), erlaubt aber explizites 0", async () => {
    const invalidInputs: Array<Record<string, unknown>> = [
      {},
      { total: -1 },
      { total: 1.5 },
      { total: "42" },
      { total: null },
      { total: Number.MAX_SAFE_INTEGER + 1 },
    ];
    for (const extra of invalidInputs) {
      const c = new ProtonDbClient(
        fakeHttp({ [url(620)]: summary("gold", "strong", extra) }),
        memCache(),
      );
      const res = await c.getSummary(620);
      expect(res.kind === "summary" ? res.summary.total : undefined).toBeUndefined();
    }

    const zeroClient = new ProtonDbClient(
      fakeHttp({ [url(620)]: summary("gold", "strong", { total: 0 }) }),
      memCache(),
    );
    const zero = await zeroClient.getSummary(620);
    expect(zero.kind === "summary" ? zero.summary.total : undefined).toBe(0);
  });

  it("ignoriert ungültiges oder fehlendes trendingTier als undefined", async () => {
    for (const extra of [
      {},
      { trendingTier: "unknown" },
      { trendingTier: "diamond" },
      { trendingTier: 123 },
    ]) {
      const c = new ProtonDbClient(
        fakeHttp({ [url(620)]: summary("gold", "strong", extra) }),
        memCache(),
      );
      const res = await c.getSummary(620);
      expect(res.kind === "summary" ? res.summary.trendingTier : undefined).toBeUndefined();
    }
  });

  it("behandelt alte v1-Cache-Einträge ohne v: 2 als Cache-Miss und überschreibt sie mit v: 2", async () => {
    let calls = 0;
    const cache = memCache();
    await cache.set(
      "protondb:620",
      JSON.stringify({ tier: "silver", confidence: "strong", fetchedAt: 0 }),
    );
    const http = {
      async get() {
        calls++;
        return summary("gold", "strong", { total: 7, trendingTier: "platinum" });
      },
    };
    const c = new ProtonDbClient(http, cache, () => 100);

    const res = await c.getSummary(620);
    expect(calls).toBe(1);
    expect(res).toEqual({
      kind: "summary",
      summary: {
        tier: "gold",
        confidence: "strong",
        total: 7,
        trendingTier: "platinum",
        fromCache: false,
      },
    });
    const stored: unknown = JSON.parse((await cache.get("protondb:620")) ?? "{}");
    expect(stored).toMatchObject({ v: 2, total: 7, trendingTier: "platinum" });
  });

  it("validiert optionales total und trendingTier auch beim Lesen aus dem v2-Cache", async () => {
    const cache = memCache();
    await cache.set(
      "protondb:620",
      JSON.stringify({
        v: 2,
        tier: "gold",
        confidence: "strong",
        total: -5,
        trendingTier: "evil",
        fetchedAt: 0,
      }),
    );
    const c = new ProtonDbClient(fakeHttp({}), cache, () => 0);

    const res = await c.getSummary(620);
    expect(res).toEqual({
      kind: "summary",
      summary: { tier: "gold", confidence: "strong", fromCache: true },
    });
    expect(res.kind === "summary" ? res.summary.total : undefined).toBeUndefined();
    expect(res.kind === "summary" ? res.summary.trendingTier : undefined).toBeUndefined();
  });

  it("abgelaufener cache-eintrag → refetch", async () => {
    let calls = 0;
    const http = {
      async get() {
        calls++;
        return summary("silver");
      },
    };
    let t = 0;
    const c = new ProtonDbClient(http, memCache(), () => t);
    const fresh = await c.getSummary(730);
    t = 8 * 24 * 60 * 60 * 1000; // > 7 tage
    const expired = await c.getSummary(730);
    expect(fresh).toEqual({
      kind: "summary",
      summary: { tier: "silver", confidence: "strong", fromCache: false },
    });
    expect(expired).toEqual({
      kind: "summary",
      summary: { tier: "silver", confidence: "strong", fromCache: false },
    });
    expect(calls).toBe(2);
  });

  it("behandelt zukunfts-zeitstempel (clock skew) als cache-miss (C5)", async () => {
    const now = 10_000_000;
    let calls = 0;
    const cache = memCache();
    await cache.set(
      "protondb:620",
      JSON.stringify({ v: 2, tier: "silver", confidence: "strong", fetchedAt: now + 3_600_000 }),
    );
    const http = {
      async get() {
        calls++;
        return summary("gold");
      },
    };
    const c = new ProtonDbClient(http, cache, () => now);

    expect(await c.getCachedSummary(620)).toBeNull();
    expect(await c.getSummary(620)).toEqual({
      kind: "summary",
      summary: { tier: "gold", confidence: "strong", fromCache: false },
    });
    expect(calls).toBe(1);
  });

  it("getCachedSummary liest gültigen Cache ohne HTTP-Aufruf (C6)", async () => {
    const now = 1_000_000;
    let calls = 0;
    const cache = memCache();
    await cache.set(
      "protondb:620",
      JSON.stringify({ v: 2, tier: "gold", confidence: "strong", fetchedAt: now - 1000 }),
    );
    await cache.set(
      "protondb:570",
      JSON.stringify({
        v: 2,
        tier: "unknown",
        confidence: "unknown",
        fetchedAt: now - 1000,
        noReport: true,
      }),
    );
    const http = {
      async get() {
        calls++;
        return summary("platinum");
      },
    };
    const c = new ProtonDbClient(http, cache, () => now);

    expect(await c.getCachedSummary(620)).toEqual({
      kind: "summary",
      summary: { tier: "gold", confidence: "strong", fromCache: true },
    });
    expect(await c.getCachedSummary(570)).toEqual({ kind: "no-report", fromCache: true });
    expect(await c.getCachedSummary(730)).toBeNull();
    expect(calls).toBe(0);
  });
});
