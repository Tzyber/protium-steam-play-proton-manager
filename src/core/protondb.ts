import { isRecord, validNonNegativeInteger } from "./guards.js";
import type { Cache, Http } from "./ports.js";
import { asTier, type Tier } from "./types.js";

const TTL_MS = 7 * 24 * 60 * 60 * 1000;
const NOT_FOUND_TTL_MS = 24 * 60 * 60 * 1000;
const CACHE_VERSION = 2;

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

  // 404, Offline oder defekte Daten ergeben `null`; der Aufrufer setzt `unknown`.
  async getSummary(appId: number): Promise<ProtonDbSummary | null> {
    const key = `protondb:${appId}`;
    try {
      const cached = await this.cache.get(key);
      if (cached) {
        const entry: unknown = JSON.parse(cached);
        // shape-prüfung statt blindem cast (K-14): ein fremd geformter cache
        // oder ein alter v1-eintrag ohne v === 2 wird wie ein miss behandelt.
        if (isRecord(entry) && entry.v === CACHE_VERSION && typeof entry.fetchedAt === "number") {
          const ttl = entry.noReport === true ? NOT_FOUND_TTL_MS : TTL_MS;
          if (this.now() - entry.fetchedAt < ttl) {
            return entry.noReport === true
              ? { tier: "unknown", confidence: "unknown", fromCache: true }
              : {
                  tier: asTier(entry.tier),
                  confidence: typeof entry.confidence === "string" ? entry.confidence : "unknown",
                  ...parseOptionalSummaryFields(entry),
                  fromCache: true,
                };
          }
        }
      }
    } catch {
      // kaputt → wie cache-miss
    }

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
        return null;
      }
      if (!res.ok) return null;
      // ein Nicht-Objekt ist kein report, sondern nur JSON dieser form (INV-3);
      // ohne die prüfung würde aus einer zahl ein report mit tier "unknown".
      const body: unknown = JSON.parse(res.text);
      if (!isRecord(body)) return null;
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
      return { ...result, fromCache: false };
    } catch {
      return null; // netzwerkfehler → degradieren
    }
  }
}
