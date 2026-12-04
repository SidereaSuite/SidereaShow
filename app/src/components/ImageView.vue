<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch, type Ref } from "vue";
import iconUrl from "../../../docs/design/icon/icon.svg?url";
import * as api from "../api";
import { paneOrigin, panePoint, type Slot } from "../logic/compare";
import { formatZoom, splitFileName } from "../logic/format";
import { infoText } from "../logic/infoLine";
import { imageAreaTheme } from "../logic/theme";
import { liveTransform, renderRequest, tileCssSize, wheelFactor, type Size, type View } from "../logic/viewport";
import { fit, hoverAt, markSecondDrawn, openDialog, panTo, presentation, renders, rendersB, runCommand, setDpr, setFullSize, showActualSize, state, zoomBy } from "../state";
import ComparePlate from "./ComparePlate.vue";
import Icon from "./Icon.vue";

// The image area. The window never holds the image: it asks the backend for the visible part in device pixels. While the view
// changes (wheel, pinch, drag) the last tile is moved and scaled with a CSS transform, so the image follows at once, and a sharp
// tile for the final view is requested after the interaction has been quiet for SETTLE_MS. Only the newest request counts.
//
// A comparison (docs/design.md, "Vergleich") adds a second pane with the same machinery for the second image: side by side the two
// panes share the area, blinking puts them on each other and shows one at a time. Without a comparison there is the one pane.

/** How long the view has to stand still before the sharp tile is requested. */
const SETTLE_MS = 80;

const box = ref<HTMLElement | null>(null);

/** The view, the area size and the pixel ratio the tile on a canvas was rendered for. */
interface Tile {
  view: View;
  box: Size;
  dpr: number;
}

/** Whether the second pane exists. */
const comparing = computed(() => state.compare.on && state.doc !== null);
/** The layout of the comparison, null for the single view. */
const layout = computed(() => (comparing.value ? state.compare.layout : null));

/** One pane: the canvas of an image, the tile on it and the request that draws it. Slot A is the image on screen, slot B the second image. */
function createPane(slot: Slot): { canvas: Ref<HTMLCanvasElement | null>; tile: Ref<Tile | null>; render: () => Promise<void>; reset: () => void } {
  const canvas = ref<HTMLCanvasElement | null>(null);
  const tile = ref<Tile | null>(null);
  const latest = slot === "a" ? renders : rendersB;
  let lastKey = "";
  /** Counts up with every image in the pane; a tile made for an older one is dropped. */
  const generationOf = (): number => (slot === "a" ? state.imageGeneration : state.compare.generation);
  const ready = (): boolean => state.doc !== null && (slot === "a" || (state.compare.on && state.compare.b !== null));
  const requestKey = (): string => JSON.stringify([generationOf(), state.viewGeneration, state.view, state.box, state.dpr]);

  async function render(): Promise<void> {
    const target = canvas.value;
    if (!ready() || !target || state.box.w === 0) return;
    const key = requestKey();
    if (key === lastKey) return;
    lastKey = key;
    const id = latest.next();
    const generation = generationOf();
    const viewGeneration = state.viewGeneration;
    const view = { ...state.view };
    const area = { ...state.box };
    const dpr = state.dpr;
    const request = renderRequest(view, area, dpr);
    try {
      const rgba = await (slot === "a" ? api.renderView : api.renderViewB)({ requestId: id, ...request });
      // A newer request, another image or another view has taken over meanwhile.
      if (!latest.isCurrent(id) || generation !== generationOf() || viewGeneration !== state.viewGeneration) return;
      if (target.width !== request.outW || target.height !== request.outH) {
        target.width = request.outW;
        target.height = request.outH;
      }
      target.getContext("2d")?.putImageData(new ImageData(rgba, request.outW, request.outH), 0, 0);
      tile.value = { view, box: area, dpr };
      // Each pane clears and sets only its own problem.
      if (slot === "a") state.drawError = null;
      else state.compare.drawError = null;
      // Blinking waits for the second image to be on its canvas.
      if (slot === "b") markSecondDrawn(generation);
    } catch (error) {
      const message = api.errorText(error);
      if (message !== api.SUPERSEDED && latest.isCurrent(id)) {
        lastKey = "";
        if (slot === "a") state.drawError = message;
        else state.compare.drawError = message;
      }
    }
  }

  /** The pane is gone (the comparison ended): the next time it is drawn again whatever the view. */
  function reset(): void {
    lastKey = "";
    tile.value = null;
  }

  return { canvas, tile, render, reset };
}

const paneA = createPane("a");
const paneB = createPane("b");
const tile = paneA.tile;
const tileB = paneB.tile;
const bindA = (el: unknown): void => {
  paneA.canvas.value = el as HTMLCanvasElement | null;
};
const bindB = (el: unknown): void => {
  paneB.canvas.value = el as HTMLCanvasElement | null;
};

let timer: ReturnType<typeof setTimeout> | undefined;

function draw(): void {
  void paneA.render();
  void paneB.render();
}

function schedule(delay: number): void {
  clearTimeout(timer);
  if (delay === 0) draw();
  else timer = setTimeout(draw, delay);
}

// A new image or a new view (Auto, channel, Debayer) is drawn at once; a change of the view waits until it has settled.
watch(
  () => [state.imageGeneration, state.viewGeneration, state.compare.generation, comparing.value],
  () => schedule(0),
  { flush: "post" },
);
watch(
  () => [state.view.scale, state.view.x, state.view.y, state.box.w, state.box.h, state.dpr],
  () => schedule(SETTLE_MS),
  { flush: "post" },
);
// An error or an empty window has no tile.
watch(
  () => state.doc === null,
  (empty) => {
    if (empty) tile.value = null;
  },
);
watch(comparing, (on) => {
  if (!on) paneB.reset();
});
// A new second image: the old tile stays until the new one is there (the view is the same), but the old one is not the image of the new one.
watch(
  () => state.compare.b === null,
  (empty) => {
    if (empty) tileB.value = null;
  },
);

/** The style of the canvas of a pane: the tile moves with the view until a sharp one arrives. */
function tileStyleOf(t: Tile | null): Record<string, string> {
  if (!t || !state.doc) return { visibility: "hidden" };
  const m = liveTransform(t.view, state.view);
  // The tile has a whole number of device pixels; its CSS size is that over the pixel ratio, so it is never resampled.
  const css = tileCssSize(t.box, t.dpr);
  return { width: `${css.w}px`, height: `${css.h}px`, transform: `translate(${m.tx}px, ${m.ty}px) scale(${m.k})` };
}
const tileStyle = computed(() => tileStyleOf(tile.value));
const tileStyleB = computed(() => tileStyleOf(tileB.value));

// ---- size and pixel ratio ----------------------------------------------------------------------------------------------

let observer: ResizeObserver | undefined;
/** The size of the whole area (not of one pane). */
let fullSize: Size = { w: 0, h: 0 };
let ratioQuery: MediaQueryList | undefined;

function watchRatio(): void {
  ratioQuery?.removeEventListener("change", watchRatio);
  ratioQuery = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
  // A window moved to another display changes the ratio; the query then no longer matches and fires once.
  ratioQuery.addEventListener("change", watchRatio, { once: true });
  setDpr(window.devicePixelRatio || 1);
}

onMounted(() => {
  const el = box.value;
  if (!el) return;
  observer = new ResizeObserver(([entry]) => {
    if (!entry) return;
    fullSize = { w: entry.contentRect.width, h: entry.contentRect.height };
    // The panes of a comparison are parts of this area: the state works out their size.
    setFullSize(fullSize);
  });
  observer.observe(el);
  el.addEventListener("wheel", onWheel, { passive: false });
  watchRatio();
});
onBeforeUnmount(() => {
  observer?.disconnect();
  box.value?.removeEventListener("wheel", onWheel);
  ratioQuery?.removeEventListener("change", watchRatio);
  clearTimeout(timer);
});

// ---- pointer -----------------------------------------------------------------------------------------------------------

/** The pointer in CSS pixels of the whole area. */
function point(event: { clientX: number; clientY: number }): { x: number; y: number } {
  const rect = box.value?.getBoundingClientRect();
  return { x: event.clientX - (rect?.left ?? 0), y: event.clientY - (rect?.top ?? 0) };
}

/** The pane under a point of the area and the point in that pane: the view and the hover work in the coordinates of a pane. */
const paneAt = (p: { x: number; y: number }): { slot: Slot; x: number; y: number } => panePoint(fullSize, layout.value, state.compare.shows, p.x, p.y);

let grab: { x: number; y: number; slot: Slot } | null = null;
const dragging = ref(false);

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || !state.doc || (event.target as HTMLElement).closest(".plate, button")) return;
  // Clicking the image takes the focus off a control, so the letter keys (A, L, D, P) reach the window again: a focused list takes them.
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  const hit = paneAt(point(event));
  grab = { x: hit.x - state.view.x, y: hit.y - state.view.y, slot: hit.slot };
  dragging.value = true;
  box.value?.setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  presentation.pointerMoved(event.clientX, event.clientY);
  const p = point(event);
  if (grab) {
    // The drag goes on in the pane it began in, also when the pointer crosses the divider.
    const origin = paneOrigin(fullSize, layout.value, grab.slot);
    panTo(p.x - origin.x - grab.x, p.y - origin.y - grab.y);
  }
  // The pixel read-out is in the status bar, which the presentation hides: no request per mouse move then.
  if (!presentation.view.on) {
    const hit = paneAt(p);
    hoverAt(hit, hit.slot);
  }
}

function onPointerUp(event: PointerEvent): void {
  grab = null;
  dragging.value = false;
  if (box.value?.hasPointerCapture(event.pointerId)) box.value.releasePointerCapture(event.pointerId);
}

function onWheel(event: WheelEvent): void {
  if (!state.doc) return;
  event.preventDefault();
  const hit = paneAt(point(event));
  zoomBy(wheelFactor(event), hit);
  if (!presentation.view.on) hoverAt(hit, hit.slot);
}

// A double click switches between Fit and 100 % around the pointer.
function onDoubleClick(event: MouseEvent): void {
  if (!state.doc || (event.target as HTMLElement).closest(".plate, button")) return;
  if (state.fitted) zoomBy(1 / state.view.scale, paneAt(point(event)));
  else fit();
}

// The pinned header values as one line at the bottom left (I switches it off).
const info = computed(() => (state.doc && state.infoLine ? infoText(state.pinned, state.header) : ""));

// The presentation: the bar at the top shows the position in the folder; the cursor goes away with the bar.
const presenting = computed(() => presentation.view.on);
const position = computed(() => ({ n: state.folder ? state.folder.index + 1 : 1, m: state.folder?.files.length ?? 1 }));

const label = computed(() => {
  if (!state.doc) return "Image area";
  const text = `${state.doc.fileName}, ${state.doc.image.width} by ${state.doc.image.height} pixels`;
  return comparing.value ? `Image A: ${text}` : text;
});
const labelB = computed(() => (state.compare.b ? `Image B: ${state.compare.b.fileName}, ${state.compare.b.image.width} by ${state.compare.b.image.height} pixels` : "Image B"));

// The plates with the names of the images: one per pane side by side, the visible image's alone while blinking.
const names = computed(() => {
  if (!comparing.value) return [];
  const a = { slot: "a" as const, ...splitFileName(state.doc?.fileName ?? "") };
  const b = { slot: "b" as const, ...splitFileName(state.compare.b?.fileName ?? state.compare.error?.file ?? "") };
  if (state.compare.layout === "blink") return [state.compare.shows === "a" ? a : b];
  return [a, b];
});
/** While blinking, which image is not visible: its pane is hidden (both stay drawn, so a flip costs nothing). */
const hidden = (slot: Slot): boolean => state.compare.layout === "blink" && state.compare.shows !== slot;
</script>

<template>
  <div
    ref="box"
    class="view"
    :data-theme="imageAreaTheme(state.redLight)"
    :class="{ dropping: state.dropping, dragging, present: presenting, still: presenting && !presentation.view.bar, side: layout === 'side', blink: layout === 'blink' }"
    role="group"
    aria-label="Image area"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @pointerleave="hoverAt(null)"
    @dblclick="onDoubleClick"
  >
    <!-- Only the picture is the image for screen readers; the states and the zoom plate around it stay operable. -->
    <div class="picture pa" :class="{ hidden: comparing && hidden('a') }" role="img" :aria-label="label">
      <canvas :ref="bindA" class="tile" :style="tileStyle"></canvas>
    </div>
    <template v-if="comparing">
      <div v-if="layout === 'side'" class="divider" aria-hidden="true"></div>
      <div class="picture pb" :class="{ hidden: hidden('b') }" role="img" :aria-label="labelB">
        <canvas :ref="bindB" class="tile" :style="tileStyleB"></canvas>
      </div>
      <!-- B could not be read: the same error state as for A, in the place of B. -->
      <div v-if="state.compare.error" class="state second" :class="{ hidden: hidden('b') }" role="alert">
        <Icon class="state-icon danger" name="warning" />
        <p class="sentence">{{ state.compare.error.message }}</p>
        <p class="file mono">{{ state.compare.error.file }}</p>
        <p class="hint">Choose another file in the filmstrip (Shift+Enter) to compare with it.</p>
      </div>
      <div v-for="n in names" :key="n.slot" class="plate name" :class="`n${n.slot}`" :title="n.head + n.tail">
        <span class="letter mono">{{ n.slot.toUpperCase() }}</span>
        <span class="dot" aria-hidden="true">·</span>
        <span class="head">{{ n.head }}</span><span class="tail">{{ n.tail }}</span>
        <span v-if="layout === 'blink' && state.compare.held" class="held">· held</span>
      </div>
      <ComparePlate v-if="!presenting || presentation.view.bar" :presenting="presenting" />
    </template>

    <div v-if="state.loading || state.compare.loading" class="loading" role="progressbar" aria-label="Opening"></div>

    <div v-if="state.error" class="state" role="alert">
      <Icon class="state-icon danger" name="warning" />
      <p class="sentence">{{ state.error.message }}</p>
      <p class="file mono">{{ state.error.file }}</p>
      <p v-if="(state.folder?.files.length ?? 0) > 1" class="hint">Press ← or → to go on with the other files.</p>
      <button class="btn" @click="openDialog()">Open another file…</button>
    </div>

    <div v-else-if="!state.doc && !state.loading" class="state">
      <img class="app-icon" :src="iconUrl" width="96" height="96" alt="" />
      <p class="sentence">Open a FITS or XISF file</p>
      <p class="hint">or drop it here</p>
      <button class="btn" @click="openDialog()">Open…</button>
    </div>

    <div v-if="info" class="plate info" role="status" :title="info" aria-label="Image info">{{ info }}</div>

    <!-- The bar of the presentation: shown for two seconds after the mouse moved, and as long as the pointer rests on it. -->
    <div
      v-if="presenting && presentation.view.bar"
      class="plate present-bar"
      role="toolbar"
      aria-label="Presentation"
      @pointerenter="presentation.hold(true)"
      @pointerleave="presentation.hold(false)"
    >
      <button class="plate-btn" aria-label="Previous file" :disabled="position.n <= 1" @click="runCommand('previous')"><Icon name="chevronLeft" /></button>
      <span class="mono position">{{ position.n }} / {{ position.m }}</span>
      <button class="plate-btn" aria-label="Next file" :disabled="position.n >= position.m" @click="runCommand('next')"><Icon name="chevronRight" /></button>
      <button class="btn" title="Leave the presentation" @click="presentation.leave()">Exit</button>
    </div>

    <div v-if="state.doc && !presenting" class="plate zoom">
      <button class="plate-btn" aria-label="Zoom out" @click="zoomBy(1 / 1.25)"><Icon name="minus" /></button>
      <button class="plate-btn value" title="Show 100 %" @click="showActualSize()">{{ formatZoom(state.view.scale) }}</button>
      <button class="plate-btn" aria-label="Zoom in" @click="zoomBy(1.25)"><Icon name="plus" /></button>
      <button class="plate-btn" title="Fit to window" @click="fit()">Fit</button>
    </div>
  </div>
</template>

<style scoped>
/* The image area stays dark in every appearance (docs/design.md): the element carries the dark theme, so everything on it, the plates
   and their controls included, takes the dark values of the tokens. */
.view {
  position: relative;
  background: var(--canvas);
  overflow: hidden;
  min-width: 0;
  min-height: 0;
  cursor: grab;
  touch-action: none;
}
.view.dragging {
  cursor: grabbing;
}
/* The presentation: the image on pure black, and no cursor once the mouse has rested. */
.view.present,
.view.present .state {
  background: var(--present-bg);
}
.view.present.still,
.view.present.still * {
  cursor: none;
}
/* The drop target: an accent frame on the inside of the image area. */
.view.dropping::after {
  content: "";
  position: absolute;
  inset: 0;
  border: var(--focus-w) solid var(--accent);
  pointer-events: none;
}
.picture {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}
/* A comparison: side by side the two panes share the area around a hairline divider; blinking puts them on each other. */
.view.side .pa {
  right: calc(50% + var(--hairline) / 2);
}
.view.side .pb,
.view.side .state.second {
  left: calc(50% + var(--hairline) / 2);
}
.divider {
  position: absolute;
  top: 0;
  bottom: 0;
  left: calc(50% - var(--hairline) / 2);
  width: var(--hairline);
  background: var(--line);
  pointer-events: none;
}
.hidden {
  visibility: hidden;
}

.tile {
  position: absolute;
  left: 0;
  top: 0;
  transform-origin: 0 0;
  /* Hard pixels while the tile is scaled up before the sharp one arrives (from 100 % the renderer samples nearest neighbour). */
  image-rendering: pixelated;
}

/* Loading: the previous image stays; a thin accent bar runs along the top edge, no spinner over the image. */
.loading {
  position: absolute;
  inset: 0 0 auto 0;
  height: var(--s-2);
  overflow: hidden;
  pointer-events: none;
}
.loading::before {
  content: "";
  position: absolute;
  inset: 0;
  background: var(--accent);
  transform-origin: 0 0;
}
@media (prefers-reduced-motion: no-preference) {
  .loading::before {
    /* carbon-ok: the loop time of the loading bar; the tokens only have durations of state changes. */
    animation: run 1.1s ease-in-out infinite;
  }
}
@keyframes run {
  0% {
    transform: translateX(-100%) scaleX(0.4);
  }
  100% {
    transform: translateX(100%) scaleX(0.4);
  }
}

/* Empty and error state, in the middle of the image area. */
.state {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--s-8);
  padding: var(--s-24);
  text-align: center;
  color: var(--on-canvas);
  background: var(--canvas);
  cursor: default;
}
.state.second {
  z-index: 1;
}
.state .app-icon {
  margin-bottom: var(--s-8);
}
/* The mark of a state is twice the size of a symbol and keeps its stroke width. */
.state-icon {
  width: calc(2 * var(--icon-size));
  height: calc(2 * var(--icon-size));
  margin-bottom: var(--s-4);
}
.state-icon :deep(path) {
  vector-effect: non-scaling-stroke;
}
.state-icon.danger {
  color: var(--danger);
}
.sentence {
  margin: 0;
  font-size: var(--fs-text);
  max-width: var(--w-dialog);
}
.hint {
  margin: 0 0 var(--s-8);
  color: var(--on-canvas-muted);
}
.file {
  margin: 0 0 var(--s-8);
  color: var(--on-canvas-muted);
  font-size: var(--fs-s);
  overflow-wrap: anywhere;
  user-select: text;
  -webkit-user-select: text;
}

/* Plates on top of the image: translucent chrome, readable on any image, always in the mono font. */
.plate {
  position: absolute;
  font-family: var(--font-mono);
  font-size: var(--fs-s);
  background: var(--canvas-chrome);
  color: var(--on-canvas);
  border: var(--hairline) solid var(--canvas-line);
  border-radius: var(--r-l);
  backdrop-filter: blur(var(--blur));
  -webkit-backdrop-filter: blur(var(--blur));
}
/* The info line: pinned header values, one line, cut with an ellipsis before it runs into the zoom plate. */
.info {
  left: var(--s-16);
  bottom: var(--s-16);
  /* 200px is the room the zoom plate needs at the other corner. */
  max-width: calc(100% - 2 * var(--s-16) - 200px);
  padding: var(--s-4) var(--s-8);
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
/* In the presentation the info line sits at the bottom centre, larger; it keeps its plate. */
.view.present .info {
  left: 50%;
  transform: translateX(-50%);
  max-width: calc(100% - var(--s-32));
  font-size: var(--fs-text);
}
/* The name of an image in its pane: letter and file name, cut in the middle; it takes no mouse events. */
.name {
  top: var(--s-16);
  left: var(--s-16);
  display: flex;
  align-items: baseline;
  gap: var(--s-6);
  max-width: calc(50% - var(--hairline) / 2 - var(--s-32));
  padding: var(--s-4) var(--s-8);
  pointer-events: none;
  white-space: nowrap;
}
.view.blink .name {
  max-width: calc(100% - var(--s-32));
}
.view.side .name.nb {
  left: calc(50% + var(--hairline) / 2 + var(--s-16));
}
.name .letter {
  flex: none;
  font-weight: var(--fw-strong);
}
.name .dot {
  flex: none;
  margin: 0 calc(-1 * var(--s-2));
  color: var(--on-canvas-muted);
}
.name .head {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
/* Head and tail are one file name: the gap of the plate does not come between them. */
.name .tail {
  flex: none;
  margin-left: calc(-1 * var(--s-6));
}
.name .held {
  flex: none;
  color: var(--on-canvas-muted);
}
.plate .btn {
  font-family: var(--font);
  font-size: var(--fs);
}
.present-bar {
  top: var(--s-16);
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  align-items: center;
  gap: var(--s-8);
  padding: var(--s-2) var(--s-2) var(--s-2) var(--s-6);
  cursor: default;
}
.position {
  min-width: var(--w-num);
  text-align: center;
}
.zoom {
  right: var(--s-16);
  bottom: var(--s-16);
  display: flex;
  align-items: center;
  padding: var(--s-2);
  color: var(--on-canvas-muted);
}
.plate-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: var(--h-field);
  height: var(--h-field);
  padding: 0 var(--s-6);
  border: 0;
  border-radius: var(--r);
  background: transparent;
  color: inherit;
  cursor: default;
}
.plate-btn:disabled {
  opacity: var(--o-disabled);
  cursor: default;
}
.plate-btn:hover:not(:disabled) {
  background: var(--canvas-line);
  color: var(--on-canvas);
}
.plate-btn.value {
  min-width: var(--w-num);
  font-family: var(--font-mono);
}
</style>
