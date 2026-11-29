import { afterEach, describe, expect, it } from "vitest";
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
  it("is a warning unless it reports progress or success", () => {
    showNotice("The settings could not be saved");
    expect(state.noticeNeutral).toBe(false);
    showNotice("Saved M31-view.png", 5000, true);
    expect(state.noticeNeutral).toBe(true);
    // The next warning takes the colour back.
    showNotice("Something went wrong");
    expect(state.noticeNeutral).toBe(false);
    state.notice = null;
  });
});
