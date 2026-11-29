// The commands behind the native menu bar of the Mac and the keys (keys.ts): one id per command. The ids are the ones
// src-tauri/src/menu.rs gives its items, which come back as `menu-action` events.

export type CommandId = "open" | "zoomFit" | "zoomActual" | "zoomIn" | "zoomOut" | "togglePanel" | "toggleAuto" | "toggleLinked" | "toggleDebayer";

const commandIds: readonly string[] = [
  "open",
  "zoomFit",
  "zoomActual",
  "zoomIn",
  "zoomOut",
  "togglePanel",
  "toggleAuto",
  "toggleLinked",
  "toggleDebayer",
] satisfies CommandId[];

/** What a menu item stands for, from the id it sends; null for an id that is not a command of the window (e.g. the disabled Help). */
export function parseMenuId(id: string): CommandId | null {
  return commandIds.includes(id) ? (id as CommandId) : null;
}
