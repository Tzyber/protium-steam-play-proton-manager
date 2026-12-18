import { isRecord, validNonNegativeInteger } from "./guards.js";
import type { Cache, Http } from "./ports.js";
import { asTier, type Tier } from "./types.js";

const TTL_MS = 7 * 24 * 60 * 60 * 1000;
const NOT_FOUND_TTL_MS = 24 * 60 * 60 * 1000;
const CACHE_VERSION = 2;

export const PROTONDB_FAILURE_BREAKER = 5;

// Spiegel zu PROTONDB_SUMMARY_PREFIX in http_get.rs (`www`, nicht Apex), sonst
// lehnt das Backend die URL ab. export nur für den spiegel-test
// (tests/security/github-capability.test.ts; Q-02)
export const PROTONDB_API_BASE = "https://www.protondb.com/api/v1/reports/summaries";

/** öffentliche protondb-seite eines spiels (reports mit OS/proton-version/text). */
export function protonDbAppUrl(appId: number): string {
  return `https://www.protondb.com/app/${appId}`;
}

interface CacheEntry {
  v: typeof CACHE_VERSION;
  tier: Tier;
  confidence: string;
  total?: number;
  trendingTier?: Tier;
  fetchedAt: number;
  noReport?: true;
}

interface ProtonDbSummary {
  tier: Tier;
  confidence: string;
  total?: number;
  trendingTier?: Tier;
  /** true nur bei einem gültigen Cache-Treffer, nie nach einem HTTP-Abruf. */
  fromCache: boolean;
}

export type ProtonDbLookup =
  | { kind: "summary"; summary: ProtonDbSummary }
  | { kind: "no-report"; fromCache: boolean }
  | { kind: "failed" };

type CachedProtonDbLookup = Exclude<ProtonDbLookup, { kind: "failed" }>;

function parseOptionalSummaryFields(source: Record<string, unknown>): {
  total?: number;
  trendingTier?: Tier;
} {
  const total = validNonNegativeInteger(source.total);
  const trending = asTier(source.trendingTier);
  return {
    ...(total !== null ? { total } : {}),
    ...(trending !== "unknown" ? { trendingTier: trending } : {}),
  };
}

export class ProtonDbClient {
  constructor(
    private http: Http,
    private cache: Cache,
    private now: () => number = Date.now,
  ) {}

  /** reiner cache-zugriff ohne netzwerk: liefert gültigen treffer oder null bei
   *  miss, ablauf, defekt oder zukunfts-zeitstempel (C5, C6). */
  async getCachedSummary(appId: number): Promise<CachedProtonDbLookup | null> {
    const key = `protondb:${appId}`;
    try {
      const cached = await this.cache.get(key);
      if (!cached) return null;
      const entry: unknown = JSON.parse(cached);
      // shape-prüfung statt blindem cast (K-14): ein fremd geformter cache
      // oder ein alter v1-eintrag ohne v === 2 wird wie ein miss behandelt.
      if (!isRecord(entry) || entry.v !== CACHE_VERSION || typeof entry.fetchedAt !== "number") {
        return null;
      }
      const ttl = entry.noReport === true ? NOT_FOUND_TTL_MS : TTL_MS;
      const age = this.now() - entry.fetchedAt;
      // negativer abstand = zeitstempel aus der zukunft (clock skew): wie miss behandeln (C5).
      if (!(age >= 0 && age < ttl)) return null;
      if (entry.noReport === true) {
        return { kind: "no-report", fromCache: true };
      }
      return {
        kind: "summary",
        summary: {
          tier: asTier(entry.tier),
          confidence: typeof entry.confidence === "string" ? entry.confidence : "unknown",
          ...parseOptionalSummaryFields(entry),
          fromCache: true,
        },
      };
    } catch {
      return null; // kaputt → wie cache-miss
    }
  }

  /** unterscheidet Report (`summary`), belegtes 404 (`no-report`) und
   *  Transport-/Server-/Parse-Fehler (`failed`) für den Failure-Breaker (C6). */
  async getSummary(appId: number): Promise<ProtonDbLookup> {
    const cached = await this.getCachedSummary(appId);
    if (cached !== null) return cached;

    const key = `protondb:${appId}`;
    try {
      const res = await this.http.get(`${PROTONDB_API_BASE}/${appId}.json`);
      if (res.status === 404) {
        const entry: CacheEntry = {
          v: CACHE_VERSION,
          tier: "unknown",
          confidence: "unknown",
          fetchedAt: this.now(),
          noReport: true,
        };
        try {
          await this.cache.set(key, JSON.stringify(entry));
        } catch {
          // cache-schreibfehler darf fehlenden report nicht als fehler melden
        }
        return { kind: "no-report", fromCache: false };
      }
      if (!res.ok) return { kind: "failed" };
      // ein Nicht-Objekt ist kein report, sondern nur JSON dieser form (INV-3);
      // ohne die prüfung würde aus einer zahl ein report mit tier "unknown".
      const body: unknown = JSON.parse(res.text);
      if (!isRecord(body)) return { kind: "failed" };
      const result = {
        tier: asTier(body.tier),
        confidence: typeof body.confidence === "string" ? body.confidence : "unknown",
        ...parseOptionalSummaryFields(body),
      };
      const entry: CacheEntry = { v: CACHE_VERSION, ...result, fetchedAt: this.now() };
      try {
        await this.cache.set(key, JSON.stringify(entry));
      } catch {
        // cache-schreibfehler darf frische daten nicht verwerfen
      }
      return { kind: "summary", summary: { ...result, fromCache: false } };
    } catch {
      return { kind: "failed" }; // netzwerkfehler → degradieren
    }
  }
}
