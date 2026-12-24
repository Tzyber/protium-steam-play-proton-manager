<script setup lang="ts">
import { computed } from "vue";
import type { Game } from "../../core/types";
import type { SaveState } from "../composables/useGameConfigSave";
import type { ExplainTopic } from "../explain";
import {
  compatOptions as buildCompatOptions,
  configTopics as buildConfigTopics,
  compatProvenance as deriveCompatProvenance,
  launchHints as deriveLaunchHints,
  prefixFormatDisplay as derivePrefixFormatDisplay,
  compatToolUnrecognized as isCompatToolUnrecognized,
  launchConfigUnavailable as isLaunchConfigUnavailable,
  saveLabel,
} from "../gameConfig";
import { type Key, t } from "../i18n";
import { useScanStore } from "../stores/scanStore";
import ExplainInfo from "./ExplainInfo.vue";
import SelectBox from "./SelectBox.vue";

const props = defineProps<{
  game: Game;
  compatState: SaveState;
  compatDirty: boolean;
  launchState: SaveState;
  launchDirty: boolean;
  prefixState: "idle" | "opening" | "opened" | "failed";
  prefixErrorKey: Key;
  prefixDisabledReason: Key | null;
  prefixResetState: "idle" | "resetting" | "done" | "failed";
  prefixResetError: string | null;
  prefixResetBusy: boolean;
}>();

const compatSelected = defineModel<string>("compatSelected", { required: true });
const launchInput = defineModel<string>("launchInput", { required: true });

const emit = defineEmits<{
  "save-compat": [];
  "save-launch": [];
  "open-prefix": [];
  "reset-prefix": [];
}>();

const scan = useScanStore();

const launchHints = computed(() =>
  deriveLaunchHints(launchInput.value, props.game, scan.result, scan.status),
);

const launchConfigUnavailable = computed(() => isLaunchConfigUnavailable(scan.result));

const compatProvenance = computed(() => deriveCompatProvenance(scan.result, props.game));

const compatToolUnrecognized = computed(() =>
  isCompatToolUnrecognized(props.game, scan.protonChecks),
);

const configTopics = computed<ExplainTopic[]>(() =>
  buildConfigTopics(scan.result, props.game, compatToolUnrecognized.value),
);

const compatOptions = computed(() => buildCompatOptions(scan.result, props.game));

const prefixFormat = computed(() =>
  derivePrefixFormatDisplay(scan.prefixDrifts?.[props.game.appId], scan.prefixMetaStatus ?? "idle"),
);
</script>

<template>
  <div class="divider" />
  <div class="section-label-explained">
    <p class="section-label mono">{{ t("drawer.configuration") }}</p>
    <ExplainInfo
      :label="t('drawer.configuration')"
      :topics="configTopics"
      :context-key="game.appId"
    />
  </div>

  <div class="field">
    <label class="k" for="compat-tool">{{ t("drawer.compatToolLabel") }}</label>
    <div class="field-row">
      <SelectBox id="compat-tool" v-model="compatSelected" :options="compatOptions" />
      <button
        class="save"
        type="button"
        :disabled="!compatDirty || compatState.kind === 'saving'"
        @click="emit('save-compat')"
      >
        {{ saveLabel(compatState) }}
      </button>
    </div>
    <p class="hint" data-testid="compat-provenance">
      {{ compatProvenance }}
    </p>
    <p v-if="compatToolUnrecognized" class="hint" data-testid="compat-unrecognized">
      {{ t("drawer.compatToolUnrecognized") }}
    </p>
  </div>

  <div class="field">
    <label class="k" for="launch-options">{{ t("drawer.launchOptionsLabel") }}</label>
    <div class="field-row">
      <input
        id="launch-options"
        v-model="launchInput"
        type="text"
        class="control mono"
        :placeholder="t('drawer.launchOptionsPlaceholder')"
        aria-describedby="launch-options-hint"
        spellcheck="false"
        @keydown.enter="emit('save-launch')"
      />
      <button
        class="save"
        type="button"
        :disabled="!launchDirty || launchState.kind === 'saving'"
        @click="emit('save-launch')"
      >
        {{ saveLabel(launchState) }}
      </button>
    </div>
    <p id="launch-options-hint" class="hint">
      {{ t("drawer.launchOptionsHint") }}
    </p>
    <p v-if="launchConfigUnavailable" class="hint" data-testid="launch-config-unavailable">
      {{ t("drawer.launchOptionsUnavailable") }}
    </p>
    <ul
      v-if="launchHints.length"
      class="launch-hints"
      data-testid="launch-hints"
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      <li v-for="hint in launchHints" :key="hint">{{ hint }}</li>
    </ul>
  </div>

  <div class="prefix-block">
    <span class="prefix-block-title">{{ t("drawer.prefixSection") }}</span>
    <div class="field prefix-format">
      <div class="prefix-format-row">
        <span class="k prefix-format-label">{{ t("drawer.prefixFormatLabel") }}</span>
        <span class="prefix-format-value mono" data-testid="prefix-format-value">{{ prefixFormat.value }}</span>
      </div>
      <p v-if="prefixFormat.differs" class="prefix-differs-notice" role="status" data-testid="prefix-format-differs">
        {{ t("drawer.prefixFormatDiffers") }}
      </p>
    </div>

    <div class="prefix-actions" :aria-busy="prefixState === 'opening' || prefixResetState === 'resetting'">
      <div class="prefix-action-row">
        <button
          class="save save--ghost save--sm"
          data-testid="prefix-open"
          type="button"
          :disabled="prefixDisabledReason !== null || prefixState === 'opening'"
          :aria-describedby="prefixDisabledReason ? 'prefix-disabled-reason' : undefined"
          @click="emit('open-prefix')"
        >
          {{ t(prefixState === 'opening' ? 'drawer.prefixOpening' : 'drawer.prefixOpen') }}
        </button>
        <button
          class="save save--danger save--sm"
          data-testid="prefix-reset"
          type="button"
          :disabled="prefixDisabledReason !== null || prefixResetState === 'resetting' || prefixResetBusy"
          :aria-describedby="prefixDisabledReason ? 'prefix-disabled-reason' : undefined"
          @click="emit('reset-prefix')"
        >
          {{ t(prefixResetState === 'resetting' ? 'drawer.prefixResetting' : 'drawer.prefixReset') }}
        </button>
      </div>
      <p v-if="prefixDisabledReason" id="prefix-disabled-reason" class="hint" data-testid="prefix-reason" role="status">{{ t(prefixDisabledReason) }}</p>
      <p v-if="prefixState === 'opened' || prefixState === 'failed'" class="hint" data-testid="prefix-status" :role="prefixState === 'failed' ? 'alert' : 'status'">{{ t(prefixState === 'opened' ? 'drawer.prefixOpened' : prefixErrorKey) }}</p>
      <p
        v-if="prefixResetState === 'done' || (prefixResetState === 'failed' && prefixResetError)"
        class="hint"
        data-testid="prefix-reset-status"
        :role="prefixResetState === 'failed' ? 'alert' : 'status'"
      >
        {{ prefixResetState === 'done' ? t('drawer.prefixResetDone') : prefixResetError }}
      </p>
    </div>
  </div>
</template>

<style scoped>
.divider { height: 1px; background: var(--line-soft); margin: var(--space-5) 0 var(--space-4); }

.field { margin-bottom: var(--space-4); }
.field-row { display: flex; gap: var(--space-2); }
.field-row .control { flex: 1; }
.control:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; border-color: var(--signal); }

.launch-hints {
  margin: var(--space-2) var(--space-1) 0;
  padding-left: var(--space-4);
  color: var(--fg-2);
  font-size: var(--text-sm);
  line-height: var(--leading-prose);
}

.prefix-block {
  margin-top: var(--space-4);
  padding-top: var(--space-4);
  border-top: 1px solid var(--line-soft);
}
.prefix-block-title {
  display: block;
  margin-bottom: var(--space-2);
  font-family: var(--font-body);
  font-weight: 600;
  font-size: var(--text-xs);
  letter-spacing: var(--tracking-label);
  color: var(--fg-2);
  text-transform: uppercase;
}
.prefix-format { margin-bottom: var(--space-3); }
.prefix-actions { margin-top: var(--space-2); }
.prefix-action-row { display: flex; flex-wrap: wrap; gap: var(--space-2); }
.prefix-format-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--space-2);
}
.prefix-format-label { margin-bottom: 0; }
.prefix-format-value { color: var(--fg-0); font-size: var(--text-sm); text-align: right; }
.prefix-differs-notice {
  margin: var(--space-2) 0 0;
  padding: var(--space-2) var(--space-3);
  border-radius: var(--r-sm);
  border: 1px solid var(--warning-border);
  background: var(--warning-surface);
  color: var(--warning-text);
  font-size: var(--text-sm);
  line-height: var(--leading-prose);
}
</style>
