// Lesende Compat-Tool-Regeln: Mapping aus config.vdf, Identität aus der
// tool-vdf und die eine usedBy-Regel. Bewusst getrennt vom Verzeichnis-Scan in
// `compat.ts`, hier steht nur Parsing und Zuordnung, dort Dateisystem und
// Größenmessung.

import type { CompatTool } from "./types.js";
import { childKeys, getVdfValue, parseVdfTokens, readMappingNames } from "./vdfRead.js";

/** appId → compat-tool-name (interner name, wie in config.vdf). */
export type CompatToolMapping = Map<number, string>;

/** nur tools mit nutzbarer VDF: ohne gültigen `internalName` löst Steam den
 *  ordner nicht im mapping auf, ein solches tool ist weder wählbar noch präsent. */
export function steamUsableTools(tools: readonly CompatTool[]): CompatTool[] {
  return tools.filter((tool) => tool.steamUsable);
}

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
  const tokens = parseVdfTokens(configVdfText);
  const out: CompatToolMapping = new Map();
  // Beide layout-pfade werden gelesen, in der reihenfolge von MAPPING_ROOTS.
  // Lesepfad ist first-wins: `readMappingNames` behält je AppID den ersten
  // kanonischen key (nur dezimalziffern ohne führende nullen, ausnahme "0") und
  // die erste zuordnung; die regel selbst lebt im leser, nicht hier. Der
  // löschpfad (delete_usage.rs:404-413) vereinigt beide layouts und kann deshalb
  // mehr apps nennen als diese anzeige zeigt; die divergence ist bewusst, weil
  // die anzeige dem first-wins-lesepfad folgt und nicht dem löschpfad.
  //
  // Dritte divergence: der schreibpfad (steam.rs `save_compat_tool`) kennt
  // weiterhin nur das klassische layout. Eine zuordnung, die ausschließlich im
  // flachen `Software`-dokument steht, wird hier also angezeigt, bleibt beim
  // speichern/entfernen dort aber unberührt: `remove_vdf_entry` findet den
  // klassischen pfad nicht und ist ein no-op, `set_vdf_value` patcht den
  // klassischen pfad (und legt ihn bei bedarf an), das flache dokument bleibt
  // unverändert. Auch diese divergence ist bewusst und hier nur dokumentiert,
  // nicht repariert, weil der schreibpfad ein eigener, konservativer pfad ist.
  for (const path of MAPPING_ROOTS) {
    readMappingNames(tokens, path, out);
  }
  return out;
}

// interner name (key) + display_name aus der tool-vdf; hasEntry=false signalisiert
// eine vdf ohne gültigen compat_tools-eintrag.
export function readToolVdf(
  text: string,
  fallbackName: string,
): { internalName: string; displayName: string; hasEntry: boolean } {
  let internalName = fallbackName;
  let displayName = fallbackName;
  const keys = childKeys(text, ["compatibilitytools", "compat_tools"]);
  // mehrere einträge machen die identität mehrdeutig; rust lehnt sie ebenso ab
  if (keys.length > 1) throw new Error("compat_tools must contain exactly one tool");
  const internal = keys[0];
  const hasEntry = Boolean(internal);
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
  return { internalName, displayName, hasEntry };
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
  tools: { internalName: string; usedBy: number[]; steamUsable: boolean }[],
  games: readonly { appId: number; compatTool: string }[],
): void {
  const mapping = games.map((game) => [game.appId, game.compatTool] as const);
  const installed = new Set(games.map((game) => game.appId));
  for (const tool of tools) {
    tool.usedBy = tool.steamUsable ? usedBy(tool.internalName, mapping, installed) : [];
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
