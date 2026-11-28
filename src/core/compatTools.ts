// Lesende Compat-Tool-Regeln: Mapping aus config.vdf, Identität aus der
// tool-vdf und die eine usedBy-Regel. Bewusst getrennt vom Verzeichnis-Scan in
// `compat.ts`, hier steht nur Parsing und Zuordnung, dort Dateisystem und
// Größenmessung.

import { parseSafeAppId } from "./guards.js";
import { childKeys, getVdfValue } from "./vdfRead.js";

/** appId → compat-tool-name (interner name, wie in config.vdf). */
export type CompatToolMapping = Map<number, string>;

/** Beide layouts, in denen Steam die zuordnung ablegt, in fester reihenfolge:
 *  das klassische `InstallConfigStore`-dokument und ein flaches `Software`-
 *  dokument. Die reihenfolge ist teil des vertrags, weil der erste treffer je
 *  AppID gewinnt. */
const MAPPING_ROOTS = [
  ["InstallConfigStore", "Software", "Valve", "Steam", "CompatToolMapping"],
  ["Software", "Valve", "Steam", "CompatToolMapping"],
] as const;

// Ein fehlender teilbaum ergibt eine leere Map; ungültiges VDF wirft.
export function parseCompatToolMapping(configVdfText: string): CompatToolMapping {
  const out: CompatToolMapping = new Map();
  // Beide layout-pfade werden gelesen, in der reihenfolge von MAPPING_ROOTS.
  // Lesepfad ist first-wins: `out.has(appId)` hält die erste zuordnung je
  // AppID fest. Der löschpfad (delete_usage.rs:404-413) vereinigt beide layouts
  // und kann deshalb mehr apps nennen als diese anzeige zeigt; die divergence
  // ist bewusst (P2/5.4).
  //
  // Dritte divergence: der schreibpfad (steam.rs `save_compat_tool`) kennt
  // weiterhin nur das klassische layout. Eine zuordnung, die ausschließlich im
  // flachen `Software`-dokument steht, wird hier also angezeigt, bleibt beim
  // speichern/entfernen dort aber unberührt: `remove_vdf_entry` findet den
  // klassischen pfad nicht und ist ein no-op, `set_vdf_value` patcht den
  // klassischen pfad (und legt ihn bei bedarf an), das flache dokument bleibt
  // unverändert. Auch diese divergence ist bewusst und hier nur dokumentiert,
  // nicht repariert (P2/5.4).
  for (const path of MAPPING_ROOTS) {
    for (const key of childKeys(configVdfText, path)) {
      // "0" ist die globale standard-zuordnung in Steam (scan/tools.ts liest
      // mapping.get(0)). Alle übrigen keys müssen sichere steam-app-ids sein:
      // eine reine ziffernprüfung hat keine obergrenze (400 ziffern ergeben in
      // Number() Infinity), parseSafeAppId prüft 1 <= id <= u32::MAX.
      const appId = key === "0" ? 0 : parseSafeAppId(key);
      if (appId === null || out.has(appId)) continue;
      const name = getVdfValue(configVdfText, [...path, key, "name"]);
      if (name && name.trim() !== "") out.set(appId, name);
    }
  }
  return out;
}

// interner name (key) + display_name aus der tool-vdf.
export function readToolVdf(
  text: string,
  fallbackName: string,
): { internalName: string; displayName: string } {
  let internalName = fallbackName;
  let displayName = fallbackName;
  const keys = childKeys(text, ["compatibilitytools", "compat_tools"]);
  // mehrere einträge machen die identität mehrdeutig; rust lehnt sie ebenso ab
  if (keys.length > 1) throw new Error("compat_tools must contain exactly one tool");
  const internal = keys[0];
  if (internal) {
    internalName = internal;
    const displayNameValue = getVdfValue(text, [
      "compatibilitytools",
      "compat_tools",
      internal,
      "display_name",
    ]);
    if (displayNameValue) displayName = displayNameValue;
  }
  return { internalName, displayName };
}

/** die eine usedBy-regel: appIds, die dem tool über das mapping zugeordnet und
 *  installiert sind. `mapping` kann der config.vdf-stand oder der
 *  in-memory-spielstand sein; beide quellen tragen dieselbe bedeutung. */
export function usedBy(
  toolName: string,
  mapping: Iterable<readonly [number, string]>,
  installedAppIds: ReadonlySet<number>,
): number[] {
  const found: number[] = [];
  for (const [appId, name] of mapping) {
    if (name === toolName && installedAppIds.has(appId)) found.push(appId);
  }
  return found;
}

/** dieselbe regel gegen den in-memory-spielstand: nach einem compat-tool-wechsel
 *  im drawer ist config.vdf auf disk schon aktuell, die scan-ergebnisse aber
 *  nicht neu gerechnet, sonst zeigt der proton-manager bis zum nächsten rescan
 *  stale spiele-zähler. */
export function recomputeToolUsedBy(
  tools: { internalName: string; usedBy: number[] }[],
  games: readonly { appId: number; compatTool: string }[],
): void {
  const mapping = games.map((game) => [game.appId, game.compatTool] as const);
  const installed = new Set(games.map((game) => game.appId));
  for (const tool of tools) {
    tool.usedBy = usedBy(tool.internalName, mapping, installed);
  }
}

/** Sortierte AppIDs aller Spiele mit expliziter Zuordnung zu einem der Namen
 *  (kanonischer Name oder Alias); der globale Standard zählt nicht mit. */
export function explicitUsedByForNames(
  names: readonly string[],
  games: readonly { appId: number; compatTool: string; compatToolSource: string }[],
): number[] {
  if (names.length === 0) return [];
  const nameSet = new Set(names);
  return games
    .filter((game) => game.compatToolSource === "explicit" && nameSet.has(game.compatTool))
    .map((game) => game.appId)
    .sort((a, b) => a - b);
}
