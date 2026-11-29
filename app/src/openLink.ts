// Opens an address in the system browser. The links of the help pages and the About dialog go through here.

import { openUrl } from "@tauri-apps/plugin-opener";

const inTauri = (): boolean => "__TAURI_INTERNALS__" in window;

export async function openLink(url: string): Promise<void> {
  if (!inTauri()) {
    // A plain browser during UI work: a new tab does the same job.
    window.open(url, "_blank", "noopener");
    return;
  }
  try {
    await openUrl(url);
  } catch (error) {
    // Inside the app a refusal (capability scope) must stay visible rather than turn into a stray window.
    console.error("Could not open the link:", error);
  }
}
