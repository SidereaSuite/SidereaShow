// Which appearance the window shows: the system's dark or light one, or Red Light (everything red on near-black, for the night at the
// telescope). The tokens define all three under `data-theme` (docs/design/tokens.css); theme.ts puts the result on <html>.

export type DataTheme = "dark" | "light" | "redlight";

/** The appearance for the switch and the system: Red Light wins, otherwise the system decides. */
export function dataTheme(redLight: boolean, systemDark: boolean): DataTheme {
  if (redLight) return "redlight";
  return systemDark ? "dark" : "light";
}

/** Whether a stored `theme` setting means Red Light. Anything else ("system", but also "dark" or "light" of older files) follows the system. */
export function redLightFromSetting(stored: string): boolean {
  return stored === "redlight";
}

/** The value of the `theme` setting for the switch. */
export function settingFromRedLight(redLight: boolean): "system" | "redlight" {
  return redLight ? "redlight" : "system";
}

/** The appearance of the image area: it stays dark so plates over the image take the dark values in the light appearance, but follows Red Light. */
export function imageAreaTheme(redLight: boolean): "dark" | "redlight" {
  return redLight ? "redlight" : "dark";
}
