import type { SupportFacts } from "../core/support";
import { formatKnownBytes } from "./format";
import { type Key, t } from "./i18n";
import { tierText } from "./tier";

const CONFIG_STATUS_LABEL: Record<Exclude<SupportFacts["launchConfigStatus"], "available">, Key> = {
  missing: "support.statusMissing",
  unreadable: "support.statusUnreadable",
  ambiguous: "support.statusAmbiguous",
  // Der Eintrag ist erreichbar: `launchConfigStatus` umfasst neben den
  // ausgeschlossenen auch den Wert "unknown" (und ein defektes Scan-Ergebnis
  // kann ihn tragen). supportText.test.ts prüft `undefined` und erwartet
  // "unbekannt"/"unknown".
  unknown: "support.unknown",
};

const COVERAGE_LABEL: Record<SupportFacts["scanCoverage"], Key> = {
  complete: "support.coverageComplete",
  incomplete: "support.coverageIncomplete",
  limited: "support.coverageLimited",
};

const ASSIGNMENT_SOURCE_LABEL: Record<SupportFacts["compatToolSource"], Key> = {
  explicit: "support.assignmentExplicit",
  default: "support.assignmentDefault",
  unavailable: "support.assignmentUnavailable",
};

const TOOL_AVAILABILITY_LABEL: Record<SupportFacts["compatToolAvailability"], Key> = {
  available: "support.toolPresent",
  "not-recognized": "support.toolNotRecognized",
  unknown: "support.unknown",
};

const EXTERNAL_COMPATDATA_LINE: Record<SupportFacts["externalCompatdata"], Key> = {
  detected: "support.externalCompatdataDetected",
  "not-detected": "support.externalCompatdataNotDetected",
  unknown: "support.externalCompatdataUnknown",
};

const PRESENCE_LABEL: Record<SupportFacts["prefixPresence"], Key> = {
  present: "support.presencePresent",
  missing: "support.presenceMissing",
  unknown: "support.unknown",
};

function configStatusLabel(
  status: Exclude<SupportFacts["launchConfigStatus"], "available">,
): string {
  return t(CONFIG_STATUS_LABEL[status] ?? "support.unknown");
}

function footprintLine(facts: SupportFacts): string {
  const { status, sizeBytes } = facts.footprint;
  if (status === "complete" && sizeBytes !== undefined) {
    return t("support.footprintComplete", { size: formatKnownBytes(sizeBytes) });
  }
  if (status === "partial" && sizeBytes !== undefined) {
    return t("support.footprintPartial", { size: formatKnownBytes(sizeBytes) });
  }
  return t("support.footprintNotMeasured");
}

function cleanupLines(facts: SupportFacts): string[] {
  const cleanup = facts.cleanup;
  if (
    !cleanup.scanInProgress &&
    !cleanup.prefixUnavailable &&
    !cleanup.shaderUnavailable &&
    !cleanup.trashUnavailable &&
    !(cleanup.incompleteDeletionsCount !== null && cleanup.incompleteDeletionsCount > 0) &&
    !cleanup.incompleteDeletionsUnreadable
  ) {
    // eine sperre setzt immer eine der flaggen und läuft deshalb in den zweig
    // darunter; der library-befund bleibt von beiden unberührt.
    return [
      cleanup.coverageState === "unchecked"
        ? t("support.cleanupUnchecked")
        : t("support.cleanupNoFindings"),
    ];
  }
  const lines = [t("support.cleanupDisplayedState")];
  if (cleanup.scanInProgress) lines.push(t("support.cleanupCheckInProgress"));

  const blockedAreas: readonly [boolean, string][] = [
    [cleanup.prefixUnavailable, t("support.cleanupAreaPrefix")],
    [cleanup.shaderUnavailable, t("support.cleanupAreaShader")],
    [cleanup.trashUnavailable, t("support.cleanupAreaTrash")],
  ];
  let hasBlockade = false;
  for (const [blocked, area] of blockedAreas) {
    if (!blocked) continue;
    hasBlockade = true;
    lines.push(t("support.cleanupBlocked", { area }));
  }

  if (cleanup.incompleteDeletionsCount !== null && cleanup.incompleteDeletionsCount > 0) {
    lines.push(
      t("support.cleanupIncompleteDeletion", {
        n: cleanup.incompleteDeletionsCount,
      }),
    );
  } else {
    lines.push(t("support.cleanupIncompleteDeletionUnknown"));
  }
  if (cleanup.incompleteDeletionsUnreadable) {
    lines.push(t("support.cleanupClaimCheckIncomplete"));
  }
  if (!hasBlockade) lines.push(t("support.cleanupClearanceUnknown"));
  return lines;
}

export function formatSupportFacts(facts: SupportFacts, appVersion: string): string {
  const lines = [
    t("support.product", { version: appVersion }),
    t("support.appId", { value: facts.appId ?? t("support.unknown") }),
    t("support.library", { value: facts.library ?? t("support.unknown") }),
    "",
    t("support.scanCoverage", { state: t(COVERAGE_LABEL[facts.scanCoverage]) }),
  ];
  if (facts.compatConfigStatus !== "available") {
    lines.push(t("support.config", { status: configStatusLabel(facts.compatConfigStatus) }));
  }
  if (facts.launchConfigStatus !== "available") {
    lines.push(t("support.launchConfig", { status: configStatusLabel(facts.launchConfigStatus) }));
  }
  if (facts.scanCoverageCounts !== null) {
    lines.push(
      t("support.scanCoverageCounts", {
        read: facts.scanCoverageCounts.librariesRead,
        total: facts.scanCoverageCounts.librariesTotal,
        manifests: facts.scanCoverageCounts.manifestsFailed,
        tools: facts.scanCoverageCounts.toolsFailed,
      }),
    );
  }
  lines.push(
    t("support.assignedToolWithSource", {
      tool: facts.compatToolAlias ?? t("support.unknown"),
      source: t(ASSIGNMENT_SOURCE_LABEL[facts.compatToolSource]),
    }),
    t("support.toolAvailability", {
      status: t(TOOL_AVAILABILITY_LABEL[facts.compatToolAvailability]),
    }),
    facts.protonDbTier === "unknown"
      ? t("support.protonDbUnknown")
      : t("support.protonDb", { tier: tierText(facts.protonDbTier) }),
    footprintLine(facts),
    t("support.prefixPresence", { state: t(PRESENCE_LABEL[facts.prefixPresence]) }),
    t("support.shaderCachePresence", { state: t(PRESENCE_LABEL[facts.shaderCachePresence]) }),
    t(EXTERNAL_COMPATDATA_LINE[facts.externalCompatdata]),
    ...cleanupLines(facts),
    "",
    t("support.anonymized"),
  );
  return lines.join("\n");
}
