// Reine Auswertung des Prefix-Formatstands gegen die konfigurierte
// Steam-Zuordnung (F1/F4, INV-5, Roadmap Abschnitt P). Unklare oder numerische
// Migrationsstrings werden niemals geraten.

import { hasExternalCompatdata } from "./footprint.js";
import { isManagedGeName } from "./geprotonNames.js";
import type { PrefixVersion } from "./ports.js";
import {
  type BuiltinProton,
  type CompatConfigStatus,
  type CompatTool,
  type Game,
  isCompatToolSentinel,
  type LaunchConfigStatus,
} from "./types.js";

export type PrefixDriftStatus = "match" | "differs" | "unknown";

export type PrefixDriftReason =
  | "matched"
  | "differs"
  | "external-compatdata"
  | "launch-config-unavailable"
  | "config-unavailable"
  | "prefix-missing"
  | "prefix-unreadable"
  | "prefix-unclear"
  | "unmappable-version"
  | "effective-tool-unknown";

export interface PrefixDriftResult {
  status: PrefixDriftStatus;
  /** Belegter Formatstand / Tool-Verzeichnisname (niemals Rohpfad). */
  observedLabel?: string;
  /** Aufgeloester interner Tool-Name, wenn eindeutig belegbar. */
  observedToolId?: string;
  reason: PrefixDriftReason;
}

export interface PrefixDriftInput {
  game: Pick<Game, "compatTool" | "compatToolSource" | "launchOptions">;
  prefixMeta: PrefixVersion | undefined;
  compatConfigStatus: CompatConfigStatus;
  launchConfigStatus: LaunchConfigStatus;
  defaultCompatTool: string | null;
  compatToolsInstalled: readonly Pick<CompatTool, "name" | "internalName" | "displayName">[];
  builtinProtonsInstalled: readonly Pick<
    BuiltinProton,
    "internalName" | "displayName" | "installdir"
  >[];
}

export interface ToolPrefixEvidence {
  matched: number;
  unknownCount: number;
  measured: boolean;
}

interface ResolvedObservedTool {
  observedToolId: string;
  observedLabel: string;
}

function resolveObservedTool(
  prefixMeta: PrefixVersion,
  compatToolsInstalled: readonly Pick<CompatTool, "name" | "internalName" | "displayName">[],
  builtinProtonsInstalled: readonly Pick<
    BuiltinProton,
    "internalName" | "displayName" | "installdir"
  >[],
): ResolvedObservedTool | null {
  const { toolDir, version } = prefixMeta;
  if (toolDir) {
    const installedTool = compatToolsInstalled.find((tool) => tool.name === toolDir);
    if (installedTool) {
      return {
        observedToolId: installedTool.internalName,
        observedLabel: installedTool.displayName,
      };
    }
    const builtin = builtinProtonsInstalled.find(
      (entry) => entry.installdir !== undefined && entry.installdir === toolDir,
    );
    if (builtin) {
      return {
        observedToolId: builtin.internalName,
        observedLabel: builtin.displayName,
      };
    }
    if (isManagedGeName(toolDir)) {
      return {
        observedToolId: toolDir,
        observedLabel: toolDir,
      };
    }
    return null;
  }

  if (version) {
    const exactCompat = compatToolsInstalled.find(
      (tool) => tool.name === version || tool.internalName === version,
    );
    if (exactCompat) {
      return {
        observedToolId: exactCompat.internalName,
        observedLabel: exactCompat.displayName,
      };
    }
  }
  return null;
}

function resolveEffectiveTool(
  game: Pick<Game, "compatTool" | "compatToolSource">,
  defaultCompatTool: string | null,
): string | null {
  if (
    game.compatToolSource === "explicit" &&
    game.compatTool.length > 0 &&
    !isCompatToolSentinel(game.compatTool)
  ) {
    return game.compatTool;
  }
  if (
    game.compatToolSource === "default" &&
    defaultCompatTool !== null &&
    defaultCompatTool.length > 0
  ) {
    return defaultCompatTool;
  }
  return null;
}

export function evaluatePrefixDrift(input: PrefixDriftInput): PrefixDriftResult {
  const {
    game,
    prefixMeta,
    compatConfigStatus,
    launchConfigStatus,
    defaultCompatTool,
    compatToolsInstalled,
    builtinProtonsInstalled,
  } = input;

  if (hasExternalCompatdata(game.launchOptions)) {
    return { status: "unknown", reason: "external-compatdata" };
  }
  if (launchConfigStatus !== "available") {
    return { status: "unknown", reason: "launch-config-unavailable" };
  }
  if (compatConfigStatus !== "available") {
    return { status: "unknown", reason: "config-unavailable" };
  }
  if (!prefixMeta) {
    return { status: "unknown", reason: "prefix-unclear" };
  }
  if (prefixMeta.state === "missing") {
    return { status: "unknown", reason: "prefix-missing" };
  }
  if (prefixMeta.state === "unreadable") {
    return { status: "unknown", reason: "prefix-unreadable" };
  }
  if (prefixMeta.state === "unclear") {
    return { status: "unknown", reason: "prefix-unclear" };
  }

  const observed = resolveObservedTool(prefixMeta, compatToolsInstalled, builtinProtonsInstalled);
  if (!observed) {
    const rawLabel = prefixMeta.toolDir ?? prefixMeta.version;
    return rawLabel
      ? { status: "unknown", observedLabel: rawLabel, reason: "unmappable-version" }
      : { status: "unknown", reason: "prefix-unclear" };
  }

  const effectiveTool = resolveEffectiveTool(game, defaultCompatTool);
  if (effectiveTool === null) {
    return {
      status: "unknown",
      observedLabel: observed.observedLabel,
      observedToolId: observed.observedToolId,
      reason: "effective-tool-unknown",
    };
  }

  const matches = observed.observedToolId === effectiveTool;
  return {
    status: matches ? "match" : "differs",
    observedLabel: observed.observedLabel,
    observedToolId: observed.observedToolId,
    reason: matches ? "matched" : "differs",
  };
}

/** Zaehlt fuer ein installiertes Compat-Tool die Spiele des aktuellen Scans,
 *  deren Prefix-Formatstand eindeutig auf dieses Tool zeigt (F4). Ohne
 *  abgeschlossene Messung bleibt `measured: false`, niemals ein stilles 0 (Q3). */
export function countPrefixesForTool(
  games: readonly Pick<Game, "appId" | "launchOptions">[],
  prefixMetaByAppId: Readonly<Record<number, PrefixVersion>>,
  compatToolsInstalled: readonly Pick<CompatTool, "name" | "internalName" | "displayName">[],
  builtinProtonsInstalled: readonly Pick<
    BuiltinProton,
    "internalName" | "displayName" | "installdir"
  >[],
  tool: Pick<CompatTool, "name" | "internalName">,
  measured: boolean,
): ToolPrefixEvidence {
  if (!measured) {
    return { matched: 0, unknownCount: games.length, measured: false };
  }

  let matched = 0;
  let unknownCount = 0;
  for (const game of games) {
    if (hasExternalCompatdata(game.launchOptions)) {
      unknownCount += 1;
      continue;
    }
    const meta = prefixMetaByAppId[game.appId];
    if (!meta) {
      unknownCount += 1;
      continue;
    }
    if (meta.state === "missing") continue;
    if (meta.state !== "ok") {
      unknownCount += 1;
      continue;
    }
    const observed = resolveObservedTool(meta, compatToolsInstalled, builtinProtonsInstalled);
    if (observed?.observedToolId === tool.internalName || meta.toolDir === tool.name) {
      matched += 1;
    } else if (!observed) {
      unknownCount += 1;
    }
  }
  return { matched, unknownCount, measured: true };
}
