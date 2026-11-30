<script setup lang="ts">
import { computed, ref, watch } from "vue";
import * as api from "../api";
import { createLatest } from "../logic/latest";
import { setAuto, setChannel, setDebayer, setLinked, state } from "../state";
import type { ChannelName, HistogramDto, PatternName } from "../types";
import HistogramPlot from "./HistogramPlot.vue";

// The body of the Stretch section: the histogram and the switches for Auto, Linked, the channel view and Debayer. Show is a viewer,
// so there is nothing to drag or type: the histogram only shows what the auto-stretch did (docs/design.md, "Abschnitt Stretch").

const channels: { id: ChannelName; label: string; title: string }[] = [
  { id: "rgb", label: "RGB", title: "All channels" },
  { id: "red", label: "R", title: "Red channel" },
  { id: "green", label: "G", title: "Green channel" },
  { id: "blue", label: "B", title: "Blue channel" },
  { id: "luminance", label: "L", title: "Luminance" },
];
const patterns: PatternName[] = ["RGGB", "BGGR", "GRBG", "GBRG"];

const doc = computed(() => state.doc);
const view = computed(() => state.doc?.view ?? null);
const colour = computed(() => view.value?.channels === 3);

const data = ref<HistogramDto | null>(null);
const latest = createLatest();

// The histogram follows the image and how it is shown; the newest answer wins, and the old curve stays until the new one is there.
async function refresh(): Promise<void> {
  const id = latest.next();
  // Folded away, nobody sees it: no histogram is counted until the section is opened again (it is in the watch list below).
  if (!state.sections.stretch) return;
  if (!state.doc) {
    data.value = null;
    return;
  }
  try {
    const histogram = await api.getHistogram(state.histogramKind);
    if (latest.isCurrent(id)) data.value = histogram;
  } catch {
    if (latest.isCurrent(id)) data.value = null;
  }
}
watch(() => [state.imageGeneration, state.viewGeneration, state.histogramKind, state.sections.stretch], () => void refresh(), { immediate: true });

function onPattern(event: Event): void {
  const select = event.target as HTMLSelectElement;
  void setDebayer(true, select.value as PatternName);
  select.blur();
}
</script>

<template>
  <div class="stretch">
    <HistogramPlot v-if="view" :data="data" :view="view" />
    <div v-else class="empty">No image</div>

    <div class="row">
      <span class="lab">Histogram</span>
      <div class="seg" role="group" aria-label="Histogram of">
        <button :class="{ on: state.histogramKind === 'input' }" :aria-pressed="state.histogramKind === 'input'" :disabled="!doc" title="Values of the file, before the stretch" @click="state.histogramKind = 'input'">Input</button>
        <button :class="{ on: state.histogramKind === 'display' }" :aria-pressed="state.histogramKind === 'display'" :disabled="!doc" title="Values as shown, after the stretch" @click="state.histogramKind = 'display'">Display</button>
      </div>
    </div>

    <div class="row">
      <span class="lab">Stretch</span>
      <button class="btn" :class="{ on: view?.auto }" :aria-pressed="view?.auto ?? false" :disabled="!doc" title="Auto stretch (A)" @click="view && setAuto(!view.auto)">Auto</button>
      <button v-if="colour && view" class="btn" :class="{ on: view.linked }" :aria-pressed="view.linked" :disabled="!view.auto" :title="view.auto ? 'One stretch for all channels, or one each (L)' : 'Linked applies to the auto stretch'" @click="setLinked(!view.linked)">Linked</button>
    </div>

    <div v-if="colour && view" class="row">
      <span class="lab">Channels</span>
      <div class="seg" role="group" aria-label="Channels">
        <button v-for="channel in channels" :key="channel.id" :class="{ on: view.channel === channel.id }" :aria-pressed="view.channel === channel.id" :title="channel.title" :aria-label="channel.title" @click="setChannel(channel.id)">{{ channel.label }}</button>
      </div>
    </div>

    <div v-if="view?.debayer.available" class="row">
      <span class="lab">Debayer</span>
      <div class="seg" role="group" aria-label="Debayer">
        <button :class="{ on: view.debayer.enabled }" :aria-pressed="view.debayer.enabled" :disabled="view.debayer.pattern === null" title="Show the raw frame as colour (D)" @click="setDebayer(true)">Colour</button>
        <button :class="{ on: !view.debayer.enabled }" :aria-pressed="!view.debayer.enabled" :disabled="view.debayer.pattern === null" title="Show the raw mosaic (D)" @click="setDebayer(false)">Raw</button>
      </div>
      <span v-if="view.debayer.fromHeader" class="pattern mono" title="Bayer pattern from the header">{{ view.debayer.pattern }}</span>
      <select v-else class="sel" aria-label="Bayer pattern" title="The header has no Bayer pattern: pick the one of the camera" :value="view.debayer.pattern ?? ''" @change="onPattern">
        <option v-if="view.debayer.pattern === null" value="" disabled>Pattern</option>
        <option v-for="pattern in patterns" :key="pattern" :value="pattern">{{ pattern }}</option>
      </select>
    </div>
    <p v-if="view?.debayer.failed" class="warn" role="status">This frame is too large to show in colour on this computer, so the raw mosaic is shown.</p>
  </div>
</template>

<style scoped>
.stretch {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.empty {
  display: grid;
  place-items: center;
  height: 84px;
  background: var(--field);
  border-radius: var(--r);
  color: var(--muted);
}
.row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.lab {
  flex: none;
  width: 68px;
  color: var(--muted);
}
.seg button:disabled,
.btn:disabled {
  color: var(--off);
  cursor: default;
}
.pattern {
  color: var(--muted);
}
.warn {
  margin: 0;
  color: var(--muted);
  font-size: var(--fs-xs);
}
</style>
