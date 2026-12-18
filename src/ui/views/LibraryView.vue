<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { filterAndSortGames } from "../../core/filter";
import type { Game } from "../../core/types";
import BulkConfigDialog from "../components/BulkConfigDialog.vue";
import FilterBar from "../components/FilterBar.vue";
import GameCard from "../components/GameCard.vue";
import GameDetailDrawer from "../components/GameDetailDrawer.vue";
import ScanCoveragePanel from "../components/ScanCoveragePanel.vue";
import { useSelection } from "../composables/useSelection";
import { logError } from "../diagnostics";
import { compatOptions as buildCompatOptions } from "../gameConfig";
import type { Key } from "../i18n";
import { t } from "../i18n";
import { ports } from "../ports";
import { useConfigStore } from "../stores/configStore";
import { useLibraryStore } from "../stores/libraryStore";
import type { ScanStatus } from "../stores/scanStore";
import { useScanStore } from "../stores/scanStore";

const scan = useScanStore();
const lib = useLibraryStore();
const config = useConfigStore();

const visible = computed(() =>
  filterAndSortGames(scan.games, {
    search: lib.search,
    sortKey: lib.sortKey,
    sortDir: lib.sortDir,
    tiers: lib.tierSet,
    compatTools: lib.compatToolSet,
    libraries: lib.librarySet,
    compatSource: lib.compatSource ?? undefined,
    protonCheckAppIds: lib.protonCheck ? scan.protonCheckAppIds : undefined,
    prefixDiffersAppIds: lib.prefixDiffers ? scan.prefixDiffersAppIds : undefined,
  }),
);

interface SelectableGame {
  path: string;
  game: Game;
}

const selectableGames = computed<SelectableGame[]>(() =>
  visible.value.map((entry) => ({ path: String(entry.appId), game: entry })),
);
const selection = useSelection(() => selectableGames.value);
const selectedGames = computed<Game[]>(() => selection.selectedEntries.map((entry) => entry.game));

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
    visible.value.length === 0 &&
    !(lib.prefixDiffers && (scan.status === "scanning" || scan.prefixMetaStatus === "loading")),
  (shouldReset) => {
    if (shouldReset && selectionMode.value) {
      selectionMode.value = false;
      selection.selected.clear();
    }
  },
);
/** "checking": erster/laufender Check; "unavailable": Check fehlgeschlagen (fail-closed). */
type SteamStatus = "checking" | "running" | "stopped" | "unavailable";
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

watch(
  () => selectedGames.value.length > 0,
  (hasSelection) => {
    if (hasSelection) {
      void refreshSteamStatus();
    } else {
      steamCheckSeq += 1;
      steamStatus.value = "checking";
    }
  },
);

watch(
  () => scan.scanGeneration,
  () => {
    if (selectedGames.value.length > 0) {
      void refreshSteamStatus();
    } else {
      steamCheckSeq += 1;
      steamStatus.value = "checking";
    }
  },
);

function onBulkApplied() {
  bulkDialogMode.value = null;
  selection.selected.clear();
  selectionMode.value = false;
}

// t() übersetzt beim rendern, der store hält keinen text. status und phase sind
// exhaustiv auf keys gemappt: ein neuer wert bricht den typecheck.
const STATUS_KEYS: Record<Exclude<ScanStatus, "scanning">, Key> = {
  idle: "status.ready",
  done: "status.ready",
  "not-found": "status.noSteamInstallation",
  error: "status.error",
};

const PHASE_KEYS: Record<"finding-steam" | "scanning-library", Key> = {
  "finding-steam": "status.findingSteam",
  "scanning-library": "status.scanningLibrary",
};

const baseStatusText = computed(() =>
  scan.status === "scanning"
    ? t(scan.scanPhase === "idle" ? "status.findingSteam" : PHASE_KEYS[scan.scanPhase])
    : t(STATUS_KEYS[scan.status]),
);

const visibleStatusText = computed(() =>
  scan.protonDbRemaining > 0
    ? t("library.protonDbRemaining", { n: scan.protonDbRemaining })
    : baseStatusText.value,
);
</script>

<template>
  <section class="library">
    <header class="bar">
      <div class="title">
        <span class="label">{{ t("library.label") }}</span>
        <h1>
          {{ visible.length }}
          <span class="unit">{{ t("library.gamesCount", { n: scan.games.length }) }}</span>
        </h1>
      </div>

      <div class="right">
        <span class="status">{{ visibleStatusText }}</span>
        <span class="sr-only" role="status" aria-live="polite" aria-atomic="true">{{ baseStatusText }}</span>
        <button class="rescan" type="button" :disabled="scan.status === 'scanning'" @click="scan.runScan()">
          {{ scan.status === "scanning" ? t("library.scanning") : t("library.rescan") }}
        </button>
      </div>
    </header>

    <ScanCoveragePanel />

    <FilterBar v-if="scan.games.length">
      <template v-if="visible.length" #actions>
        <button
          class="select-mode-btn"
          :class="{ on: selectionMode }"
          type="button"
          data-testid="bulk-mode-toggle"
          :aria-pressed="selectionMode"
          @click="toggleSelectionMode"
        >
          {{ selectionMode ? t("bulk.exitMode") : t("bulk.enterMode") }}
        </button>
      </template>
    </FilterBar>

    <div v-if="selectionMode && visible.length" class="bulk-bar" data-testid="bulk-action-bar">
      <div class="bulk-left">
        <button
          class="bulk-btn ghost"
          type="button"
          data-testid="bulk-select-all"
          :aria-pressed="selection.allSelected"
          @click="selection.selectAll()"
        >
          {{ selection.allSelected ? t("bulk.deselectAll") : t("bulk.selectAll") }}
        </button>
        <span class="bulk-count" aria-live="polite" data-testid="bulk-selected-count">
          {{ t("bulk.selectedCount", { n: selectedGames.length }) }}
        </span>
      </div>
      <div class="bulk-right">
        <span v-if="selectedGames.length > 0 && steamMessage" class="bulk-hint" role="status">
          {{ steamMessage }}
        </span>
        <span v-else-if="selectedGames.length > 0 && !hasSteamAccount" class="bulk-hint" role="status">
          {{ t("bulk.noSteamAccountHint") }}
        </span>
        <button
          class="bulk-btn"
          type="button"
          data-testid="bulk-compat-btn"
          :disabled="selectedGames.length === 0 || config.bulkWriting || steamBlocked"
          @click="bulkDialogMode = 'compat'"
        >
          {{ t("bulk.setCompatTool") }}
        </button>
        <button
          class="bulk-btn"
          type="button"
          data-testid="bulk-launch-btn"
          :disabled="selectedGames.length === 0 || !hasSteamAccount || config.bulkWriting || steamBlocked"
          @click="bulkDialogMode = 'launch'"
        >
          {{ t("bulk.editLaunchOptions") }}
        </button>
      </div>
    </div>

    <div v-if="scan.status === 'not-found'" class="empty">
      {{ t("library.noSteamFound") }}
    </div>
    <div v-else-if="scan.status === 'error'" class="empty err" role="alert">
      {{ t("library.errorPrefix", { error: scan.error ?? "" }) }}<button class="linklike" type="button" @click="scan.runScan()">{{ t("library.retryScan") }}</button>
    </div>
    <div v-else-if="scan.status === 'scanning' && !scan.games.length" class="empty">{{ t("library.scanningState") }}</div>
    <div v-else-if="!scan.games.length" class="empty">{{ t("library.noGames") }}</div>
    <div v-else-if="!visible.length" class="empty">
      {{ t("library.nothingFound") }}<button class="linklike" type="button" @click="lib.reset()">{{ t("library.resetFilter") }}</button>
    </div>

    <ul v-else class="grid">
      <li
        v-for="g in visible"
        :key="g.appId"
        class="grid-item"
        :class="{ selected: selection.selected.has(String(g.appId)) }"
      >
        <label v-if="selectionMode" class="card-select">
          <input
            class="card-select-input"
            data-testid="game-select-checkbox"
            type="checkbox"
            :checked="selection.selected.has(String(g.appId))"
            :aria-label="t('library.selectGame', { name: g.name })"
            @change="selection.toggle(String(g.appId))"
          />
          <span class="card-select-box" aria-hidden="true">
            <svg class="card-select-check" viewBox="0 0 16 16" fill="none" focusable="false">
              <path
                d="M3.5 8.5 6.5 11.5 12.5 4.5"
                stroke="currentColor"
                stroke-width="2.4"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
            </svg>
          </span>
        </label>
        <GameCard :game="g" />
      </li>
    </ul>

    <GameDetailDrawer />
    <BulkConfigDialog
      v-if="bulkDialogMode !== null"
      :mode="bulkDialogMode"
      :games="selectedGames"
      :compat-options="bulkCompatOptions"
      @close="bulkDialogMode = null"
      @applied="onBulkApplied"
      @steam-running="steamStatus = 'running'"
    />
  </section>
</template>

<style scoped>
.library {
  height: 100%;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-gutter: stable;
  /* gleicher kopfabstand wie Proton/Cleanup/Verlauf: sonst springt die
     titelzeile beim viewwechsel um 8px. */
  padding: var(--view-pad);
}

.bar {
  gap: var(--space-4);
}
.title .unit { color: var(--fg-2); font-family: var(--font-body); font-size: var(--text-lg); font-weight: 400; }

.right { position: relative; display: flex; align-items: center; gap: var(--space-3); }
.status { color: var(--fg-2); font-size: var(--text-md); }

.rescan {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-height: var(--control-md);
  background: var(--signal);
  color: var(--on-signal);
  border: none;
  border-radius: var(--r-sm);
  padding: var(--space-1) var(--space-3);
  font-family: var(--font-body);
  font-weight: 600;
  font-size: var(--text-lg);
  cursor: pointer;
  transition:
    background var(--dur-2) var(--ease-std),
    box-shadow var(--dur-2) var(--ease-std);
}
.rescan:hover:not(:disabled) { background: var(--signal-bright); box-shadow: 0 0 20px -4px var(--signal-glow); }
.rescan:disabled { opacity: 0.4; cursor: default; }

.select-mode-btn {
  background: var(--bg-2);
  border: 1px solid var(--line);
  color: var(--fg-1);
  border-radius: var(--r-sm);
  padding: var(--space-2) var(--space-3);
  font-family: var(--font-body);
  font-size: var(--text-sm);
  cursor: pointer;
  transition:
    border-color var(--dur-1) var(--ease-std),
    color var(--dur-1) var(--ease-std),
    background var(--dur-1) var(--ease-std);
}
.select-mode-btn:hover { color: var(--fg-0); border-color: var(--signal-dim); }
.select-mode-btn.on {
  color: var(--signal-bright);
  border-color: var(--signal);
  background: color-mix(in srgb, var(--signal) 14%, transparent);
}

.bulk-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2) var(--space-3);
  margin: 0 0 var(--space-3);
  padding: var(--space-2) var(--space-3);
  background: var(--bg-1);
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
}

.bulk-left,
.bulk-right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
}

.bulk-count {
  font-size: var(--text-xs);
  color: var(--fg-2);
}

.bulk-hint {
  font-size: var(--text-xs);
  color: var(--warning-text);
}

.bulk-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-height: var(--control-sm);
  padding: var(--space-1) var(--space-2);
  border: 1px solid var(--signal-dim);
  border-radius: var(--r-sm);
  background: color-mix(in srgb, var(--signal) 12%, transparent);
  color: var(--signal-bright);
  font-family: var(--font-body);
  font-size: var(--text-xs);
  font-weight: 600;
  cursor: pointer;
}

.bulk-btn.ghost {
  border-color: var(--line);
  background: transparent;
  color: var(--fg-1);
  font-weight: 500;
}

.bulk-btn:hover:not(:disabled) {
  border-color: var(--signal);
  color: var(--fg-0);
}

.bulk-btn:disabled {
  opacity: 0.4;
  cursor: default;
}

.bulk-btn:focus-visible {
  outline: 2px solid var(--signal);
  outline-offset: 2px;
}

.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  gap: var(--space-4);
  list-style: none;
  padding: 0;
  margin: 0;
}

.grid-item {
  display: grid;
  position: relative;
}

.grid-item.selected {
  outline: 2px solid var(--signal);
  outline-offset: 2px;
  border-radius: var(--r-md);
}

.card-select {
  position: absolute;
  top: var(--space-1);
  left: var(--space-1);
  z-index: 2;
  display: grid;
  place-items: center;
  padding: var(--space-1);
  cursor: pointer;
}

.card-select-input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  opacity: 0;
  cursor: pointer;
}

.card-select-input:focus-visible {
  outline: none;
}

.card-select-box {
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  border-radius: var(--r-sm);
  /* dunkle traegerflaeche plus aussenring: auf weissen wie schwarzen covern
     sichtbar (gegenstueck zu TierBadge). */
  background: color-mix(in srgb, var(--bg-0) 82%, transparent);
  border: 2px solid var(--fg-1);
  color: var(--on-signal);
  box-shadow:
    0 2px 8px color-mix(in srgb, var(--bg-0) 70%, transparent),
    0 0 0 1px color-mix(in srgb, var(--bg-0) 65%, transparent);
  transition:
    background-color var(--dur-1) var(--ease-std),
    border-color var(--dur-1) var(--ease-std);
}

.card-select-check {
  width: 14px;
  height: 14px;
  opacity: 0;
}

.card-select:hover .card-select-box {
  border-color: var(--signal-bright);
  background: var(--bg-0);
}

.card-select-input:focus-visible + .card-select-box {
  outline: 2px solid var(--signal);
  outline-offset: 2px;
}

.card-select-input:checked + .card-select-box {
  background: var(--signal);
  border-color: var(--signal);
}

.card-select-input:checked + .card-select-box .card-select-check {
  opacity: 1;
}

.card-select:hover .card-select-input:checked + .card-select-box {
  background: var(--signal-bright);
  border-color: var(--signal-bright);
}

.empty {
  padding: var(--space-7) 0;
  text-align: center;
  color: var(--fg-2);
  font-family: var(--font-body);
}
.empty.err { color: var(--danger-fg); }
.linklike { background: none; border: none; color: var(--signal-bright); cursor: pointer; font: inherit; text-decoration: underline; }
</style>
