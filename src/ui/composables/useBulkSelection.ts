import { computed, ref, watch } from "vue";
import type { Game } from "../../core/types";
import { logError } from "../diagnostics";
import { compatOptions as buildCompatOptions } from "../gameConfig";
import { t } from "../i18n";
import { ports } from "../ports";
import { useLibraryStore } from "../stores/libraryStore";
import { useScanStore } from "../stores/scanStore";
import { useSelection } from "./useSelection";

interface SelectableGame {
  path: string;
  game: Game;
}

/** "checking": erster/laufender Check; "unavailable": Check fehlgeschlagen (fail-closed). */
type SteamStatus = "checking" | "running" | "stopped" | "unavailable";

export function useBulkSelection(visible: () => readonly Game[]) {
  const scan = useScanStore();
  const lib = useLibraryStore();

  const selectableGames = computed<SelectableGame[]>(() =>
    visible().map((entry) => ({ path: String(entry.appId), game: entry })),
  );
  const selection = useSelection(() => selectableGames.value);
  const selectedGames = computed<Game[]>(() =>
    selection.selectedEntries.map((entry) => entry.game),
  );

  const hasSteamAccount = computed(() => Boolean(scan.result?.steamUserId));
  const bulkCompatOptions = computed(() => buildCompatOptions(scan.result, null));
  const bulkDialogMode = ref<"compat" | "launch" | null>(null);
  const selectionMode = ref(false);

  function toggleSelectionMode() {
    selectionMode.value = !selectionMode.value;
    if (!selectionMode.value) selection.selected.clear();
  }

  watch(
    () =>
      visible().length === 0 &&
      !(lib.prefixDiffers && (scan.status === "scanning" || scan.prefixMetaStatus === "loading")),
    (shouldReset) => {
      if (shouldReset && selectionMode.value) {
        selectionMode.value = false;
        selection.selected.clear();
      }
    },
  );

  const steamStatus = ref<SteamStatus>("checking");
  const steamMessage = computed(() =>
    steamStatus.value === "running"
      ? t("errors.codes.steamRunning")
      : steamStatus.value === "unavailable"
        ? t("errors.codes.steamCheckUnavailable")
        : null,
  );
  const steamBlocked = computed(() => steamStatus.value !== "stopped");
  let steamCheckSeq = 0;

  async function refreshSteamStatus() {
    const seq = ++steamCheckSeq;
    steamStatus.value = "checking";
    try {
      const running = await ports.system.isSteamRunning();
      if (seq === steamCheckSeq) steamStatus.value = running ? "running" : "stopped";
    } catch (e) {
      logError("Steam-Status für Bulk-Aktionen nicht prüfbar", e);
      if (seq === steamCheckSeq) steamStatus.value = "unavailable";
    }
  }

  function syncSteamStatus() {
    if (selectedGames.value.length > 0) {
      void refreshSteamStatus();
    } else {
      steamCheckSeq += 1;
      steamStatus.value = "checking";
    }
  }

  watch(() => selectedGames.value.length > 0, syncSteamStatus);
  watch(() => scan.scanGeneration, syncSteamStatus);

  function onBulkApplied() {
    bulkDialogMode.value = null;
    selection.selected.clear();
    selectionMode.value = false;
  }

  return {
    selection,
    selectedGames,
    hasSteamAccount,
    bulkCompatOptions,
    bulkDialogMode,
    selectionMode,
    toggleSelectionMode,
    steamStatus,
    steamMessage,
    steamBlocked,
    onBulkApplied,
  };
}
