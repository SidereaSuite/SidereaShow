<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { scrollToShow, tabStop, tileLeft, trackWidth, visibleRange } from "../logic/filmstrip";
import FilmTile from "./FilmTile.vue";
import { openFolderFile, presentation, requestThumbnailRange, setCompareImage, state, toggleFilmstrip } from "../state";

// Hidden, not removed, in the presentation, so the scroll position and the tiles are still there afterwards.
// The filmstrip of the folder (docs/design.md): a tile per file, the current one framed and kept in view, "n / m" at the right, folded
// away with the chevron. Only the tiles near the viewport exist as elements, and only for those are thumbnails asked for.

/** Tiles rendered beyond the viewport on each side, so scrolling does not show empty space. */
const OVERSCAN = 4;
/** Tiles whose thumbnails are asked for beyond the viewport on each side. */
const PREFETCH = 8;

const count = computed(() => state.folder?.files.length ?? 0);
const shown = computed(() => count.value > 1);
const index = computed(() => state.folder?.index ?? 0);

const nav = ref<HTMLElement | null>(null);
const strip = ref<HTMLElement | null>(null);
const scrollLeft = ref(0);
const width = ref(0);

const rendered = computed(() => visibleRange(scrollLeft.value, width.value, count.value, OVERSCAN));
// The tile Tab reaches: the current one, or the first rendered one while the current one is scrolled out.
const stop = computed(() => tabStop(index.value, rendered.value.start, rendered.value.end));
const tiles = computed(() => {
  const files = state.folder?.files ?? [];
  const out: { i: number; name: string }[] = [];
  for (let i = rendered.value.start; i < rendered.value.end; i += 1) out.push({ i, name: files[i]?.fileName ?? "" });
  return out;
});

// Thumbnails for what is in view (and a margin), asked again whenever the view, the folder or the fold changes.
watch(
  () => [visibleRange(scrollLeft.value, width.value, count.value, PREFETCH), state.folder?.folderGen, state.filmstripOpen] as const,
  ([range]) => requestThumbnailRange(range.start, range.end),
  { immediate: true, flush: "post" },
);

// The strip follows the current file.
let observer: ResizeObserver | undefined;
function measure(): void {
  const el = strip.value;
  if (!el) return;
  width.value = el.clientWidth;
  scrollLeft.value = el.scrollLeft;
}
watch(
  strip,
  (el, previous) => {
    if (previous) observer?.disconnect();
    if (el) {
      observer = new ResizeObserver(measure);
      observer.observe(el);
      measure();
      keepCurrentInView();
    }
  },
  { flush: "post" },
);
onBeforeUnmount(() => observer?.disconnect());

function keepCurrentInView(): void {
  const el = strip.value;
  if (!el || width.value <= 0) return;
  const target = scrollToShow(el.scrollLeft, el.clientWidth, index.value, count.value);
  if (target !== el.scrollLeft) el.scrollLeft = target;
  measure();
}

watch(
  () => [index.value, count.value, state.filmstripOpen, width.value],
  async () => {
    // A key that moved the position while the focus was on a tile takes the focus along.
    const hadFocus = nav.value?.contains(document.activeElement) ?? false;
    await nextTick();
    keepCurrentInView();
    if (hadFocus) {
      await nextTick();
      nav.value?.querySelector<HTMLElement>('[aria-current="true"]')?.focus({ preventScroll: true });
    }
  },
  { flush: "post" },
);

// The wheel scrolls the strip sideways.
function onWheel(event: WheelEvent): void {
  const el = strip.value;
  if (!el || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
  event.preventDefault();
  el.scrollLeft += event.deltaY;
}

const position = computed(() => `${index.value + 1} / ${count.value}`);

// ---- context menu of a tile: "Compare with this" ------------------------------------------------------------------------

const menu = ref<{ x: number; y: number; index: number; from: HTMLElement } | null>(null);
const menuBox = ref<HTMLElement | null>(null);

function openMenu(i: number, x: number, y: number, from: HTMLElement): void {
  menu.value = { x: Math.min(x, window.innerWidth - 192), y: Math.max(0, Math.min(y, window.innerHeight - 44)), index: i, from };
  void nextTick(() => menuBox.value?.querySelector<HTMLElement>("button:not(:disabled)")?.focus());
}

function closeMenu(restoreFocus = false): void {
  const from = menu.value?.from;
  menu.value = null;
  if (restoreFocus) from?.focus();
}

function chooseSecond(): void {
  const target = menu.value?.index;
  closeMenu(true);
  if (target !== undefined) void setCompareImage(target);
}

const closeOutside = (event: Event): void => {
  if (!menuBox.value?.contains(event.target as Node)) closeMenu();
};
const closeNow = (): void => closeMenu();
function removeMenuListeners(): void {
  window.removeEventListener("pointerdown", closeOutside, true);
  window.removeEventListener("blur", closeNow);
  window.removeEventListener("resize", closeNow);
}
watch(menu, (now, before) => {
  if (now && !before) {
    window.addEventListener("pointerdown", closeOutside, true);
    window.addEventListener("blur", closeNow);
    window.addEventListener("resize", closeNow);
  } else if (!now && before) removeMenuListeners();
});
onBeforeUnmount(removeMenuListeners);

/** The file that is the second image of the comparison, by its path (the folder may have been listed again since it was chosen). */
const secondPath = computed(() => (state.compare.on ? (state.compare.b?.path ?? null) : null));
const isSecond = (i: number): boolean => secondPath.value !== null && state.folder?.files[i]?.path === secondPath.value;
/** A and B are told apart on the tiles while two images are compared. */
const badgeOf = (i: number): string | null => (!state.compare.on ? null : isSecond(i) ? "B" : i === index.value ? "A" : null);
</script>

<template>
  <nav v-if="shown" v-show="!presentation.view.on" ref="nav" class="film" :class="{ folded: !state.filmstripOpen }" aria-label="Files in this folder">
    <div v-show="state.filmstripOpen" ref="strip" class="strip" @scroll.passive="measure" @wheel="onWheel">
      <ul class="track" :style="{ width: `${trackWidth(count)}px` }">
        <li v-for="tile in tiles" :key="tile.i" class="slot" :style="{ left: `${tileLeft(tile.i)}px` }" :aria-posinset="tile.i + 1" :aria-setsize="count">
          <FilmTile
            :name="tile.name"
            :current="tile.i === index"
            :second="isSecond(tile.i)"
            :badge="badgeOf(tile.i)"
            :tabbable="tile.i === stop"
            :thumb="state.thumbs[tile.i]"
            @open="openFolderFile(tile.i)"
            @compare="setCompareImage(tile.i)"
            @menu="(x, y, from) => openMenu(tile.i, x, y, from)"
          />
        </li>
      </ul>
    </div>
    <!-- Esc closes the menu and stays with it: it must not also end the comparison. -->
    <div v-if="menu" ref="menuBox" class="menu" role="menu" aria-label="File" :style="{ left: `${menu.x}px`, top: `${menu.y}px` }" @keydown.esc.prevent.stop="closeMenu(true)" @keydown.tab="closeMenu()" @contextmenu.prevent>
      <button role="menuitem" :disabled="menu.index === index" :title="menu.index === index ? 'This is the first image' : undefined" @click="chooseSecond">Compare with this</button>
    </div>
    <div class="side">
      <span class="count mono" aria-label="Position in the folder">{{ position }}</span>
      <button class="fold" :aria-expanded="state.filmstripOpen" :aria-label="state.filmstripOpen ? 'Hide the filmstrip' : 'Show the filmstrip'" :title="state.filmstripOpen ? 'Hide the filmstrip' : 'Show the filmstrip'" @click="toggleFilmstrip()">
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path v-if="state.filmstripOpen" d="M2 4.2 6 8l4-3.8" />
          <path v-else d="M2 7.8 6 4l4 3.8" />
        </svg>
      </button>
    </div>
  </nav>
</template>

<style scoped>
.film {
  display: flex;
  align-items: stretch;
  height: var(--filmstrip);
  background: var(--chrome);
  border-top: 1px solid var(--line);
}
.film.folded {
  height: var(--h-row);
  align-items: center;
  justify-content: flex-end;
}
.strip {
  flex: 1;
  min-width: 0;
  overflow-x: auto;
  overflow-y: hidden;
  /* The wheel and the keys scroll it; a bar would eat into the 96 px of height. */
  scrollbar-width: none;
}
.strip::-webkit-scrollbar {
  display: none;
}
.track {
  position: relative;
  height: 100%;
  margin: 0;
  padding: 0;
  list-style: none;
}
.slot {
  position: absolute;
  top: 6px;
}
.menu {
  position: fixed;
  z-index: 10;
  display: flex;
  flex-direction: column;
  min-width: 160px;
  padding: 4px;
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-l);
  box-shadow: 0 4px 16px rgba(0, 0, 0, 0.4);
}
.menu button {
  height: var(--h-field);
  padding: 0 10px;
  border: 0;
  border-radius: var(--r);
  background: none;
  text-align: left;
  cursor: pointer;
}
.menu button:hover:not(:disabled),
.menu button:focus-visible {
  background: var(--accent-soft);
}
.menu button:disabled {
  color: var(--off);
  cursor: default;
}
.side {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 8px 0 12px;
  color: var(--muted);
  white-space: nowrap;
}
.film:not(.folded) .side {
  align-items: flex-start;
  padding-top: 6px;
}
.count {
  font-size: var(--fs-s);
  height: var(--h-field);
  display: inline-flex;
  align-items: center;
}
.fold {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--h-field);
  height: var(--h-field);
  padding: 0;
  border: 0;
  border-radius: var(--r);
  background: transparent;
  color: var(--icon);
  cursor: pointer;
}
.fold:hover {
  background: var(--raised);
  color: var(--text);
}
.fold:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}
</style>
