<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import iconUrl from "../../../docs/design/icon/icon.svg?url";
import * as api from "../api";
import { formatZoom } from "../logic/format";
import { infoText } from "../logic/infoLine";
import { liveTransform, renderRequest, tileCssSize, wheelFactor, type Size, type View } from "../logic/viewport";
import { fit, hoverAt, openDialog, panTo, presentation, renders, runCommand, setBox, setDpr, showActualSize, state, zoomBy } from "../state";

// The image area. The window never holds the image: it asks the backend for the visible part in device pixels. While the view
// changes (wheel, pinch, drag) the last tile is moved and scaled with a CSS transform, so the image follows at once, and a sharp
// tile for the final view is requested after the interaction has been quiet for SETTLE_MS. Only the newest request counts.

/** How long the view has to stand still before the sharp tile is requested. */
const SETTLE_MS = 80;

const box = ref<HTMLElement | null>(null);
const canvas = ref<HTMLCanvasElement | null>(null);
/** The view, the area size and the pixel ratio the tile on the canvas was rendered for. */
const tile = ref<{ view: View; box: Size; dpr: number } | null>(null);

let timer: ReturnType<typeof setTimeout> | undefined;
let lastKey = "";

const requestKey = (): string => JSON.stringify([state.imageGeneration, state.viewGeneration, state.view, state.box, state.dpr]);

async function render(): Promise<void> {
  const target = canvas.value;
  if (!state.doc || !target || state.box.w === 0) return;
  const key = requestKey();
  if (key === lastKey) return;
  lastKey = key;
  const id = renders.next();
  const generation = state.imageGeneration;
  const viewGeneration = state.viewGeneration;
  const view = { ...state.view };
  const area = { ...state.box };
  const dpr = state.dpr;
  const request = renderRequest(view, area, dpr);
  try {
    const rgba = await api.renderView({ requestId: id, ...request });
    // A newer request, another image or another view has taken over meanwhile.
    if (!renders.isCurrent(id) || generation !== state.imageGeneration || viewGeneration !== state.viewGeneration) return;
    if (target.width !== request.outW || target.height !== request.outH) {
      target.width = request.outW;
      target.height = request.outH;
    }
    target.getContext("2d")?.putImageData(new ImageData(rgba, request.outW, request.outH), 0, 0);
    tile.value = { view, box: area, dpr };
    state.drawError = null;
  } catch (error) {
    const message = api.errorText(error);
    if (message !== api.SUPERSEDED && renders.isCurrent(id)) {
      lastKey = "";
      state.drawError = message;
    }
  }
}

function schedule(delay: number): void {
  clearTimeout(timer);
  if (delay === 0) void render();
  else timer = setTimeout(() => void render(), delay);
}

// A new image or a new view (Auto, channel, Debayer) is drawn at once; a change of the view waits until it has settled.
watch(
  () => [state.imageGeneration, state.viewGeneration],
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

const tileStyle = computed(() => {
  const t = tile.value;
  if (!t || !state.doc) return { visibility: "hidden" as const };
  const m = liveTransform(t.view, state.view);
  // The tile has a whole number of device pixels; its CSS size is that over the pixel ratio, so it is never resampled.
  const css = tileCssSize(t.box, t.dpr);
  return { width: `${css.w}px`, height: `${css.h}px`, transform: `translate(${m.tx}px, ${m.ty}px) scale(${m.k})` };
});

// ---- size and pixel ratio ----------------------------------------------------------------------------------------------

let observer: ResizeObserver | undefined;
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
    if (entry) setBox({ w: entry.contentRect.width, h: entry.contentRect.height });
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

function point(event: { clientX: number; clientY: number }): { x: number; y: number } {
  const rect = box.value?.getBoundingClientRect();
  return { x: event.clientX - (rect?.left ?? 0), y: event.clientY - (rect?.top ?? 0) };
}

let grab: { x: number; y: number } | null = null;
const dragging = ref(false);

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || !state.doc || (event.target as HTMLElement).closest(".plate, button")) return;
  // Clicking the image takes the focus off a control, so the letter keys (A, L, D, P) reach the window again: a focused list takes them.
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  const p = point(event);
  grab = { x: p.x - state.view.x, y: p.y - state.view.y };
  dragging.value = true;
  box.value?.setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  presentation.pointerMoved(event.clientX, event.clientY);
  const p = point(event);
  if (grab) panTo(p.x - grab.x, p.y - grab.y);
  // The pixel read-out is in the status bar, which the presentation hides: no request per mouse move then.
  if (!presentation.view.on) hoverAt(p);
}

function onPointerUp(event: PointerEvent): void {
  grab = null;
  dragging.value = false;
  if (box.value?.hasPointerCapture(event.pointerId)) box.value.releasePointerCapture(event.pointerId);
}

function onWheel(event: WheelEvent): void {
  if (!state.doc) return;
  event.preventDefault();
  const p = point(event);
  zoomBy(wheelFactor(event), p);
  if (!presentation.view.on) hoverAt(p);
}

// A double click switches between Fit and 100 % around the pointer.
function onDoubleClick(event: MouseEvent): void {
  if (!state.doc || (event.target as HTMLElement).closest(".plate, button")) return;
  if (state.fitted) zoomBy(1 / state.view.scale, point(event));
  else fit();
}

// The pinned header values as one line at the bottom left (I switches it off).
const info = computed(() => (state.doc && state.infoLine ? infoText(state.pinned, state.header) : ""));

// The presentation: the bar at the top shows the position in the folder; the cursor goes away with the bar.
const presenting = computed(() => presentation.view.on);
const position = computed(() => ({ n: state.folder ? state.folder.index + 1 : 1, m: state.folder?.files.length ?? 1 }));

const label = computed(() => (state.doc ? `${state.doc.fileName}, ${state.doc.image.width} by ${state.doc.image.height} pixels` : "Image area"));
</script>

<template>
  <div
    ref="box"
    class="view"
    :class="{ dropping: state.dropping, dragging, present: presenting, still: presenting && !presentation.view.bar }"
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
    <div class="picture" role="img" :aria-label="label">
      <canvas ref="canvas" class="tile" :style="tileStyle"></canvas>
    </div>

    <div v-if="state.loading" class="loading" role="progressbar" aria-label="Opening"></div>

    <div v-if="state.error" class="state" role="alert">
      <svg class="state-icon danger" width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 3 2.5 20h19L12 3Z" />
        <path d="M12 10v4.5" />
        <circle cx="12" cy="17.3" r=".6" fill="currentColor" />
      </svg>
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
      <button class="plate-btn" aria-label="Previous file" :disabled="position.n <= 1" @click="runCommand('previous')">‹</button>
      <span class="mono position">{{ position.n }} / {{ position.m }}</span>
      <button class="plate-btn" aria-label="Next file" :disabled="position.n >= position.m" @click="runCommand('next')">›</button>
      <button class="btn" title="Leave the presentation (Esc)" @click="runCommand('leavePresent')">Exit</button>
    </div>

    <div v-if="state.doc && !presenting" class="plate zoom">
      <button class="plate-btn" aria-label="Zoom out" @click="zoomBy(1 / 1.25)">−</button>
      <button class="plate-btn value" title="Show 100 %" @click="showActualSize()">{{ formatZoom(state.view.scale) }}</button>
      <button class="plate-btn" aria-label="Zoom in" @click="zoomBy(1.25)">+</button>
      <button class="plate-btn" title="Fit to window" @click="fit()">Fit</button>
    </div>
  </div>
</template>

<style scoped>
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
/* The drop target: a 3 px accent frame on the inside of the image area. */
.view.dropping::after {
  content: "";
  position: absolute;
  inset: 0;
  border: 3px solid var(--accent);
  pointer-events: none;
}
.picture {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}

.tile {
  position: absolute;
  left: 0;
  top: 0;
  transform-origin: 0 0;
  /* Hard pixels while the tile is scaled up before the sharp one arrives (from 100 % the renderer samples nearest neighbour). */
  image-rendering: pixelated;
}

/* Loading: the previous image stays; a 2 px accent bar runs along the top edge, no spinner over the image. */
.loading {
  position: absolute;
  inset: 0 0 auto 0;
  height: 2px;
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
  gap: 8px;
  padding: 24px;
  text-align: center;
  color: var(--on-canvas);
  background: var(--canvas);
  cursor: default;
}
.state .app-icon {
  margin-bottom: 8px;
}
.state-icon {
  margin-bottom: 4px;
}
.state-icon.danger {
  color: var(--danger);
}
.sentence {
  margin: 0;
  font-size: 1.15em;
  max-width: 460px;
}
.hint {
  margin: 0 0 8px;
  color: var(--on-canvas-muted);
}
.file {
  margin: 0 0 8px;
  color: var(--on-canvas-muted);
  font-size: var(--fs-s);
  overflow-wrap: anywhere;
  user-select: text;
  -webkit-user-select: text;
}

/* Plates on top of the image: translucent chrome, readable on any image. */
.plate {
  position: absolute;
  background: var(--canvas-chrome);
  color: var(--on-canvas);
  border: 1px solid var(--canvas-line);
  border-radius: var(--r-l);
  backdrop-filter: blur(6px);
  -webkit-backdrop-filter: blur(6px);
}
/* The info line: pinned header values, one line, cut with an ellipsis before it runs into the zoom plate. */
.info {
  left: 16px;
  bottom: 16px;
  max-width: calc(100% - 16px - 16px - 200px);
  padding: 6px 10px;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
/* In the presentation the info line sits at the bottom centre, larger; it keeps its plate. */
.view.present .info {
  left: 50%;
  transform: translateX(-50%);
  max-width: calc(100% - 32px);
  font-size: var(--fs-present);
}
.present-bar {
  top: 16px;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 2px 2px 2px 6px;
  cursor: default;
}
.position {
  min-width: 70px;
  text-align: center;
}
.zoom {
  right: 16px;
  bottom: 16px;
  display: flex;
  align-items: center;
  padding: 2px;
  color: var(--on-canvas-muted);
}
.plate-btn {
  min-width: var(--h-field);
  height: var(--h-field);
  padding: 0 6px;
  border: 0;
  border-radius: var(--r);
  background: transparent;
  color: inherit;
  cursor: pointer;
}
.plate-btn:disabled {
  color: var(--off);
  cursor: default;
}
.plate-btn:hover:not(:disabled) {
  background: var(--canvas-line);
  color: var(--on-canvas);
}
.plate-btn.value {
  min-width: 54px;
  font-family: var(--font-mono);
}
</style>
