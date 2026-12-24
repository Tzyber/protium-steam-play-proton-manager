// Texte der Scan-Coverage: übersetzt die Warnungen und Statuswerte eines
// Scans in die Zeilen, die das Coverage-Panel zeigt. Reine Abbildung ohne
// Zustand, damit sie ohne gemountete View prüfbar bleibt (vorher lag der
// vierfach verschachtelte Switch in `LibraryView.vue`).

import type { ScanWarning, SkipReason } from "../core/types";
import { formatDetail } from "./formatError";
import { type Key, t } from "./i18n";

const WARNING_REASON: Record<ScanWarning["reason"], Key> = {
  "path-missing": "library.coverageReasonPathMissing",
  "scope-failed": "library.coverageReasonScopeFailed",
  "read-failed": "library.coverageReasonReadFailed",
  unverified: "library.coverageReasonUnverified",
  missing: "library.coverageReasonMissing",
  unreadable: "library.coverageReasonUnreadable",
  "selection-ambiguous": "library.coverageReasonSelectionAmbiguous",
  "invalid-filename": "library.coverageReasonInvalidFilename",
  "invalid-content": "library.coverageReasonInvalidContent",
  "appid-mismatch": "library.coverageReasonAppIdMismatch",
  duplicate: "library.coverageReasonDuplicate",
  "name-heuristic": "library.coverageReasonNameHeuristic",
  "path-identity": "library.coverageReasonPathIdentity",
  "directory-unreadable": "library.coverageReasonDirectoryUnreadable",
  symlink: "library.coverageReasonSymlink",
  "vdf-missing": "library.coverageReasonVdfMissing",
  "vdf-unreadable": "library.coverageReasonVdfUnreadable",
  "vdf-invalid": "library.coverageReasonVdfInvalid",
  "size-unreadable": "library.coverageReasonSizeUnreadable",
};

const WARNING_SOURCE: Record<ScanWarning["type"], Key> = {
  library: "library.coverageLibraries",
  "compat-config": "library.coverageCompatConfig",
  "launch-config": "library.coverageLaunchConfig",
  manifest: "library.coverageManifests",
  "compat-tool": "library.coverageTools",
};

const CONFIG_STATUS: Record<"available" | "missing" | "unreadable" | "ambiguous", Key> = {
  available: "library.coverageStatusAvailable",
  missing: "library.coverageStatusMissing",
  unreadable: "library.coverageStatusUnreadable",
  ambiguous: "library.coverageStatusAmbiguous",
};

export function formatLibraryReason(reason: SkipReason): string {
  return t(WARNING_REASON[reason]);
}

export function formatConfigStatus(
  status: "available" | "missing" | "unreadable" | "ambiguous",
): string {
  return t(CONFIG_STATUS[status]);
}

/** Hängt eine geprüfte Detailklammer an; ein unbekannter Rohtext entfällt. */
function withDetail(base: string, ...parts: (string | undefined)[]): string {
  const shown = parts.filter((part): part is string => part !== undefined && part !== "");
  return shown.length === 0 ? base : `${base} · ${shown.join(" · ")}`;
}

export function formatWarning(warning: ScanWarning): string {
  switch (warning.type) {
    case "library":
      return withDetail(
        t("library.coverageWarningLibrary", {
          path: warning.path,
          reason: t(WARNING_REASON[warning.reason]),
        }),
        formatDetail(warning.detail),
      );
    case "compat-config":
      return withDetail(
        t("library.coverageWarningConfig", {
          source: t(WARNING_SOURCE["compat-config"]),
          reason: t(WARNING_REASON[warning.reason]),
        }),
        formatDetail(warning.detail),
      );
    case "launch-config": {
      const account = warning.steamUserId
        ? t("library.coverageLaunchAccount", { id: warning.steamUserId })
        : undefined;
      return withDetail(
        t("library.coverageWarningConfig", {
          source: t(WARNING_SOURCE["launch-config"]),
          reason: t(WARNING_REASON[warning.reason]),
        }),
        account,
        formatDetail(warning.detail),
      );
    }
    case "manifest":
      return withDetail(
        t("library.coverageWarningManifest", {
          name: warning.manifestName,
          reason: t(WARNING_REASON[warning.reason]),
        }),
        formatDetail(warning.detail),
      );
    case "compat-tool":
      return withDetail(
        t("library.coverageWarningTool", {
          name: warning.toolName ?? warning.directory,
          directory: warning.directory,
          reason: t(WARNING_REASON[warning.reason]),
        }),
        formatDetail(warning.detail),
      );
  }
}

export type WarningGroupItem =
  | { kind: "single"; key: string; text: string }
  | { kind: "group"; key: string; summary: string; items: string[] };

function formatWarningGroupSummary(sample: ScanWarning, count: number): string {
  return t("library.coverageWarningGroup", {
    source: t(WARNING_SOURCE[sample.type]),
    reason: t(WARNING_REASON[sample.reason]),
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
