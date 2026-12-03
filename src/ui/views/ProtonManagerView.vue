<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { isManagedGeName } from "../../core/geprotonNames";
import { countPrefixesForTool } from "../../core/prefixDrift";
import type { CompatTool } from "../../core/types";
import BuiltinToolsPanel from "../components/BuiltinToolsPanel.vue";
import CollapsibleSection from "../components/CollapsibleSection.vue";
import ExplainInfo from "../components/ExplainInfo.vue";
import ReleaseRow from "../components/ReleaseRow.vue";
import SelectBox from "../components/SelectBox.vue";
import { relativeTime } from "../dateTime";
import { formatKnownBytes, sizeText } from "../format";
import { formatError } from "../formatError";
import { compatOptions as buildCompatOptions } from "../gameConfig";
import { t } from "../i18n";
import { formatSizeSummary } from "../sizeSummary";
import { useConfigStore } from "../stores/configStore";
import { useConfirmStore } from "../stores/confirmStore";
import { useProtonStore } from "../stores/protonStore";
import { useScanStore } from "../stores/scanStore";
import { useUiStore } from "../stores/uiStore";

const proton = useProtonStore();
const scan = useScanStore();
const confirm = useConfirmStore();
const ui = useUiStore();
const config = useConfigStore();

onMounted(() => proton.init());

// F3 Teil 2: globaler Proton-Standard (CompatToolMapping["0"]).
const defaultSelection = ref("__default__");
const defaultSaving = ref(false);
const defaultError = ref<string | null>(null);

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
  defaultError.value = null;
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
          ui.showNotification(t("proton.defaultSaved"));
        } catch (e: unknown) {
          defaultError.value = formatError(e);
        } finally {
          defaultSaving.value = false;
        }
      },
    },
    reservation,
  );
  if (!accepted) confirm.release(reservation);
}

/** Blockiert eine laufende oder reservierte Aktion das Entfernen? */
const removeBlocked = computed(
  () => proton.busyRemove !== null || confirm.reserved || confirm.busy,
);

function removable(tt: CompatTool): boolean {
  return tt.source === "user" && isManagedGeName(tt.name);
}

function prefixCountText(tt: CompatTool): string {
  const evidence = countPrefixesForTool(
    scan.games ?? [],
    scan.prefixMetaByAppId ?? {},
    proton.installedTools,
    scan.builtinProtons ?? [],
    tt,
    scan.prefixMetaStatus === "ready",
  );
  return evidence.measured
    ? t("proton.prefixFormatCount", { n: evidence.matched })
    : t("proton.prefixFormatNotMeasured");
}

// abgleich über den VERZEICHNISNAMEN: r.installName ist der autorisierte
// ordnername in compatibilitytools.d (= tt.name). r.tag bleibt der release-
// und job-schlüssel; internalName aus der tool-vdf kann davon abweichen.
const installedNames = computed(() => new Set(proton.installedTools.map((tt) => tt.name)));

const mappedTools = computed(() => proton.installedTools.filter((tool) => tool.usedBy.length > 0));
const mappedSize = computed(() => formatSizeSummary(mappedTools.value, formatKnownBytes));

const statusFlash = ref(false);
let flashTimer: ReturnType<typeof setTimeout> | null = null;
/** Kurzes aufleuchten der Statuszeile nach dem Refresh: lang genug zum sehen,
 *  kurz genug, um nicht als dauerzustand zu wirken. */
const STATUS_FLASH_MS = 1400;
async function refreshReleases() {
  await proton.loadReleases(true); // expliziter klick → cache umgehen
  statusFlash.value = true;
  if (flashTimer) clearTimeout(flashTimer);
  flashTimer = setTimeout(() => {
    statusFlash.value = false;
  }, STATUS_FLASH_MS);
}
// Date.now() ist nicht reaktiv; ohne takt bliebe „gerade eben" stehen.
const now = ref(Date.now());
const nowTimer = setInterval(() => {
  now.value = Date.now();
}, 60_000);
onBeforeUnmount(() => {
  if (flashTimer) clearTimeout(flashTimer);
  clearInterval(nowTimer);
});

const statusLine = computed(() => {
  if (proton.loading) return null;
  if (proton.lastSource == null) return null;
  const n = proton.releases.length;
  switch (proton.lastSource) {
    case "fresh":
      return { icon: "✓", text: t("proton.statusUpdated", { n }), ok: true };
    case "not-modified":
    case "cache":
      return proton.lastFetchedAt == null
        ? null
        : {
            icon: "✓",
            text: t("proton.statusCurrent", {
              when: relativeTime(proton.lastFetchedAt, now.value),
            }),
            ok: true,
          };
    case "offline":
      return proton.lastFetchedAt == null
        ? { icon: "⚠", text: t("proton.statusOfflineNever"), ok: false }
        : {
            icon: "⚠",
            text: t("proton.statusOffline", {
              when: relativeTime(proton.lastFetchedAt, now.value),
            }),
            ok: false,
          };
    default:
      return null;
  }
});
</script>

<template>
  <section class="pm">
    <header class="bar">
      <div class="title">
        <span class="label">{{ t("filter.proton") }}</span>
        <h1>{{ t("proton.versions") }}</h1>
      </div>
      <div class="update">
        <button
          class="rescan"
          type="button"
          :disabled="proton.loading"
          :aria-describedby="proton.loading ? 'proton-rescan-reason' : undefined"
          @click="refreshReleases"
        >
          {{ proton.loading ? t("proton.loading") : t("proton.refreshReleases") }}
        </button>
        <span v-if="proton.loading" id="proton-rescan-reason" class="sr-only">
          {{ t("proton.rescanBlocked") }}
        </span>
        <div
          v-if="statusLine"
          class="statusline"
          role="status"
          :class="{ warn: !statusLine.ok, flash: statusFlash }"
        >
          <span class="ic" aria-hidden="true">{{ statusLine.icon }}</span> {{ statusLine.text }}
        </div>
      </div>
    </header>

    <!-- globaler standard (F3): gilt für alle spiele ohne eigene zuordnung -->
    <div class="default-panel" data-testid="global-default">
      <div class="default-head">
        <h3 class="section">{{ t("proton.defaultTitle") }}</h3>
        <ExplainInfo :label="t('proton.defaultTitle')" :topics="['global-default']" />
      </div>
      <div class="default-row">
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
      <p class="rsub">{{ t("proton.defaultHint") }}</p>
      <p v-if="defaultError" class="hint" role="alert" data-testid="global-default-error">
        {{ defaultError }}
      </p>
    </div>

    <!-- installiert -->
    <CollapsibleSection
      id="proton-installed"
      :title="t('proton.installed')"
      :count="proton.installedTools.length"
      heading-class="installed-heading"
      toggle-test-id="toggle-section-installed"
      :open="ui.protonSections.installed"
      @update:open="ui.setProtonSection('installed', $event)"
    >
      <template #actions>
        <ExplainInfo :label="t('proton.installed')" :topics="['explicit-mapping-count', 'prefix-format-state', 'ge-delete-scope']" />
      </template>
      <!-- A-05: der löschfehler gehört zum installiert-abschnitt; vorher lag er in
           `loadError` und erschien damit unter der release-überschrift. -->
      <template #notice>
        <div v-if="proton.removeError" class="hint" role="alert" data-testid="remove-error">
          {{ proton.removeError }}
        </div>
      </template>
      <p class="rsub mapping-summary" data-testid="mapping-summary">{{ t("proton.mappingSummary", { n: mappedTools.length, size: mappedSize }) }}</p>
      <ul class="list" :aria-busy="proton.loading">
        <li v-for="tt in proton.installedTools" :key="tt.name">
          <div class="row">
            <div class="rmain">
              <div class="rname">{{ tt.displayName }}</div>
              <div class="rsub mono">
                {{ tt.internalName }} · {{ sizeText(tt.sizeBytes) }}
                <span v-if="tt.source === 'system'" class="tag distro">{{ t("proton.distroReadonly") }}</span>
              </div>
              <div class="rsub" data-testid="tool-prefix-count">{{ prefixCountText(tt) }}</div>
            </div>
            <button
              v-if="tt.usedBy.length"
              class="used"
              type="button"
              @click="ui.showLibraryForTool(tt.internalName)"
            >
              {{ t("proton.usedBy", { n: tt.usedBy.length }) }}
            </button>
            <span v-else class="used muted">{{ t("proton.unused") }}</span>
            <button
              v-if="removable(tt)"
              class="rm"
              type="button"
              :disabled="removeBlocked"
              :aria-describedby="removeBlocked ? `proton-remove-reason-${tt.name}` : undefined"
              :aria-label="t('proton.deleteToolLabel', { name: tt.name })"
              :aria-busy="proton.busyRemove === tt.name"
              @click="proton.remove(tt)"
            >
              {{ proton.busyRemove === tt.name ? "…" : t("common.delete") }}
            </button>
            <!-- Sperrgrund bzw. Schloss gehören zum selben Zustand: an `removable`,
                 nicht aneinander. Sonst zeigt ein nicht entfernbares Tool bei
                 globaler Sperre die Begründung ohne Knopf, und bei aufgehobener
                 Sperre erscheint das Schloss ohne Aussage. -->
            <span
              v-if="removable(tt) && removeBlocked"
              :id="`proton-remove-reason-${tt.name}`"
              class="sr-only"
            >
              {{ t("proton.removeBlocked") }}
            </span>
            <span v-else-if="!removable(tt)" class="rm-lock" :title="t('proton.notManageable')"
              ><span aria-hidden="true">🔒</span
              ><span class="sr-only">{{ t("proton.notManageable") }}</span></span
            >
          </div>
        </li>
      </ul>
    </CollapsibleSection>

    <BuiltinToolsPanel
      :builtin-protons="scan.builtinProtons ?? []"
      :runtimes="scan.runtimes ?? []"
      :open="ui.protonSections.builtin"
      @update:open="ui.setProtonSection('builtin', $event)"
      @select-tool="ui.showLibraryForTool"
    />

    <!-- verfügbar -->
    <CollapsibleSection
      id="proton-releases"
      :title="t('proton.geReleases')"
      :count="proton.releases.length"
      toggle-test-id="toggle-section-releases"
      :open="ui.protonSections.releases"
      @update:open="ui.setProtonSection('releases', $event)"
    >
      <template #notice>
        <div v-if="proton.loadError" class="hint" role="alert" data-testid="releases-error">{{ proton.loadError }}</div>
        <div v-if="proton.extractLeftovers.length" class="leftovers">
          <button
            v-for="name in proton.extractLeftovers"
            :key="name"
            class="rm"
            type="button"
            data-testid="remove-leftover"
            :disabled="removeBlocked"
            :aria-busy="proton.busyRemove === name"
            @click="proton.removeLeftover(name)"
          >
            {{ proton.busyRemove === name ? "…" : t("proton.removeLeftover", { name }) }}
          </button>
        </div>
        <div v-if="proton.warning" class="hint hint--warning" role="status">
          {{ proton.warning.msg }}
          <button type="button" class="hint-close" :aria-label="t('drawer.close')" @click="proton.clearWarning()">×</button>
        </div>
      </template>
      <ul class="list" :aria-busy="proton.loading">
        <li v-for="r in proton.releases" :key="r.tag">
          <ReleaseRow :release="r" :installed="installedNames.has(r.installName)" />
        </li>
      </ul>
    </CollapsibleSection>

  </section>
</template>

<style scoped>
.pm {
  height: 100%;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-gutter: stable;
  padding: var(--view-pad);
}
.default-panel {
  margin-bottom: var(--space-5);
  padding: var(--space-3);
  border: 1px solid var(--line-soft);
  border-radius: var(--r-sm);
  background: var(--bg-1);
}
.default-head { display: flex; align-items: center; gap: var(--space-2); }
.default-head .section {
  margin: 0;
  font-family: var(--font-display);
  font-size: var(--text-md);
  font-weight: 600;
  color: var(--fg-1);
}
.default-row { display: flex; align-items: center; gap: var(--space-2); margin-top: var(--space-2); }
.default-row .rescan { flex-shrink: 0; }
.update { position: relative; display: flex; flex-direction: column; align-items: flex-end; gap: var(--space-2); }
.statusline {
  font-family: var(--font-body);
  font-size: var(--text-sm);
  color: var(--fg-1);
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-1) var(--space-3);
  border-radius: 999px;
  background: var(--bg-2);
  border: 1px solid var(--line);
  transition: background 0.3s, border-color 0.3s, color 0.3s;
}
.statusline .ic { color: var(--success-text); font-size: var(--icon-md); }
.statusline.warn { color: var(--warning-text); }
.statusline.warn .ic { color: var(--warning-text); }
.statusline.flash {
  color: var(--signal-bright);
  border-color: var(--signal);
  background: color-mix(in srgb, var(--signal) 16%, transparent);
}

.rescan {
  background: var(--bg-2); color: var(--fg-1);
  border: 1px solid var(--line); border-radius: var(--r-sm);
  padding: var(--space-2) var(--space-3); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer;
}
.rescan:hover:not(:disabled) { color: var(--fg-0); border-color: var(--signal-dim); }

.rmain { flex: 1; min-width: 0; }
.rname { font-family: var(--font-display); font-weight: 600; font-size: var(--text-md); display: flex; align-items: center; gap: var(--space-2); }
.rsub { color: var(--fg-2); font-size: var(--text-sm); font-weight: 400; margin-top: var(--space-1); }
.mapping-summary { margin: 0 0 var(--space-3); }

.tag { font-family: var(--font-body); font-size: var(--text-xs); text-transform: uppercase; letter-spacing: var(--tracking-label); padding: var(--space-1) var(--space-2); border-radius: 999px; }
.tag.distro { color: var(--fg-2); border: 1px solid var(--line); margin-left: var(--space-2); }

.used { background: none; border: 1px solid var(--signal-dim); color: var(--signal-bright); border-radius: var(--r-sm); padding: var(--space-1) var(--space-2); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer; white-space: nowrap; }
.used.muted { color: var(--fg-2); border-color: var(--line); cursor: default; }

.rm { background: none; border: 1px solid var(--error-border); color: var(--danger-fg); border-radius: var(--r-sm); padding: var(--space-1) var(--space-3); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer; }
.rm:hover:not(:disabled) { background: var(--error-surface); }
.rm-lock { position: relative; color: var(--fg-2); font-size: var(--text-sm); }

.list { display: grid; gap: var(--space-2); list-style: none; padding: 0; margin: 0; }
.row {
  position: relative;
  display: flex; align-items: center; gap: var(--space-3);
  background: var(--bg-2); border: 1px solid var(--line);
  border-radius: var(--r-md); padding: var(--space-3);
}

.hint { color: var(--danger-fg); font-family: var(--font-body); font-size: var(--text-xs); margin: var(--space-2) 0 0; }
.leftovers { display: flex; flex-wrap: wrap; gap: var(--space-2); margin: var(--space-2) 0 0; }
.hint--warning { color: var(--warning-text); display: flex; align-items: center; gap: var(--space-2); }
.hint-close {
  flex: 0 0 32px;
  width: 32px;
  height: 32px;
  display: grid;
  place-items: center;
  background: none;
  border: none;
  color: inherit;
  cursor: pointer;
  font-size: var(--icon-md);
  line-height: 1;
  padding: 0;
}
.hint-close:hover { opacity: 0.6; }
</style>
