// The width of the right panel: dragged between PANEL_MIN and PANEL_MAX; without a remembered width the CSS default (--side) applies.

export const PANEL_MIN = 260;
export const PANEL_MAX = 560;

export const clampPanelWidth = (width: number): number => Math.min(PANEL_MAX, Math.max(PANEL_MIN, Math.round(width)));

/** The width from the settings: 0 (or anything that is not a width) is the default width of the CSS token, so null. */
export function panelWidthFromSetting(width: number): number | null {
  return Number.isFinite(width) && width > 0 ? clampPanelWidth(width) : null;
}

/** The width as it goes into the settings: null (the default) is 0. */
export const panelWidthToSetting = (width: number | null): number => width ?? 0;
