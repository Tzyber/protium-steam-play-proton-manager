import {
  availableBuiltinProtons,
  availableInstalledRuntimes,
  blocklistMappingNames,
} from "../blocklist.js";
import { listCompatTools } from "../compat.js";
import type { CompatToolMapping } from "../compatTools.js";
import { explicitUsedByForNames } from "../compatTools.js";
import { validNonNegativeInteger } from "../guards.js";
import { paths } from "../paths.js";
import type { DirectorySize, Ports } from "../ports.js";
import type {
  BuiltinProton,
  CompatTool,
  Game,
  InstalledRuntime,
  ReadFailedCounts,
  ScanWarning,
} from "../types.js";
import type { BlockedManifest } from "./games.js";

function resolveSafeInstallPath(
  manifest: BlockedManifest | undefined,
): { installdir: string; path: string } | null {
  if (!manifest?.installdir) return null;
  try {
    return {
      installdir: manifest.installdir,
      path: paths.gameInstallPath(manifest.library, manifest.installdir),
    };
  } catch {
    return null;
  }
}

function measuredSizeOrUndefined(entry: DirectorySize | undefined): number | undefined {
  if (entry?.status !== "measured") return undefined;
  return validNonNegativeInteger(entry.sizeBytes) ?? undefined;
}

export async function readCompatTools(
  fs: Ports["fs"],
  system: Ports["system"],
  steamRoot: string,
  mapping: CompatToolMapping,
  blockedAppIds: ReadonlySet<number>,
  games: Game[],
  systemCompatDirs: readonly string[],
  blockedManifests: ReadonlyMap<number, BlockedManifest> = new Map(),
): Promise<{
  compatToolsInstalled: CompatTool[];
  builtinProtonsInstalled: BuiltinProton[];
  runtimesInstalled: InstalledRuntime[];
  defaultCompatTool: string | null;
  compatToolCounts: ReadFailedCounts;
  warnings: ScanWarning[];
}> {
  const installedAppIds = new Set(games.map((g) => g.appId));
  const rawBuiltins = availableBuiltinProtons(blockedAppIds);
  const rawRuntimes = availableInstalledRuntimes(blockedAppIds);

  const resolvedByAppId = new Map<number, { installdir: string; path: string }>();
  const pathsToMeasure: string[] = [];
  const seenPaths = new Set<string>();
  const registerPath = (appId: number | undefined): void => {
    if (appId === undefined || resolvedByAppId.has(appId)) return;
    const resolved = resolveSafeInstallPath(blockedManifests.get(appId));
    if (!resolved) return;
    resolvedByAppId.set(appId, resolved);
    if (!seenPaths.has(resolved.path)) {
      seenPaths.add(resolved.path);
      pathsToMeasure.push(resolved.path);
    }
  };
  for (const builtin of rawBuiltins) registerPath(builtin.appId);
  for (const runtime of rawRuntimes) registerPath(runtime.appId);

  let measuredSizes: Record<string, DirectorySize> = {};
  if (pathsToMeasure.length > 0) {
    try {
      measuredSizes = await system.batchDirSizes(pathsToMeasure);
    } catch {
      measuredSizes = {};
    }
  }

  const builtinProtonsInstalled: BuiltinProton[] = rawBuiltins.map((builtin) => {
    const resolved = builtin.appId !== undefined ? resolvedByAppId.get(builtin.appId) : undefined;
    const sizeBytes = resolved ? measuredSizeOrUndefined(measuredSizes[resolved.path]) : undefined;
    const names =
      builtin.appId !== undefined ? blocklistMappingNames(builtin.appId) : [builtin.internalName];
    return {
      ...builtin,
      ...(resolved ? { installdir: resolved.installdir } : {}),
      ...(sizeBytes !== undefined ? { sizeBytes } : {}),
      usedBy: explicitUsedByForNames(names, games),
    };
  });

  const runtimesInstalled: InstalledRuntime[] = rawRuntimes.map((runtime) => {
    const resolved = resolvedByAppId.get(runtime.appId);
    const sizeBytes = resolved ? measuredSizeOrUndefined(measuredSizes[resolved.path]) : undefined;
    return {
      ...runtime,
      ...(resolved ? { installdir: resolved.installdir } : {}),
      ...(sizeBytes !== undefined ? { sizeBytes } : {}),
      usedBy: explicitUsedByForNames(blocklistMappingNames(runtime.appId), games),
    };
  });

  const defaultCompatTool = mapping.get(0) ?? null; // mapping[0] = globaler default
  const toolResult = await listCompatTools(
    fs,
    system,
    steamRoot,
    mapping,
    installedAppIds,
    systemCompatDirs,
  );
  return {
    compatToolsInstalled: toolResult.tools,
    builtinProtonsInstalled,
    runtimesInstalled,
    defaultCompatTool,
    compatToolCounts: toolResult.counts,
    warnings: toolResult.warnings,
  };
}
