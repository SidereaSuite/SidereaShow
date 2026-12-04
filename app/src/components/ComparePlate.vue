<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import { BLINK_MAX_S, BLINK_MIN_S } from "../logic/compare";
import { holdBlink, leaveCompare, presentation, setBlinkInterval, setCompareLayout, state } from "../state";

// The controls of a comparison (docs/design.md, "Vergleich"): side by side or blinking, hold, the blink time in a small popover, Exit.
// A plate at the top right of the image area, like the zoom plate at the bottom. In the presentation it shows with the bar of the pointer.

defineProps<{ presenting: boolean }>();

const open = ref(false);
const popover = ref<HTMLElement | null>(null);

/** A click outside the popover closes it. */
function onOutside(event: PointerEvent): void {
  if (popover.value && !popover.value.contains(event.target as Node)) open.value = false;
}
watch(open, (isOpen) => {
  if (isOpen) document.addEventListener("pointerdown", onOutside, true);
  else document.removeEventListener("pointerdown", onOutside, true);
});
// The interval has a meaning only while blinking: leaving that layout closes the popover.
watch(
  () => state.compare.layout,
  (layout) => {
    if (layout !== "blink") open.value = false;
  },
);
onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onOutside, true);
  // A plate that goes under the pointer never sees it leave: let go of the bar of the presentation.
  presentation.hold(false);
});

function onInterval(event: Event): void {
  setBlinkInterval(Number((event.target as HTMLInputElement).value));
}

/** The controls keep the focus out of the way of the keys of the window (Space holds the blink, it must not press a button). */
function drop(event: Event): void {
  (event.currentTarget as HTMLElement).blur();
}
</script>

<template>
  <div
    class="plate compare"
    :class="{ present: presenting }"
    role="toolbar"
    aria-label="Compare"
    @pointerenter="presentation.hold(true)"
    @pointerleave="presentation.hold(false)"
  >
    <div class="seg" role="group" aria-label="Layout">
      <button :class="{ on: state.compare.layout === 'side' }" :aria-pressed="state.compare.layout === 'side'" title="Two images next to each other (B)" @click="setCompareLayout('side'); drop($event)">Side by side</button>
      <button :class="{ on: state.compare.layout === 'blink' }" :aria-pressed="state.compare.layout === 'blink'" title="Blink between the two images (B)" @click="setCompareLayout('blink'); drop($event)">Blink</button>
    </div>
    <template v-if="state.compare.layout === 'blink'">
      <button class="plate-btn" :aria-pressed="state.compare.held" title="Hold or resume the blinking (Space)" @click="holdBlink(); drop($event)">{{ state.compare.held ? "Resume" : "Hold" }}</button>
      <div ref="popover" class="interval" @keydown.esc.prevent.stop="open = false">
        <button class="plate-btn value" aria-haspopup="true" :aria-expanded="open" title="Time per image" @click="open = !open">{{ state.compare.interval.toFixed(1) }} s</button>
        <div v-if="open" class="popover" role="group" aria-label="Blink time">
          <label class="row">
            <span>Time per image</span>
            <input type="range" :min="BLINK_MIN_S" :max="BLINK_MAX_S" step="0.1" :value="state.compare.interval" aria-label="Seconds per image" @input="onInterval" />
            <span class="mono value">{{ state.compare.interval.toFixed(1) }} s</span>
          </label>
        </div>
      </div>
    </template>
    <button class="plate-btn" title="Leave the comparison (Esc)" @click="leaveCompare()">Exit</button>
  </div>
</template>

<style scoped>
/* Below the plates with the file names (they sit one step from the edge), so a long name never runs under the controls. */
.compare {
  top: calc(var(--s-16) + var(--h-btn) + var(--s-8));
  right: var(--s-16);
  display: flex;
  align-items: center;
  gap: var(--s-6);
  padding: var(--s-2);
  cursor: default;
}
.seg {
  height: var(--h-field);
}
.seg button {
  font-size: var(--fs-s);
}
.plate-btn {
  min-width: var(--h-field);
  height: var(--h-field);
  padding: 0 var(--s-8);
  border: 0;
  border-radius: var(--r);
  background: transparent;
  color: var(--on-canvas-muted);
  cursor: default;
}
.plate-btn:hover {
  background: var(--canvas-line);
  color: var(--on-canvas);
}
.plate-btn[aria-pressed="true"] {
  color: var(--accent-ink);
}
.plate-btn.value {
  min-width: var(--w-num);
  font-family: var(--font-mono);
}
.interval {
  position: relative;
}
/* The popover hangs below the time and is as wide as its slider needs. */
.popover {
  position: absolute;
  top: calc(100% + var(--s-6));
  right: 0;
  z-index: 2;
  padding: var(--s-8) var(--s-12);
  background: var(--chrome);
  color: var(--text);
  border: var(--hairline) solid var(--line-strong);
  border-radius: var(--r-l);
  box-shadow: var(--shadow);
}
.row {
  display: flex;
  align-items: center;
  gap: var(--s-8);
  white-space: nowrap;
}
.row input[type="range"] {
  width: 140px;
}
.row .value {
  min-width: 4ch;
  text-align: right;
}
</style>
