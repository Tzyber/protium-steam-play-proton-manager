<script lang="ts">
export interface TabItem {
  id: string;
  label: string;
  count?: number;
  unseenError?: boolean;
  unseenErrorLabel?: string;
}
</script>

<script setup lang="ts">
import { nextTick, ref } from "vue";
import { nextTabIndex } from "../a11y";

const props = defineProps<{
  tabs: readonly TabItem[];
  modelValue: string;
  idPrefix: string;
  ariaLabel?: string;
}>();

const emit = defineEmits<{
  "update:modelValue": [value: string];
}>();

const tabEls = ref<(HTMLButtonElement | null)[]>([]);

function setTabRef(el: unknown, i: number) {
  tabEls.value[i] = el instanceof HTMLButtonElement ? el : null;
}

/** pfeiltasten-navigation nach WAI-ARIA tabs-pattern */
function onTabKeydown(e: KeyboardEvent, i: number) {
  const next = nextTabIndex(e.key, i, props.tabs.length);
  if (next === null) return;
  const target = props.tabs[next];
  if (!target) return;
  e.preventDefault();
  emit("update:modelValue", target.id);
  nextTick(() => tabEls.value[next]?.focus());
}

function select(id: string) {
  emit("update:modelValue", id);
}
</script>

<template>
  <div class="tabs" role="tablist" :aria-label="props.ariaLabel">
    <button
      v-for="(item, i) in tabs"
      :key="item.id"
      :ref="(el) => setTabRef(el, i)"
      type="button"
      class="tab"
      :class="{ on: modelValue === item.id }"
      role="tab"
      :id="`${idPrefix}-tab-${item.id}`"
      :aria-selected="modelValue === item.id"
      :aria-controls="`${idPrefix}-panel-${item.id}`"
      :aria-describedby="item.unseenError ? `${idPrefix}-tab-error-${item.id}` : undefined"
      :tabindex="modelValue === item.id ? 0 : -1"
      @click="select(item.id)"
      @keydown="onTabKeydown($event, i)"
    >
      {{ item.label }}
      <span v-if="item.count !== undefined" class="tab-count">{{ item.count }}</span>
      <span v-if="item.unseenError" class="tab-error-dot" aria-hidden="true" />
      <span v-if="item.unseenError" :id="`${idPrefix}-tab-error-${item.id}`" class="sr-only">
        {{ item.unseenErrorLabel }}
      </span>
    </button>
  </div>
</template>

<style scoped>
.tab {
  position: relative;
}
.tab-error-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--danger-fg);
  flex-shrink: 0;
}
</style>
