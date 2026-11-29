<script setup lang="ts">
// The filmstrip of the folder (SIDSHOW-14). Until then it is a hidden placeholder: the layout has its row, the component its place.
defineProps<{ visible: boolean }>();
</script>

<template>
  <nav v-if="visible" class="film" aria-label="Files in this folder"></nav>
</template>

<style scoped>
.film {
  height: var(--filmstrip);
  background: var(--chrome);
  border-top: 1px solid var(--line);
}
</style>
