<script setup lang="ts">
import { computed } from "vue";
import type { useGameFootprint } from "../composables/useGameFootprint";
import type { ExplainTopic } from "../explain";
import { footprintTopics as buildFootprintTopics } from "../gameConfig";
import { t } from "../i18n";
import ExplainInfo from "./ExplainInfo.vue";

const props = defineProps<{
  footprint: ReturnType<typeof useGameFootprint>;
  appId: number;
}>();

// In einem Objekt-Prop werden Refs im Template nicht automatisch entpackt;
// hier destrukturiert, damit das Template dieselben Namen wie im Drawer nutzt.
const {
  state: footprintState,
  result: footprintResult,
  measure: measureFootprint,
  partText: footprintPartText,
  summaryLabel: footprintSummaryLabel,
  summaryText: footprintSummaryText,
} = props.footprint;

const footprintTopics = computed<ExplainTopic[]>(() =>
  buildFootprintTopics(footprintResult.value?.externalCompatdata),
);
</script>

<template>
  <section class="footprint" data-testid="footprint-section" :aria-busy="footprintState === 'measuring'">
    <div class="footprint-head">
      <div class="section-label-explained footprint-title-wrap">
        <h3 class="section-label">{{ t("drawer.footprintTitle") }}</h3>
        <ExplainInfo
          :label="t('drawer.footprintTitle')"
          :topics="footprintTopics"
          :context-key="appId"
        />
      </div>
      <button
        class="save save--ghost save--sm"
        data-testid="footprint-measure"
        type="button"
        :disabled="footprintState === 'measuring'"
        @click="measureFootprint"
      >
        {{
          footprintState === "measuring"
            ? t("drawer.footprintMeasuring")
            : t("drawer.footprintMeasure")
        }}
      </button>
    </div>

    <div v-if="footprintState !== 'idle'" class="footprint-values">
      <div class="footprint-row" data-testid="footprint-game-install">
        <span class="k">{{ t("drawer.footprintGameFiles") }}</span>
        <span data-testid="footprint-game-install-value">{{
          footprintPartText(footprintResult?.gameInstall)
        }}</span>
      </div>
      <div class="footprint-row" data-testid="footprint-compatdata">
        <span class="k">{{ t("drawer.footprintCompatdata") }}</span>
        <span data-testid="footprint-compatdata-value">{{
          footprintPartText(footprintResult?.compatdata)
        }}</span>
      </div>
      <div class="footprint-row" data-testid="footprint-shadercache">
        <span class="k">{{ t("drawer.footprintShadercache") }}</span>
        <span data-testid="footprint-shadercache-value">{{
          footprintPartText(footprintResult?.shadercache)
        }}</span>
      </div>

      <div
        v-if="footprintState === 'measuring'"
        class="footprint-row footprint-summary"
        data-testid="footprint-summary"
      >
        <span class="k">{{ t("drawer.footprintSummaryLabel") }}</span>
        <span>{{ footprintSummaryText() }}</span>
      </div>
      <p
        v-else-if="footprintResult?.summary.status === 'not-measured'"
        class="hint footprint-summary"
        data-testid="footprint-summary"
      >
        {{ t("common.notMeasured") }}
      </p>
      <div v-else class="footprint-row footprint-summary" data-testid="footprint-summary">
        <span class="k">{{ footprintSummaryLabel(footprintResult?.summary ?? { status: "not-measured" }) }}</span>
        <span>{{ footprintSummaryText() }}</span>
      </div>

      <p
        v-if="footprintResult?.externalCompatdata"
        class="hint"
        data-testid="footprint-external-compatdata"
      >
        {{ t("drawer.footprintExternalCompatdata") }}
      </p>
      <p
        v-if="footprintResult?.compatdataNotChecked"
        class="hint"
        data-testid="footprint-compatdata-not-checked"
      >
        {{ t("drawer.footprintCompatdataNotChecked") }}
      </p>
    </div>
  </section>
</template>

<style scoped>
.footprint {
  margin-top: var(--space-5);
  padding-top: var(--space-4);
  border-top: 1px solid var(--line-soft);
}
.footprint-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-3);
}
.footprint-title-wrap { margin-bottom: 0; }
.footprint-title-wrap .section-label { margin-bottom: 0; }
.footprint-values { margin-top: var(--space-4); }
.footprint-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--space-4);
  min-height: 28px;
  color: var(--fg-0);
  font-size: var(--text-sm);
}
.footprint-row .k { margin: 0; color: var(--fg-1); }
.footprint-summary {
  border-top: 1px solid var(--line-soft);
  margin-top: var(--space-2);
  padding-top: var(--space-3);
  font-weight: 600;
}
.footprint-summary .k { color: var(--fg-0); }
.footprint .hint { margin-top: var(--space-3); }
</style>
