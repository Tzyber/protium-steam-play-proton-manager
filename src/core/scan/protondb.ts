import type { Ports } from "../ports.js";
import { PROTONDB_FAILURE_BREAKER, ProtonDbClient, type ProtonDbLookup } from "../protondb.js";
import type { Game } from "../types.js";

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

interface EnrichProtondbOptions {
  shouldApply?: () => boolean;
  onSettled?: (game: Game) => void;
  onBreakerTripped?: () => void;
  // option nur für den test (tests/core/scan/protondb.test.ts; K-13).
  sleep?: (ms: number) => Promise<void>;
}

/** wendet ein Lookup-Ergebnis auf das Spiel an; bei `failed` bleibt ein
 *  bereits vorgefülltes Tier (U5) erhalten statt mit `unknown` überschrieben
 *  zu werden (C6). Rückgabe: `true` genau dann, wenn ein gültiger Cache-Treffer vorlag. */
function applyProtonDbLookup(game: Game, lookup: ProtonDbLookup): boolean {
  if (lookup.kind === "summary") {
    const { summary } = lookup;
    game.protonDb = {
      tier: summary.tier,
      confidence: summary.confidence,
      ...(summary.total !== undefined ? { total: summary.total } : {}),
      ...(summary.trendingTier !== undefined ? { trendingTier: summary.trendingTier } : {}),
    };
    return summary.fromCache;
  }
  if (lookup.kind === "no-report") {
    game.protonDb = { tier: "unknown", confidence: "unknown" };
    return lookup.fromCache;
  }
  if (game.protonDb === null) {
    game.protonDb = { tier: "unknown", confidence: "unknown" };
  }
  return false;
}

export async function enrichProtondb(
  ports: Pick<Ports, "http" | "cache">,
  games: Game[],
  delayMs: number,
  options: EnrichProtondbOptions = {},
): Promise<void> {
  const client = new ProtonDbClient(ports.http, ports.cache);
  const shouldApply = options.shouldApply ?? (() => true);
  const pause = options.sleep ?? sleep;
  let consecutiveFailures = 0;
  let breakerTripped = false;

  for (let index = 0; index < games.length; index += 1) {
    if (!shouldApply()) return;
    const game = games[index];
    // sparse-arrays: eine lücke überspringen statt die ganze anreicherung zu beenden.
    if (!game) continue;

    const lookup: ProtonDbLookup = breakerTripped
      ? ((await client.getCachedSummary(game.appId)) ?? { kind: "failed" })
      : await client.getSummary(game.appId);
    if (!shouldApply()) return;

    const fromCache = applyProtonDbLookup(game, lookup);
    if (!breakerTripped) {
      if (lookup.kind === "failed") {
        consecutiveFailures += 1;
        if (consecutiveFailures >= PROTONDB_FAILURE_BREAKER) {
          breakerTripped = true;
          options.onBreakerTripped?.();
        }
      } else if (!fromCache) {
        // nur echter HTTP-Kontakt (200 oder 404) belegt Erreichbarkeit; Cache-Treffer
        // darf eine laufende Ausfallserie nicht verdecken (C6).
        consecutiveFailures = 0;
      }
    }

    options.onSettled?.(game);
    // Pause nur nach HTTP, solange der Breaker nicht ausgelöst hat.
    if (!breakerTripped && !fromCache && index + 1 < games.length && delayMs > 0) {
      await pause(delayMs);
      if (!shouldApply()) return;
    }
  }
}
