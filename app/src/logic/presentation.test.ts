import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BAR_MS, FOCUS_RETRY_MS, createPresentation, type FullscreenWindow } from "./presentation";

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
  const restoreFocus = vi.fn(async () => undefined);
  const presentation = createPresentation({ window: win, canPresent: () => options.canPresent ?? true, fail, restoreFocus });
  return { win, fail, restoreFocus, presentation };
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

describe("the keyboard focus", () => {
  it("goes back to the web view after the window has left full screen, which takes the focus away on macOS", async () => {
    const { win, restoreFocus, presentation } = setup();
    await presentation.enter();
    expect(restoreFocus).not.toHaveBeenCalled();
    await presentation.leave();
    expect(win.calls).toEqual(["set:true", "set:false"]);
    expect(restoreFocus).toHaveBeenCalledTimes(1);
  });

  it("asks again once the leaving animation is over, because macOS takes the focus again when it ends", async () => {
    const { restoreFocus, presentation } = setup();
    await presentation.enter();
    await presentation.leave();
    expect(restoreFocus).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(FOCUS_RETRY_MS - 1);
    expect(restoreFocus).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1);
    expect(restoreFocus).toHaveBeenCalledTimes(2);
  });

  it("goes back after the system has left full screen as well", async () => {
    const { win, restoreFocus, presentation } = setup();
    await presentation.enter();
    win.fullscreen = false;
    await presentation.syncWithWindow();
    expect(restoreFocus).toHaveBeenCalledTimes(1);
  });

  it("is left alone when the window stayed in full screen", async () => {
    const { restoreFocus, presentation } = setup({ initial: true });
    await presentation.enter();
    await presentation.leave();
    expect(restoreFocus).not.toHaveBeenCalled();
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
    // Only the second try to give the focus back is left; the bar has no timer.
    expect(vi.getTimerCount()).toBe(1);
    vi.advanceTimersByTime(FOCUS_RETRY_MS);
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
