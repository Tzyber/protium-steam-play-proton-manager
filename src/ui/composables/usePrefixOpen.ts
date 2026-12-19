import { computed, type Ref, shallowRef, watch } from "vue";
import { ProtiumError } from "../../core/errors";
import { errText, parseError } from "../../core/errtext";
import { hasExternalCompatdata } from "../../core/footprint";
import { isRecord } from "../../core/guards";
import type { Game } from "../../core/types";
import type { Key } from "../i18n";
import { ports } from "../ports";
import { sameContext } from "../sameContext";
import { useScanStore } from "../stores/scanStore";

const ERROR_KEYS = {
  "external-target": "drawer.prefixExternal",
  unchecked: "drawer.prefixUnchecked",
  "not-found": "drawer.prefixNotFound",
  unreadable: "drawer.prefixUnreadable",
  blocked: "drawer.prefixBlocked",
  "handler-unavailable": "drawer.prefixHandlerUnavailable",
} as const satisfies Record<string, Key>;
const FALLBACK_KEY: Key = "drawer.prefixBlocked";

function isErrorCode(value: unknown): value is keyof typeof ERROR_KEYS {
  return typeof value === "string" && Object.hasOwn(ERROR_KEYS, value);
}

// "external-target" und "unchecked" stehen nicht in CODE_KINDS (errtext.ts)
// und würden von parseError sonst auf "unknown" abgebildet. Objekt-Codes von
// Nicht-Error-Objekten ({ code, detail }) und ProtiumError gehen vor; für
// Strings/Errors folgt nach parseError ein Präfix-Match auf dem Rohtext.
function extractErrorCode(error: unknown): keyof typeof ERROR_KEYS | null {
  if (
    (!(error instanceof Error) || error instanceof ProtiumError) &&
    isRecord(error) &&
    isErrorCode(error.code)
  ) {
    return error.code;
  }
  const parsed = parseError(error).code;
  if (isErrorCode(parsed)) return parsed;
  const rawCode = /^([a-z][a-z0-9-]*)(?::\s*[\s\S]*)?$/.exec(errText(error).trim())?.[1];
  return isErrorCode(rawCode) ? rawCode : null;
}

type PrefixOpenState = "idle" | "opening" | "opened" | "failed";

interface PrefixResult {
  state: Exclude<PrefixOpenState, "idle">;
  errorKey: Key;
}

/** alles, was die offene anfrage fachlich bindet: ändert sich eines davon,
 *  gehört ihre antwort nicht mehr hierher. */
interface PrefixOpenContext {
  appId: number | undefined;
  library: string | undefined;
  launchOptions: string | undefined;
  scanGeneration: number;
  status: string;
  launchConfigStatus: string | undefined;
  saving: boolean;
}

export const samePrefixContext = sameContext<PrefixOpenContext>([
  "appId",
  "library",
  "launchOptions",
  "scanGeneration",
  "status",
  "launchConfigStatus",
  "saving",
]);

export function createPrefixContext(
  game: Readonly<Ref<Game | null>>,
  saving: Readonly<Ref<boolean>>,
) {
  const scan = useScanStore();
  const context = computed<PrefixOpenContext>(() => ({
    appId: game.value?.appId,
    library: game.value?.library,
    launchOptions: game.value?.launchOptions,
    scanGeneration: scan.scanGeneration,
    status: scan.status,
    launchConfigStatus: scan.result?.launchConfigStatus,
    saving: saving.value,
  }));
  const disabledReason = computed<Key | null>(() => {
    if (!game.value || !scan.result || scan.status !== "done") return "drawer.prefixScanPending";
    if (saving.value) return "drawer.prefixSaving";
    if (scan.result.launchConfigStatus !== "available") {
      return "drawer.prefixUnchecked";
    }
    return hasExternalCompatdata(game.value.launchOptions) ? "drawer.prefixExternal" : null;
  });
  return { scan, context, disabledReason };
}

export function usePrefixOpen(game: Readonly<Ref<Game | null>>, saving: Readonly<Ref<boolean>>) {
  const { context, disabledReason } = createPrefixContext(game, saving);
  const result = shallowRef<PrefixResult | null>(null);
  const state = computed<PrefixOpenState>(() => result.value?.state ?? "idle");
  const errorKey = computed<Key>(() => result.value?.errorKey ?? FALLBACK_KEY);
  // sync: auch A/B/A innerhalb eines Ticks macht die alte Anfrage dauerhaft
  // ungültig, weil jeder wechsel die offene anfrage aus dem slot nimmt.
  watch(
    context,
    (current, previous) => {
      if (!samePrefixContext(current, previous)) result.value = null;
    },
    { flush: "sync" },
  );

  async function open(): Promise<void> {
    const current = game.value;
    if (!current || disabledReason.value || state.value === "opening") return;
    const request: PrefixResult = { state: "opening", errorKey: FALLBACK_KEY };
    result.value = request;
    let settled: PrefixResult = { ...request, state: "opened" };
    try {
      await ports.system.openPrefixFolder(current.library, current.appId);
    } catch (error) {
      const code = extractErrorCode(error);
      settled = {
        ...settled,
        state: "failed",
        errorKey: code ? ERROR_KEYS[code] : FALLBACK_KEY,
      };
    }
    // Nur die noch ausstehende Anfrage darf ihr Ergebnis eintragen.
    if (result.value === request) {
      result.value = settled;
    }
  }

  return { state, errorKey, disabledReason, open };
}
