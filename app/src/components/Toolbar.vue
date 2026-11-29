<script setup lang="ts">
import { computed, ref } from "vue";
import { formatZoom, splitFileName } from "../logic/format";
import { chord, isMac } from "../logic/platform";
import { fit, openDialog, selectImage, setStretchMode, showActualSize, state, togglePanel, zoomBy } from "../state";
import type { StretchModeName } from "../types";

const doc = computed(() => state.doc);
const name = computed(() => splitFileName(doc.value?.fileName ?? ""));
const showsActual = computed(() => !state.fitted && Math.abs(state.view.scale - 1) < 0.0005);
const zoomText = computed(() => formatZoom(state.view.scale));

const modes: { id: StretchModeName; label: string }[] = [
  { id: "autoStf", label: "Auto-STF" },
  { id: "linear", label: "Linear" },
  { id: "asinh", label: "Asinh" },
  { id: "log", label: "Log" },
];

function onHdu(event: Event): void {
  const select = event.target as HTMLSelectElement;
  void selectImage(Number(select.value), 0);
  select.blur();
}

function onMode(event: Event): void {
  const select = event.target as HTMLSelectElement;
  void setStretchMode(select.value as StretchModeName);
  select.blur();
}

// Dragging the plane slider asks for every plane it passes; only the newest answer is shown (state.ts). While the thumb is held it
// shows where it is, not the plane that has arrived last.
const dragPlane = ref<number | null>(null);
function onPlane(event: Event): void {
  const plane = Number((event.target as HTMLInputElement).value);
  dragPlane.value = plane;
  if (doc.value) void selectImage(doc.value.hdu, plane);
}
</script>

<template>
  <header class="toolbar" role="toolbar" aria-label="Toolbar">
    <button class="btn" :title="`Open a file (${chord('O', isMac)})`" @click="openDialog()">
      <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true">
        <path d="M1.5 4.5v8.2c0 .5.4.8.8.8h11.4c.4 0 .8-.3.8-.8V6.2c0-.5-.4-.8-.8-.8H8L6.6 3.5H2.3c-.5 0-.8.4-.8 1Z" />
      </svg>
      Open
    </button>

    <span v-if="doc" class="file" :title="doc.path">
      <span class="head">{{ name.head }}</span><span class="tail">{{ name.tail }}</span>
    </span>

    <select v-if="doc && doc.hdus.length > 1" class="sel" aria-label="HDU" :value="doc.hdu" @change="onHdu">
      <option v-for="(hdu, i) in doc.hdus" :key="hdu.index" :value="hdu.index">HDU {{ i + 1 }} / {{ doc.hdus.length }}{{ hdu.name ? ` · ${hdu.name}` : "" }}</option>
    </select>

    <label v-if="doc && doc.planeCount > 1" class="plane">
      <span class="mono">Plane {{ (dragPlane ?? doc.plane) + 1 }} / {{ doc.planeCount }}</span>
      <input type="range" min="0" :max="doc.planeCount - 1" step="1" :value="doc.plane" aria-label="Cube plane" @input="onPlane" @change="dragPlane = null" />
    </label>

    <span class="grow"></span>

    <div class="seg" role="group" aria-label="Zoom mode">
      <button :class="{ on: state.fitted }" :disabled="!doc" title="Fit to window (0)" @click="fit()">Fit</button>
      <button :class="{ on: showsActual }" :disabled="!doc" title="Actual pixels (1)" @click="showActualSize()">100 %</button>
    </div>
    <button class="btn icon ghost" :disabled="!doc" aria-label="Zoom out" title="Zoom out (−)" @click="zoomBy(1 / 1.25)">−</button>
    <button class="zoomv mono" :disabled="!doc" title="Show 100 %" @click="showActualSize()">{{ doc ? zoomText : "" }}</button>
    <button class="btn icon ghost" :disabled="!doc" aria-label="Zoom in" title="Zoom in (+)" @click="zoomBy(1.25)">+</button>

    <span class="grow"></span>

    <select class="sel" aria-label="Stretch" title="Stretch (A: Auto-STF / Linear)" :disabled="!doc" :value="doc?.stretch.mode ?? 'autoStf'" @change="onMode">
      <option v-for="mode in modes" :key="mode.id" :value="mode.id">{{ mode.label }}</option>
      <option v-if="doc?.stretch.mode === 'manual'" value="manual" disabled>Manual</option>
    </select>
    <span class="sep"></span>
    <button class="btn icon" :class="{ on: state.panelOpen }" :title="`Panel (Tab)`" aria-label="Toggle panel" :aria-pressed="state.panelOpen" @click="togglePanel()">
      <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true">
        <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" />
        <path d="M10 2.5v11" />
        <path d="M11.8 5h1M11.8 7h1M11.8 9h1" stroke-linecap="round" />
      </svg>
    </button>
  </header>
</template>

<style scoped>
.toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px;
  background: var(--chrome);
  border-bottom: 1px solid var(--line);
  min-width: 0;
}
.file {
  display: flex;
  min-width: 0;
  max-width: 300px;
  white-space: nowrap;
}
.file .head {
  overflow: hidden;
  text-overflow: ellipsis;
}
.file .tail {
  flex: none;
}
.plane {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  color: var(--muted);
  white-space: nowrap;
}
.plane input[type="range"] {
  width: 140px;
  accent-color: var(--accent);
}
.zoomv {
  min-width: 56px;
  height: var(--h-btn);
  border: 0;
  border-radius: var(--r);
  background: transparent;
  text-align: center;
  cursor: pointer;
}
.zoomv:hover:not(:disabled) {
  background: var(--raised);
}
.zoomv:disabled {
  cursor: default;
}
</style>
