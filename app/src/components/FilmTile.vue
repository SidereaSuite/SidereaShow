<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { extensionOf, middleTruncate } from "../logic/filmstrip";
import type { ThumbEntry } from "../state";

// One tile of the filmstrip: the thumbnail fitted into 72 x 72, or a placeholder with the file extension until it is made, or an error
// marker when the file could not be read. The name stands below, cut in the middle.

const props = defineProps<{ name: string; current: boolean; tabbable: boolean; thumb: ThumbEntry | undefined }>();
defineEmits<{ open: [] }>();

/** About as many characters as fit under a tile in --fs-xs. */
const NAME_CHARS = 12;

const canvas = ref<HTMLCanvasElement | null>(null);
const shortName = computed(() => middleTruncate(props.name, NAME_CHARS));
const extension = computed(() => extensionOf(props.name));
const failed = computed(() => props.thumb?.state === "failed");
const label = computed(() => (failed.value ? `${props.name}, could not be read` : props.name));

function draw(): void {
  const target = canvas.value;
  const thumb = props.thumb;
  if (!target || thumb?.state !== "ready") return;
  if (target.width !== thumb.width || target.height !== thumb.height) {
    target.width = thumb.width;
    target.height = thumb.height;
  }
  target.getContext("2d")?.putImageData(new ImageData(thumb.rgba, thumb.width, thumb.height), 0, 0);
}
onMounted(draw);
watch(() => props.thumb, draw, { flush: "post" });
</script>

<template>
  <button class="tile" :class="{ current }" :tabindex="tabbable ? 0 : -1" :aria-current="current ? 'true' : undefined" :aria-label="label" :title="name" @click="$emit('open')">
    <span class="frame" :class="{ failed, placeholder: thumb?.state !== 'ready' }">
      <canvas v-if="thumb?.state === 'ready'" ref="canvas" class="pic" aria-hidden="true"></canvas>
      <template v-else>
        <svg v-if="failed" class="mark" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M12 3 2.5 20h19L12 3Z" />
          <path d="M12 10v4.5" />
          <circle cx="12" cy="17.3" r=".6" fill="currentColor" />
        </svg>
        <span class="ext" aria-hidden="true">{{ extension }}</span>
      </template>
    </span>
    <span class="name" aria-hidden="true">{{ shortName }}</span>
  </button>
</template>

<style scoped>
.tile {
  display: block;
  width: 72px;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  cursor: pointer;
  text-align: center;
}
/* Fitted into the tile on the canvas colour; the current file has a 2 px accent frame. */
.frame {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  box-sizing: border-box;
  width: 72px;
  height: 72px;
  border: 2px solid transparent;
  border-radius: var(--r);
  background: var(--canvas);
  overflow: hidden;
}
.tile.current .frame {
  border-color: var(--accent);
}
.tile:focus-visible {
  outline: none;
}
.tile:focus-visible .frame {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}
.pic {
  width: 100%;
  height: 100%;
  object-fit: contain;
}
/* Not made yet: a raised surface with the extension. A file that could not be read gets the danger colour and a mark besides. */
.frame.placeholder {
  background: var(--raised);
}
.ext {
  font-size: var(--fs-xs);
  letter-spacing: 0.04em;
  color: var(--muted);
}
.mark {
  color: var(--danger);
}
.failed .ext {
  color: var(--danger);
}
.name {
  display: block;
  margin-top: 3px;
  font-size: var(--fs-xs);
  line-height: 14px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
}
.tile.current .name {
  color: var(--text);
}
</style>
