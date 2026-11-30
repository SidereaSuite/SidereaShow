import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const OFFER = { version: "0.2.0", notes: "", canInstall: true };

// The real updater talks to the Tauri plugins; here it is a state with the two things the window reads from it.
const updater = vi.hoisted(() => ({ checkForUpdates: vi.fn<() => Promise<void>>() }));
vi.mock("./updater", async () => {
  const { reactive } = await import("vue");
  return {
    updates: reactive({ state: { update: null as { version: string; notes: string; canInstall: boolean } | null,
      note: null as { text: string; failure: boolean } | null,
      checking: false,
      offeredManually: false,
    } }),
    checkForUpdates: updater.checkForUpdates,
  };
});

import { overlayOpen, runCommand, showNotice, state, updateDialogVisible } from "./state";
import { updates } from "./updater";

beforeEach(() => {
  vi.useFakeTimers();
  updater.checkForUpdates.mockReset();
  updater.checkForUpdates.mockResolvedValue(undefined);
});

afterEach(() => {
  vi.useRealTimers();
  state.helpOpen = false;
  state.aboutOpen = false;
  state.notice = null;
  updates.state.update = null;
  updates.state.note = null;
  updates.state.checking = false;
  updates.state.offeredManually = false;
});

describe("the dialog of a new version over the window", () => {
  it("counts as an open overlay, so the keys and the menu bar stay out of the window behind it", () => {
    expect(overlayOpen()).toBe(false);
    updates.state.update = OFFER;
    expect(overlayOpen()).toBe(true);
  });

  it("leaves the commands of the window alone", () => {
    updates.state.update = OFFER;
    state.infoLine = false;
    runCommand("toggleInfoLine");
    expect(state.infoLine).toBe(false);
  });
});

describe("when the dialog of a new version shows", () => {
  it("shows at once for a version that nobody covers", () => {
    updates.state.update = OFFER;
    expect(updateDialogVisible()).toBe(true);
  });

  it("is not there without a new version", () => {
    expect(updateDialogVisible()).toBe(false);
  });

  it("waits for About and for the Help when the check at the start found the version", () => {
    updates.state.update = OFFER;
    state.aboutOpen = true;
    expect(updateDialogVisible()).toBe(false);
    state.aboutOpen = false;
    state.helpOpen = true;
    expect(updateDialogVisible()).toBe(false);
  });

  it("shows above the Help for a version that Check for Updates… found, as About opened from the Help leaves Help under it", () => {
    updates.state.update = OFFER;
    updates.state.offeredManually = true;
    state.helpOpen = true;
    expect(updateDialogVisible()).toBe(true);
  });

  it("still waits for an About that is open", () => {
    updates.state.update = OFFER;
    updates.state.offeredManually = true;
    state.aboutOpen = true;
    expect(updateDialogVisible()).toBe(false);
  });
});

describe("Check for Updates… of the menu bar", () => {
  it("looks for an update and tells in the status bar that the app is up to date", async () => {
    updater.checkForUpdates.mockImplementation(async () => {
      updates.state.note = { text: "Siderea Show is up to date.", failure: false };
    });
    runCommand("checkForUpdates");
    await vi.waitFor(() => expect(state.notice).toBe("Siderea Show is up to date."));
    expect(state.noticeNeutral).toBe(true);
  });

  it("tells in the status bar, as a problem, that no update information could be fetched", async () => {
    updater.checkForUpdates.mockImplementation(async () => {
      updates.state.note = { text: "No update information could be fetched.", failure: true };
    });
    runCommand("checkForUpdates");
    await vi.waitFor(() => expect(state.notice).toBe("No update information could be fetched."));
    expect(state.noticeNeutral).toBe(false);
  });

  it("says nothing in the status bar when it opened the dialog of a new version", async () => {
    updater.checkForUpdates.mockImplementation(async () => {
      updates.state.update = OFFER;
    });
    runCommand("checkForUpdates");
    await vi.waitFor(() => expect(updater.checkForUpdates).toHaveBeenCalledOnce());
    await Promise.resolve();
    expect(state.notice).toBeNull();
  });

  it("says in the status bar that it is looking while it waits for the answer", async () => {
    let answer: () => void = () => undefined;
    updater.checkForUpdates.mockImplementation(() => new Promise<void>((resolve) => (answer = resolve)));
    runCommand("checkForUpdates");
    expect(state.notice).toBe("Checking for updates…");
    expect(state.noticeNeutral).toBe(true);
    answer();
    await vi.waitFor(() => expect(state.notice).toBeNull());
  });

  it("works while the help or About is open, where the answer shows in the dialog or waits for it", () => {
    state.helpOpen = true;
    runCommand("checkForUpdates");
    state.helpOpen = false;
    state.aboutOpen = true;
    runCommand("checkForUpdates");
    expect(updater.checkForUpdates).toHaveBeenCalledTimes(2);
  });

  it("does nothing while the dialog of a new version is open", () => {
    updates.state.update = OFFER;
    runCommand("checkForUpdates");
    expect(updater.checkForUpdates).not.toHaveBeenCalled();
  });

  it("keeps another notice that appears while it waits", async () => {
    let answer: () => void = () => undefined;
    updater.checkForUpdates.mockImplementation(() => new Promise<void>((resolve) => (answer = resolve)));
    runCommand("checkForUpdates");
    showNotice("The settings could not be saved.");
    answer();
    await Promise.resolve();
    await Promise.resolve();
    expect(state.notice).toBe("The settings could not be saved.");
  });

  it("does not start a second check or flash a notice for a check that already runs", () => {
    updates.state.checking = true;
    runCommand("checkForUpdates");
    expect(updater.checkForUpdates).not.toHaveBeenCalled();
    expect(state.notice).toBeNull();
  });
});
