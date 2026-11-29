// The full-screen presentation (docs/design.md, "Vollbild-Präsentation"): one key and only the image is left.
//
// What the window shows (`view`) changes at once; what the operating system does (full screen on, full screen off) follows through a
// queue, one call at a time, so two quick presses of F cannot overtake each other. A press that is overtaken by the next one is
// dropped before it touches the window (`generation`).
//
// The window can also leave full screen by itself (the green button, Ctrl+Cmd+F, F11): `syncWithWindow` is called on every resize
// and ends the presentation then. A resize that comes while the window is still going in is not taken for an exit: the exit counts
// only after the window has been seen in full screen once.

import { reactive } from "vue";

/** How long the bar and the cursor stay after the last mouse movement. */
export const BAR_MS = 2000;

/** The window takes the focus away from the web view again when the animation of leaving full screen ends: ask once more after it. */
export const FOCUS_RETRY_MS = 800;

/** What the presentation needs of the window (the Tauri window, or a fake in the tests). */
export interface FullscreenWindow {
  isFullscreen(): Promise<boolean>;
  setFullscreen(on: boolean): Promise<void>;
}

export interface PresentationDeps {
  window: FullscreenWindow;
  /** Whether there is an image to present. */
  canPresent(): boolean;
  /** A problem the user should read once the toolbar is back (the window could not go into full screen). */
  fail(message: string): void;
  /** Gives the keyboard focus back to the web view; the window loses it when it leaves full screen (macOS), and the keys go dead. */
  restoreFocus(): Promise<void>;
}

export function createPresentation(deps: PresentationDeps) {
  /** `on`: the chrome is hidden. `bar`: the bar with the position and Exit is shown (the cursor is hidden while it is not). */
  const view = reactive({ on: false, bar: false });

  let generation = 0;
  let queue: Promise<void> = Promise.resolve();
  /** The presentation itself switched the window into full screen, so it switches it out again. */
  let enteredFullscreen = false;
  /** The window has been seen in full screen since the presentation began. */
  let seenFullscreen = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let held = false;
  let last: { x: number; y: number } | null = null;

  /** Runs `job` after the earlier jobs; a failing job does not stop the later ones. */
  const enqueue = (job: () => Promise<void>): Promise<void> => {
    queue = queue.then(job).catch(() => undefined);
    return queue;
  };

  /** Best effort: a web view that cannot be focused is no reason to report anything. */
  const refocus = async (): Promise<void> => {
    const ask = (): Promise<void> => deps.restoreFocus().catch(() => undefined);
    setTimeout(() => void ask(), FOCUS_RETRY_MS);
    await ask();
  };

  function restartTimer(): void {
    clearTimeout(timer);
    if (!held) timer = setTimeout(() => (view.bar = false), BAR_MS);
  }

  function showBar(): void {
    view.bar = true;
    restartTimer();
  }

  /** The window part of leaving: chrome back, timers gone. */
  function end(): void {
    generation += 1;
    view.on = false;
    view.bar = false;
    held = false;
    last = null;
    clearTimeout(timer);
  }

  function enter(): Promise<void> {
    if (view.on || !deps.canPresent()) return Promise.resolve();
    const mine = (generation += 1);
    view.on = true;
    last = null;
    seenFullscreen = false;
    // The bar shows for a moment, so the way out is visible.
    showBar();
    return enqueue(async () => {
      try {
        const already = await deps.window.isFullscreen();
        if (mine !== generation) return;
        if (already) {
          seenFullscreen = true;
          return;
        }
        await deps.window.setFullscreen(true);
        enteredFullscreen = true;
        if (mine !== generation) return;
        seenFullscreen = await deps.window.isFullscreen();
      } catch {
        if (mine !== generation) return;
        end();
        deps.fail("Could not switch to full screen.");
      }
    });
  }

  function leave(): Promise<void> {
    if (!view.on) return Promise.resolve();
    end();
    return enqueue(async () => {
      if (!enteredFullscreen) return;
      enteredFullscreen = false;
      try {
        await deps.window.setFullscreen(false);
      } catch {
        deps.fail("Could not leave full screen.");
      }
      await refocus();
    });
  }

  /** Called on every resize of the window: ends the presentation when the window has left full screen without us. */
  async function syncWithWindow(): Promise<void> {
    if (!view.on) return;
    const mine = generation;
    let fullscreen: boolean;
    try {
      fullscreen = await deps.window.isFullscreen();
    } catch {
      return;
    }
    if (mine !== generation) return;
    if (fullscreen) seenFullscreen = true;
    else if (seenFullscreen) {
      // The system has done it already: nothing to switch off.
      enteredFullscreen = false;
      end();
      await refocus();
    }
  }

  return {
    view,
    enter,
    leave,
    toggle: (): Promise<void> => (view.on ? leave() : enter()),
    /** The pointer moved to this position (client pixels). A repeat of the same position is no movement. */
    pointerMoved(x: number, y: number): void {
      if (!view.on || (last && last.x === x && last.y === y)) return;
      last = { x, y };
      showBar();
    },
    /** The pointer is on the bar (true) or left it (false): the bar stays while it rests on it. */
    hold(on: boolean): void {
      if (!view.on) return;
      held = on;
      if (on) {
        clearTimeout(timer);
        view.bar = true;
      } else restartTimer();
    },
    syncWithWindow,
  };
}
