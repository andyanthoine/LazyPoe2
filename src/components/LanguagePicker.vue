<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getSettings, saveSettings, type Settings } from "../settings";
import { language, LANGUAGES, t, type Language } from "../i18n";
import LanguageFlag from "./LanguageFlag.vue";
import { languageSwitched } from "../spanish-note";
defineProps<{ compact?: boolean }>();
const chosen = ref<Settings['language']>('auto');
const open = ref(false);
const busy = ref(false);
const failed = ref(false);
const root = ref<HTMLElement>();
const trigger = ref<HTMLButtonElement>();
const flags = ref<HTMLButtonElement[]>([]);
const languages = Object.keys(LANGUAGES) as Language[];
let unlisten: UnlistenFn | undefined;
let disposed = false;
function close(focus = false) { open.value = false; if (focus) trigger.value?.focus(); }
function outside(event: PointerEvent) { if (!root.value?.contains(event.target as Node)) close(); }
async function toggle() { open.value = !open.value; if (open.value) { await nextTick(); flags.value[0]?.focus(); } }
function navigate(event: KeyboardEvent) {
  if (event.key === 'Escape') { event.preventDefault(); close(true); }
  else if (['ArrowRight','ArrowDown','ArrowLeft','ArrowUp','Home','End'].includes(event.key) && open.value) {
    event.preventDefault();
    const buttons = flags.value.filter(button => button?.isConnected);
    const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const index = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 : (current + (['ArrowLeft','ArrowUp'].includes(event.key) ? -1 : 1) + buttons.length) % buttons.length;
    buttons[index]?.focus();
  }
}
onMounted(async () => {
  document.addEventListener('pointerdown', outside);
  chosen.value = (await getSettings()).language;
  const release = await listen<Settings>('settings-changed', ({payload}) => { chosen.value = payload.language; });
  if (disposed) release(); else unlisten = release;
});
onUnmounted(() => { disposed = true; unlisten?.(); document.removeEventListener('pointerdown', outside); });
async function change(value: Language) {
  if (busy.value) return;
  busy.value = true; failed.value = false;
  try {
    const before = chosen.value;
    const updated = await saveSettings({language: value});
    chosen.value = updated.language;
    languageSwitched(before, updated.language);
    close(true);
  } catch { failed.value = true; }
  finally { busy.value = false; }
}
</script>
<template>
  <div ref="root" class="language-picker" :class="{compact}" @keydown="navigate" @focusout="event => { if (!root?.contains(event.relatedTarget as Node)) close(); }">
    <button ref="trigger" type="button" class="flag" :aria-label="t('Language') + ': ' + LANGUAGES[language]" aria-haspopup="true" :aria-expanded="open" @click="toggle">
      <LanguageFlag :code="language" />
    </button>
    <div v-if="open" class="flags" :aria-label="t('Language')">
      <button v-for="(code, index) in languages.filter(code => code !== language)" :key="code" :ref="el => { if (el) flags[index] = el as HTMLButtonElement; }" type="button" class="flag" :disabled="busy" :aria-label="LANGUAGES[code]" :title="LANGUAGES[code]" @click="change(code)">
        <LanguageFlag :code="code" />
      </button>
    </div>
    <span v-if="failed" class="error" role="alert">!</span>
  </div>
</template>
<style scoped>
.language-picker { position: relative; display: inline-flex; align-items: center; }
.flag { display: flex; padding: 0.3em; background: transparent; }
.flags { position: absolute; top: 100%; left: 0; z-index: 100; display: flex; gap: 0.3em; padding: 0.35em; background: var(--raised); border: 1px solid var(--line2); border-radius: 9px; }
.error { color: var(--bad); font-weight: 800; }
</style>
