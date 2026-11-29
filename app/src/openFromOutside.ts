// Files that come from outside the window: dropped onto it and opened from outside (Finder, Explorer, a second start; SIDSHOW-16).

import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as api from "./api";
import { watchOpenedFiles as watch } from "./logic/openedFiles";
import { openFile, overlayOpen, state } from "./state";

/** Files dropped onto the window open like the Open dialog; the first one is shown. Outside the Tauri window there is nothing to listen to. */
export function openDroppedFiles(): void {
  try {
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        // The help and the About dialog cover the window: a drop onto them opens nothing and draws no frame.
        if (overlayOpen()) {
          state.dropping = false;
          return;
        }
        if (payload.type === "enter" || payload.type === "over") state.dropping = true;
        else if (payload.type === "leave") state.dropping = false;
        else if (payload.type === "drop") {
          state.dropping = false;
          const first = payload.paths[0];
          if (first) void openFile(first);
        }
      })
      .catch(() => undefined);
  } catch {
    // Not running inside Tauri.
  }
}

/**
 * Opens a file that the system asked for. Unlike a drop, which the help and About ignore, this brings the window to the front for
 * exactly this file, so the help or About over it closes and the image shows.
 */
export function openFromOutside(path: string): Promise<void> {
  state.helpOpen = false;
  state.aboutOpen = false;
  return openFile(path);
}

/**
 * Files the system asks the app to open (double click or Open With in Finder, Explorer, a file manager; a second start): the ones
 * that came before the window listened and every one that comes later. The newest open wins (`openFile` supersedes older loads).
 */
export function watchOpenedFiles(): Promise<void> {
  return watch({ listen: (handler) => listen("files-opened", handler), take: api.takeOpenedFiles, open: openFromOutside });
}
