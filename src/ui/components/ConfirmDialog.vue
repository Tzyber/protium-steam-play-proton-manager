<script lang="ts">
let dialogCount = 0;
</script>

<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { focusFirstFocusable, restoreFocus, trapFocus } from "../a11y";
import { t } from "../i18n";

const {
  title,
  confirmLabel,
  busy = false,
} = defineProps<{
  title: string;
  confirmLabel?: string;
  busy?: boolean;
}>();
const emit = defineEmits<{ confirm: []; cancel: [] }>();

const dialogRef = ref<HTMLElement | null>(null);
const instanceId = ++dialogCount;
const titleId = `confirm-dialog-title-${instanceId}`;
const contentId = `confirm-dialog-content-${instanceId}`;

let lastFocusedElement: HTMLElement | null = null;

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.stopPropagation();
    if (!busy) emit("cancel");
    return;
  }

  trapFocus(event, dialogRef.value);
}

function cancel() {
  if (!busy) emit("cancel");
}

function confirm() {
  if (!busy) emit("confirm");
}

onMounted(async () => {
  lastFocusedElement =
    document.activeElement instanceof HTMLElement ? document.activeElement : null;
  await nextTick();
  focusFirstFocusable(dialogRef.value);
});

onBeforeUnmount(() => {
  restoreFocus(lastFocusedElement);
});
</script>

<template>
  <Teleport to="body">
    <div class="backdrop" @click.self="cancel">
      <div
        ref="dialogRef"
        class="dialog"
        role="dialog"
        aria-modal="true"
        :aria-labelledby="titleId"
        :aria-describedby="contentId"
        :aria-busy="busy"
        tabindex="-1"
        @keydown="onKeydown"
      >
        <h3 :id="titleId">{{ title }}</h3>
        <div :id="contentId" class="content"><slot /></div>
        <div class="actions">
          <button class="btn ghost" type="button" :disabled="busy" @click="cancel">
            {{ t("common.cancel") }}
          </button>
          <button class="btn danger" type="button" :disabled="busy" @click="confirm">
            {{ confirmLabel ?? t("common.confirm") }}
          </button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.backdrop { z-index: var(--z-confirm); }
h3 {
  margin: 0 0 var(--space-3);
  font-family: var(--font-display);
  font-size: var(--text-xl);
  font-weight: 600;
}
.content { color: var(--fg-1); font-size: var(--text-sm); margin-bottom: var(--space-4); }
.actions { display: flex; justify-content: flex-end; gap: var(--space-3); }
</style>
