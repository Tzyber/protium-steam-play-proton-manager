<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from "vue";
import { type SortKey, TIER_ORDER } from "../../core/filter";
import { pathBasename } from "../format";
import { t } from "../i18n";
import { useLibraryStore } from "../stores/libraryStore";
import { useScanStore } from "../stores/scanStore";
import { tierName, tierTone } from "../tier";

const scan = useScanStore();
const lib = useLibraryStore();

const filtersOpen = ref(lib.activeFilterCount > 0);
watch(
  () => lib.activeFilterCount,
  (next, prev) => {
    if (next > 0 && prev === 0) filtersOpen.value = true;
  },
);

// labels via t(), bei locale-wechsel bleibt die sort-auswahl dieselbe
// (key-basiert), nur das label ändert sich.
const SORTS = computed(() => [
  { key: "name" as const, label: t("filter.sortName") },
  { key: "size" as const, label: t("filter.sortSize") },
  { key: "tier" as const, label: t("filter.sortTier") },
  { key: "lastPlayed" as const, label: t("filter.sortLastPlayed") },
]);

const sortGroupRef = ref<HTMLElement | null>(null);
// der gruppenname der radiogroup kommt aus dem sichtbaren label: eine id pro
// instanz (useId) statt eines zweiten textes im aria-label, der bei jeder
// übersetzung doppelt gepflegt werden müsste.
const sortLabelId = `filter-sort-label-${useId()}`;

function arrowStep(key: string): number | undefined {
  if (key === "ArrowRight" || key === "ArrowDown") return 1;
  if (key === "ArrowLeft" || key === "ArrowUp") return -1;
  return undefined;
}

// die sortierung ist eine einfache auswahl: pfeiltasten wechseln auswahl und
// fokus, klick sowie enter/leertaste behalten die sortier-umkehr des klicks.
// ein wechsel auf den bereits aktiven key darf die richtung nicht umdrehen.
function onSortKeydown(event: KeyboardEvent, index: number): void {
  const step = arrowStep(event.key);
  if (step === undefined) return;
  event.preventDefault();
  const keys: SortKey[] = SORTS.value.map((sort) => sort.key);
  const nextIndex = (index + step + keys.length) % keys.length;
  const next = keys[nextIndex];
  if (next === undefined) return;
  if (next !== lib.sortKey) lib.setSort(next);
  void nextTick(() => {
    sortGroupRef.value?.querySelectorAll<HTMLButtonElement>("[role='radio']")[nextIndex]?.focus();
  });
}

const compatSourceLabel = computed(() => {
  if (lib.compatSource === "unavailable") return t("filter.compatSourceUnavailable");
  if (lib.compatSource === "default") return t("filter.compatSourceDefault");
  return t("filter.compatSourceAll");
});

// nur tatsächlich vorkommende werte als filteroptionen anbieten
const tiersPresent = computed(() => {
  const set = new Set(scan.games.map((g) => g.protonDb?.tier ?? "unknown"));
  return TIER_ORDER.filter((tier) => set.has(tier));
});
const compatToolsPresent = computed(() => [...new Set(scan.games.map((g) => g.compatTool))].sort());
const librariesPresent = computed(() => [...new Set(scan.games.map((g) => g.library))]);

const arrow = computed(() => (lib.sortDir === "asc" ? "↑" : "↓"));
</script>

<template>
  <div class="filterbar">
    <div class="filter-main">
      <div class="search">
        <label class="sr-only" for="library-search">{{ t("filter.search") }}</label>
        <span class="ico" aria-hidden="true">⌕</span>
        <input id="library-search" v-model="lib.search" type="text" :placeholder="t('filter.searchPlaceholder')" spellcheck="false" />
        <button v-if="lib.search" class="clear" type="button" :aria-label="t('filter.searchClear')" @click="lib.search = ''">
          <span aria-hidden="true">✕</span>
        </button>
      </div>

      <div ref="sortGroupRef" class="group" role="radiogroup" :aria-labelledby="sortLabelId">
        <span :id="sortLabelId" class="label">{{ t("filter.sort") }}</span>
        <button
          v-for="(s, index) in SORTS"
          :key="s.key"
          class="seg"
          :class="{ on: lib.sortKey === s.key }"
          type="button"
          role="radio"
          :aria-checked="lib.sortKey === s.key"
          :tabindex="lib.sortKey === s.key ? 0 : -1"
          @click="lib.setSort(s.key)"
          @keydown="onSortKeydown($event, index)"
        >
          {{ s.label }}<span v-if="lib.sortKey === s.key" class="arr" aria-hidden="true">{{ arrow }}</span><span v-if="lib.sortKey === s.key" class="sr-only">{{ lib.sortDir === "asc" ? t("filter.sortAsc") : t("filter.sortDesc") }}</span>
        </button>
      </div>

      <button
        class="seg filter-toggle"
        :class="{ on: lib.activeFilterCount > 0 }"
        type="button"
        data-testid="filter-toggle"
        :aria-expanded="filtersOpen"
        aria-controls="library-filter-panel"
        @click="filtersOpen = !filtersOpen"
      >
        {{ lib.activeFilterCount > 0 ? t("filter.filtersActive", { n: lib.activeFilterCount }) : t("filter.filters") }}
      </button>

      <slot name="actions" />

      <button v-if="lib.activeFilterCount || lib.search" class="reset" type="button" @click="lib.reset()">
        {{ t("filter.reset") }}
      </button>
    </div>

    <div v-show="filtersOpen" id="library-filter-panel" class="filter-panel">
      <div
        v-if="scan.protonChecks.length || scan.prefixDiffersAppIds.size || lib.prefixDiffers"
        class="group"
      >
        <button
          v-if="scan.protonChecks.length"
          class="seg proton-check"
          :class="{ on: lib.protonCheck }"
          type="button"
          :aria-label="t('filter.protonCheckAria')"
          :aria-pressed="lib.protonCheck"
          @click="lib.protonCheck = !lib.protonCheck"
        >
          {{ t("filter.protonCheck") }}
        </button>

        <button
          v-if="scan.prefixDiffersAppIds.size || lib.prefixDiffers"
          class="seg prefix-differs"
          :class="{ on: lib.prefixDiffers }"
          type="button"
          :aria-label="t('filter.prefixDiffersAria')"
          :aria-pressed="lib.prefixDiffers"
          @click="lib.prefixDiffers = !lib.prefixDiffers"
        >
          {{ t("filter.prefixDiffers") }}
        </button>
      </div>

      <div class="group">
        <button
          v-for="tier in tiersPresent"
          :key="tier"
          class="tier-pill"
          :class="{ on: lib.tiers.includes(tier) }"
          :style="{ '--c': tierTone(tier) }"
          type="button"
          :aria-pressed="lib.tiers.includes(tier)"
          @click="lib.toggle('tiers', tier)"
        >
          {{ tierName(tier) }}
        </button>
      </div>

      <div class="group">
        <span class="label">{{ t("filter.compatSource") }}</span>
        <button
          class="seg compat-source"
          :class="{ on: lib.compatSource !== null }"
          type="button"
          :aria-pressed="lib.compatSource !== null"
          @click="lib.cycleCompatSource()"
        >
          {{ compatSourceLabel }}<span class="sr-only">{{ t("filter.compatSource") }}</span>
        </button>
      </div>

      <div v-if="compatToolsPresent.length > 1" class="group">
        <span class="label">{{ t("filter.proton") }}</span>
        <button
          v-for="c in compatToolsPresent"
          :key="c"
          class="seg small"
          :class="{ on: lib.compatTools.includes(c) }"
          type="button"
          :aria-pressed="lib.compatTools.includes(c)"
          :title="c"
          @click="lib.toggle('compatTools', c)"
        >
          {{ c }}
        </button>
      </div>

      <div v-if="librariesPresent.length > 1" class="group">
        <span class="label">{{ t("filter.disk") }}</span>
        <button
          v-for="library in librariesPresent"
          :key="library"
          class="seg small"
          :class="{ on: lib.libraries.includes(library) }"
          type="button"
          :aria-pressed="lib.libraries.includes(library)"
          :title="library"
          @click="lib.toggle('libraries', library)"
        >
          {{ pathBasename(library) }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.filterbar {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  padding: var(--space-3);
  margin-bottom: var(--space-4);
  background: var(--bg-1);
  border: 1px solid var(--line);
  border-radius: var(--r-md);
}

.filter-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-3);
}

.filter-panel {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-3);
  padding-top: var(--space-3);
  border-top: 1px solid var(--line-soft);
}

.search {
  position: relative;
  display: flex;
  align-items: center;
  gap: var(--space-2);
  background: var(--bg-0);
  border: 1px solid var(--line-control);
  border-radius: var(--r-sm);
  padding: 0 var(--space-2);
  flex: 1 1 200px;
  min-width: 160px;
}
.search:focus-within { border-color: var(--signal); }
.search .ico { color: var(--fg-2); font-size: var(--icon-lg); }
.search input {
  flex: 1;
  background: transparent;
  border: none;
  color: var(--fg-0);
  font-family: var(--font-body);
  font-size: var(--text-md);
  padding: var(--space-2) 0;
}
/* das eingabefeld bleibt ohne outline: der container zeigt den fokus über
   :focus-within. der clear-knopf liegt in demselben container und braucht
   deshalb einen eigenen ring, sonst wäre er nicht als fokussiert erkenbar. */
.search input:focus-visible { outline: none; }
.search .clear:focus-visible {
  outline: 2px solid var(--signal);
  outline-offset: -2px;
  border-radius: var(--r-sm);
  color: var(--fg-0);
}
.search .clear {
  align-self: stretch;
  background: none;
  border: none;
  color: var(--fg-2);
  cursor: pointer;
  display: grid;
  font-size: var(--text-lg);
  min-height: 36px;
  min-width: 36px;
  margin: 0 calc(-1 * var(--space-2)) 0 0;
  place-items: center;
}

.group { display: flex; align-items: center; gap: var(--space-1); flex-wrap: wrap; }

.seg {
  position: relative;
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
.seg.small { font-size: var(--text-xs); padding: var(--space-1) var(--space-2); max-width: 150px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.seg:hover { color: var(--fg-0); border-color: var(--signal-dim); }
.seg.on {
  color: var(--signal-bright);
  border-color: var(--signal);
  background: color-mix(in srgb, var(--signal) 14%, transparent);
}
.arr { margin-left: var(--space-1); opacity: 0.8; }

.tier-pill {
  --c: var(--tier-unknown);
  background: transparent;
  border: 1px solid color-mix(in srgb, var(--c) 45%, transparent);
  color: color-mix(in srgb, var(--c) 75%, var(--fg-1));
  border-radius: var(--r-pill);
  padding: var(--space-1) var(--space-3);
  font-family: var(--font-body);
  font-size: var(--text-xs);
  text-transform: uppercase;
  letter-spacing: var(--tracking-micro);
  cursor: pointer;
}
.tier-pill.on { background: color-mix(in srgb, var(--c) 20%, transparent); color: var(--c); border-color: var(--c); }

/* filter-gruppen-labels (SORT / PROTON / DISK) werden gelesen, nicht gescannt:
   körperschrift statt der globalen mono-.label, gleiche schrift wie die chips
   daneben, damit das gruppen-label nicht aus dem raster fällt. */
.label { font-family: var(--font-body); }

.reset {
  margin-left: auto;
  background: none;
  border: 1px solid var(--line);
  color: var(--fg-2);
  border-radius: var(--r-sm);
  padding: var(--space-2) var(--space-3);
  font-family: var(--font-body);
  font-size: var(--text-xs);
  cursor: pointer;
}
.reset:hover { color: var(--fg-0); border-color: var(--signal-dim); }
</style>
