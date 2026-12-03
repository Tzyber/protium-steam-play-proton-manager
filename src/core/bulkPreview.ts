// Reine Vorschau- und Payload-Berechnung für F3-Massenänderungen (INV-5: UI-frei).
// Die gesendeten Bulk-Einträge entstehen unmittelbar aus den geänderten
// Vorschauzeilen, sodass Anzeige und Schreibpayload nie auseinanderlaufen.

import { validAppId } from "./guards.js";
import type { CompatToolBulkEntry, LaunchOptionsBulkEntry } from "./ports.js";
import type { Game } from "./types.js";

/** Spiegel zu `MAX_BULK_WRITE_ENTRIES` in `src-tauri/src/commands/steam.rs`. */
export const MAX_BULK_WRITE_ENTRIES = 500;

export type BulkLaunchMode = "replace" | "append";

export interface BulkPreviewRow {
  appId: number;
  name: string;
  currentValue: string;
  nextValue: string;
  changed: boolean;
}

export interface CompatToolBulkPlan {
  rows: BulkPreviewRow[];
  entries: CompatToolBulkEntry[];
  changedCount: number;
}

export interface LaunchOptionsBulkPlan {
  rows: BulkPreviewRow[];
  entries: LaunchOptionsBulkEntry[];
  changedCount: number;
}

function uniqueValidGames(games: readonly Game[]): Game[] {
  const seen = new Set<number>();
  const result: Game[] = [];
  for (const game of games) {
    const appId = validAppId(game.appId);
    if (appId === null || seen.has(appId)) continue;
    seen.add(appId);
    result.push(game);
  }
  return result;
}

export function buildCompatToolBulkPlan(
  games: readonly Game[],
  toolName: string | null,
): CompatToolBulkPlan {
  const targetTool =
    toolName === null || toolName.trim() === "" || toolName === "default" ? null : toolName;
  const nextValue = targetTool ?? "default";
  const rows: BulkPreviewRow[] = [];
  const entries: CompatToolBulkEntry[] = [];

  for (const game of uniqueValidGames(games)) {
    const currentValue = game.compatTool;
    const changed = currentValue !== nextValue;
    rows.push({
      appId: game.appId,
      name: game.name,
      currentValue,
      nextValue,
      changed,
    });
    if (changed) {
      entries.push({ appId: game.appId, toolName: targetTool });
    }
  }

  return { rows, entries, changedCount: entries.length };
}

function computeNextLaunchOptions(
  currentValue: string,
  value: string,
  mode: BulkLaunchMode,
): string {
  if (mode === "replace") return value.trim().length === 0 ? "" : value;
  const addition = value.trim();
  if (addition.length === 0) return currentValue;
  const base = currentValue.trimEnd();
  return base.length > 0 ? `${base} ${addition}` : addition;
}

export function buildLaunchOptionsBulkPlan(
  games: readonly Game[],
  value: string,
  mode: BulkLaunchMode,
): LaunchOptionsBulkPlan {
  const rows: BulkPreviewRow[] = [];
  const entries: LaunchOptionsBulkEntry[] = [];

  for (const game of uniqueValidGames(games)) {
    const currentValue = game.launchOptions ?? "";
    const nextValue = computeNextLaunchOptions(currentValue, value, mode);
    const changed = nextValue !== currentValue;
    rows.push({
      appId: game.appId,
      name: game.name,
      currentValue,
      nextValue,
      changed,
    });
    if (changed) {
      entries.push({ appId: game.appId, launchOptions: nextValue });
    }
  }

  return { rows, entries, changedCount: entries.length };
}
