// The full-screen presentation (docs/design.md, "Vollbild-Präsentation"): one key and only the image is left.
//
// What the window shows (`view`) changes at once; what the operating system does (full screen on, full screen off) follows through a
// queue, one call at a time, so two quick presses of F cannot overtake each other. A press that is overtaken by the next one is
// dropped before it touches the window (`generation`). A job ends only when the window has really arrived (`settle`): on macOS
// `setFullscreen` returns while the animation runs, and the next job (or a resize event) would otherwise see the half-way state.
//
// The window can also leave full screen by itself (the green button, Ctrl+Cmd+F, F11): `syncWithWindow` is called on every resize
// and ends the presentation then. Resizes that come while a job of ours is running belong to our own transition and are ignored, and
// the exit counts only after the window has been seen in full screen once.

import { reactive } from "vue";

/** How long the bar and the cursor stay after the last mouse movement. */
export const BAR_MS = 2000;

/** The window needs a while for its full-screen animation: how often and for how long it is asked whether it has arrived. */
export const SETTLE_STEP_MS = 50;
export const SETTLE_MS = 2500;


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
  /** Jobs that are changing the window's full-screen state right now; the resizes they cause are no exit of the system. */
  let transitions = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let held = false;
  let last: { x: number; y: number } | null = null;

  /** Runs `job` after the earlier jobs; a failing job does not stop the later ones. */
  const enqueue = (job: () => Promise<void>): Promise<void> => {
    queue = queue.then(job).catch(() => undefined);
    return queue;
  };

  /** Asks the window until it is (or is not) in full screen, at most SETTLE_MS; answers what it last said. */
  async function settle(target: boolean): Promise<boolean> {
    let now = await deps.window.isFullscreen();
    for (let waited = 0; now !== target && waited < SETTLE_MS; waited += SETTLE_STEP_MS) {
      await new Promise((resolve) => setTimeout(resolve, SETTLE_STEP_MS));
      now = await deps.window.isFullscreen();
    }
    return now;
  }

  /** Runs `job` as a transition of the window: the resizes meanwhile are ignored by `syncWithWindow`. */
  async function transition(job: () => Promise<void>): Promise<void> {
    transitions += 1;
    try {
      await job();
    } finally {
      transitions -= 1;
    }
  }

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
    return enqueue(() =>
      transition(async () => {
        try {
          // Earlier jobs have settled, so this is where the window really is.
          const already = await deps.window.isFullscreen();
          if (mine !== generation) return;
          if (already) {
            seenFullscreen = true;
            return;
          }
          await deps.window.setFullscreen(true);
          enteredFullscreen = true;
          // A window that is left behind by the next press is taken out of full screen by that press's job, after this one has arrived.
          if (await settle(true)) seenFullscreen = true;
        } catch {
          if (mine !== generation) return;
          end();
          deps.fail("Could not switch to full screen.");
        }
      }),
    );
  }

  function leave(): Promise<void> {
    if (!view.on) return Promise.resolve();
    end();
    return enqueue(() =>
      transition(async () => {
        if (!enteredFullscreen) return;
        enteredFullscreen = false;
        try {
          await deps.window.setFullscreen(false);
          await settle(false);
        } catch {
          deps.fail("Could not leave full screen.");
        }
      }),
    );
  }

  /** Called on every resize of the window: ends the presentation when the window has left full screen without us. */
  async function syncWithWindow(): Promise<void> {
    if (!view.on || transitions > 0) return;
    const mine = generation;
    let fullscreen: boolean;
    try {
      fullscreen = await deps.window.isFullscreen();
    } catch {
      return;
    }
    if (mine !== generation || transitions > 0) return;
    if (fullscreen) seenFullscreen = true;
    else if (seenFullscreen) {
      // The system has done it already: nothing to switch off.
      enteredFullscreen = false;
      end();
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
