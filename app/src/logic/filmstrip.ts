// The rules of the filmstrip that need no DOM: which file an arrow key leads to, which tiles are in view, how far the strip has to scroll
// to show the current one, and what a tile shows while its thumbnail is not there. The strip itself is components/Filmstrip.vue.

/** Width of a tile in CSS pixels (docs/design.md: 72 x 72). */
export const TILE = 72;
/** Space between two tiles. */
export const GAP = 8;
/** Distance of one tile to the next. */
export const PITCH = TILE + GAP;
/** Space before the first tile. */
export const PAD = 12;

/** What the browsing commands of the keys ask for. */
export type Step = "previous" | "next" | "first" | "last";

/** The index a step leads to, or null when there is nowhere to go (no wrap-around at the ends, no files, or already there). */
export function stepTarget(step: Step, index: number, count: number): number | null {
  if (count < 1) return null;
  const target = step === "previous" ? index - 1 : step === "next" ? index + 1 : step === "first" ? 0 : count - 1;
  if (target < 0 || target >= count || target === index) return null;
  return target;
}

/** The left edge of tile `index` in the scrolled content. */
export const tileLeft = (index: number): number => PAD + index * PITCH;

/** Width of the scrolled content for `count` tiles. */
export const trackWidth = (count: number): number => (count > 0 ? PAD * 2 + count * PITCH - GAP : 0);

/**
 * The tiles `[start, end)` that touch the viewport, widened by `margin` tiles on each side. An empty viewport (a collapsed or hidden
 * strip) has none.
 */
export function visibleRange(scrollLeft: number, viewport: number, count: number, margin = 0): { start: number; end: number } {
  if (count < 1 || viewport <= 0) return { start: 0, end: 0 };
  const first = Math.floor((scrollLeft - PAD) / PITCH);
  const last = Math.ceil((scrollLeft + viewport - PAD) / PITCH);
  const start = Math.max(0, Math.min(count, first - margin));
  const end = Math.max(start, Math.min(count, last + margin));
  return { start, end };
}

/**
 * The scroll position that keeps tile `index` fully in view, with one tile of room on the side it came from. The strip does not move
 * when the tile is in view already.
 */
export function scrollToShow(scrollLeft: number, viewport: number, index: number, count: number): number {
  if (count < 1 || viewport <= 0) return scrollLeft;
  const left = tileLeft(index);
  const right = left + TILE;
  const room = PITCH;
  const max = Math.max(0, trackWidth(count) - viewport);
  let target = scrollLeft;
  if (left - room < scrollLeft) target = left - room;
  else if (right + room > scrollLeft + viewport) target = right + room - viewport;
  return Math.min(Math.max(0, target), max);
}

/** A name cut in the middle to at most `max` characters, so the end (the frame number, the extension) stays readable. */
export function middleTruncate(name: string, max: number): string {
  if (max < 3 || name.length <= max) return name;
  const keep = max - 1;
  const tail = Math.ceil(keep * 0.55);
  const head = keep - tail;
  return `${name.slice(0, head)}…${name.slice(name.length - tail)}`;
}

/** The extension of a file name in capitals, `""` when there is none: what a tile shows until the thumbnail is made. */
export function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 && dot < name.length - 1 ? name.slice(dot + 1).toUpperCase() : "";
}

/** Whether a `thumbnail-ready` event belongs to the folder the window knows: an event of another generation is ignored. */
export const isCurrentGeneration = (eventGen: number, folderGen: number | null): boolean => folderGen !== null && eventGen === folderGen;

/** The indices of `[start, end)` that `known` does not have yet. */
export function missing(start: number, end: number, known: (index: number) => boolean): number[] {
  const out: number[] = [];
  for (let i = start; i < end; i += 1) if (!known(i)) out.push(i);
  return out;
}

/** Of the indices held, the ones to let go so that `keep` remain: those farthest from `centre`. */
export function farthest(held: readonly number[], centre: number, keep: number): number[] {
  if (held.length <= keep) return [];
  return [...held].sort((a, b) => Math.abs(b - centre) - Math.abs(a - centre)).slice(0, held.length - keep);
}

/** The tile the Tab key reaches: the current one, or the first one that exists while the current one is scrolled out of the rendered range. */
export const tabStop = (index: number, start: number, end: number): number => (index >= start && index < end ? index : start);

/** What a gesture on a tile of the filmstrip does: open the file as the first image, or make it the second image of a comparison. */
export type TileAction = "open" | "compare";

/** A click opens; Option+click on the Mac makes the file the second image (Alt+click is a window gesture of some Linux desktops). */
export function clickAction(event: { altKey: boolean }, mac: boolean): TileAction {
  return mac && event.altKey ? "compare" : "open";
}

/** Whether a key press on a focused tile makes the file the second image: Shift+Enter (plain Enter opens it, as a click does). */
export function isCompareKey(event: { key: string; shiftKey: boolean; altKey: boolean; ctrlKey: boolean; metaKey: boolean }): boolean {
  return event.key === "Enter" && event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey;
}

/** Whether the menu of a tile ("Compare with this") opens for it: not for the tile of the first image, which has nothing to offer. */
export function canOpenTileMenu(index: number, current: number): boolean {
  return index !== current;
}
