<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { steamUsableTools } from "../../core/compatTools";
import { isManagedGeName } from "../../core/geprotonNames";
import { countPrefixesForTool } from "../../core/prefixDrift";
import type { CompatTool } from "../../core/types";
import { nextTabIndex } from "../a11y";
import BuiltinToolsPanel from "../components/BuiltinToolsPanel.vue";
import ExplainInfo from "../components/ExplainInfo.vue";
import GlobalDefaultPanel from "../components/GlobalDefaultPanel.vue";
import ReleaseRow from "../components/ReleaseRow.vue";
import { relativeTime } from "../dateTime";
import { formatKnownBytes, sizeText } from "../format";
import { t } from "../i18n";
import { formatSizeSummary } from "../sizeSummary";
import { useConfirmStore } from "../stores/confirmStore";
import { useProtonStore } from "../stores/protonStore";
import { useScanStore } from "../stores/scanStore";
import { type ProtonTabId, useUiStore } from "../stores/uiStore";

const proton = useProtonStore();
const scan = useScanStore();
const confirm = useConfirmStore();
const ui = useUiStore();

onMounted(() => proton.init());

const TABS: ProtonTabId[] = ["installed", "releases", "builtin"];
const tabEls = ref<(HTMLButtonElement | null)[]>([]);

function setTabRef(el: unknown, i: number) {
  tabEls.value[i] = el instanceof HTMLButtonElement ? el : null;
}

/** pfeiltasten-navigation nach WAI-ARIA tabs-pattern */
function onTabKeydown(e: KeyboardEvent, i: number) {
  const next = nextTabIndex(e.key, i, TABS.length);
  if (next === null) return;
  const target = TABS[next];
  if (!target) return;
  e.preventDefault();
  ui.setProtonTab(target);
  nextTick(() => tabEls.value[next]?.focus());
}

const tabCount = (id: ProtonTabId) =>
  id === "installed"
    ? proton.installedTools.length
    : id === "releases"
      ? proton.releases.length
      : (scan.builtinProtons?.length ?? 0) + (scan.runtimes?.length ?? 0);

const tabLabel = (id: ProtonTabId) =>
  id === "installed"
    ? t("proton.installed")
    : id === "releases"
      ? t("proton.geReleases")
      : t("proton.steamBuiltinTitle");

const tabUnseenError = (id: ProtonTabId): boolean => {
  if (ui.protonTab === id) return false;
  if (id === "installed") {
    return Boolean(proton.removeError && proton.removeErrorTarget !== "extractLeftover");
  }
  if (id === "releases") {
    return Boolean(
      proton.loadError || (proton.removeError && proton.removeErrorTarget === "extractLeftover"),
    );
  }
  return false;
};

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
    steamUsableTools(proton.installedTools),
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
  await proton.loadReleases(true); // expliziter klick -> cache umgehen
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
        <div
          v-if="statusLine"
          class="statusline"
          role="status"
          :class="{ warn: !statusLine.ok, flash: statusFlash }"
        >
          <span class="ic" aria-hidden="true">{{ statusLine.icon }}</span> {{ statusLine.text }}
        </div>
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
      </div>
    </header>

    <GlobalDefaultPanel />

    <div class="tabs" role="tablist" :aria-label="t('proton.tabsLabel')">
      <button
        v-for="(id, i) in TABS"
        :key="id"
        :ref="(el) => setTabRef(el, i)"
        type="button"
        class="tab"
        :class="{ on: ui.protonTab === id }"
        role="tab"
        :id="`pm-tab-${id}`"
        :aria-selected="ui.protonTab === id"
        :aria-controls="`pm-panel-${id}`"
        :aria-describedby="tabUnseenError(id) ? `pm-tab-error-${id}` : undefined"
        :tabindex="ui.protonTab === id ? 0 : -1"
        @click="ui.setProtonTab(id)"
        @keydown="onTabKeydown($event, i)"
      >
        {{ tabLabel(id) }}
        <span class="tab-count">{{ tabCount(id) }}</span>
        <span v-if="tabUnseenError(id)" class="tab-error-dot" aria-hidden="true" />
        <span v-if="tabUnseenError(id)" :id="`pm-tab-error-${id}`" class="sr-only">
          {{ t("proton.tabUnseenError") }}
        </span>
      </button>
    </div>

    <div class="pm-scroller">
      <!-- installiert -->
      <div
        v-show="ui.protonTab === 'installed'"
        id="pm-panel-installed"
        class="panel"
        role="tabpanel"
        aria-labelledby="pm-tab-installed"
        tabindex="0"
      >
        <div class="panel-head installed-heading">
          <p class="rsub mapping-summary" data-testid="mapping-summary">
            {{ t("proton.mappingSummary", { n: mappedTools.length, size: mappedSize }) }}
          </p>
          <ExplainInfo
            :label="t('proton.installed')"
            :topics="['explicit-mapping-count', 'prefix-format-state', 'ge-delete-scope']"
          />
        </div>
        <div
          v-if="proton.removeError && proton.removeErrorTarget !== 'extractLeftover'"
          class="hint panel-notice"
          role="alert"
          data-testid="remove-error"
        >
          {{ proton.removeError }}
        </div>
        <ul v-if="proton.installedTools.length" class="list" :aria-busy="proton.loading">
          <li v-for="(tt, idx) in proton.installedTools" :key="`${tt.source}:${tt.name}:${tt.internalName}:${idx}`">
            <div class="row">
              <div class="rmain">
                <div class="rname">
                  {{ tt.displayName }}
                  <span v-if="tt.source === 'system'" class="tag distro">{{ t("proton.distroReadonly") }}</span>
                  <span v-if="!tt.steamUsable" class="tag warn" data-testid="tool-unusable">{{ t("proton.unusableVdf") }}</span>
                </div>
                <div class="rsub mono">
                  <template v-if="tt.internalName !== tt.displayName">{{ tt.internalName }} · </template>{{ sizeText(tt.sizeBytes) }} · <span data-testid="tool-prefix-count">{{ prefixCountText(tt) }}</span>
                </div>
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
              <span v-else-if="!removable(tt)" class="rm-lock" :title="t('proton.notManageable')">
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <rect x="3" y="7" width="10" height="7" rx="1.5" stroke="currentColor" stroke-width="1.5" />
                  <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
                </svg>
                <span class="sr-only">{{ t("proton.notManageable") }}</span>
              </span>
            </div>
          </li>
        </ul>
        <p v-else class="empty-tab">{{ t("proton.installedEmpty") }}</p>
      </div>

      <!-- verfügbar -->
      <div
        v-show="ui.protonTab === 'releases'"
        id="pm-panel-releases"
        class="panel"
        role="tabpanel"
        aria-labelledby="pm-tab-releases"
        tabindex="0"
      >
        <div v-if="proton.loadError" class="hint panel-notice" role="alert" data-testid="releases-error">
          {{ proton.loadError }}
        </div>
        <div
          v-if="proton.removeError && proton.removeErrorTarget === 'extractLeftover'"
          class="hint panel-notice"
          role="alert"
          data-testid="leftover-remove-error"
        >
          {{ proton.removeError }}
        </div>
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
        <div v-if="proton.warning" class="hint hint--warning panel-notice" role="status">
          {{ proton.warning.msg }}
          <button type="button" class="hint-close" :aria-label="t('drawer.close')" @click="proton.clearWarning()">×</button>
        </div>
        <ul v-if="proton.releases.length" class="list" :aria-busy="proton.loading">
          <li v-for="r in proton.releases" :key="r.tag">
            <ReleaseRow :release="r" :installed="installedNames.has(r.installName)" />
          </li>
        </ul>
        <p v-else-if="!proton.loading" class="empty-tab">{{ t("proton.noReleases") }}</p>
      </div>

      <!-- Steam-intern -->
      <div
        v-show="ui.protonTab === 'builtin'"
        id="pm-panel-builtin"
        class="panel"
        role="tabpanel"
        aria-labelledby="pm-tab-builtin"
        tabindex="0"
      >
        <BuiltinToolsPanel
          :builtin-protons="scan.builtinProtons ?? []"
          :runtimes="scan.runtimes ?? []"
          @select-tool="ui.showLibraryForTool"
        />
      </div>
    </div>
  </section>
</template>

<style scoped>
.pm {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
  overflow-x: hidden;
  padding: var(--view-pad) 0 0;
}
.bar {
  flex: 0 0 auto;
  padding: 0 var(--view-pad);
  flex-wrap: wrap;
  gap: var(--space-3);
}

.update { position: relative; display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-3); }
.statusline {
  font-family: var(--font-body);
  font-size: var(--text-sm);
  color: var(--fg-1);
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-1) var(--space-3);
  border-radius: var(--r-pill);
  background: var(--bg-2);
  border: 1px solid var(--line);
  transition:
    background var(--dur-3) var(--ease-std),
    border-color var(--dur-3) var(--ease-std),
    color var(--dur-3) var(--ease-std);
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
  display: inline-flex; align-items: center; justify-content: center; min-height: var(--control-sm);
  background: var(--bg-2); color: var(--fg-1);
  border: 1px solid var(--line); border-radius: var(--r-sm);
  padding: var(--space-1) var(--space-3); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer;
}
.rescan:hover:not(:disabled) { color: var(--fg-0); border-color: var(--signal-dim); }
.rescan:disabled { opacity: 0.4; cursor: default; }

.tab { position: relative; }
.tab-error-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--danger-fg);
  flex-shrink: 0;
}
.pm-scroller {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-gutter: stable;
  padding: 0 var(--view-pad) var(--view-pad);
}
.panel {
  padding-top: var(--space-4);
}
.panel:focus-visible { outline: 2px solid var(--signal); outline-offset: 4px; border-radius: var(--r-sm); }

.rmain { flex: 1; min-width: 0; }
.rname { font-family: var(--font-display); font-weight: 600; font-size: var(--text-md); display: flex; align-items: center; gap: var(--space-2); }
.rsub { color: var(--fg-2); font-size: var(--text-sm); font-weight: 400; margin-top: var(--space-1); }
.mapping-summary { margin: 0; }

.tag.distro { color: var(--fg-2); border: 1px solid var(--line); margin-left: var(--space-2); }
.tag.warn { color: var(--warning-text); background: var(--warning-surface); border: 1px solid var(--warning-border); }

.rm {
  display: inline-flex; align-items: center; justify-content: center; min-height: var(--control-sm);
  background: none; border: 1px solid var(--error-border); color: var(--danger-fg); border-radius: var(--r-sm); padding: var(--space-1) var(--space-3); font-family: var(--font-body); font-size: var(--text-md); cursor: pointer;
}
.rm:hover:not(:disabled) { background: var(--error-surface); }
.rm:disabled { opacity: 0.4; cursor: default; }
.rm-lock {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--control-xs);
  height: var(--control-xs);
  color: var(--fg-2);
  font-size: var(--text-sm);
}

.list { display: grid; gap: var(--space-2); list-style: none; padding: 0; margin: 0; }
.row {
  position: relative;
  display: flex; align-items: center; gap: var(--space-3);
  background: var(--bg-2); border: 1px solid var(--line);
  border-radius: var(--r-md); padding: var(--space-3);
}

.hint { color: var(--danger-fg); font-family: var(--font-body); font-size: var(--text-xs); margin: var(--space-2) 0 0; }
.panel-notice { margin-bottom: var(--space-3); }
.leftovers { display: flex; flex-wrap: wrap; gap: var(--space-2); margin: 0 0 var(--space-3); }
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
