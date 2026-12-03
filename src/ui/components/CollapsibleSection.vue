<script setup lang="ts">
import { t } from "../i18n";

const props = defineProps<{
  id: string;
  title: string;
  count?: number;
  headingClass?: string;
  toggleTestId?: string;
}>();

const open = defineModel<boolean>("open", { default: true });

function toggle() {
  open.value = !open.value;
}
</script>

<template>
  <section class="collapsible">
    <div class="collapsible-head" :class="props.headingClass">
      <div class="collapsible-trigger-wrap">
        <h3 :id="`${props.id}-heading`" class="section">
          {{ props.title }}
          <span v-if="props.count !== undefined" class="count">{{ props.count }}</span>
        </h3>
        <button
          class="collapsible-toggle"
          type="button"
          :data-testid="props.toggleTestId"
          :aria-expanded="open"
          :aria-controls="`${props.id}-panel`"
          :aria-label="
            open
              ? t('proton.collapseSection', { section: props.title })
              : t('proton.expandSection', { section: props.title })
          "
          @click="toggle"
        >
          <span class="collapsible-chevron" aria-hidden="true">{{ open ? "⌃" : "⌄" }}</span>
        </button>
      </div>
      <div v-if="$slots.actions" class="collapsible-actions">
        <slot name="actions" />
      </div>
    </div>

    <slot name="notice" />

    <div
      v-show="open"
      :id="`${props.id}-panel`"
      class="collapsible-body"
      role="region"
      :aria-labelledby="`${props.id}-heading`"
    >
      <slot />
    </div>
  </section>
</template>

<style scoped>
.collapsible {
  margin-top: var(--space-4);
}

.collapsible-head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  background: var(--bg-1);
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
  transition:
    background-color var(--dur-1) var(--ease-std),
    border-color var(--dur-1) var(--ease-std);
}

.collapsible-trigger-wrap {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: var(--control-md);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  padding: var(--space-2) var(--space-3);
  border-radius: var(--r-sm);
}

.section {
  margin: 0;
  font-family: var(--font-display);
  font-size: var(--text-md);
  font-weight: 600;
  color: var(--fg-1);
}

.section .count {
  color: var(--fg-2);
  font-family: var(--font-body);
  font-weight: 400;
}

.collapsible-toggle {
  display: grid;
  place-items: center;
  width: var(--control-sm);
  height: var(--control-sm);
  padding: 0;
  border: none;
  background: transparent;
  color: var(--fg-2);
  cursor: pointer;
}

.collapsible-toggle::after {
  content: "";
  position: absolute;
  inset: 0;
}

.collapsible-toggle:focus-visible {
  outline: none;
}

.collapsible-chevron {
  font-size: var(--icon-md);
  line-height: 1;
}

.collapsible-actions {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  padding-right: var(--space-3);
}

.collapsible-head:has(.collapsible-toggle:hover) {
  background: var(--bg-2);
  border-color: var(--signal-dim);
}

.collapsible-head:has(.collapsible-toggle:hover) .section,
.collapsible-head:has(.collapsible-toggle:hover) .collapsible-toggle {
  color: var(--fg-0);
}

.collapsible-trigger-wrap:has(.collapsible-toggle:focus-visible) {
  outline: 2px solid var(--signal);
  outline-offset: 2px;
}

.collapsible-body {
  margin-top: var(--space-3);
}
</style>
