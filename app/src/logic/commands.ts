// The commands behind the native menu bar of the Mac and the keys (keys.ts): one id per command. The ids are the ones
// src-tauri/src/menu.rs gives its items, which come back as `menu-action` events.

import type { PatternName } from "../types";

export const PATTERNS: readonly PatternName[] = ["RGGB", "BGGR", "GRBG", "GBRG"];

/** The View menu picks a Bayer pattern for a frame whose header has none: `debayerPattern:RGGB` and so on. */
export type PatternCommand = `debayerPattern:${PatternName}`;

export type CommandId =
  | "open"
  | "zoomFit"
  | "zoomActual"
  | "zoomIn"
  | "zoomOut"
  | "togglePanel"
  | "toggleAuto"
  | "toggleLinked"
  | "toggleDebayer"
  | "toggleInfoLine"
  | "toggleRedLight"
  | "toggleCompare"
  | "toggleBlink"
  | "holdBlink"
  | "present"
  | "exportPng"
  | "exportJpeg"
  | "copyView"
  | "leavePresent"
  | "help"
  | "about"
  | "checkForUpdates"
  | "previous"
  | "next"
  | "first"
  | "last"
  | PatternCommand;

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
  "toggleInfoLine",
  "toggleRedLight",
  "toggleCompare",
  "toggleBlink",
  "holdBlink",
  "present",
  "exportPng",
  "exportJpeg",
  "copyView",
  "leavePresent",
  "help",
  "about",
  "checkForUpdates",
  "previous",
  "next",
  "first",
  "last",
  ...PATTERNS.map((pattern) => `debayerPattern:${pattern}`),
] satisfies string[];

/** What a menu item stands for, from the id it sends; null for an id that is not a command of the window. */
export function parseMenuId(id: string): CommandId | null {
  return commandIds.includes(id) ? (id as CommandId) : null;
}

/** The pattern a `debayerPattern:…` command picks, null for any other command. */
export function patternOf(id: CommandId): PatternName | null {
  return id.startsWith("debayerPattern:") ? (id.slice("debayerPattern:".length) as PatternName) : null;
}

/** Whether holding the key may repeat the command: zooming and stepping to the next or previous file yes, a switch no (a held key would flip it at key-repeat rate). */
export const repeats = (id: CommandId): boolean => id.startsWith("zoom") || id === "next" || id === "previous";
