<script setup lang="ts">
import { computed } from "vue";
import type { BuiltinProton, InstalledRuntime } from "../../core/types";
import { sizeText } from "../format";
import { t } from "../i18n";
import ExplainInfo from "./ExplainInfo.vue";

const props = defineProps<{
  builtinProtons: readonly BuiltinProton[];
  runtimes: readonly InstalledRuntime[];
}>();

const emit = defineEmits<{
  "select-tool": [internalName: string];
}>();

interface DisplayEntry {
  key: string;
  displayName: string;
  internalName?: string;
  sizeBytes?: number;
  usedBy: readonly number[];
  selectable: boolean;
}

const entries = computed<DisplayEntry[]>(() => [
  ...props.builtinProtons.map((entry) => ({
    key: `builtin:${entry.appId ?? entry.internalName}`,
    displayName: entry.displayName,
    internalName: entry.internalName,
    sizeBytes: entry.sizeBytes,
    usedBy: entry.usedBy ?? [],
    selectable: true,
  })),
  ...props.runtimes.map((entry) => ({
    key: `runtime:${entry.appId}`,
    displayName: entry.displayName,
    internalName: entry.internalName,
    sizeBytes: entry.sizeBytes,
    usedBy: entry.usedBy,
    selectable: entry.internalName !== undefined,
  })),
]);
</script>

<template>
  <div class="builtin-panel" data-testid="builtin-tools-panel">
    <div class="panel-head">
      <span class="panel-note">{{ t("proton.steamBuiltinTitle") }}</span>
      <ExplainInfo
        :label="t('proton.steamBuiltinTitle')"
        :topics="['explicit-mapping-count', 'steam-owned']"
      />
    </div>
    <ul v-if="entries.length" class="builtin-list">
      <li v-for="entry in entries" :key="entry.key">
        <div class="row">
          <div class="rmain">
            <div class="rname">{{ entry.displayName }}</div>
            <div class="rsub mono">
              <template v-if="entry.internalName && entry.internalName !== entry.displayName">{{ entry.internalName }} · </template>
              {{ sizeText(entry.sizeBytes, { missing: t("common.notMeasured"), measured: true }) }}
              <span class="tag steam">{{ t("proton.steamReadonly") }}</span>
            </div>
          </div>
          <template v-if="entry.selectable && entry.internalName">
            <button
              v-if="entry.usedBy.length"
              class="used"
              type="button"
              @click="emit('select-tool', entry.internalName)"
            >
              {{ t("proton.usedBy", { n: entry.usedBy.length }) }}
            </button>
            <span v-else class="used muted">{{ t("proton.unused") }}</span>
          </template>
          <span v-else class="used muted">{{ t("proton.steamRuntime") }}</span>
        </div>
      </li>
    </ul>
    <p v-else class="empty-tab">{{ t("proton.builtinEmpty") }}</p>
  </div>
</template>

<style scoped>
.panel-note { margin: 0; color: var(--fg-2); font-size: var(--text-sm); }
.builtin-list { display: grid; gap: var(--space-2); list-style: none; padding: 0; margin: 0; }
.row {
  position: relative;
  display: flex; align-items: center; gap: var(--space-3);
  background: var(--bg-2); border: 1px solid var(--line);
  border-radius: var(--r-md); padding: var(--space-3);
}
.rmain { flex: 1; min-width: 0; }
.rname { font-family: var(--font-display); font-weight: 600; font-size: var(--text-md); display: flex; align-items: center; gap: var(--space-2); }
.rsub { color: var(--fg-2); font-size: var(--text-sm); font-weight: 400; margin-top: var(--space-1); }

.tag.steam { color: var(--fg-2); border: 1px solid var(--line); margin-left: var(--space-2); }
</style>
