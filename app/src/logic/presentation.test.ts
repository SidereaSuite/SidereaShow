import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BAR_MS, createPresentation, type FullscreenWindow } from "./presentation";

/** A window whose full-screen state the test controls; calls are recorded. */
function fakeWindow(initial = false) {
  const win = {
    fullscreen: initial,
    calls: [] as string[],
    isFullscreen: vi.fn(async () => win.fullscreen),
    setFullscreen: vi.fn(async (on: boolean) => {
      win.calls.push(`set:${on}`);
      win.fullscreen = on;
    }),
  };
  return win satisfies FullscreenWindow & Record<string, unknown>;
}

function setup(options: { initial?: boolean; canPresent?: boolean } = {}) {
  const win = fakeWindow(options.initial ?? false);
  const fail = vi.fn();
  const presentation = createPresentation({ window: win, canPresent: () => options.canPresent ?? true, fail });
  return { win, fail, presentation };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("entering and leaving", () => {
  it("enters OS full screen and hides the chrome at once", async () => {
    const { win, presentation } = setup();
    const done = presentation.enter();
    expect(presentation.view.on).toBe(true);
    await done;
    expect(win.calls).toEqual(["set:true"]);
  });

  it("leaves OS full screen again when it was the one that entered", async () => {
    const { win, presentation } = setup();
    await presentation.enter();
    await presentation.leave();
    expect(presentation.view.on).toBe(false);
    expect(win.calls).toEqual(["set:true", "set:false"]);
  });

  it("keeps the window full screen when it already was before the presentation", async () => {
    const { win, presentation } = setup({ initial: true });
    await presentation.enter();
    expect(presentation.view.on).toBe(true);
    await presentation.leave();
    expect(presentation.view.on).toBe(false);
    expect(win.calls).toEqual([]);
    expect(win.fullscreen).toBe(true);
  });

  it("does nothing without an image to present", async () => {
    const { win, presentation } = setup({ canPresent: false });
    await presentation.enter();
    expect(presentation.view.on).toBe(false);
    expect(win.isFullscreen).not.toHaveBeenCalled();
  });

  it("toggles", async () => {
    const { presentation } = setup();
    await presentation.toggle();
    expect(presentation.view.on).toBe(true);
    await presentation.toggle();
    expect(presentation.view.on).toBe(false);
  });

  it("goes back to the normal window and reports it when full screen is refused", async () => {
    const { win, fail, presentation } = setup();
    win.setFullscreen.mockRejectedValueOnce(new Error("not allowed"));
    await presentation.enter();
    expect(presentation.view.on).toBe(false);
    expect(fail).toHaveBeenCalledWith("Could not switch to full screen.");
  });

  it("does not leave a stale full-screen request behind when F is pressed twice quickly", async () => {
    const { win, presentation } = setup({ initial: true });
    const first = presentation.enter();
    expect(presentation.view.on).toBe(true);
    const second = presentation.leave();
    await Promise.all([first, second]);
    expect(presentation.view.on).toBe(false);
    expect(win.fullscreen).toBe(true);
    expect(win.calls).toEqual([]);
  });

  it("enter, leave, enter in a row ends up presenting in full screen", async () => {
    const { win, presentation } = setup();
    const jobs = [presentation.enter(), presentation.leave(), presentation.enter()];
    await Promise.all(jobs);
    expect(presentation.view.on).toBe(true);
    expect(win.fullscreen).toBe(true);
  });
});

/**
 * A window like the Mac's: `setFullscreen` returns at once, the state changes only when the animation ends, and every change is
 * announced as a resize (the test calls `syncWithWindow` for it, as App.vue does on `onResized`).
 */
function animatedWindow(animationMs: number, onResize: () => Promise<void>) {
  const win = {
    fullscreen: false,
    calls: [] as boolean[],
    isFullscreen: async () => win.fullscreen,
    setFullscreen: async (on: boolean) => {
      win.calls.push(on);
      setTimeout(() => {
        win.fullscreen = on;
        void onResize();
      }, animationMs);
    },
  };
  return win;
}

describe("a window that finishes its full-screen animation later", () => {
  function animated(animationMs = 600) {
    let sync: () => Promise<void> = async () => undefined;
    const win = animatedWindow(animationMs, () => sync());
    const presentation = createPresentation({ window: win, canPresent: () => true, fail: vi.fn() });
    sync = presentation.syncWithWindow;
    return { win, presentation };
  }

  it("keeps a presentation that is started while the leaving animation still runs", async () => {
    const { win, presentation } = animated();
    const entered = presentation.enter();
    await vi.advanceTimersByTimeAsync(700);
    await entered;
    expect(win.fullscreen).toBe(true);
    // Esc and F again before the window is out of full screen: the late resize of the exit must not end the new presentation.
    void presentation.leave();
    const again = presentation.enter();
    await vi.advanceTimersByTimeAsync(5000);
    await again;
    expect(presentation.view.on).toBe(true);
    expect(win.fullscreen).toBe(true);
  });

  it("F, Esc, F in a row ends up presenting in full screen and stays there", async () => {
    const { win, presentation } = animated();
    const jobs = [presentation.enter(), presentation.leave(), presentation.enter()];
    await vi.advanceTimersByTimeAsync(8000);
    await Promise.all(jobs);
    expect(presentation.view.on).toBe(true);
    expect(win.fullscreen).toBe(true);
  });

  it("Esc right after the window went into full screen takes it out again once the animation is over", async () => {
    const { win, presentation } = animated();
    const entered = presentation.enter();
    const left = presentation.leave();
    await vi.advanceTimersByTimeAsync(8000);
    await Promise.all([entered, left]);
    expect(presentation.view.on).toBe(false);
    expect(win.fullscreen).toBe(false);
  });

  it("does not send the window back while it is still going in", async () => {
    const { win, presentation } = animated();
    void presentation.enter();
    await vi.advanceTimersByTimeAsync(100);
    const left = presentation.leave();
    await vi.advanceTimersByTimeAsync(300);
    // 400 ms into the 600 ms going-in animation: nothing may have been asked of the window yet.
    expect(win.calls).toEqual([true]);
    await vi.advanceTimersByTimeAsync(8000);
    await left;
    expect(win.calls).toEqual([true, false]);
    expect(win.fullscreen).toBe(false);
  });

  it("still ends the presentation when the system leaves full screen later on", async () => {
    const { win, presentation } = animated();
    const entered = presentation.enter();
    await vi.advanceTimersByTimeAsync(700);
    await entered;
    win.fullscreen = false;
    await presentation.syncWithWindow();
    expect(presentation.view.on).toBe(false);
  });

  it("gives up waiting for a window that never gets there, and keeps presenting", async () => {
    const { win, presentation } = animated(1_000_000);
    const entered = presentation.enter();
    await vi.advanceTimersByTimeAsync(10_000);
    await entered;
    expect(win.fullscreen).toBe(false);
    expect(presentation.view.on).toBe(true);
    // The window comes later: that is no exit either.
    await presentation.syncWithWindow();
    expect(presentation.view.on).toBe(true);
  });
});

describe("the OS leaves full screen", () => {
  it("ends the presentation and does not ask the window to leave again", async () => {
    const { win, presentation } = setup();
    await presentation.enter();
    win.fullscreen = false; // green button, Ctrl+Cmd+F, F11
    await presentation.syncWithWindow();
    expect(presentation.view.on).toBe(false);
    expect(win.calls).toEqual(["set:true"]);
  });

  it("ends a presentation that started in full screen as well, and leaves the window as the user left it", async () => {
    const { win, presentation } = setup({ initial: true });
    await presentation.enter();
    expect(presentation.view.on).toBe(true);
    win.fullscreen = false;
    await presentation.syncWithWindow();
    expect(presentation.view.on).toBe(false);
    expect(win.calls).toEqual([]);
  });

  it("does not take the resize of the going-in animation for an exit", async () => {
    const { win, presentation } = setup();
    win.setFullscreen.mockImplementationOnce(async () => {
      // The window reports full screen only after the animation: a resize arrives in between.
      win.fullscreen = false;
      await presentation.syncWithWindow();
      win.fullscreen = true;
    });
    await presentation.enter();
    expect(presentation.view.on).toBe(true);
  });

  it("ignores resizes when nothing is presented", async () => {
    const { win, presentation } = setup();
    await presentation.syncWithWindow();
    expect(win.isFullscreen).not.toHaveBeenCalled();
  });
});

describe("the bar and the cursor", () => {
  it("shows the bar when the presentation starts and hides it after two seconds", async () => {
    const { presentation } = setup();
    await presentation.enter();
    expect(presentation.view.bar).toBe(true);
    vi.advanceTimersByTime(BAR_MS - 1);
    expect(presentation.view.bar).toBe(true);
    vi.advanceTimersByTime(1);
    expect(presentation.view.bar).toBe(false);
  });

  it("shows the bar again on mouse movement and restarts the two seconds", async () => {
    const { presentation } = setup();
    await presentation.enter();
    vi.advanceTimersByTime(BAR_MS);
    expect(presentation.view.bar).toBe(false);
    presentation.pointerMoved(10, 10);
    expect(presentation.view.bar).toBe(true);
    vi.advanceTimersByTime(BAR_MS - 500);
    presentation.pointerMoved(12, 10);
    vi.advanceTimersByTime(BAR_MS - 500);
    expect(presentation.view.bar).toBe(true);
    vi.advanceTimersByTime(500);
    expect(presentation.view.bar).toBe(false);
  });

  it("ignores a move event that reports the position it already had", async () => {
    const { presentation } = setup();
    await presentation.enter();
    presentation.pointerMoved(10, 10);
    expect(presentation.view.bar).toBe(true);
    vi.advanceTimersByTime(BAR_MS);
    expect(presentation.view.bar).toBe(false);
    presentation.pointerMoved(10, 10);
    expect(presentation.view.bar).toBe(false);
  });

  it("keeps the bar while the pointer rests on it and hides it two seconds after the pointer left", async () => {
    const { presentation } = setup();
    await presentation.enter();
    presentation.hold(true);
    vi.advanceTimersByTime(BAR_MS * 3);
    expect(presentation.view.bar).toBe(true);
    presentation.hold(false);
    vi.advanceTimersByTime(BAR_MS);
    expect(presentation.view.bar).toBe(false);
  });

  it("shows no bar and runs no timer outside the presentation", async () => {
    const { presentation } = setup();
    presentation.pointerMoved(5, 5);
    expect(presentation.view.bar).toBe(false);
    await presentation.enter();
    await presentation.leave();
    expect(presentation.view.bar).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("drops a held bar when the presentation ends, so the next one hides it again", async () => {
    const { presentation } = setup();
    await presentation.enter();
    presentation.hold(true);
    await presentation.leave();
    await presentation.enter();
    expect(presentation.view.bar).toBe(true);
    vi.advanceTimersByTime(BAR_MS);
    expect(presentation.view.bar).toBe(false);
  });
});
