// Lokalisiert die Backend-Konsequenzen für den destruktiven Bestätigungsdialog.
// Das Backend liefert in `DeleteConsequence` strukturierte Fakten (action,
// path, affectedAppIds); die Struktur wird hier vollständig auf i18n-Keys
// gemappt, ohne rohe Backend-Texte in die Oberfläche durchzureichen (A-09).
import type { PendingDeleteInfo } from "../core/ports";
import type { ToolPrefixEvidence } from "../core/prefixDrift";
import { pathBasename } from "./format";
import { t } from "./i18n";

export function formatGeRemoveMessage(
  pending: PendingDeleteInfo,
  prefixEvidence: ToolPrefixEvidence,
): string {
  const impactUnknown = pending.consequences.some((c) => c.impactUnknown === true);
  const explicitAppIds = new Set<number>();
  for (const consequence of pending.consequences) {
    for (const appId of consequence.affectedAppIds ?? []) {
      explicitAppIds.add(appId);
    }
  }
  const explicitLine = impactUnknown
    ? t("proton.removeExplicitMappingsUnknown")
    : t("proton.removeExplicitMappings", { n: explicitAppIds.size });
  const prefixLine = prefixEvidence.measured
    ? t("proton.prefixFormatCount", { n: prefixEvidence.matched })
    : t("proton.prefixFormatNotMeasured");
  return [
    ...localizeConsequences(pending),
    explicitLine,
    prefixLine,
    t("proton.removePrefixEvidenceBoundary"),
    t("proton.removeKeepsPrefixes"),
  ].join("\n");
}

export function localizeConsequences(
  pending: PendingDeleteInfo,
  targetName?: string | null,
): string[] {
  return pending.consequences.flatMap((c) => {
    switch (pending.targetType) {
      case "orphan": {
        const name =
          targetName ?? String(c.affectedAppIds?.[0] ?? pathBasename(pending.targetPath));
        if (c.action === "trash") return t("cleanup.consequenceMoveToTrash", { name });
        if (c.action === "permanentDelete") {
          return t("cleanup.consequencePermanentShadercache", { name });
        }
        break;
      }
      case "trash":
        return t("cleanup.consequenceTrashEntry", { name: pathBasename(c.path) });
      case "compatTool": {
        const affected = c.affectedAppIds ?? [];
        const name = pathBasename(c.path);
        // impactUnknown: die tool-VDF war nicht lesbar, die liste ist also
        // belegbar unvollständig. "leer" darf hier nicht als "keine" gelten;
        // die aktionszeile bleibt sichtbar.
        const lines =
          c.impactUnknown === true
            ? [
                t("cleanup.consequenceCompatTool", { name }),
                t("cleanup.consequenceCompatToolAppsUnknown", { name }),
              ]
            : [
                affected.length > 0
                  ? t("cleanup.consequenceCompatToolMapped", { name, n: affected.length })
                  : t("cleanup.consequenceCompatTool", { name }),
              ];
        return c.affectsGlobalDefault === true
          ? [...lines, t("cleanup.consequenceCompatToolGlobalDefault")]
          : lines;
      }
      case "extractLeftover":
        return t("cleanup.consequenceExtractLeftover", { name: pathBasename(c.path) });
      case "gamePrefix": {
        const name =
          targetName ?? String(c.affectedAppIds?.[0] ?? pathBasename(pending.targetPath));
        if (c.action === "trash") return t("cleanup.consequenceResetGamePrefix", { name });
        break;
      }
    }
    return t("cleanup.consequenceUnknownEntry", {
      name: pathBasename(c.path || pending.targetPath),
    });
  });
}
