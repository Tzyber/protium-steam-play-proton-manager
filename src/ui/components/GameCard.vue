<script setup lang="ts">
import { ref } from "vue";
import type { Game } from "../../core/types";
import { useCover } from "../composables/useCover";
import { formatBytes } from "../format";
import { t } from "../i18n";
import { useUiStore } from "../stores/uiStore";
import PlayButton from "./PlayButton.vue";
import TierBadge from "./TierBadge.vue";

const props = defineProps<{ game: Game }>();
const ui = useUiStore();

const cardRef = ref<HTMLElement | null>(null);
const { src, onError } = useCover(() => props.game, cardRef);
</script>

<template>
  <article ref="cardRef" class="card">
    <button
      class="card-main"
      type="button"
      :aria-label="t('card.openDetails', { name: game.name })"
      @click="ui.openGame(game.appId)"
    >
      <div class="cover">
        <img
          v-if="src"
          :src="src"
          alt=""
          loading="lazy"
          decoding="async"
          @error="onError"
        />
        <div v-else class="cover-fallback" aria-hidden="true">
          <span class="fb-name">{{ game.name }}</span>
        </div>

        <div class="overlay-top">
          <TierBadge
            v-if="game.protonDb"
            :tier="game.protonDb.tier"
            :confidence="game.protonDb.confidence"
          />
        </div>
      </div>

      <div class="body">
        <h3 :title="game.name">{{ game.name }}</h3>
      </div>
    </button>

    <div class="meta">
      <span class="chip" :class="{ muted: game.compatTool === 'default' }" :title="game.compatTool">
        {{ game.compatTool }}
      </span>
      <div class="meta-right">
        <PlayButton variant="compact" :appId="game.appId" :name="game.name" />
        <span class="size mono">{{ formatBytes(game.sizeBytes) }}</span>
      </div>
    </div>
  </article>
</template>

<style scoped>
.card {
  background: var(--bg-2);
  border: 1px solid var(--line);
  border-radius: var(--r-md);
  overflow: hidden;
  cursor: default;
  /* kein transform auf hover: dynamische compositing-layer in webkitgtk
     lassen die .library-scrollbar beim hovern kurz verschwinden und flashen. */
  transition:
    border-color var(--dur-2) var(--ease-std),
    background-color var(--dur-2) var(--ease-std);
}
.card:has(.card-main:hover) {
  border-color: var(--signal-dim);
  background: var(--bg-3);
  box-shadow: 0 8px 24px -12px var(--signal-glow);
}
.card:has(.card-main:focus-visible) {
  outline: 2px solid var(--signal);
  outline-offset: 2px;
}

.card-main {
  display: block;
  width: 100%;
  background: none;
  border: none;
  padding: 0;
  margin: 0;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.card-main:focus-visible { outline: none; }

.cover {
  position: relative;
  aspect-ratio: 460 / 215;
  background: var(--bg-3);
}
.cover img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.cover-fallback {
  width: 100%;
  height: 100%;
  display: grid;
  place-items: center;
  padding: var(--space-3);
  text-align: center;
  background:
    radial-gradient(120% 100% at 50% 0%, color-mix(in srgb, var(--signal) 10%, transparent), transparent 70%),
    linear-gradient(135deg, var(--bg-3), var(--bg-1));
}
.fb-name {
  font-family: var(--font-display);
  font-weight: 600;
  font-size: var(--text-lg);
  color: var(--fg-1);
  letter-spacing: var(--tracking-tight);
}

.overlay-top { position: absolute; top: 8px; right: 8px; }

.body { padding: var(--space-3) var(--space-3) var(--space-2); }
h3 {
  margin: 0 0 var(--space-3);
  font-family: var(--font-display);
  font-size: var(--text-xl);
  font-weight: 600;
  letter-spacing: var(--tracking-tight);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.meta { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); padding: 0 var(--space-3) var(--space-3); }
.chip {
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  color: var(--signal-bright);
  background: color-mix(in srgb, var(--signal) 12%, transparent);
  border: 1px solid var(--signal-dim);
  padding: var(--space-1) var(--space-2);
  border-radius: var(--r-pill);
  max-width: 62%;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.chip.muted { color: var(--fg-2); background: transparent; border-color: var(--line); }
.size { color: var(--fg-2); font-size: var(--text-sm); white-space: nowrap; }

.meta-right { display: flex; align-items: center; gap: var(--space-2); }

.card:has(.card-main:hover) .chip.muted,
.card:has(.card-main:hover) .size {
  color: var(--fg-1);
}
</style>
