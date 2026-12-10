<script setup lang="ts">
import { computed } from "vue";
import type { TrashEntry } from "../../core/trash";
import type { useSelection } from "../composables/useSelection";
import { shortDate } from "../dateTime";
import { formatKnownBytes, shortPath, sizeText } from "../format";
import { formatError } from "../formatError";
import { t } from "../i18n";
import { bySizeDesc, formatSizeSummary } from "../sizeSummary";
import { useCleanupStore } from "../stores/cleanupStore";
import { useConfirmStore } from "../stores/confirmStore";
import CleanupRow from "./CleanupRow.vue";
import ExplainInfo from "./ExplainInfo.vue";

// das panel liest nur `selected` und `allSelected`; der rest der
// selection-fassade (toggle/selectAll) gehört der view.
defineProps<{
  selection: Pick<ReturnType<typeof useSelection<TrashEntry>>, "selected" | "allSelected">;
}>();

// FR-4: nur die CleanupView mutiert die auswahl, das panel meldet die absicht.
const emit = defineEmits<{
  toggle: [path: string];
  "select-all": [];
  restore: [entry: TrashEntry];
}>();

const cleanup = useCleanupStore();
const confirm = useConfirmStore();

const trashBySize = computed(() => [...cleanup.trash].sort(bySizeDesc));

const trashTotal = computed(() => formatSizeSummary(cleanup.trash, formatKnownBytes));

const restoreDisabled = computed(
  () => cleanup.restoring.size > 0 || confirm.reserved || confirm.busy,
);
</script>

<template>
  <div class="section-bar">
    <span class="section">
      <span class="count" data-testid="trash-total">{{
        t("cleanup.total", { size: trashTotal })
      }}</span>
    </span>
    <div class="section-actions">
      <button
        v-if="trashBySize.length"
        class="sel-all"
        type="button"
        :aria-pressed="selection.allSelected"
        @click="emit('select-all')"
      >
        {{ t("cleanup.selectAll") }}
      </button>
      <button
        class="sel-all"
        type="button"
        :disabled="cleanup.trashScanning || cleanup.restoring.size > 0"
        @click="cleanup.scanTrash()"
      >
        {{ cleanup.trashScanning ? t("cleanup.searching") : t("cleanup.trashSearchButton") }}
      </button>
    </div>
  </div>

  <div v-if="cleanup.trashLibraries.length" class="libstatus">
    <div v-for="l in cleanup.trashLibraries" :key="l.library" class="mono">
      {{ l.duplicateOf
        ? t("cleanup.trashLibDuplicate", { dir: l.dir || l.library, lib: l.duplicateOf })
        : l.error
          ? t("cleanup.trashLibError", { dir: l.dir || l.library, msg: formatError(l.error) })
          : !l.present
            ? t("cleanup.trashLibNone", { dir: l.dir || l.library })
            : t("cleanup.trashLibCount", { dir: l.dir, n: l.count }) }}
    </div>
  </div>

  <div v-if="cleanup.trashUnknown.length" class="blocked">
    {{ t("cleanup.trashUnknownHint", { n: cleanup.trashUnknown.length }) }}
    <ul class="pm-list">
      <li v-for="p in cleanup.trashUnknown" :key="p" class="mono">{{ p }}</li>
    </ul>
  </div>

  <ul v-if="trashBySize.length" class="list">
    <li v-for="entry in trashBySize" :key="entry.path" class="trash-item">
      <CleanupRow
        class="trash-row"
        :label="String(entry.appId)"
        :path="entry.path"
        :short-path="shortPath(entry.path)"
        :size-text="sizeText(entry.sizeBytes)"
        :extra="shortDate(entry.trashedAt)"
        :extra-title="t('cleanup.trashTrashedAt', { date: shortDate(entry.trashedAt) })"
        with-date
        :selected="selection.selected.has(entry.path)"
        @toggle="emit('toggle', entry.path)"
      />
      <button
        v-if="entry.type === 'compatdata'"
        class="restore-btn"
        data-testid="trash-restore"
        type="button"
        :disabled="restoreDisabled"
        :aria-label="t('cleanup.trashRestoreEntryLabel', { appId: entry.appId })"
        @click="emit('restore', entry)"
      >
        {{ cleanup.restoring.has(entry.path) ? t("cleanup.trashRestoring") : t("cleanup.trashRestore") }}
      </button>
    </li>
  </ul>
  <div v-else-if="cleanup.trashScanning" class="empty">{{ t("cleanup.searching") }}</div>
  <div v-else-if="!cleanup.trashUnavailable" class="empty">
    {{ t("cleanup.trashEmptyState") }}
  </div>
  <div v-else class="empty">
    {{ t("cleanup.unavailable") }}<ExplainInfo
      class="explain-inline"
      :label="t('explain.topics.cleanupBlocked.title')"
      :topics="['cleanup-blocked']"
    />
  </div>
</template>

<style scoped>
.libstatus {
  font-family: var(--font-mono); font-size: var(--text-md); color: var(--fg-1); line-height: var(--leading-mono);
  background: var(--bg-2); border: 1px solid var(--line);
  border-radius: var(--r-sm); padding: var(--space-3) var(--space-4); margin-bottom: var(--space-3);
  overflow-wrap: anywhere;
}

.pm-list { margin: 0 0 var(--space-3); padding-left: var(--space-4); }
.pm-list li { color: var(--fg-1); font-family: var(--font-mono); font-size: var(--text-md); line-height: var(--leading-mono); }

.list { display: grid; gap: var(--space-2); list-style: none; padding: 0; margin: 0; }
.trash-item { display: flex; align-items: stretch; gap: var(--space-2); min-width: 0; }
.trash-row { flex: 1; min-width: 0; }
.restore-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-height: var(--control-sm);
  flex: 0 0 auto;
  background: var(--bg-2); color: var(--fg-1);
  border: 1px solid var(--line); border-radius: var(--r-sm);
  padding: var(--space-2) var(--space-3);
  font-family: var(--font-body); font-size: var(--text-md); cursor: pointer;
  white-space: nowrap;
}
.restore-btn:hover:not(:disabled) { color: var(--fg-0); border-color: var(--signal-dim); background: var(--bg-3); }
.restore-btn:disabled { opacity: 0.4; cursor: default; }
.restore-btn:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }

.empty { color: var(--fg-2); font-family: var(--font-body); font-size: var(--text-md); padding: var(--space-6) 0; text-align: center; }

.section-bar { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); margin: 0 0 var(--space-3); min-height: 34px; }
.section {
  font-family: var(--font-display); font-size: var(--text-lg); font-weight: 600; color: var(--fg-1);
  display: flex; align-items: center; gap: var(--space-3);
}
.section .count { color: var(--fg-2); font-family: var(--font-body); font-weight: 400; }
.section-actions { display: flex; gap: var(--space-2); }

.explain-inline { margin-left: var(--space-2); vertical-align: middle; }
</style>
