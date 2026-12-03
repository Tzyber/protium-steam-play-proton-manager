// F6 Prefix-Reset im GameDetailDrawer: verschiebt das Spiel-Prefix über
// `runDeleteFlow` (DeleteTargetType::GamePrefix) reversibel in `.protium-trash`.

import { getCurrentScope, onScopeDispose, type Ref, ref, watch } from "vue";
import { paths } from "../../core/paths";
import type { Game } from "../../core/types";
import { localizeConsequences } from "../consequences";
import { logError } from "../diagnostics";
import { formatError } from "../formatError";
import { t } from "../i18n";
import { ports } from "../ports";
import { useConfirmStore } from "../stores/confirmStore";
import { runDeleteFlow } from "../stores/deleteFlow";
import { createPrefixContext, samePrefixContext } from "./usePrefixOpen";

type PrefixResetState = "idle" | "resetting" | "done" | "failed";

export function usePrefixReset(
  game: Readonly<Ref<Game | null>>,
  saving: Readonly<Ref<boolean>>,
  onAfterReset: (appId: number, library: string, scanGeneration: number) => void,
) {
  const { scan, context, disabledReason } = createPrefixContext(game, saving);
  const state = ref<PrefixResetState>("idle");
  const errorMessage = ref<string | null>(null);
  let activeRequestId = 0;

  watch(
    context,
    (current, previous) => {
      if (!samePrefixContext(current, previous)) {
        activeRequestId += 1;
        state.value = "idle";
        errorMessage.value = null;
      }
    },
    { flush: "sync" },
  );

  if (getCurrentScope()) {
    onScopeDispose(() => {
      activeRequestId += 1;
    });
  }

  async function reset(): Promise<void> {
    const current = game.value;
    const scanResult = scan.result;
    const confirm = useConfirmStore();
    if (
      !current ||
      !scanResult ||
      disabledReason.value ||
      state.value === "resetting" ||
      confirm.reserved ||
      confirm.busy
    ) {
      return;
    }

    const requestId = ++activeRequestId;
    const expectedGeneration = scan.scanGeneration;
    const isCurrent = () => requestId === activeRequestId;
    let settledFailure = false;

    await runDeleteFlow({
      items: [current],
      isCurrent,
      onReserve: () => {
        state.value = "resetting";
        errorMessage.value = null;
      },
      prepareItem: async (item) => {
        const pending = await ports.system.prepareDelete({
          targetType: "gamePrefix",
          path: paths.compatdataPath(item.library, item.appId),
          steamRoot: scanResult.steamRoot,
        });
        return {
          token: pending.token,
          descriptions: localizeConsequences(pending, item.name),
        };
      },
      onPrepareError: (_item, e) => {
        logError(`Prefix-Reset vorbereiten fehlgeschlagen (${current.appId})`, e);
        settledFailure = true;
        if (!isCurrent()) return;
        state.value = "failed";
        errorMessage.value = formatError(e);
      },
      buildDialog: (prepared) => ({
        title: t("drawer.prefixResetConfirmTitle"),
        confirmLabel: t("drawer.prefixResetConfirmAction"),
        message: [...prepared.flatMap((p) => p.descriptions), t("drawer.prefixResetWarning")].join(
          "\n",
        ),
      }),
      onExecuted: () => {
        onAfterReset(current.appId, current.library, expectedGeneration);
        if (!isCurrent()) return;
        state.value = "done";
      },
      onUnexpectedError: (e) => {
        logError(`Prefix-Reset fehlgeschlagen (${current.appId})`, e);
        settledFailure = true;
        if (!isCurrent()) return;
        state.value = "failed";
        errorMessage.value = formatError(e);
      },
      onCleanup: () => {
        if (!isCurrent()) return;
        if (!settledFailure && state.value === "resetting") {
          state.value = "idle";
        }
      },
    });
  }

  return { state, errorMessage, disabledReason, reset };
}
