<script setup lang="ts">
// What a Russian game can't be read for yet: Windows OCR runs in English, and so is the text /played is looked for in.
import { language, t } from "../i18n";
</script>

<template>
  <p v-if="language === 'ru'" class="help">
    {{ t("With the game in Russian, LazyPoe2 can't read the texts on screen yet (Well of Souls, Runeshape tome), nor the time given by /played. The Currency tab's counters don't depend on the language.") }}
  </p>
</template>
