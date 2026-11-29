<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { PANEL_MAX, PANEL_MIN } from "../logic/panel";
import { setPanelWidth, state, toggleSection } from "../state";
import StretchSection from "./StretchSection.vue";

// The right panel: two sections that fold on their own (Stretch is SIDSHOW-12, Header comes with SIDSHOW-13) and a left edge that is
// dragged between 260 and 560 px. The width is remembered; a double click on the edge puts the default back.

const panel = ref<HTMLElement | null>(null);
let dragStart: { pointerX: number; width: number } | null = null;

function onPointerDown(event: PointerEvent): void {
  if (!panel.value) return;
  dragStart = { pointerX: event.clientX, width: panel.value.getBoundingClientRect().width };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent): void {
  // The panel sits on the right, so dragging left makes it wider.
  if (dragStart) setPanelWidth(dragStart.width + (dragStart.pointerX - event.clientX));
}

function onPointerUp(event: PointerEvent): void {
  dragStart = null;
  const edge = event.currentTarget as HTMLElement;
  if (edge.hasPointerCapture(event.pointerId)) edge.releasePointerCapture(event.pointerId);
}

// Arrow keys on the focused edge move it too (Shift: ten times as far).
function onKeydown(event: KeyboardEvent): void {
  const step = event.shiftKey ? 100 : 10;
  const current = panel.value?.getBoundingClientRect().width ?? PANEL_MIN;
  if (event.key === "ArrowLeft") setPanelWidth(current + step);
  else if (event.key === "ArrowRight") setPanelWidth(current - step);
  else if (event.key === "Home") setPanelWidth(PANEL_MIN);
  else if (event.key === "End") setPanelWidth(PANEL_MAX);
  else return;
  event.preventDefault();
}

// The separator announces the width it has, also while the default of the CSS token applies.
const measured = ref<number | undefined>(undefined);
let observer: ResizeObserver | undefined;
onMounted(() => {
  if (!panel.value) return;
  observer = new ResizeObserver(([entry]) => {
    if (entry) measured.value = Math.round(entry.borderBoxSize?.[0]?.inlineSize ?? entry.contentRect.width);
  });
  observer.observe(panel.value);
});
onBeforeUnmount(() => {
  dragStart = null;
  observer?.disconnect();
});

const sections = [
  { id: "stretch", title: "Stretch" },
  { id: "header", title: "Header" },
] as const;
</script>

<template>
  <aside ref="panel" class="side" aria-label="Inspector">
    <div
      class="edge"
      role="separator"
      aria-orientation="vertical"
      aria-label="Panel width"
      :aria-valuemin="PANEL_MIN"
      :aria-valuemax="PANEL_MAX"
      :aria-valuenow="state.panelWidth ?? measured"
      tabindex="0"
      title="Drag to resize, double click to reset"
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="onPointerUp"
      @pointercancel="onPointerUp"
      @dblclick="setPanelWidth(null)"
      @keydown="onKeydown"
    ></div>

    <section v-for="section in sections" :key="section.id" class="section">
      <button class="sec-h" :aria-expanded="state.sections[section.id]" @click="toggleSection(section.id)">
        <span class="chev" aria-hidden="true">{{ state.sections[section.id] ? "▾" : "▸" }}</span>
        {{ section.title }}
      </button>
      <div v-show="state.sections[section.id]" class="sec-b">
        <StretchSection v-if="section.id === 'stretch'" />
        <p v-else class="soon">Coming soon</p>
      </div>
    </section>
  </aside>
</template>

<style scoped>
.side {
  position: relative;
  background: var(--panel);
  border-left: 1px solid var(--line);
  overflow-y: auto;
  min-height: 0;
  min-width: 0;
}
/* The drag handle sits on the left edge, over the border line. */
.edge {
  position: absolute;
  left: -3px;
  top: 0;
  bottom: 0;
  width: 7px;
  z-index: 2;
  cursor: col-resize;
  touch-action: none;
}
.edge:hover,
.edge:active {
  background: var(--accent-soft);
}
.edge:focus-visible {
  outline-offset: -2px;
}
.sec-h {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  height: var(--h-row);
  padding: 0 12px;
  background: var(--chrome);
  border: 0;
  border-bottom: 1px solid var(--line);
  font-weight: 600;
  text-align: left;
  cursor: pointer;
}
.sec-h:hover {
  background: var(--raised);
}
.chev {
  color: var(--muted);
  width: 12px;
}
.sec-b {
  padding: 12px;
}
.soon {
  margin: 0;
  color: var(--muted);
}
</style>
