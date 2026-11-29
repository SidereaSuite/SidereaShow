// Development builds only: how long a browsing key takes from the key press to the drawn tile (docs/rendering.md). The numbers go to the
// console and, so they can be read from outside, to the title of the window ("nav 31 ms · tile 24 ms").

import { getCurrentWindow } from "@tauri-apps/api/window";
import { hooks } from "./api";

const KEYS = new Set(["ArrowLeft", "ArrowRight", "Home", "End"]);

export function installDevTiming(): void {
  let pressed: number | null = null;
  window.addEventListener(
    "keydown",
    (event) => {
      // The time stamp of the event is when the system made it, before the page got to see it.
      if (KEYS.has(event.key) && !event.repeat) pressed = event.timeStamp;
    },
    true,
  );
  hooks.tileArrived = () => {
    const start = pressed;
    if (start === null) return;
    pressed = null;
    // After the code that draws the tile (a timer), and after the next frame has been painted.
    setTimeout(() => {
      const drawn = performance.now() - start;
      requestAnimationFrame(() => {
        const painted = performance.now() - start;
        const text = `nav ${drawn.toFixed(0)} ms drawn · ${painted.toFixed(0)} ms painted`;
        console.info(`[timing] ${text}`);
        void getCurrentWindow().setTitle(text).catch(() => undefined);
      });
    }, 0);
  };
}
