// The rules of the comparison (docs/design.md, "Vergleich") that need no DOM: how the image area is divided, where a pointer is, how the
// shared view moves between areas of different size, the blink timer and the order in which Esc closes things. The window state that
// uses them is in state.ts, the drawing in components/ImageView.vue.

import type { Size, View } from "./viewport";

/** Side by side (two panes) or blinking (one pane, A and B in turn). */
export type Layout = "side" | "blink";
/** The two images of a comparison. */
export type Slot = "a" | "b";

/** Blink time per image in seconds: the default, and the range the popover offers. */
export const BLINK_DEFAULT_S = 1;
export const BLINK_MIN_S = 0.5;
export const BLINK_MAX_S = 2;

/** A blink time within its range, in steps of a tenth of a second; the default for anything that is no number. */
export function clampInterval(seconds: number): number {
  if (!Number.isFinite(seconds)) return BLINK_DEFAULT_S;
  return Math.min(BLINK_MAX_S, Math.max(BLINK_MIN_S, Math.round(seconds * 10) / 10));
}

/** Width of the line between the two panes, in CSS pixels. */
export const DIVIDER = 1;

/** The size of one pane. Side by side the area is halved around the divider; blinking and the single view use all of it. */
export function paneSize(full: Size, layout: Layout | null): Size {
  return layout === "side" ? { w: (full.w - DIVIDER) / 2, h: full.h } : full;
}

/** Where a pane starts in the area (CSS pixels): only the second pane of the side-by-side layout is not at the origin. */
export function paneOrigin(full: Size, layout: Layout | null, slot: Slot): { x: number; y: number } {
  return layout === "side" && slot === "b" ? { x: paneSize(full, layout).w + DIVIDER, y: 0 } : { x: 0, y: 0 };
}

/**
 * The pane under a pointer at (x, y) of the area, and the pointer's position inside that pane. Side by side the pointer belongs to the
 * pane it is nearer to; blinking has one pane, which shows `shows`; without a comparison there is only A.
 */
export function panePoint(full: Size, layout: Layout | null, shows: Slot, x: number, y: number): { slot: Slot; x: number; y: number } {
  const slot: Slot = layout === "side" ? (x < paneSize(full, layout).w + DIVIDER / 2 ? "a" : "b") : layout === "blink" ? shows : "a";
  const origin = paneOrigin(full, layout, slot);
  return { slot, x: x - origin.x, y: y - origin.y };
}

/** The image position (pixels) at the middle of an area for a view. */
export function viewCentre(view: View, box: Size, dpr: number): { x: number; y: number } {
  return { x: ((box.w / 2 - view.x) * dpr) / view.scale, y: ((box.h / 2 - view.y) * dpr) / view.scale };
}

/** The view with `scale` that puts the image position `centre` in the middle of an area: the way a view moves from one pane size to another. */
export function viewFromCentre(centre: { x: number; y: number }, scale: number, box: Size, dpr: number): View {
  return { scale, x: box.w / 2 - (centre.x * scale) / dpr, y: box.h / 2 - (centre.y * scale) / dpr };
}

/** The size Fit has to show: both images whole (they sit on each other at the top-left pixel). */
export function fitSize(a: Size, b: Size | null): Size {
  return b ? { w: Math.max(a.w, b.w), h: Math.max(a.h, b.h) } : a;
}

/** The size panning keeps in reach: the part both images have, so neither can be dragged out of the area. */
export function clampSize(a: Size, b: Size | null): Size {
  return b ? { w: Math.min(a.w, b.w), h: Math.min(a.h, b.h) } : a;
}

/** The file that is the second image when none was chosen: the next of the folder, at the end the previous one; none for a lone file. */
export function secondIndex(current: number, count: number): number | null {
  if (count < 2) return null;
  return current + 1 < count ? current + 1 : current - 1;
}

/** What Esc closes, innermost first: the help or the About dialog, the menu of a tile, the comparison, then the presentation. */
export function escapeTarget(open: { overlay: boolean; menu?: boolean; compare: boolean; presenting: boolean }): "overlay" | "menu" | "compare" | "presentation" | null {
  if (open.overlay) return "overlay";
  if (open.menu) return "menu";
  if (open.compare) return "compare";
  return open.presenting ? "presentation" : null;
}

export interface Blinker {
  /** Makes the timer match: running with this time per image, or stopped. A call that changes nothing leaves the timer alone. */
  sync(running: boolean, seconds: number): void;
}

/** The blink timer: `flip` is called once per interval while it runs. */
export function createBlinker(flip: () => void): Blinker {
  let timer: ReturnType<typeof setInterval> | undefined;
  let current: number | null = null;
  return {
    sync(running, seconds) {
      const wanted = running ? seconds : null;
      if (wanted === current) return;
      clearInterval(timer);
      timer = undefined;
      current = wanted;
      if (wanted !== null) timer = setInterval(flip, wanted * 1000);
    },
  };
}
