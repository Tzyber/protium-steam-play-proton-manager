<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId } from "vue";
import {
  type BulkLaunchMode,
  buildCompatToolBulkPlan,
  buildLaunchOptionsBulkPlan,
  MAX_BULK_WRITE_ENTRIES,
} from "../../core/bulkPreview";
import { SteamRunningError } from "../../core/errors";
import type { WriteResult } from "../../core/ports";
import type { Game } from "../../core/types";
import { focusFirstFocusable, restoreFocus, trapFocus } from "../a11y";
import { formatError } from "../formatError";
import { t } from "../i18n";
import { useConfigStore } from "../stores/configStore";
import { useUiStore } from "../stores/uiStore";
import SelectBox from "./SelectBox.vue";

const props = defineProps<{
  mode: "compat" | "launch";
  games: readonly Game[];
  compatOptions: { value: string; label: string }[];
}>();

const emit = defineEmits<{
  close: [];
  applied: [result: WriteResult];
  "steam-running": [];
}>();

const config = useConfigStore();
const ui = useUiStore();

const uid = useId();
const titleId = `bulk-dialog-title-${uid}`;
const descId = `bulk-dialog-desc-${uid}`;
const dialogRef = ref<HTMLElement | null>(null);
let lastFocusedElement: HTMLElement | null = null;

const selectedTool = ref("__default__");
const launchMode = ref<BulkLaunchMode>("replace");
const launchValue = ref("");
const error = ref<string | null>(null);

const compatPlan = computed(() =>
  buildCompatToolBulkPlan(
    props.games,
    selectedTool.value === "__default__" ? null : selectedTool.value,
  ),
);

const launchPlan = computed(() =>
  buildLaunchOptionsBulkPlan(props.games, launchValue.value, launchMode.value),
);

const previewRows = computed(() =>
  props.mode === "compat" ? compatPlan.value.rows : launchPlan.value.rows,
);

const changedCount = computed(() =>
  props.mode === "compat" ? compatPlan.value.changedCount : launchPlan.value.changedCount,
);

const overLimit = computed(() => changedCount.value > MAX_BULK_WRITE_ENTRIES);

const summaryText = computed(() => {
  if (overLimit.value) {
    return t("bulk.tooManyEntries", { n: changedCount.value, max: MAX_BULK_WRITE_ENTRIES });
  }
  if (changedCount.value === 0) return t("bulk.previewEmpty");
  return t("bulk.previewSummary", {
    changed: changedCount.value,
    total: previewRows.value.length,
  });
});

function formatCellValue(value: string): string {
  if (props.mode === "compat") {
    return value === "default" ? t("drawer.compatDefault") : value;
  }
  return value.length > 0 ? value : t("bulk.emptyValue");
}

function onClose() {
  if (!config.bulkWriting) emit("close");
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    onClose();
    return;
  }
  trapFocus(event, dialogRef.value);
}

async function apply() {
  if (config.bulkWriting || changedCount.value === 0 || overLimit.value) return;
  error.value = null;
  try {
    const result =
      props.mode === "compat"
        ? await config.saveCompatToolsBulk(compatPlan.value.entries)
        : await config.saveLaunchOptionsBulk(launchPlan.value.entries);
    emit("applied", result);
  } catch (e: unknown) {
    if (e instanceof SteamRunningError) emit("steam-running");
    error.value = formatError(e);
  }
}

onMounted(async () => {
  lastFocusedElement =
    document.activeElement instanceof HTMLElement ? document.activeElement : null;
  ui.openModal();
  await nextTick();
  focusFirstFocusable(dialogRef.value);
});

onBeforeUnmount(() => {
  ui.closeModal();
  restoreFocus(lastFocusedElement);
});
</script>

<template>
  <Teleport to="body">
    <div class="backdrop" @click.self="onClose">
      <section
        ref="dialogRef"
        class="dialog"
        role="dialog"
        aria-modal="true"
        :aria-labelledby="titleId"
        :aria-describedby="descId"
        :aria-busy="config.bulkWriting"
        tabindex="-1"
        @keydown="onKeydown"
      >
        <h3 :id="titleId">
          {{ props.mode === "compat" ? t("bulk.compatTitle") : t("bulk.launchTitle") }}
        </h3>

        <div v-if="props.mode === 'compat'" class="field">
          <label class="field-label" for="bulk-compat-tool">{{ t("bulk.toolLabel") }}</label>
          <SelectBox
            id="bulk-compat-tool"
            v-model="selectedTool"
            :options="props.compatOptions"
            :disabled="config.bulkWriting"
          />
        </div>

        <div v-else class="field">
          <span class="field-label">{{ t("bulk.launchModeLabel") }}</span>
          <div class="mode-row">
            <button
              type="button"
              class="mode-btn"
              data-testid="bulk-mode-replace"
              :class="{ active: launchMode === 'replace' }"
              :aria-pressed="launchMode === 'replace'"
              :disabled="config.bulkWriting"
              @click="launchMode = 'replace'"
            >
              {{ t("bulk.modeReplace") }}
            </button>
            <button
              type="button"
              class="mode-btn"
              data-testid="bulk-mode-append"
              :class="{ active: launchMode === 'append' }"
              :aria-pressed="launchMode === 'append'"
              :disabled="config.bulkWriting"
              @click="launchMode = 'append'"
            >
              {{ t("bulk.modeAppend") }}
            </button>
          </div>
          <label class="field-label" for="bulk-launch-input">{{ t("bulk.launchValueLabel") }}</label>
          <input
            id="bulk-launch-input"
            v-model="launchValue"
            type="text"
            class="control mono"
            :placeholder="t('drawer.launchOptionsPlaceholder')"
            :disabled="config.bulkWriting"
            spellcheck="false"
          />
        </div>

        <p :id="descId" class="summary" :role="overLimit ? 'alert' : 'status'" :class="{ err: overLimit }">
          {{ summaryText }}
        </p>

        <div class="preview-wrap">
          <table class="preview-table" data-testid="bulk-preview-table">
            <thead>
              <tr>
                <th scope="col">{{ t("bulk.colGame") }}</th>
                <th scope="col">{{ t("bulk.colCurrent") }}</th>
                <th scope="col">{{ t("bulk.colNext") }}</th>
              </tr>
            </thead>
            <tbody>
              <tr
                v-for="row in previewRows"
                :key="row.appId"
                :class="{ unchanged: !row.changed }"
                data-testid="bulk-preview-row"
              >
                <td class="col-name">{{ row.name }}</td>
                <td class="col-val mono">{{ formatCellValue(row.currentValue) }}</td>
                <td class="col-val mono">{{ formatCellValue(row.nextValue) }}</td>
              </tr>
            </tbody>
          </table>
        </div>

        <p v-if="error" class="error-hint" role="alert" data-testid="bulk-error">{{ error }}</p>

        <div class="actions">
          <button
            class="btn ghost"
            type="button"
            data-testid="bulk-cancel"
            :disabled="config.bulkWriting"
            @click="onClose"
          >
            {{ t("common.cancel") }}
          </button>
          <button
            class="btn primary"
            type="button"
            data-testid="bulk-confirm"
            :disabled="config.bulkWriting || changedCount === 0 || overLimit"
            @click="apply"
          >
            {{ config.bulkWriting ? t("bulk.applying") : t("bulk.apply", { n: changedCount }) }}
          </button>
        </div>
      </section>
    </div>
  </Teleport>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  background: var(--overlay);
  backdrop-filter: blur(2px);
  display: grid;
  place-items: center;
  z-index: 50;
}
.dialog {
  width: min(680px, calc(100vw - 2 * var(--space-5)));
  max-height: 85vh;
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  background: var(--bg-1);
  border: 1px solid var(--line);
  border-radius: var(--r-lg);
  padding: var(--space-5);
  box-shadow: 0 24px 60px -20px rgba(0, 0, 0, 0.7);
}
h3 { margin: 0; font-family: var(--font-display); font-size: var(--text-xl); font-weight: 600; color: var(--fg-0); }
.field { display: flex; flex-direction: column; gap: var(--space-2); }
.field-label { font-size: var(--text-xs); color: var(--fg-2); text-transform: uppercase; letter-spacing: var(--tracking-label); }
.mode-row { display: flex; gap: var(--space-2); }
.mode-btn {
  padding: var(--space-1) var(--space-3);
  border: 1px solid var(--line);
  border-radius: var(--r-sm);
  background: transparent;
  color: var(--fg-1);
  font-family: var(--font-body);
  font-size: var(--text-sm);
  cursor: pointer;
}
.mode-btn.active { border-color: var(--signal-dim); color: var(--signal-bright); background: color-mix(in srgb, var(--signal) 12%, transparent); }
.mode-btn:focus-visible, .control:focus-visible, .btn:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }
.control {
  width: 100%;
  box-sizing: border-box;
  padding: var(--space-2) var(--space-3);
  background: var(--bg-2);
  border: 1px solid var(--line-control);
  border-radius: var(--r-sm);
  color: var(--fg-0);
  font-size: var(--text-sm);
}
.summary { margin: 0; font-size: var(--text-sm); color: var(--fg-1); }
.summary.err { color: var(--danger-fg); }
.preview-wrap {
  max-height: 280px;
  overflow-y: auto;
  overscroll-behavior: contain;
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
  background: var(--bg-0);
}
.preview-table { width: 100%; border-collapse: collapse; font-size: var(--text-xs); }
.preview-table th, .preview-table td {
  padding: var(--space-2) var(--space-3);
  text-align: left;
  border-bottom: 1px solid var(--line-soft);
  vertical-align: top;
}
.preview-table th {
  position: sticky;
  top: 0;
  background: var(--bg-1);
  color: var(--fg-2);
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: var(--tracking-label);
}
.col-name { color: var(--fg-0); font-weight: 500; }
.col-val { color: var(--fg-1); word-break: break-word; }
.preview-table tr.unchanged td { color: var(--fg-2); }
.error-hint {
  margin: 0;
  padding: var(--space-2) var(--space-3);
  border-radius: var(--r-sm);
  border: 1px solid var(--error-border);
  background: var(--error-surface);
  color: var(--danger-fg);
  font-size: var(--text-sm);
}
.actions { display: flex; justify-content: flex-end; gap: var(--space-3); }
.btn {
  border-radius: var(--r-sm);
  padding: var(--space-2) var(--space-3);
  font-family: var(--font-body);
  font-weight: 600;
  font-size: var(--text-sm);
  cursor: pointer;
}
.btn.ghost { background: transparent; color: var(--fg-1); border: 1px solid var(--line); }
.btn.ghost:hover:not(:disabled) { color: var(--fg-0); border-color: var(--signal-dim); }
.btn.primary { background: var(--signal); color: var(--on-signal); border: 1px solid var(--signal); }
.btn.primary:hover:not(:disabled) { background: var(--signal-bright); border-color: var(--signal-bright); }
.btn:disabled { opacity: 0.45; cursor: default; }
</style>
