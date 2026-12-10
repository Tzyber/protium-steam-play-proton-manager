<script setup lang="ts">
import { computed } from "vue";
import type { OrphanSaveState } from "../../core/ports";
import type { OrphanEntry } from "../../core/types";
import type { useSelection } from "../composables/useSelection";
import { shortDate } from "../dateTime";
import { formatKnownBytes, shortPath, sizeText } from "../format";
import { t } from "../i18n";
import { formatSizeSummary } from "../sizeSummary";
import { useCleanupStore } from "../stores/cleanupStore";
import CleanupRow from "./CleanupRow.vue";
import ExplainInfo from "./ExplainInfo.vue";

const props = defineProps<{
  kind: "shader" | "prefix";
  entries: OrphanEntry[];
  // das panel liest nur `selected` und `allSelected`; der rest der
  // selection-fassade (toggle/selectAll) gehört der view.
  selection: Pick<ReturnType<typeof useSelection<OrphanEntry>>, "selected" | "allSelected">;
}>();

// FR-4: das panel liest die auswahl nur. mutiert wird ausschließlich in der
// CleanupView, sonst schreibt jedes panel in denselben fremden state.
const emit = defineEmits<{ toggle: [path: string]; "select-all": [] }>();

const cleanup = useCleanupStore();

const total = computed(() => formatSizeSummary(props.entries, formatKnownBytes));
const steamOwnedTotal = computed(() =>
  formatSizeSummary(cleanup.steamOwnedPrefixes, formatKnownBytes),
);
const unavailable = computed(() =>
  props.kind === "shader" ? cleanup.shaderUnavailable : cleanup.prefixUnavailable,
);

/** spielname aus steams localconfig, sonst die app-id (z. B. bei
 *  non-steam-shortcuts oder fehlendem eintrag). */
function orphanLabel(o: OrphanEntry): string {
  return cleanup.orphanNames[o.path] ?? String(o.appId);
}

/** Sichtbarer Spielstands-Hinweis fuer Prefix-Orphans (F9, Q3: fehlend = unbekannt). */
function orphanSaveDisplay(o: OrphanEntry): { text: string; tone: OrphanSaveState } | null {
  if (props.kind !== "prefix") return null;
  const hint = cleanup.orphanSaveHints[o.path];
  if (!hint || hint.state === "unknown") {
    return { text: t("cleanup.orphanSavesUnknown"), tone: "unknown" };
  }
  if (hint.state === "empty") {
    return { text: t("cleanup.orphanSavesEmpty"), tone: "empty" };
  }
  const single = hint.fileCount === 1;
  if (hint.latestModifiedSecs !== undefined) {
    return {
      text: t(single ? "cleanup.orphanSavesFoundSingleDate" : "cleanup.orphanSavesFoundDate", {
        n: hint.fileCount,
        date: shortDate(hint.latestModifiedSecs * 1000),
      }),
      tone: "found",
    };
  }
  return {
    text: t(single ? "cleanup.orphanSavesFoundSingle" : "cleanup.orphanSavesFound", {
      n: hint.fileCount,
    }),
    tone: "found",
  };
}
</script>

<template>
  <div class="section-bar">
    <span class="section">
      <span v-if="kind === 'prefix'" class="warn-label">{{ t("cleanup.winePrefixWarn") }}</span>
      <ExplainInfo
        v-if="kind === 'prefix' && entries.length"
        class="explain-inline"
        :label="t('explain.topics.orphanSaveHint.title')"
        :topics="['orphan-save-hint']"
      />
      <span class="count" :data-testid="kind === 'shader' ? 'shader-total' : 'prefix-total'">{{
        t("cleanup.total", { size: total })
      }}</span>
    </span>
    <button
      v-if="entries.length"
      class="sel-all"
      :class="{ warn: kind === 'prefix' }"
      type="button"
      :aria-pressed="selection.allSelected"
      @click="emit('select-all')"
    >
      {{ t("cleanup.selectAll") }}
    </button>
  </div>

  <p v-if="kind === 'prefix'" class="moved-note">{{ t("cleanup.winePrefixMovedNote") }}</p>

  <div
    v-if="kind === 'prefix' && cleanup.steamOwnedPrefixes.length"
    class="blocked"
    role="status"
    data-testid="steam-owned-total"
  >
    {{
      t("cleanup.steamOwnedHint", {
        n: cleanup.steamOwnedPrefixes.length,
        size: steamOwnedTotal,
      })
    }}
    <ExplainInfo
      class="explain-inline"
      :label="t('explain.topics.steamOwned.title')"
      :topics="['steam-owned']"
    />
  </div>

  <ul v-if="entries.length" class="list">
    <li v-for="o in entries" :key="o.path">
      <CleanupRow
        :label="orphanLabel(o)"
        :path="o.path"
        :short-path="shortPath(o.path)"
        :size-text="sizeText(o.sizeBytes)"
        :selected="selection.selected.has(o.path)"
        :warning="
          kind === 'prefix' && o.potentialShortcut ? t('cleanup.potentialShortcutTooltip') : undefined
        "
        :save-hint="orphanSaveDisplay(o)?.text"
        :save-hint-tone="orphanSaveDisplay(o)?.tone"
        @toggle="emit('toggle', o.path)"
      />
    </li>
  </ul>
  <div v-else-if="cleanup.scanning" class="empty">{{ t("cleanup.searching") }}</div>
  <div v-else-if="!unavailable" class="empty">{{ t("cleanup.empty") }}</div>
  <div v-else class="empty">
    {{ t("cleanup.unavailable") }}<ExplainInfo
      class="explain-inline"
      :label="t('explain.topics.cleanupBlocked.title')"
      :topics="['cleanup-blocked']"
    />
  </div>
</template>

<style scoped>
.section-bar { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); margin: 0 0 var(--space-3); min-height: 34px; }
.section {
  font-family: var(--font-display); font-size: var(--text-lg); font-weight: 600; color: var(--fg-1);
  display: flex; align-items: center; gap: var(--space-3);
}
.section .count { color: var(--fg-2); font-family: var(--font-body); font-weight: 400; }
.section .warn-label {
  font-family: var(--font-body); font-size: var(--text-md); color: var(--fg-1);
  border: 1px solid var(--warning-border);
  border-radius: var(--r-pill); padding: var(--space-1) var(--space-2);
}

.sel-all.warn:hover:not(:disabled) { border-color: var(--warning-text); color: var(--warning-text); }

.moved-note {
  color: var(--fg-2); font-size: var(--text-md); font-family: var(--font-body);
  margin: 0 0 var(--space-3);
}

.list { display: grid; gap: var(--space-2); list-style: none; padding: 0; margin: 0; }

.empty { color: var(--fg-2); font-family: var(--font-body); font-size: var(--text-md); padding: var(--space-6) 0; text-align: center; }
.explain-inline { margin-left: var(--space-2); vertical-align: middle; }
</style>
