// The maths of the histogram plot: log scaling, the outline of a curve and the marks of the black and white point. No drawing here, so
// it is testable without a canvas (HistogramPlot.vue draws).

import type { HistogramDto } from "../types";

export type HistogramKind = HistogramDto["kind"];

/** Height of a bar on a log axis, 0..1: `log(1 + count)` against `log(1 + peak)`, so one pixel in a bin is still visible next to millions. */
export function logHeight(count: number, peak: number): number {
  if (!(count > 0) || !(peak > 0)) return 0;
  return Math.min(1, Math.log1p(count) / Math.log1p(peak));
}

/** The largest count of any bin of any curve; the plot is scaled by it so the curves stay comparable. */
export function peakCount(curves: readonly (readonly number[])[]): number {
  let peak = 0;
  for (const curve of curves) for (const count of curve) if (count > peak) peak = count;
  return peak;
}

/** A point of a plot in CSS pixels, y counted from the top. */
export interface Point {
  x: number;
  y: number;
}

/**
 * The outline of a curve for a plot of `width` x `height` pixels: one point per bin, at the centre of the bin, with the top at `pad`
 * pixels from the edge so a full-height curve does not touch it.
 */
export function curvePoints(bins: readonly number[], peak: number, width: number, height: number, pad = 1): Point[] {
  const n = bins.length;
  return bins.map((count, i) => ({
    x: ((i + 0.5) / n) * width,
    y: height - pad - logHeight(count, peak) * (height - 2 * pad),
  }));
}

/** The x positions (CSS pixels) of the black and white point marks. A linked or mono stretch has one pair, otherwise one per channel. */
export function markPositions(black: readonly number[], white: readonly number[], perChannel: boolean, width: number): number[] {
  const take = (values: readonly number[]): number[] => (perChannel ? values.slice(0, 3) : values.slice(0, 1));
  const unique = [...new Set([...take(black), ...take(white)].map((v) => Math.min(1, Math.max(0, v))))];
  return unique.map((v) => v * width);
}

const percent = (v: number): string => `${(v * 100).toFixed(v >= 0.1 || v === 0 ? 0 : 1)} %`;

/** The text alternative of the plot: what it shows and, with Auto on, where the stretch put black and white. */
export function describeHistogram(kind: HistogramKind, colour: boolean, auto: boolean, black: readonly number[], white: readonly number[], linked: boolean): string {
  const what = kind === "input" ? "values of the file" : "displayed values";
  const curves = colour ? "red, green, blue and luminance" : "luminance";
  const text = `Histogram of the ${what}, log scale, ${curves}.`;
  if (kind !== "input" || !auto) return text;
  const b = linked || !colour ? [black[0] ?? 0] : black.slice(0, 3);
  const w = linked || !colour ? [white[0] ?? 1] : white.slice(0, 3);
  const join = (values: number[]): string => values.map(percent).join(" / ");
  return `${text} Auto stretch: black point ${join(b)}, white point ${join(w)} of the display range.`;
}

/** The line dash of the curve of a channel (0 red solid, 1 green dashed, 2 blue dotted) in CSS pixels: in Red Light the three share one colour. */
export function channelDash(channel: number): number[] {
  if (channel === 1) return [4, 3];
  if (channel === 2) return [1, 2];
  return [];
}
