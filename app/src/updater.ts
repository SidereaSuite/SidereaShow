// The auto-updater (SIDSHOW-19): the real calls behind updateController.ts. The Tauri updater plugin reads the release feed named in
// `plugins.updater` of src-tauri/tauri.conf.json (GitHub Releases), checks the signature of the download against the public key
// there and installs it; the process plugin restarts the app. The flow and the rules are in updateController.ts and logic/updates.ts.

import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import { createUpdater, type AvailableUpdate, type KeyValueStore } from "./updateController";

/** Waits this long after the start before the automatic check, so it does not compete with the window coming up. */
const START_DELAY_MS = 5000;

/** How long the plugin waits for the release feed; a connection that stalls (captive portal, half-open proxy) would otherwise never answer. */
const CHECK_TIMEOUT_MS = 30_000;

/** localStorage of the webview; where it is blocked every read says "nothing stored" and a write is dropped. */
const storage: KeyValueStore = {
  get: (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  },
  set: (key, value) => {
    try {
      localStorage.setItem(key, value);
    } catch {
      // Storage can be blocked; the choice is then forgotten at the next start.
    }
  },
};

/** The plugin's answer as the controller sees it: version, notes and the two steps. */
export async function checkRelease(): Promise<AvailableUpdate | null> {
  let update;
  try {
    update = await check({ timeout: CHECK_TIMEOUT_MS });
  } catch (error) {
    // The window only says that nothing could be fetched; the reason (a 404 while the repository is private, no connection) is for the console.
    console.warn("The check for updates failed:", error);
    throw error;
  }
  if (!update) return null;
  return {
    version: update.version,
    notes: update.body ?? "",
    download: async (onProgress) => {
      let total: number | null = null;
      let received = 0;
      await update.download((event) => {
        if (event.event === "Started") total = event.data.contentLength ?? null;
        if (event.event === "Progress") received += event.data.chunkLength;
        onProgress(total ? Math.min(1, received / total) : null);
      });
    },
    install: () => update.install(),
    close: () => update.close(),
  };
}

/** The state of the dialog and the About settings, and the actions of its buttons. */
export const updates = createUpdater({
  check: checkRelease,
  relaunch,
  installSupported: () => invoke<boolean>("update_install_supported"),
  now: () => Date.now(),
  storage,
});

const inTauri = (): boolean => "__TAURI_INTERNALS__" in window;

/** The check at the start of the app, once a day and only when switched on in About. Called once from main.ts. */
export function startUpdateCheck(): void {
  // A plain browser during UI work has no updater, and a development build (`pnpm tauri dev`) is no installed release: it would
  // offer to replace a binary that is not inside an app bundle.
  if (!inTauri() || import.meta.env.DEV) return;
  window.setTimeout(() => void updates.startCheck(), START_DELAY_MS);
}

/** Check for Updates…: asks at once; the answer is in `updates.state` (the dialog, or a note). */
export const checkForUpdates = (): Promise<void> => updates.checkNow();
