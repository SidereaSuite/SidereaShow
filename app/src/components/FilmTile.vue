<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { clickAction, extensionOf, isCompareKey, middleTruncate } from "../logic/filmstrip";
import { isMac } from "../logic/platform";
import type { ThumbEntry } from "../state";

// One tile of the filmstrip: the thumbnail fitted into 72 x 72, or a placeholder with the file extension until it is made, or an error
// marker when the file could not be read. The name stands below, cut in the middle.

// While two images are compared, the tiles of both carry their letter; the second one has a frame in the text colour.
const props = defineProps<{ name: string; current: boolean; second: boolean; badge: string | null; tabbable: boolean; thumb: ThumbEntry | undefined }>();
const emit = defineEmits<{ open: []; compare: []; menu: [x: number, y: number, from: HTMLElement] }>();

/** A click opens the file; on the Mac Option+click makes it the second image of a comparison. */
function onClick(event: MouseEvent): void {
  if (clickAction(event, isMac) === "compare") emit("compare");
  else emit("open");
}

/** Shift+Enter on a focused tile makes it the second image; plain Enter is the click that opens it. */
function onKeydown(event: KeyboardEvent): void {
  if (!isCompareKey(event)) return;
  event.preventDefault();
  emit("compare");
}

/** The menu of the tile (right click, the menu key, Shift+F10): "Compare with this". */
function onContextmenu(event: MouseEvent): void {
  event.preventDefault();
  const el = event.currentTarget as HTMLElement;
  // From the keyboard the event has no pointer position: the menu opens at the tile.
  const rect = el.getBoundingClientRect();
  const keyboard = event.clientX === 0 && event.clientY === 0;
  emit("menu", keyboard ? rect.left : event.clientX, keyboard ? rect.top : event.clientY, el);
}

/** About as many characters as fit under a tile in --fs-xs. */
const NAME_CHARS = 12;

const canvas = ref<HTMLCanvasElement | null>(null);
const shortName = computed(() => middleTruncate(props.name, NAME_CHARS));
const extension = computed(() => extensionOf(props.name));
const failed = computed(() => props.thumb?.state === "failed");
const label = computed(() => {
  const text = failed.value ? `${props.name}, could not be read` : props.name;
  return props.second ? `${text}, second image of the comparison` : text;
});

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
  <button
    class="tile"
    :class="{ current, second }"
    :tabindex="tabbable ? 0 : -1"
    :aria-current="current ? 'true' : undefined"
    :aria-label="label"
    :title="name"
    @click="onClick"
    @keydown="onKeydown"
    aria-haspopup="menu"
    @contextmenu="onContextmenu"
  >
    <span class="frame" :class="{ failed, placeholder: thumb?.state !== 'ready' }">
      <span v-if="badge" class="badge mono" aria-hidden="true">{{ badge }}</span>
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
.tile.second .frame {
  border-color: var(--text);
}
.frame {
  position: relative;
}
.badge {
  position: absolute;
  top: 2px;
  left: 2px;
  padding: 0 4px;
  border-radius: var(--r);
  background: var(--canvas-chrome);
  color: var(--on-canvas);
  font-size: var(--fs-xs);
  line-height: 14px;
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
