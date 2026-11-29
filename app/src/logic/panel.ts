// The width of the right panel: dragged between PANEL_MIN and PANEL_MAX; without a remembered width the CSS default (--side) applies.

export const PANEL_MIN = 260;
export const PANEL_MAX = 560;

export const clampPanelWidth = (width: number): number => Math.min(PANEL_MAX, Math.max(PANEL_MIN, Math.round(width)));

/** The width remembered in the previous run, or null when there is none or it is not a number. */
export function parseStoredWidth(raw: string | null): number | null {
  if (raw === null || raw.trim() === "") return null;
  const width = Number(raw);
  return Number.isFinite(width) ? clampPanelWidth(width) : null;
}
