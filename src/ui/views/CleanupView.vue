<script setup lang="ts">
import { computed, nextTick, reactive, ref, watch } from "vue";
import CleanupActionBar from "../components/CleanupActionBar.vue";
import CleanupNotices from "../components/CleanupNotices.vue";
import OrphanPanel from "../components/OrphanPanel.vue";
import TrashPanel from "../components/TrashPanel.vue";
import { useSelection } from "../composables/useSelection";
import { logError } from "../diagnostics";
import { formatKnownBytes } from "../format";
import { t } from "../i18n";
import { bySizeDesc, formatSizeSummary } from "../sizeSummary";
import { useCleanupStore } from "../stores/cleanupStore";
import { useScanStore } from "../stores/scanStore";

const cleanup = useCleanupStore();
const scan = useScanStore();

// ---- tabs ----
// pro tab genau eine liste und genau eine leiste, die sich auf DIESE liste bezieht.
type Tab = "shaders" | "prefixes" | "trash";
const TABS: Tab[] = ["shaders", "prefixes", "trash"];
const tab = ref<Tab>("shaders");
const tabEls = ref<(HTMLButtonElement | null)[]>([]);

function setTabRef(el: unknown, i: number) {
  tabEls.value[i] = el instanceof HTMLButtonElement ? el : null;
}

/** pfeiltasten-navigation nach WAI-ARIA tabs-pattern */
function onTabKeydown(e: KeyboardEvent, i: number) {
  let next: number;
  if (e.key === "ArrowRight") next = (i + 1) % TABS.length;
  else if (e.key === "ArrowLeft") next = (i - 1 + TABS.length) % TABS.length;
  else if (e.key === "Home") next = 0;
  else if (e.key === "End") next = TABS.length - 1;
  else return;
  e.preventDefault();
  const target = TABS[next];
  if (!target) return;
  tab.value = target;
  nextTick(() => tabEls.value[next]?.focus());
}

// ---- verwaiste daten ----

const shadercacheOrphans = computed(() => [...cleanup.shadercacheOrphans].sort(bySizeDesc));
const compatdataOrphans = computed(() => [...cleanup.compatdataOrphans].sort(bySizeDesc));

const selected = reactive(new Set<string>());
const shaders = useSelection(() => shadercacheOrphans.value, { selected });
const prefixes = useSelection(() => compatdataOrphans.value, {
  selected,
  candidates: (entries) => entries.filter((entry) => !entry.potentialShortcut),
});
const trashSelection = useSelection(() => cleanup.trash);

// ---- ladepfad ----

/** quelle des aktuell angezeigten cleanup-snapshots. ein neuer library-scan
 *  verwirft den alten stand sofort und lädt nach seinem erfolgreichen ende
 *  genau einmal nach. */
let cleanupScanGeneration: number | null = null;

async function refreshCleanupForScan(generation: number) {
  await cleanup.scanOrphans();
  if (scan.status !== "done" || scan.scanGeneration !== generation || scan.result === null) return;
  await cleanup.scanTrash();
}

function resetCleanupForLibraryScan() {
  selected.clear();
  trashSelection.selected.clear();
  cleanup.resetForLibraryScan();
}

/** true, wenn die liste des aktuell gezeigten tabs nichts anzuzeigen hat. */
function currentTabIsEmpty(): boolean {
  if (tab.value === "shaders") return shadercacheOrphans.value.length === 0;
  if (tab.value === "prefixes") return compatdataOrphans.value.length === 0;
  return cleanup.trash.length === 0;
}

/** der EINZIGE ladepfad: mount, fortschritt und ergebnis laufen hier durch,
 *  damit kein zweiter pfad denselben zustand anders setzt (FR-1). */
watch(
  () => [scan.status, scan.scanGeneration, scan.result] as const,
  async ([status, generation, result]) => {
    if (status === "scanning") {
      cleanupScanGeneration = null;
      resetCleanupForLibraryScan();
      return;
    }
    if (status !== "done" || result === null) {
      if (status !== "idle") resetCleanupForLibraryScan();
      return;
    }
    if (cleanupScanGeneration === generation) return;
    cleanupScanGeneration = generation;
    await refreshCleanupForScan(generation);
    // nicht auf einem leeren tab landen; ein tab, den der nutzer bewusst
    // gewählt hat und der inhalt hat, bleibt stehen (FR-2).
    if (shadercacheOrphans.value.length || !currentTabIsEmpty()) return;
    if (compatdataOrphans.value.length) tab.value = "prefixes";
    else if (cleanup.trash.length) tab.value = "trash";
  },
  { immediate: true },
);

function displaySize(entries: readonly { sizeBytes?: number }[]): string {
  return formatSizeSummary(entries, formatKnownBytes);
}

/** auswahl des SICHTBAREN tabs, sonst stünde "0 ausgewählt", während in einer
 *  anderen liste 19 einträge markiert sind. */
const selectedHere = computed(() =>
  tab.value === "shaders" ? shaders.selectedEntries : prefixes.selectedEntries,
);
const selectedHereSize = computed(() => displaySize(selectedHere.value));
const deleteBlockedHere = computed(() =>
  cleanup.orphanDeleteBlocked(tab.value === "shaders" ? "shadercache" : "compatdata"),
);

async function confirmDeleteOrphans() {
  // der rescan läuft IM store (deleteOrphans), ein zweiter hier würde die
  // dort gesammelten löschfehler wieder zurücksetzen.
  await cleanup.deleteOrphans(selectedHere.value, 0, (paths) => {
    for (const path of paths) selected.delete(path);
  });
}

function deleteShadersAll() {
  // alle shader-caches leeren, selections-umweg unnötig: der store bestätigt
  // über den in-app-dialog (confirmStore).
  cleanup.deleteOrphansAll(shadercacheOrphans.value).catch((error: unknown) => {
    logError("Shader-Bereinigung fehlgeschlagen", error);
  });
}

const busy = computed(
  () => cleanup.scanning || cleanup.deleting.size > 0 || cleanup.restoring.size > 0,
);

// ---- papierkorb ----

const trashSelectedSize = computed(() => displaySize(trashSelection.selectedEntries));

const trashDeleting = ref(false);

async function restoreTrashEntry(entry: Parameters<typeof cleanup.restoreTrashEntry>[0]) {
  await cleanup.restoreTrashEntry(entry, (path) => {
    trashSelection.selected.delete(path);
  });
}

/** all: der „papierkorb leeren“-knopf (löscht alles, unabhängig von der
 *  auswahl); sonst nur die ausgewählten einträge. */
async function deleteTrashEntries(all: boolean) {
  trashDeleting.value = true;
  const onConfirmed = (paths: string[]) => {
    for (const path of paths) trashSelection.selected.delete(path);
  };
  try {
    if (all) {
      await cleanup.emptyTrash(onConfirmed);
    } else {
      await cleanup.deleteTrashEntries([...trashSelection.selectedEntries], 0, onConfirmed);
    }
  } finally {
    trashDeleting.value = false;
  }
}

const tabCount = (id: Tab) =>
  id === "shaders"
    ? shadercacheOrphans.value.length
    : id === "prefixes"
      ? compatdataOrphans.value.length
      : cleanup.trash.length;

const tabLabel = (id: Tab) =>
  id === "shaders"
    ? t("cleanup.shaderCaches")
    : id === "prefixes"
      ? t("cleanup.winePrefixes")
      : t("cleanup.trash");
</script>

<template>
  <section class="cv">
    <header class="bar">
      <div class="title">
        <span class="label">{{ t("cleanup.label") }}</span>
        <h1>{{ t("cleanup.orphanedData") }}</h1>
      </div>
      <button class="scan-btn" type="button" :disabled="busy" @click="cleanup.scanOrphans()">
        {{ cleanup.scanning ? t("cleanup.searching") : t("cleanup.searchButton") }}
      </button>
    </header>
    <div
        v-if="cleanup.ignoredMissingLibs.length && !cleanup.pathMissingLibs.length"
        class="ignored"
    >
        <span :title="cleanup.ignoredMissingLibs.join('\n')">
          {{ t("cleanup.ignoredMissingNote", { n: cleanup.ignoredMissingLibs.length }) }}
        </span>
      <button class="sel-all" type="button" @click="cleanup.unignoreMissingLibs()">
        {{ t("cleanup.ignoredMissingUndo") }}
      </button>
    </div>


    <div v-if="cleanup.error" class="hint" role="alert">{{ cleanup.error }}</div>

    <!-- tabs: eine liste sichtbar, eine aktionsleiste, kein endloses scrollen -->
    <div class="tabs" role="tablist" :aria-label="t('cleanup.tabsLabel')">
      <button
        v-for="(id, i) in TABS"
        :key="id"
        :ref="(el) => setTabRef(el, i)"
        type="button"
        class="tab"
        :class="{ on: tab === id }"
        role="tab"
        :id="`cv-tab-${id}`"
        :aria-selected="tab === id"
        :aria-controls="`cv-panel-${id}`"
        :tabindex="tab === id ? 0 : -1"
        @click="tab = id"
        @keydown="onTabKeydown($event, i)"
      >
        {{ tabLabel(id) }}
        <span class="tab-count">{{ tabCount(id) }}</span>
      </button>
    </div>

    <!-- alles zwischen kopf und aktionsleiste scrollt; leiste und tabs nicht -->
    <div class="scroller">
      <CleanupNotices :shortcut-hint="tab === 'prefixes'" />

      <!-- ---- shader-caches ---- -->
      <div
        v-show="tab === 'shaders'"
        :aria-busy="cleanup.scanning"
        id="cv-panel-shaders"
        class="panel"
        role="tabpanel"
        aria-labelledby="cv-tab-shaders"
        tabindex="0"
      >
        <OrphanPanel
          kind="shader"
          :entries="shadercacheOrphans"
          :selection="shaders"
          @toggle="shaders.toggle"
          @select-all="shaders.selectAll"
        />
      </div>

      <!-- ---- wine-prefixes ---- -->
      <div
        v-show="tab === 'prefixes'"
        :aria-busy="cleanup.scanning"
        id="cv-panel-prefixes"
        class="panel"
        role="tabpanel"
        aria-labelledby="cv-tab-prefixes"
        tabindex="0"
      >
        <OrphanPanel
          kind="prefix"
          :entries="compatdataOrphans"
          :selection="prefixes"
          @toggle="prefixes.toggle"
          @select-all="prefixes.selectAll"
        />
      </div>

      <!-- ---- papierkorb ---- -->
      <div
        v-show="tab === 'trash'"
        :aria-busy="cleanup.trashScanning"
        id="cv-panel-trash"
        class="panel"
        role="tabpanel"
        aria-labelledby="cv-tab-trash"
        tabindex="0"
      >
        <TrashPanel
          :selection="trashSelection"
          @toggle="trashSelection.toggle"
          @select-all="trashSelection.selectAll"
          @restore="restoreTrashEntry"
        />
      </div>

    </div>

    <CleanupActionBar
      :tab="tab"
      :selected-count="selectedHere.length"
      :selected-size="selectedHereSize"
      :total-tab-count="tabCount(tab)"
      :has-shaders="shadercacheOrphans.length > 0"
      :busy="busy"
      :delete-blocked-here="deleteBlockedHere"
      :trash-selected-count="trashSelection.selectedEntries.length"
      :trash-selected-size="trashSelectedSize"
      :trash-deleting="trashDeleting"
      @delete-shaders-all="deleteShadersAll"
      @confirm-delete-orphans="confirmDeleteOrphans"
      @delete-trash="deleteTrashEntries"
    />

  </section>
</template>

<style scoped>
/* die view füllt die höhe von .content (grid-item mit definierter höhe) und
   scrollt INTERN. dadurch ist die aktionsleiste ein echter footer statt
   position:sticky, sie sitzt immer am unteren rand, unabhängig davon wie kurz
   oder lang die liste ist, und kann keine zeile verdecken. */
.cv {
  display: flex; flex-direction: column;
  height: 100%; min-height: 0;
  min-width: 0; overflow-x: hidden;
  padding: var(--view-pad) 0 0;
}
.bar {
  flex: 0 0 auto;
  padding: 0 var(--view-pad);
}
.scroller {
  flex: 1; min-height: 0;
  overflow-y: auto; overflow-x: hidden;
  scrollbar-gutter: stable;
  padding: 0 var(--view-pad) var(--space-2);
}

.scan-btn {
  display: inline-flex; align-items: center; justify-content: center; min-height: var(--control-md);
  align-self: flex-start;
  background: var(--bg-2); color: var(--fg-1);
  border: 1px solid var(--line); border-radius: var(--r-sm);
  padding: var(--space-2) var(--space-4); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer;

}
.scan-btn:hover:not(:disabled) { color: var(--fg-0); border-color: var(--signal-dim); }
.scan-btn:disabled { opacity: 0.4; cursor: default; }
.scan-btn:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }


/* ---- tabs ---- */
.tabs {
  display: flex; gap: var(--space-2);
  padding: 0 var(--view-pad);
  border-bottom: 1px solid var(--line);
  margin-bottom: var(--space-1);
  flex: 0 0 auto;
}
.tab {
  display: flex; align-items: center; gap: var(--space-2);
  background: none; border: none; border-bottom: 2px solid transparent;
  color: var(--fg-2); cursor: pointer;
  /* großzügige trefferfläche statt kompakter reiter (a11y) */
  padding: var(--space-3) var(--space-4);
  font-family: var(--font-body); font-size: var(--text-lg); font-weight: 600;
  margin-bottom: -1px;
}
.tab:hover { color: var(--fg-1); }
.tab:focus-visible { outline: 2px solid var(--signal); outline-offset: -2px; border-radius: var(--r-sm); }
.tab.on { color: var(--fg-0); border-bottom-color: var(--signal); }
.tab-count {
  font-family: var(--font-mono); font-size: var(--text-sm); font-weight: 400;
  color: var(--fg-2); background: var(--bg-2);
  border: 1px solid var(--line); border-radius: var(--r-pill); padding: var(--space-1) var(--space-2);
}
.tab.on .tab-count { color: var(--fg-1); border-color: var(--signal-dim); }

.panel { padding-top: var(--space-3); }
.panel:focus-visible { outline: 2px solid var(--signal); outline-offset: 4px; border-radius: var(--r-sm); }

.ignored {
  display: flex; align-items: center; gap: var(--space-3);
  background: none; border: none; padding: 0 var(--view-pad);
  margin: calc(-1 * var(--space-1)) 0 var(--space-3);
  font-size: var(--text-md); color: var(--fg-2);
}
.ignored button {
  background: none; border: none; padding: 0;
  color: var(--signal); font-size: var(--text-md); cursor: pointer;
  text-decoration: underline; text-underline-offset: 3px;
}
.hint { color: var(--warning-text); font-family: var(--font-body); font-size: var(--text-md); padding: 0 var(--view-pad); margin-bottom: var(--space-3); }


</style>
