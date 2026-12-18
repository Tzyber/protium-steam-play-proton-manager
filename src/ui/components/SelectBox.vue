<script lang="ts">
let selectBoxCount = 0;
</script>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";

const props = defineProps<{
  options: { value: string; label: string }[];
  modelValue: string;
  id?: string;
  disabled?: boolean;
  ariaLabel?: string;
}>();

const emit = defineEmits<{
  "update:modelValue": [v: string];
}>();

const open = ref(false);
const listRef = ref<HTMLUListElement | null>(null);
const btnRef = ref<HTMLButtonElement | null>(null);
const highlightIndex = ref(0);
const instanceId = ++selectBoxCount;
const triggerId = props.id ?? `select-box-trigger-${instanceId}`;
const listboxId = `select-box-listbox-${instanceId}`;

const selectedLabel = computed(
  () => props.options.find((o) => o.value === props.modelValue)?.label ?? props.modelValue,
);

function selectedIndex(): number {
  if (props.options.length === 0) return 0;
  const idx = props.options.findIndex((o) => o.value === props.modelValue);
  return idx >= 0 ? idx : 0;
}

function toggle() {
  if (props.disabled) return;
  open.value = !open.value;
  if (open.value) highlightIndex.value = selectedIndex();
}

function select(value: string) {
  emit("update:modelValue", value);
  open.value = false;
  highlightIndex.value = 0;
  nextTick(() => btnRef.value?.focus());
}

function onBtnKeydown(e: KeyboardEvent) {
  if (props.disabled) return;
  const n = props.options.length;
  if (e.key === "Tab") {
    open.value = false;
  } else if (e.key === "Escape" && open.value) {
    // per maus geöffnet, fokus noch am knopf: ESC schließt nur die liste, nicht den drawer.
    e.preventDefault();
    e.stopPropagation();
    open.value = false;
  } else if (e.key === "Enter" || e.key === " " || e.key === "ArrowDown") {
    e.preventDefault();
    open.value = true;
    if (n === 0) return;
    const idx = selectedIndex();
    highlightIndex.value = idx;
    nextTick(() => focusItem(idx));
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    open.value = true;
    if (n === 0) return;
    const idx = n - 1;
    highlightIndex.value = idx;
    nextTick(() => focusItem(idx));
  }
}

function focusItem(i: number) {
  const items = listRef.value?.querySelectorAll<HTMLElement>('[role="option"]');
  items?.[i]?.focus();
}

function onListKeydown(e: KeyboardEvent) {
  const n = props.options.length;
  if (e.key === "Tab") {
    // die fokussierte option wird unmountet; ohne rücktransport landet der
    // fokus auf <body> und die fokusfalle des drawers greift nicht mehr (audit 4.1).
    open.value = false;
    nextTick(() => btnRef.value?.focus());
  } else if (e.key === "ArrowDown") {
    e.preventDefault();
    if (n === 0) return;
    highlightIndex.value = (highlightIndex.value + 1) % n;
    nextTick(() => focusItem(highlightIndex.value));
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    if (n === 0) return;
    highlightIndex.value = (highlightIndex.value - 1 + n) % n;
    nextTick(() => focusItem(highlightIndex.value));
  } else if (e.key === "Home") {
    e.preventDefault();
    if (n === 0) return;
    highlightIndex.value = 0;
    nextTick(() => focusItem(0));
  } else if (e.key === "End") {
    e.preventDefault();
    if (n === 0) return;
    highlightIndex.value = n - 1;
    nextTick(() => focusItem(n - 1));
  } else if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    const o = props.options[highlightIndex.value];
    if (o) select(o.value);
  } else if (e.key === "Escape") {
    // stopPropagation: sonst schließt das event auch den drawer-keydown
    // (ESC schließt den drawer), obwohl nur die listbox zu schließen war.
    e.preventDefault();
    e.stopPropagation();
    open.value = false;
    nextTick(() => btnRef.value?.focus());
  }
}

// click-outside: capture-phase, nur aktiv wenn geöffnet.
// blur-basierter ansatz hat race-condition mit options-klick unter webkitgtk.
function onClickOutside(e: MouseEvent) {
  if (!open.value) return;
  const target = e.target as Node;
  if (btnRef.value?.contains(target) || listRef.value?.contains(target)) return;
  open.value = false;
}

watch(
  () => props.disabled,
  (isDisabled) => {
    if (isDisabled) open.value = false;
  },
);

watch(open, (v) => {
  if (v) document.addEventListener("click", onClickOutside, true);
  else document.removeEventListener("click", onClickOutside, true);
});

onBeforeUnmount(() => {
  open.value = false;
  document.removeEventListener("click", onClickOutside, true);
});
</script>

<template>
	<div class="sb">
		<button
			ref="btnRef"
			:id="triggerId"
			type="button"
			class="sb-btn control mono"
			:disabled="props.disabled"
			:aria-label="props.ariaLabel"
			:aria-expanded="open"
			aria-haspopup="listbox"
			:aria-controls="open ? listboxId : undefined"
			@click="toggle"
			@keydown="onBtnKeydown"
		>
			<span class="sb-label">{{ selectedLabel }}</span>
			<span class="sb-chevron" aria-hidden="true">▾</span>
		</button>
		<ul
			v-if="open"
			ref="listRef"
			:id="listboxId"
			role="listbox"
			:aria-labelledby="triggerId"
			class="sb-list mono"
			@keydown="onListKeydown"
		>
			<li
				v-for="(option, i) in options"
				:key="option.value"
				role="option"
				class="sb-opt"
				:class="{ on: option.value === modelValue, hl: i === highlightIndex }"
				:aria-selected="option.value === modelValue"
				tabindex="-1"
				@mouseenter="highlightIndex = i"
				@click="select(option.value)"
			>
				{{ option.label }}
			</li>
		</ul>
	</div>
</template>

<style scoped>
.sb { position: relative; flex: 1; min-width: 0; }
.sb-btn {
	width: 100%;
	display: flex;
	align-items: center;
	justify-content: space-between;
	gap: var(--space-2);
	padding-right: var(--space-3); /* chevron hat eigenes padding */
}
.sb-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.sb-chevron {
	flex-shrink: 0;
	font-size: var(--text-xs);
	color: var(--fg-2);
	transition: transform var(--dur-2) var(--ease-std);
}
.sb-btn[aria-expanded="true"] .sb-chevron { transform: rotate(180deg); }
.sb-btn:disabled { opacity: 0.4; cursor: default; }

.sb-list {
	position: absolute;
	top: calc(100% + 4px);
	left: 0;
	right: 0;
	z-index: var(--z-dialog);
	max-height: 240px;
	overflow-y: auto;
	/* sonst scrollt am listenende der drawer dahinter weiter */
	overscroll-behavior: contain;
	margin: 0;
	padding: var(--space-1);
	list-style: none;
	background: var(--bg-2);
	border: 1px solid var(--line-control);
	border-radius: var(--r-sm);
	box-shadow: var(--shadow-e1);
}
.sb-opt {
	padding: var(--space-2) var(--space-3);
	border-radius: 4px;
	font-size: var(--text-sm);
	color: var(--fg-1);
	cursor: pointer;
}
.sb-opt:hover,
.sb-opt:focus-visible,
.sb-opt.hl { background: var(--bg-3); color: var(--fg-0); outline: none; }
.sb-opt.on { color: var(--signal-bright); }
.sb-opt.on::before { content: "✓ "; font-size: var(--text-xs); }
</style>
