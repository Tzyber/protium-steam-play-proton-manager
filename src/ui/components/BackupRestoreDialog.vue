<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from "vue";
import { type BackupDiffResult, type BackupDiffRow, buildBackupDiff } from "../../core/backupDiff";
import { MAX_BULK_WRITE_ENTRIES } from "../../core/bulkPreview";
import type {
  CompatToolBulkEntry,
  ConfigBackupEntry,
  ConfigBackupValues,
  LaunchOptionsBulkEntry,
} from "../../core/ports";
import { focusFirstFocusable, restoreFocus, trapFocus } from "../a11y";
import { formatError } from "../formatError";
import { t } from "../i18n";
import { ports } from "../ports";
import { useConfigStore } from "../stores/configStore";
import { useConfirmStore } from "../stores/confirmStore";
import { useScanStore } from "../stores/scanStore";
import { useUiStore } from "../stores/uiStore";

const props = defineProps<{
  backup: ConfigBackupEntry;
}>();

const emit = defineEmits<{
  close: [];
  restored: [count: number];
  refresh: [];
}>();

const config = useConfigStore();
const confirm = useConfirmStore();
const scan = useScanStore();
const ui = useUiStore();

const uid = useId();
const titleId = `restore-dialog-title-${uid}`;
const descId = `restore-dialog-desc-${uid}`;
const dialogRef = ref<HTMLElement | null>(null);
let lastFocusedElement: HTMLElement | null = null;

const values = ref<ConfigBackupValues | null>(null);
const loading = ref(false);
const loadError = ref<string | null>(null);
const selected = ref<Set<number>>(new Set());
const globalSelected = ref(false);
const applying = ref(false);
const error = ref<string | null>(null);
let loadSeq = 0;
let unmounted = false;

const diff = computed<BackupDiffResult | null>(() => {
  if (values.value === null || scan.result === null) return null;
  return buildBackupDiff(values.value, scan.result);
});

const selectableRows = computed<BackupDiffRow[]>(() => diff.value?.rows ?? []);

const selectedRows = computed<BackupDiffRow[]>(() =>
  selectableRows.value.filter((row) => selected.value.has(row.appId)),
);

const overLimit = computed(() => selectedRows.value.length > MAX_BULK_WRITE_ENTRIES);

const globalChanged = computed(() => diff.value?.globalDefault?.changed === true);

const selectedCount = computed(
  () => selectedRows.value.length + (globalSelected.value && globalChanged.value ? 1 : 0),
);

const nothingSelected = computed(() => selectedCount.value === 0);

const cannotApply = computed(
  () =>
    loading.value ||
    loadError.value !== null ||
    applying.value ||
    diff.value === null ||
    diff.value.accountMismatch ||
    diff.value.configUnavailable ||
    nothingSelected.value ||
    overLimit.value,
);

/** Vorauswahl: alles Abweichende ist angehakt; Abwählen ist Teil der Auswahl. */
function resetSelection() {
  selected.value = new Set(selectableRows.value.map((row) => row.appId));
  globalSelected.value = globalChanged.value;
}

watch(selectableRows, (rows) => {
  const validIds = new Set(rows.map((row) => row.appId));
  let changed = false;
  const next = new Set<number>();
  for (const appId of selected.value) {
    if (validIds.has(appId)) next.add(appId);
    else changed = true;
  }
  if (changed) selected.value = next;
});

async function loadValues() {
  const seq = ++loadSeq;
  loading.value = true;
  loadError.value = null;
  error.value = null;
  values.value = null;
  selected.value = new Set();
  globalSelected.value = false;
  try {
    const loaded = await ports.system.readConfigBackupValues(props.backup.fileName);
    if (seq !== loadSeq || unmounted) return;
    values.value = loaded;
    resetSelection();
  } catch (e: unknown) {
    if (seq !== loadSeq || unmounted) return;
    loadError.value = formatError(e);
  } finally {
    if (seq === loadSeq && !unmounted) {
      loading.value = false;
    }
  }
}

function toggleRow(appId: number, event: Event) {
  const checked = (event.target as HTMLInputElement).checked;
  const next = new Set(selected.value);
  if (checked) next.add(appId);
  else next.delete(appId);
  selected.value = next;
}

function toggleGlobal(event: Event) {
  globalSelected.value = (event.target as HTMLInputElement).checked;
}

const selectedCompatEntries = computed<CompatToolBulkEntry[]>(() =>
  selectedRows.value.map((row) => ({
    appId: row.appId,
    toolName: row.backupValue === "default" ? null : row.backupValue,
  })),
);

const selectedLaunchEntries = computed<LaunchOptionsBulkEntry[]>(() =>
  selectedRows.value.map((row) => ({ appId: row.appId, launchOptions: row.backupValue })),
);

interface RestoreWritePlan {
  kind: ConfigBackupEntry["kind"];
  compatEntries: CompatToolBulkEntry[];
  launchEntries: LaunchOptionsBulkEntry[];
  applyGlobal: boolean;
  globalBackupValue: string | null;
  plannedCount: number;
}

function captureWritePlan(): RestoreWritePlan {
  const compatEntries = props.backup.kind === "config" ? [...selectedCompatEntries.value] : [];
  const launchEntries = props.backup.kind === "localconfig" ? [...selectedLaunchEntries.value] : [];
  const applyGlobal = globalSelected.value && globalChanged.value && diff.value !== null;
  const globalBackupValue = diff.value?.globalDefault?.backupValue ?? null;
  return {
    kind: props.backup.kind,
    compatEntries,
    launchEntries,
    applyGlobal,
    globalBackupValue,
    plannedCount: compatEntries.length + launchEntries.length + (applyGlobal ? 1 : 0),
  };
}

async function runWrites(plan: RestoreWritePlan): Promise<boolean> {
  // Reihenfolge: Datei-Zugriffe bündeln (Bulk), danach der globale Standard
  // mit eigener Bestätigung; F8-Cache und Rescan regelt der configStore.
  let bulkApplied = false;
  if (plan.kind === "config") {
    if (plan.compatEntries.length > 0) {
      bulkApplied = (await config.saveCompatToolsBulk(plan.compatEntries)) === "written";
    }
  } else if (plan.launchEntries.length > 0) {
    bulkApplied = (await config.saveLaunchOptionsBulk(plan.launchEntries)) === "written";
  }
  if (plan.applyGlobal) {
    try {
      await config.saveGlobalDefaultCompatTool(plan.globalBackupValue);
    } catch (e: unknown) {
      if (bulkApplied) {
        emit("refresh");
        error.value = t("restore.partialFailure", { error: formatError(e) });
        return false;
      }
      throw e;
    }
  }
  return true;
}

async function executePlan(plan: RestoreWritePlan): Promise<void> {
  applying.value = true;
  try {
    const completed = await runWrites(plan);
    if (completed) emit("restored", plan.plannedCount);
  } catch (e: unknown) {
    error.value = formatError(e);
  } finally {
    applying.value = false;
  }
}

async function apply() {
  if (cannotApply.value) return;
  error.value = null;
  const plan = captureWritePlan();
  if (plan.applyGlobal) {
    // INV-6: der globale Standard bekommt seine eigene Bestätigung mit
    // Warntext; erst nach Bestätigen läuft irgendein Write und wird der
    // Dialog während des Schreibens gesperrt (Fokus bleibt bis dahin stabil).
    const reservation = confirm.reserve();
    if (reservation === null) return;
    const accepted = confirm.ask(
      {
        title: t("proton.defaultConfirmTitle"),
        message: t("proton.defaultConfirmMessage", {
          tool: plan.globalBackupValue ?? t("history.scanChangesNone"),
        }),
        confirmLabel: t("proton.defaultConfirmAction"),
      },
      {
        onSuccess: async () => {
          await executePlan(plan);
        },
      },
      reservation,
    );
    if (!accepted) confirm.release(reservation);
    return;
  }
  await executePlan(plan);
}

function onClose() {
  if (!applying.value) emit("close");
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

function formatCellValue(row: BackupDiffRow, value: string, column: "current" | "backup"): string {
  if (column === "current" && row.unknownApp && value.length === 0) {
    return t("restore.unknownAppHint");
  }
  if (props.backup.kind === "config") {
    return value === "default" ? t("drawer.compatDefault") : value;
  }
  return value.length > 0 ? value : t("bulk.emptyValue");
}

onMounted(async () => {
  lastFocusedElement =
    document.activeElement instanceof HTMLElement ? document.activeElement : null;
  ui.openModal();
  await nextTick();
  if (!unmounted) focusFirstFocusable(dialogRef.value);
  await loadValues();
  await nextTick();
  if (!unmounted) focusFirstFocusable(dialogRef.value);
});

watch(
  () => props.backup.fileName,
  async () => {
    await loadValues();
  },
);

onBeforeUnmount(() => {
  unmounted = true;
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
        :aria-busy="applying"
        tabindex="-1"
        @keydown="onKeydown"
      >
        <h3 :id="titleId">{{ t("restore.title") }}</h3>
        <p :id="descId" class="hint">{{ t("restore.hint") }}</p>

        <p v-if="loading" class="summary" role="status">{{ t("proton.loading") }}</p>
        <p
          v-else-if="loadError !== null"
          class="error-hint"
          role="alert"
          data-testid="restore-error"
        >
          {{ loadError }}
        </p>
        <p
          v-else-if="scan.result === null"
          class="error-hint"
          role="alert"
          data-testid="restore-no-scan"
        >
          {{ t("errors.noScanResult") }}
        </p>
        <p
          v-else-if="diff !== null && diff.accountMismatch"
          class="error-hint"
          role="alert"
          data-testid="restore-account-mismatch"
        >
          {{
            t("restore.accountMismatch", {
              id: values?.kind === "localconfig" ? values.accountId : "",
            })
          }}
        </p>
        <p
          v-else-if="diff !== null && diff.configUnavailable"
          class="error-hint"
          role="alert"
          data-testid="restore-config-unavailable"
        >
          {{ t("restore.configUnavailable") }}
        </p>
        <template v-else-if="diff !== null">
          <label
            v-if="globalChanged"
            class="global-row"
            data-testid="restore-global-row"
          >
            <input
              type="checkbox"
              data-testid="restore-global"
              :checked="globalSelected"
              :disabled="applying"
              @change="toggleGlobal"
            />
            <span class="global-label">
              {{ t("restore.globalDefaultRow") }}
              <span v-if="diff.globalDefault?.toolMissing" class="row-hint err">{{
                t("restore.toolMissingHint")
              }}</span>
            </span>
            <span class="global-values mono">
              {{ diff.globalDefault?.currentValue ?? t("history.scanChangesNone") }}
              -> {{ diff.globalDefault?.backupValue ?? t("history.scanChangesNone") }}
            </span>
          </label>

          <p
            v-if="selectableRows.length === 0 && !globalChanged"
            class="summary"
            role="status"
          >
            {{ t("restore.empty") }}
          </p>

          <p
            v-else-if="overLimit"
            class="summary err"
            role="alert"
          >
            {{ t("bulk.tooManyEntries", { n: selectedRows.length, max: MAX_BULK_WRITE_ENTRIES }) }}
          </p>

          <div v-if="selectableRows.length > 0" class="preview-wrap">
            <table class="preview-table" data-testid="restore-table">
              <thead>
                <tr>
                  <th scope="col"><span class="sr-only">{{ t("restore.colSelect") }}</span></th>
                  <th scope="col">{{ t("restore.colGame") }}</th>
                  <th scope="col">{{ t("restore.colCurrent") }}</th>
                  <th scope="col">{{ t("restore.colBackup") }}</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="row in selectableRows" :key="row.appId" data-testid="restore-row">
                  <td class="col-check">
                    <input
                      type="checkbox"
                      :data-testid="`restore-check-${row.appId}`"
                      :aria-label="t('restore.selectRow', { name: row.name })"
                      :checked="selected.has(row.appId)"
                      :disabled="applying"
                      @change="toggleRow(row.appId, $event)"
                    />
                  </td>
                  <td class="col-name">
                    {{ row.name }}
                    <span v-if="row.unknownApp" class="row-hint">{{
                      t("restore.unknownAppHint")
                    }}</span>
                    <span v-if="row.toolMissing" class="row-hint err">{{
                      t("restore.toolMissingHint")
                    }}</span>
                  </td>
                  <td class="col-val mono">{{ formatCellValue(row, row.currentValue, "current") }}</td>
                  <td class="col-val mono">{{ formatCellValue(row, row.backupValue, "backup") }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </template>

        <p v-if="error" class="error-hint" role="alert" data-testid="restore-error">
          {{ error }}
        </p>

        <div class="actions">
          <button
            class="btn ghost"
            type="button"
            data-testid="restore-cancel"
            :disabled="applying"
            @click="onClose"
          >
            {{ t("common.cancel") }}
          </button>
          <button
            class="btn primary"
            type="button"
            data-testid="restore-confirm"
            :disabled="cannotApply"
            @click="apply"
          >
            {{
              applying
                ? t("restore.applying")
                : t("restore.apply", { n: selectedCount })
            }}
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
  position: relative;
  width: min(720px, calc(100vw - 2 * var(--space-5)));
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
.hint { margin: 0; font-size: var(--text-xs); color: var(--fg-2); }
.summary { margin: 0; font-size: var(--text-sm); color: var(--fg-1); }
.summary.err { color: var(--danger-fg); }
.global-row {
  display: grid;
  grid-template-columns: auto auto 1fr;
  align-items: baseline;
  gap: var(--space-2);
  padding: var(--space-2) var(--space-3);
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
  background: var(--bg-2);
}
.global-label { font-size: var(--text-sm); color: var(--fg-0); font-weight: 500; }
.global-values { font-size: var(--text-xs); color: var(--fg-1); }
.preview-wrap {
  max-height: 300px;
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
.col-check { width: 2rem; }
.col-name { color: var(--fg-0); font-weight: 500; }
.col-val { color: var(--fg-1); word-break: break-word; }
.row-hint { display: block; color: var(--fg-2); font-size: var(--text-xs); }
.row-hint.err { color: var(--danger-fg); }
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
.btn:focus-visible, input[type="checkbox"]:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }
</style>
