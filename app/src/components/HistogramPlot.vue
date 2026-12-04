<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import { channelDash, curvePoints, describeHistogram, markPositions, peakCount } from "../logic/histogram";
import type { HistogramDto, ViewStateDto } from "../types";

// The histogram plot of the Stretch section: log Y, luminance as an area (--ch-l at 25 %), R/G/B as 1 px lines (solid, dashed, dotted), and, for the input
// histogram with Auto on, thin --muted lines where the auto-stretch put black and white. Display only: nothing here can be dragged.
// The colours are the tokens of the theme, read when drawing.

const props = defineProps<{ data: HistogramDto | null; view: ViewStateDto }>();

/** Height of the plot in CSS pixels (docs/design.md). */
const HEIGHT = 84;

const wrap = ref<HTMLElement | null>(null);
const canvas = ref<HTMLCanvasElement | null>(null);
let width = 0;

function token(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || "currentColor";
}

function draw(): void {
  const target = canvas.value;
  const ctx = target?.getContext("2d");
  if (!target || !ctx || width === 0) return;
  const dpr = window.devicePixelRatio || 1;
  target.width = Math.round(width * dpr);
  target.height = Math.round(HEIGHT * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, width, HEIGHT);
  const data = props.data;
  if (!data || data.bins.length === 0) return;

  const peak = peakCount(data.bins);
  const luminance = data.bins[data.bins.length - 1] ?? [];
  const area = curvePoints(luminance, peak, width, HEIGHT);
  ctx.beginPath();
  ctx.moveTo(0, HEIGHT - 1);
  for (const p of area) ctx.lineTo(p.x, p.y);
  ctx.lineTo(width, HEIGHT - 1);
  ctx.closePath();
  // carbon-ok: how strongly the luminance curve is filled; part of the drawn plot, as in the reference of the design.
  ctx.globalAlpha = 0.25;
  ctx.fillStyle = token("--ch-l");
  ctx.fill();
  ctx.globalAlpha = 1;

  if (data.colour) {
    ctx.lineWidth = 1;
    ctx.lineJoin = "round";
    (["--ch-r", "--ch-g", "--ch-b"] as const).forEach((name, c) => {
      ctx.beginPath();
      curvePoints(data.bins[c] ?? [], peak, width, HEIGHT).forEach((p, i) => (i === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
      ctx.strokeStyle = token(name);
      // Red Light paints the three channels in one red: the curves differ by their stroke instead.
      ctx.setLineDash(channelDash(c));
      ctx.stroke();
    });
    ctx.setLineDash([]);
  }

  if (data.kind === "input" && props.view.auto) {
    ctx.strokeStyle = token("--muted");
    ctx.lineWidth = 1;
    for (const x of markPositions(props.view.black, props.view.white, data.colour && !props.view.linked, width)) {
      const at = Math.min(width - 0.5, Math.max(0.5, Math.round(x - 0.5) + 0.5));
      ctx.beginPath();
      ctx.moveTo(at, 0);
      ctx.lineTo(at, HEIGHT);
      ctx.stroke();
    }
  }
}

const label = (): string =>
  props.data
    ? describeHistogram(props.data.kind, props.data.colour, props.view.auto, props.view.black, props.view.white, props.view.linked)
    : "Histogram: no image.";

let observer: ResizeObserver | undefined;
let themeObserver: MutationObserver | undefined;
onMounted(() => {
  if (wrap.value) {
    observer = new ResizeObserver(([entry]) => {
      width = Math.floor(entry?.contentRect.width ?? 0);
      draw();
    });
    observer.observe(wrap.value);
  }
  themeObserver = new MutationObserver(draw);
  themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
});
onBeforeUnmount(() => {
  observer?.disconnect();
  themeObserver?.disconnect();
});

watch(
  () => [props.data, props.view.auto, props.view.linked, props.view.black, props.view.white],
  draw,
  { flush: "post" },
);
</script>

<template>
  <div ref="wrap" class="plot" :style="{ height: `${HEIGHT}px` }">
    <canvas ref="canvas" role="img" :aria-label="label()" :style="{ height: `${HEIGHT}px` }"></canvas>
  </div>
</template>

<style scoped>
.plot {
  background: var(--field);
  border-radius: var(--r);
  overflow: hidden;
}
canvas {
  display: block;
  width: 100%;
}
</style>
