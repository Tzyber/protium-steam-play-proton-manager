<script setup lang="ts">
import { computed, ref, shallowRef, watch } from "vue";
import { formatError } from "../formatError";
import { compatOptions as buildCompatOptions } from "../gameConfig";
import { t } from "../i18n";
import { useConfigStore } from "../stores/configStore";
import { useConfirmStore } from "../stores/confirmStore";
import { useScanStore } from "../stores/scanStore";
import { useUiStore } from "../stores/uiStore";
import ExplainInfo from "./ExplainInfo.vue";
import SelectBox from "./SelectBox.vue";

const scan = useScanStore();
const confirm = useConfirmStore();
const ui = useUiStore();
const config = useConfigStore();

// globaler Proton-Standard (CompatToolMapping["0"]).
const defaultSelection = ref("__default__");
const defaultSaving = ref(false);
const defaultErrorSource = shallowRef<{ error: unknown } | null>(null);
const defaultError = computed(() =>
  defaultErrorSource.value ? formatError(defaultErrorSource.value.error) : null,
);

const currentDefault = computed(() => scan.result?.defaultCompatTool ?? null);
const defaultOptions = computed(() => {
  const options = buildCompatOptions(scan.result, null);
  const current = currentDefault.value;
  if (current !== null && !options.some((option) => option.value === current)) {
    options.push({ value: current, label: t("drawer.notRecognized", { name: current }) });
  }
  return options;
});
watch(
  currentDefault,
  (value) => {
    defaultSelection.value = value ?? "__default__";
  },
  { immediate: true },
);
const defaultDirty = computed(
  () =>
    (defaultSelection.value === "__default__" ? null : defaultSelection.value) !==
    currentDefault.value,
);

async function saveDefault() {
  if (defaultSaving.value || !defaultDirty.value || confirm.busy || confirm.reserved) return;
  const reservation = confirm.reserve();
  if (reservation === null) return;
  const next = defaultSelection.value === "__default__" ? null : defaultSelection.value;
  defaultErrorSource.value = null;
  const accepted = confirm.ask(
    {
      title: t("proton.defaultConfirmTitle"),
      message: t("proton.defaultConfirmMessage", {
        tool: next ?? t("drawer.compatDefault"),
      }),
      confirmLabel: t("proton.defaultConfirmAction"),
    },
    {
      onSuccess: async () => {
        defaultSaving.value = true;
        try {
          await config.saveGlobalDefaultCompatTool(next);
          ui.showNotification(t("proton.defaultSaved"), "success");
        } catch (e: unknown) {
          defaultErrorSource.value = { error: e };
        } finally {
          defaultSaving.value = false;
        }
      },
    },
    reservation,
  );
  if (!accepted) confirm.release(reservation);
}
</script>

<template>
  <div class="default-wrap">
    <div class="default-panel" data-testid="global-default">
      <div class="default-info">
        <div class="default-head">
          <h3 class="section">{{ t("proton.defaultTitle") }}</h3>
          <ExplainInfo :label="t('proton.defaultTitle')" :topics="['global-default']" />
        </div>
        <p class="default-hint">{{ t("proton.defaultHint") }}</p>
      </div>
      <div class="default-controls">
        <SelectBox
          id="global-default-tool"
          v-model="defaultSelection"
          :options="defaultOptions"
          :disabled="defaultSaving"
          :aria-label="t('proton.defaultTitle')"
        />
        <button
          class="rescan"
          type="button"
          data-testid="global-default-save"
          :disabled="!defaultDirty || defaultSaving || confirm.busy || confirm.reserved"
          @click="saveDefault"
        >
          {{ defaultSaving ? t("proton.defaultSaving") : t("proton.defaultApply") }}
        </button>
      </div>
      <p v-if="defaultError" class="default-error" role="alert" data-testid="global-default-error">
        {{ defaultError }}
      </p>
    </div>
  </div>
</template>

<style scoped>
.default-wrap {
  flex: 0 0 auto;
  padding: 0 var(--view-pad);
  margin-bottom: var(--space-4);
}
.default-panel {
  padding: var(--space-3);
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
  background: var(--bg-1);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
}
.default-info { min-width: 0; }
.default-head { display: flex; align-items: center; gap: var(--space-2); }
.default-head .section {
  margin: 0;
  font-family: var(--font-display);
  font-size: var(--text-md);
  font-weight: 600;
  color: var(--fg-1);
}
.default-hint {
  color: var(--fg-2);
  font-size: var(--text-sm);
  margin: var(--space-half) 0 0;
}
.default-controls { display: flex; align-items: center; gap: var(--space-2); flex: 1 1 440px; max-width: 720px; }
.default-controls .rescan { flex-shrink: 0; }
.default-error {
  flex-basis: 100%;
  color: var(--danger-fg);
  font-family: var(--font-body);
  font-size: var(--text-xs);
  margin: var(--space-2) 0 0;
}

.rescan {
  display: inline-flex; align-items: center; justify-content: center; min-height: var(--control-sm);
  background: var(--bg-2); color: var(--fg-1);
  border: 1px solid var(--line); border-radius: var(--r-sm);
  padding: var(--space-1) var(--space-3); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer;
}
.rescan:hover:not(:disabled) { color: var(--fg-0); border-color: var(--signal-dim); }
.rescan:disabled { opacity: 0.4; cursor: default; }
</style>
