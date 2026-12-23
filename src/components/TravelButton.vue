<script setup lang="ts">
// The house button of an offer: Travel to the seller's hideout, as the trade site's own button (one
// click, one request). Shown only once the user turned it on in Options → Price check.
import { computed, nextTick, onUnmounted, shallowRef } from "vue";
import AppIcon from "./AppIcon.vue";
import { t } from "../i18n";
import { travelState, travelling, travelTo } from "../travel";

const props = defineProps<{
  /** The offer's travel ticket: only with the user's login. */
  ticket?: string;
  /** False once the list moved on to another search or closed. */
  stillCurrent?: () => boolean;
}>();
const emit = defineEmits<{ layout: []; error: [text: string] }>();
let alive = true;
onUnmounted(() => { alive = false; });
/** The click this button shows ("asking" or "going"), bound to the ticket and search it belongs to. */
const asked = shallowRef<{ ticket?: string; still?: () => boolean; kind: "asking" | "going" } | null>(null);
const state = computed(() =>
  asked.value && asked.value.ticket === props.ticket && asked.value.still === props.stillCurrent ? asked.value.kind : "",
);

async function travel() {
  if (state.value || travelling.value) return;
  const ticket = props.ticket;
  const still = props.stillCurrent;
  const mine = { ticket, still, kind: "asking" as const };
  asked.value = mine;
  const current = () => alive && props.ticket === ticket && props.stillCurrent === still && (!still || still());
  const gone = await travelTo(
    ticket,
    (text) => {
      emit("error", text);
      nextTick(() => emit("layout"));
    },
    current,
  );
  if (asked.value === mine) asked.value = gone && current() ? { ticket, still, kind: "going" } : null;
}
</script>

<template>
  <template v-if="travelState.on">
    <span v-if="state" class="travelled">{{ state === "asking" ? "…" : t("Travelling…") }}</span>
    <button
      v-else
      class="hideout"
      :class="{ off: !travelState.login || !ticket }"
      :disabled="travelling"
      :title="t(travelState.login ? 'Travel to the seller\'s hideout (with your trade-site login, at your own risk)' : 'Travel to the seller\'s hideout: needs your pathofexile.com login (Options → Price check)')"
      @click="travel"
    >
      <AppIcon name="house" style="width:13px;height:13px" />
    </button>
  </template>
</template>

<style scoped>
.hideout { background: #1e1a15; color: #e8c477; border: 1px solid #3a342a; border-radius: 3px; cursor: pointer; font: inherit; line-height: 1; padding: 0.1rem 0.3rem; margin: 0 0.2rem; vertical-align: middle; }
.hideout.off, .hideout:disabled { opacity: 0.45; }
.travelled { margin: 0 0.2rem; color: #2fd6a6; font-size: 0.85em; }
</style>
