<script setup lang="ts">
// Price labels over the game, at the right of each line a screen read priced (the Runeshape
// tome's runes…). The mouse goes through. Kept while those names are still on screen: a cheap
// look at their area every 150 ms (no text read) notices when it changed; with follow on, the
// list is read again automatically; with follow off, no automatic OCR runs and labels dismiss
// once the watched area has clearly changed.
import { onMounted, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { createLabelWatcher, type LabelItem, type WatchArea } from "../item/screen-read";
import { getSettings, type Settings } from "../settings";

let timer: number | undefined;
let readingTimer: number | undefined;
/** A read of the list is running: the dot blinks faster. */
const reading = ref(false);
let unlisten: UnlistenFn | undefined;
let unlistenSettings: UnlistenFn | undefined;
const dpr = () => window.devicePixelRatio || 1;

function stop() {
  if (timer !== undefined) window.clearInterval(timer);
  timer = undefined;
}

const watcher = createLabelWatcher({
  regionSignature: (area) => invoke<number[]>("region_signature", { area }),
  screenReread: (area) => invoke("screen_reread", { area }),
  hideLabels: () => {
    stop();
    invoke("hide_labels").catch(() => {});
  },
  onReading: () => {
    reading.value = true;
    window.clearTimeout(readingTimer);
    readingTimer = window.setTimeout(() => (reading.value = false), 600);
  },
});
const { labels, away, follow } = watcher;

onMounted(async () => {
  document.documentElement.classList.add("labels");
  watcher.applySettings(await getSettings().catch(() => null));
  unlistenSettings = await listen<Settings>("settings-changed", ({ payload }) => watcher.applySettings(payload));
  unlisten = await listen<{ labels: LabelItem[]; watch: WatchArea | null }>("labels", ({ payload }) => {
    stop();
    if (watcher.onLabels(payload)) timer = window.setInterval(() => watcher.tick(), 150);
  });
});
onUnmounted(() => {
  stop();
  window.clearTimeout(readingTimer);
  unlisten?.();
  unlistenSettings?.();
});
</script>

<template>
  <div class="layer" :class="{ away }">
    <span
      v-for="(l, i) in labels"
      :key="i"
      class="tag"
      :class="{ muted: l.muted }"
      :style="{ left: `${l.x / dpr() + 10}px`, top: `${(l.y + l.height / 2) / dpr()}px` }"
      ><template v-if="l.live && follow"><span class="dot" :class="{ reading }" aria-hidden="true"></span><b class="on">OCR ON</b> · </template>{{ l.text }}</span
    >
  </div>
</template>

<style>
html.labels, html.labels body { background: transparent !important; overflow: hidden; }
</style>

<style scoped>
.layer { position: fixed; inset: 0; pointer-events: none; }
.layer.away { visibility: hidden; }
.tag {
  position: absolute;
  transform: translateY(-50%);
  padding: 0.1rem 0.45rem;
  border-radius: 4px;
  background: rgba(20, 17, 14, 0.92);
  border: 1px solid #6b5a2e;
  color: #e8c477;
  font-weight: 600;
  font-size: 0.95rem;
  white-space: nowrap;
  box-shadow: 0 2px 6px rgba(0, 0, 0, 0.6);
}
.dot {
  display: inline-block; width: 0.55rem; height: 0.55rem; margin-right: 0.3rem; border-radius: 50%;
  background: #3ddc84; box-shadow: 0 0 4px #3ddc84; vertical-align: 0.05rem;
  animation: pulse 2s ease-in-out infinite;
}
.dot.reading { animation-duration: 0.4s; }
@keyframes pulse { 50% { opacity: 0.35; } }
.on { color: #3ddc84; font-weight: 700; }
.tag.muted { color: #9a9283; border-color: #4a4338; font-weight: 400; font-size: 0.85rem; }
</style>
