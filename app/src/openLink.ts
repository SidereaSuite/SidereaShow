// Opens an address in the system browser. The links of the help pages and the About dialog go through here.

import { openUrl } from "@tauri-apps/plugin-opener";

export async function openLink(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    // Not running inside Tauri (a plain browser during UI work): a new tab does the same job.
    window.open(url, "_blank", "noopener");
  }
}
