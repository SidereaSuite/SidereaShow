<script setup lang="ts">
import { computed } from "vue";
import { formatBits, formatColour, formatPixelValue, formatPosition, formatSize, formatZoom } from "../logic/format";
import { state } from "../state";

const image = computed(() => state.doc?.image ?? null);
const hover = computed(() => state.hover);
</script>

<template>
  <footer class="status mono" role="status">
    <template v-if="image">
      <span class="item">{{ formatSize(image.width, image.height) }}</span>
      <span class="item">{{ formatBits(image.bitsPerSample, image.floatingPoint) }}</span>
      <span class="item">{{ formatColour(image.channels, image.cfa) }}</span>
      <span v-if="hover" class="item pos">{{ formatPosition(hover.x, hover.y) }}</span>
      <span v-if="hover?.value" class="item">{{ formatPixelValue(hover.value, image.floatingPoint) }}</span>
      <span class="grow"></span>
      <span v-if="state.drawError" class="problem" :title="state.drawError">{{ state.drawError }}</span>
      <span>{{ formatZoom(state.view.scale) }}</span>
    </template>
    <span v-else class="idle">No image</span>
    <span v-if="state.notice" class="notice" :title="state.notice">{{ state.notice }}</span>
  </footer>
</template>

<style scoped>
.status {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 12px;
  background: var(--chrome);
  border-top: 1px solid var(--line);
  color: var(--muted);
  font-size: var(--fs-s);
  white-space: nowrap;
  overflow: hidden;
}
/* Values are separated by a middle dot, as in docs/design.md. */
.item + .item::before {
  content: "·";
  margin-right: 8px;
}
.pos {
  min-width: 14ch;
}
.problem {
  color: var(--danger);
  overflow: hidden;
  text-overflow: ellipsis;
}
.notice {
  margin-left: auto;
  color: var(--warning);
  overflow: hidden;
  text-overflow: ellipsis;
}
.idle {
  color: var(--muted);
}
</style>
