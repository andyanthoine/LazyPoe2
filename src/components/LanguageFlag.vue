<script setup lang="ts">
// The flag standing for a language of the interface.
import type { Language } from "../i18n";
defineProps<{ code: Language }>();
</script>
<template>
  <svg aria-hidden="true" viewBox="0 0 30 20">
    <template v-if="code === 'fr'"><path fill="#fff" d="M0 0h30v20H0z"/><path fill="#2449a4" d="M0 0h10v20H0z"/><path fill="#da2938" d="M20 0h10v20H20z"/></template>
    <template v-else-if="code === 'es'"><path fill="#aa151b" d="M0 0h30v20H0z"/><path fill="#f1bf00" d="M0 5h30v10H0z"/></template>
    <template v-else-if="code === 'ru'"><path fill="#fff" d="M0 0h30v7H0z"/><path fill="#0039a6" d="M0 6.67h30v6.67H0z"/><path fill="#d52b1e" d="M0 13.33h30V20H0z"/></template>
    <template v-else><path fill="#fff" d="M0 0h30v20H0z"/><path stroke="#b22234" stroke-width="1.54" d="M0 .77h30M0 3.85h30M0 6.92h30M0 10h30M0 13.08h30M0 16.15h30M0 19.23h30"/><path fill="#3c3b6e" d="M0 0h13v10.77H0z"/><path fill="#fff" d="m2 2 .4 1 1 .1-.8.7.3 1-1-.6-.9.6.3-1-.8-.7 1-.1zM6 2l.4 1 1 .1-.8.7.3 1-1-.6-.9.6.3-1-.8-.7 1-.1zM10 2l.4 1 1 .1-.8.7.3 1-1-.6-.9.6.3-1-.8-.7 1-.1zM4 6l.4 1 1 .1-.8.7.3 1-1-.6-.9.6.3-1-.8-.7 1-.1zM8 6l.4 1 1 .1-.8.7.3 1-1-.6-.9.6.3-1-.8-.7 1-.1z"/></template>
  </svg>
</template>
<style scoped>
svg { display: block; width: 24px; height: 16px; border-radius: 2px; }
</style>
