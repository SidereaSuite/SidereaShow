<script setup lang="ts">
import { computed } from "vue";
import { formatBits, formatColour, formatPixelValue, formatPosition, formatSize, formatZoom } from "../logic/format";
import { state } from "../state";

const hover = computed(() => state.hover);
/** A problem while drawing: the one of A, or the one of B. */
const problem = computed(() => state.drawError ?? state.compare.drawError);
/** The image the left part of the bar is about: with a comparison the one under the pointer (the visible one while blinking), else A. */
const slot = computed(() => (state.compare.on ? (hover.value?.slot ?? (state.compare.layout === "blink" ? state.compare.shows : "a")) : "a"));
const image = computed(() => (slot.value === "b" && state.compare.b ? state.compare.b.image : (state.doc?.image ?? null)));
</script>

<template>
  <footer class="status mono" role="status">
    <template v-if="image">
      <span v-if="state.compare.on" class="item slot" :aria-label="`Image ${slot.toUpperCase()}`">{{ slot.toUpperCase() }}</span>
      <span class="item">{{ formatSize(image.width, image.height) }}</span>
      <span class="item">{{ formatBits(image.bitsPerSample, image.floatingPoint) }}</span>
      <span class="item">{{ formatColour(image.channels, image.cfa) }}</span>
      <span v-if="hover" class="item pos">{{ formatPosition(hover.x, hover.y) }}</span>
      <span v-if="hover?.value" class="item">{{ formatPixelValue(hover.value, image.floatingPoint) }}</span>
      <span class="grow"></span>
      <span v-if="problem" class="problem" :title="problem">{{ problem }}</span>
      <span>{{ formatZoom(state.view.scale) }}</span>
    </template>
    <span v-else class="idle">No image</span>
    <span v-if="state.notice" class="notice" :class="{ neutral: state.noticeNeutral }" :title="state.notice">{{ state.notice }}</span>
  </footer>
</template>

<style scoped>
.status {
  display: flex;
  align-items: center;
  gap: var(--s-8);
  padding: 0 var(--s-12);
  background: var(--chrome);
  border-top: var(--hairline) solid var(--line);
  color: var(--muted);
  font-size: var(--fs-s);
  white-space: nowrap;
  overflow: hidden;
}
/* Values are separated by a middle dot, as in docs/design.md. */
.item + .item::before {
  content: "·";
  margin-right: var(--s-8);
}
.slot {
  color: var(--text);
  font-weight: var(--fw-strong);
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
.notice.neutral {
  color: var(--text);
}
.idle {
  color: var(--muted);
}
</style>
