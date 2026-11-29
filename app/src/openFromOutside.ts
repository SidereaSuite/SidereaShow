// Files that come from outside the window: dropped onto it (and, from SIDSHOW-16 on, opened by Finder, "Open With").

import { getCurrentWebview } from "@tauri-apps/api/webview";
import * as api from "./api";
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

/** Files the system asked the app to open before the window listened (SIDSHOW-16 fills the queue; it is empty until then). */
export async function openQueuedFiles(): Promise<void> {
  try {
    const first = (await api.takeOpenedFiles())[0];
    if (first) await openFile(first);
  } catch {
    // Not running inside Tauri.
  }
}
