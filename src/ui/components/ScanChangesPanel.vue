<script setup lang="ts">
import { computed } from "vue";
import type { ScanChangeEntry, ScanDiffResult } from "../../core/scanDiff";
import { t } from "../i18n";
import ExplainInfo from "./ExplainInfo.vue";

const props = defineProps<{
  diff: ScanDiffResult | null;
}>();

function formatChange(entry: ScanChangeEntry): string {
  switch (entry.kind) {
    case "default-compat-tool":
      return t("history.scanChangesGlobalDefault", {
        before: entry.before ?? t("history.scanChangesNone"),
        after: entry.after ?? t("history.scanChangesNone"),
      });
    case "compat-tool":
      return t("history.scanChangesCompatTool", {
        game: entry.gameName || t("library.unknownApp", { appId: entry.appId }),
        before: entry.before,
        after: entry.after,
      });
    case "launch-options":
      return t("history.scanChangesLaunchOptions", {
        game: entry.gameName || t("library.unknownApp", { appId: entry.appId }),
      });
  }
}

function changeKey(entry: ScanChangeEntry): string {
  return entry.kind === "default-compat-tool"
    ? "default-compat-tool"
    : `${entry.kind}:${entry.appId}`;
}

const statusMessage = computed(() => {
  const diff = props.diff;
  if (!diff || diff.state === "unavailable") return t("history.scanChangesUnavailable");
  switch (diff.state) {
    case "baseline":
      return t("history.scanChangesBaseline");
    case "environment-changed":
      return t("history.scanChangesEnvChanged");
    case "config-unavailable":
      return t("history.scanChangesConfigUnavailable");
    case "compared":
      return diff.changes.length === 0 ? t("history.scanChangesEmpty") : null;
  }
});
</script>

<template>
  <section class="block scan-changes" data-testid="scan-changes-panel">
    <div class="section-bar">
      <h2>{{ t("history.scanChangesTitle") }}</h2>
      <ExplainInfo
        :label="t('history.scanChangesTitle')"
        :topics="['scan-changes']"
      />
    </div>

    <ul v-if="diff && diff.changes.length" class="changes">
      <li v-for="entry in diff.changes" :key="changeKey(entry)">
        {{ formatChange(entry) }}
      </li>
    </ul>
    <p v-else-if="statusMessage" class="empty">{{ statusMessage }}</p>
  </section>
</template>

<style scoped>
.scan-changes {
  flex: 0 0 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.section-bar {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.section-bar h2 {
  margin: 0;
  font-family: var(--font-body);
  font-size: var(--text-xs);
  font-weight: 600;
  letter-spacing: var(--tracking-label);
  text-transform: uppercase;
  color: var(--fg-2);
}

.changes {
  max-height: 140px;
  overflow-y: auto;
  overscroll-behavior: contain;
  margin: 0;
  padding: var(--space-1);
  list-style: none;
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
  background: var(--bg-1);
}

.changes li {
  padding: var(--space-1) var(--space-2);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  line-height: var(--leading-mono);
  color: var(--fg-1);
}

.changes li + li {
  border-top: 1px solid var(--line-soft);
}

.empty {
  color: var(--fg-2);
  font-size: var(--text-xs);
  margin: 0;
}
</style>
