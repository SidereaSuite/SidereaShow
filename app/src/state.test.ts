import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { overlayOpen, runCommand, showNotice, state } from "./state";

afterEach(() => {
  state.helpOpen = false;
  state.aboutOpen = false;
  state.infoLine = false;
  state.panelOpen = true;
});

describe("the help and the About dialog over the window", () => {
  it("know whether one of them is open", () => {
    expect(overlayOpen()).toBe(false);
    state.aboutOpen = true;
    expect(overlayOpen()).toBe(true);
  });

  it("leave the commands of the window alone while the help is open", () => {
    state.helpOpen = true;
    runCommand("toggleInfoLine");
    runCommand("togglePanel");
    expect(state.infoLine).toBe(false);
    expect(state.panelOpen).toBe(true);
  });

  it("only let the help and About commands through while About is open", () => {
    state.aboutOpen = true;
    runCommand("toggleInfoLine");
    expect(state.infoLine).toBe(false);
    runCommand("help");
    expect(state.helpOpen).toBe(true);
  });

  it("run the commands of the window again when both are closed", () => {
    runCommand("toggleInfoLine");
    expect(state.infoLine).toBe(true);
    runCommand("about");
    expect(state.aboutOpen).toBe(true);
  });
});

describe("the notice in the status bar", () => {
  // Fake timers: the notice sets one that would otherwise stay pending after the test.
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
    state.notice = null;
    state.noticeNeutral = false;
  });

  it("is a warning unless it reports progress or success", () => {
    showNotice("The settings could not be saved");
    expect(state.noticeNeutral).toBe(false);
    showNotice("Saved M31-view.png", 5000, true);
    expect(state.noticeNeutral).toBe(true);
    // The next warning takes the colour back.
    showNotice("Something went wrong");
    expect(state.noticeNeutral).toBe(false);
  });

  it("goes away by itself after the time it was given, the newest notice keeping its own time", () => {
    showNotice("Exporting the view…", 1000, true);
    showNotice("Saved M31-view.png", 5000, true);
    // The first notice's time ran out: it must not take the newer one with it.
    vi.advanceTimersByTime(4999);
    expect(state.notice).toBe("Saved M31-view.png");
    vi.advanceTimersByTime(1);
    expect(state.notice).toBeNull();
  });
});
