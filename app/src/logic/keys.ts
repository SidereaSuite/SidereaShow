// The keys of the window (the native menu of the Mac has the same commands, see commands.ts).
//
//   Cmd/Ctrl+O  open     0  fit     1  100 %     + / −  zoom     A  Auto     L  Linked     D  Debayer     P  panel     I  info line     R  Red Light
//   C  compare two images     B  blink between them (and start the comparison)     Space  hold or resume the blinking
//   F1 or ?  help     ← / →  previous and next file of the folder     Home / End  first and last file
//   Ctrl+Shift+C  copy the view to the clipboard (Windows and Linux; on the Mac Cmd+Shift+C is in the File menu)
//   F (F11 on Windows and Linux)  full-screen presentation on or off
//   Esc  leave the comparison, else the presentation (a no-op outside of both; the help and About take it themselves)
//
// Tab is not a command: it moves the keyboard focus, so the image area is no focus trap (docs/design.md).
//
// On the Mac the combinations with Cmd are menu items: the menu bar takes them before the web view sees them, so the window
// must not handle them as well or they would run twice. Windows and Linux have no menu bar and take the Ctrl combinations here.

import type { CommandId } from "./commands";

export interface KeyInput {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

export function commandForKey(event: KeyInput, mac: boolean): CommandId | null {
  if (event.altKey) return null;
  // The menu binds Zoom In to Cmd and the plus of the number pad; the plus of the main keyboard (Cmd+= or Cmd+Shift+=) is left to us.
  if (mac && event.metaKey && !event.ctrlKey && (event.key === "=" || event.key === "+")) return "zoomIn";
  if (mac && event.metaKey) return null;
  // Ctrl on the Mac is no shortcut key of the app; Cmd on Windows and Linux does not exist.
  if (event.metaKey || (mac && event.ctrlKey)) return null;
  const key = event.key;
  // Browsing takes no modifier: Shift, Ctrl and Cmd belong to the system and to the controls that use the arrows themselves.
  if (!event.shiftKey && !event.ctrlKey) {
    const step = browseCommand(key);
    if (step) return step;
  }
  if (event.ctrlKey) {
    if (key.toLowerCase() === "o" && !event.shiftKey) return "open";
    // Ctrl+C alone stays the copy of a text field; with Shift it copies the view (on the Mac that is a menu item, Cmd+Shift+C).
    if (key.toLowerCase() === "c" && event.shiftKey) return "copyView";
    return zoomCommand(key);
  }
  switch (key.toLowerCase()) {
    case "a":
      return "toggleAuto";
    case "l":
      return "toggleLinked";
    case "d":
      return "toggleDebayer";
    case "p":
      return "togglePanel";
    case "i":
      return "toggleInfoLine";
    case "r":
      return "toggleRedLight";
    case "c":
      return "toggleCompare";
    case "b":
      return "toggleBlink";
    case " ":
      return "holdBlink";
    case "f":
      return "present";
    case "f11":
      // The habitual key for full screen on Windows and Linux; F11 on the Mac belongs to the system (show desktop).
      return mac ? null : "present";
    case "escape":
      return "leavePresent";
    case "f1":
    case "?":
      return "help";
    default:
      return zoomCommand(key);
  }
}

function browseCommand(key: string): CommandId | null {
  switch (key) {
    case "ArrowLeft":
      return "previous";
    case "ArrowRight":
      return "next";
    case "Home":
      return "first";
    case "End":
      return "last";
    default:
      return null;
  }
}

function zoomCommand(key: string): CommandId | null {
  switch (key) {
    case "0":
      return "zoomFit";
    case "1":
      return "zoomActual";
    case "+":
    case "=":
      return "zoomIn";
    case "-":
    case "_":
      return "zoomOut";
    default:
      return null;
  }
}

/** Keys of the window that a focused text field must not swallow: F1 types nothing, so the help opens from the Header filter too. */
export const passesTextField = (event: KeyInput): boolean => event.key === "F1";
