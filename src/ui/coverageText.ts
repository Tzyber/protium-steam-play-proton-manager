// Texte der Scan-Coverage: übersetzt die Warnungen und Statuswerte eines
// Scans in die Zeilen, die das Coverage-Panel zeigt. Reine Abbildung ohne
// Zustand, damit sie ohne gemountete View prüfbar bleibt (vorher lag der
// vierfach verschachtelte Switch in `LibraryView.vue`).

import type { ScanWarning, SkipReason } from "../core/types";
import { formatDetail } from "./formatError";
import { type Key, t } from "./i18n";

type LibraryWarning = Extract<ScanWarning, { type: "library" }>;
type CompatConfigWarning = Extract<ScanWarning, { type: "compat-config" }>;
type LaunchConfigWarning = Extract<ScanWarning, { type: "launch-config" }>;
type ManifestWarning = Extract<ScanWarning, { type: "manifest" }>;
type ToolWarning = Extract<ScanWarning, { type: "compat-tool" }>;

const LIBRARY_REASON: Record<SkipReason, Key> = {
  "path-missing": "library.coverageReasonPathMissing",
  "scope-failed": "library.coverageReasonScopeFailed",
  "read-failed": "library.coverageReasonReadFailed",
  unverified: "library.coverageReasonUnverified",
};

const CONFIG_REASON: Record<"missing" | "unreadable", Key> = {
  missing: "library.coverageReasonMissing",
  unreadable: "library.coverageReasonUnreadable",
};

const LAUNCH_REASON: Record<"missing" | "unreadable" | "selection-ambiguous", Key> = {
  missing: "library.coverageReasonMissing",
  unreadable: "library.coverageReasonUnreadable",
  "selection-ambiguous": "library.coverageReasonSelectionAmbiguous",
};

const MANIFEST_REASON: Record<ManifestWarning["reason"], Key> = {
  "invalid-filename": "library.coverageReasonInvalidFilename",
  unreadable: "library.coverageReasonUnreadable",
  "invalid-content": "library.coverageReasonInvalidContent",
  "appid-mismatch": "library.coverageReasonAppIdMismatch",
  duplicate: "library.coverageReasonDuplicate",
  "name-heuristic": "library.coverageReasonNameHeuristic",
};

const TOOL_REASON: Record<ToolWarning["reason"], Key> = {
  "path-identity": "library.coverageReasonPathIdentity",
  "directory-unreadable": "library.coverageReasonDirectoryUnreadable",
  symlink: "library.coverageReasonSymlink",
  "vdf-missing": "library.coverageReasonVdfMissing",
  "vdf-unreadable": "library.coverageReasonVdfUnreadable",
  "vdf-invalid": "library.coverageReasonVdfInvalid",
  "size-unreadable": "library.coverageReasonSizeUnreadable",
};

export function formatLibraryReason(reason: SkipReason): string {
  return t(LIBRARY_REASON[reason]);
}

export function formatConfigStatus(
  status: "available" | "missing" | "unreadable" | "ambiguous",
): string {
  switch (status) {
    case "available":
      return t("library.coverageStatusAvailable");
    case "missing":
      return t("library.coverageStatusMissing");
    case "unreadable":
      return t("library.coverageStatusUnreadable");
    case "ambiguous":
      return t("library.coverageStatusAmbiguous");
  }
}

/** Hängt eine geprüfte Detailklammer an; ein unbekannter Rohtext entfällt. */
function withDetail(base: string, ...parts: (string | undefined)[]): string {
  const shown = parts.filter((part): part is string => part !== undefined && part !== "");
  return shown.length === 0 ? base : `${base} · ${shown.join(" · ")}`;
}

function formatLibraryWarning(warning: LibraryWarning): string {
  return withDetail(
    t("library.coverageWarningLibrary", {
      path: warning.path,
      reason: t(LIBRARY_REASON[warning.reason]),
    }),
    formatDetail(warning.detail),
  );
}

function formatCompatConfigWarning(warning: CompatConfigWarning): string {
  return withDetail(
    t("library.coverageWarningConfig", {
      source: t("library.coverageCompatConfig"),
      reason: t(CONFIG_REASON[warning.reason]),
    }),
    formatDetail(warning.detail),
  );
}

function formatLaunchConfigWarning(warning: LaunchConfigWarning): string {
  const account = warning.steamUserId
    ? t("library.coverageLaunchAccount", { id: warning.steamUserId })
    : undefined;
  return withDetail(
    t("library.coverageWarningConfig", {
      source: t("library.coverageLaunchConfig"),
      reason: t(LAUNCH_REASON[warning.reason]),
    }),
    account,
    formatDetail(warning.detail),
  );
}

function formatManifestWarning(warning: ManifestWarning): string {
  return withDetail(
    t("library.coverageWarningManifest", {
      name: warning.manifestName,
      reason: t(MANIFEST_REASON[warning.reason]),
    }),
    formatDetail(warning.detail),
  );
}

function formatToolWarning(warning: ToolWarning): string {
  return withDetail(
    t("library.coverageWarningTool", {
      name: warning.toolName ?? warning.directory,
      directory: warning.directory,
      reason: t(TOOL_REASON[warning.reason]),
    }),
    formatDetail(warning.detail),
  );
}

export function formatWarning(warning: ScanWarning): string {
  switch (warning.type) {
    case "library":
      return formatLibraryWarning(warning);
    case "compat-config":
      return formatCompatConfigWarning(warning);
    case "launch-config":
      return formatLaunchConfigWarning(warning);
    case "manifest":
      return formatManifestWarning(warning);
    case "compat-tool":
      return formatToolWarning(warning);
  }
}

export type WarningGroupItem =
  | { kind: "single"; key: string; text: string }
  | { kind: "group"; key: string; summary: string; items: string[] };

function formatWarningGroupSummary(sample: ScanWarning, count: number): string {
  let sourceKey: Key;
  let reasonKey: Key;
  switch (sample.type) {
    case "library":
      sourceKey = "library.coverageLibraries";
      reasonKey = LIBRARY_REASON[sample.reason];
      break;
    case "compat-config":
      sourceKey = "library.coverageCompatConfig";
      reasonKey = CONFIG_REASON[sample.reason];
      break;
    case "launch-config":
      sourceKey = "library.coverageLaunchConfig";
      reasonKey = LAUNCH_REASON[sample.reason];
      break;
    case "manifest":
      sourceKey = "library.coverageManifests";
      reasonKey = MANIFEST_REASON[sample.reason];
      break;
    case "compat-tool":
      sourceKey = "library.coverageTools";
      reasonKey = TOOL_REASON[sample.reason];
      break;
  }
  return t("library.coverageWarningGroup", {
    source: t(sourceKey),
    reason: t(reasonKey),
    count,
  });
}

export function groupWarnings(
  prefix: string,
  warnings: readonly ScanWarning[],
): WarningGroupItem[] {
  const buckets = new Map<string, ScanWarning[]>();
  for (const warning of warnings) {
    const groupKey = `${warning.type}\0${warning.reason}`;
    const list = buckets.get(groupKey);
    if (list) list.push(warning);
    else buckets.set(groupKey, [warning]);
  }
  const result: WarningGroupItem[] = [];
  for (const [, items] of buckets) {
    const first = items[0];
    if (!first) continue;
    const key = `${prefix}-warning-${first.type}-${first.reason}`;
    if (items.length === 1) {
      result.push({ kind: "single", key, text: formatWarning(first) });
    } else {
      result.push({
        kind: "group",
        key,
        summary: formatWarningGroupSummary(first, items.length),
        items: items.map(formatWarning),
      });
    }
  }
  return result;
}
