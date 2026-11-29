import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The window of the app: full screen is switched through this fake, which also lets the test play the system.
const win = vi.hoisted(() => ({
  fullscreen: false,
  setTitle: async () => undefined,
  isFullscreen: async () => win.fullscreen,
  setFullscreen: async (on: boolean) => {
    win.fullscreen = on;
  },
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ setFocus: async () => undefined }) }));
vi.mock("./api", () => ({
  SUPERSEDED: "superseded",
  EPOCH: 1,
  errorText: (error: unknown) => String(error),
  getHeader: vi.fn(async () => null),
  setSettings: vi.fn(async () => undefined),
  pixelAt: vi.fn(async () => null),
}));

import { presentation, runCommand, setBox, state } from "./state";
import type { DocumentDto } from "./types";

const flush = async (): Promise<void> => {
  for (let i = 0; i < 8; i += 1) await Promise.resolve();
};

beforeEach(() => {
  win.fullscreen = false;
  state.doc = { path: "/n/f.fits", fileName: "f.fits", image: { width: 10, height: 10 } } as DocumentDto;
  state.panelOpen = true;
});
afterEach(async () => {
  await presentation.leave();
  state.doc = null;
  state.helpOpen = false;
  state.aboutOpen = false;
  state.infoLine = false;
  state.panelOpen = true;
});

describe("the presentation as a command of the window", () => {
  it("F (present) goes into full screen and back", async () => {
    runCommand("present");
    await flush();
    expect(presentation.view.on).toBe(true);
    expect(win.fullscreen).toBe(true);
    runCommand("present");
    await flush();
    expect(presentation.view.on).toBe(false);
    expect(win.fullscreen).toBe(false);
  });

  it("Esc leaves the presentation and does nothing outside of it", async () => {
    runCommand("leavePresent");
    await flush();
    expect(presentation.view.on).toBe(false);
    runCommand("present");
    await flush();
    runCommand("leavePresent");
    await flush();
    expect(presentation.view.on).toBe(false);
    expect(win.fullscreen).toBe(false);
  });

  it("does not present without an image", async () => {
    state.doc = null;
    runCommand("present");
    await flush();
    expect(presentation.view.on).toBe(false);
    expect(win.fullscreen).toBe(false);
  });

  it("closes the help first and the presentation with the next Esc", async () => {
    runCommand("present");
    await flush();
    runCommand("help");
    expect(state.helpOpen).toBe(true);
    // The help takes the Esc itself (HelpView.vue); the commands of the window do not reach through it.
    runCommand("leavePresent");
    await flush();
    expect(presentation.view.on).toBe(true);
    state.helpOpen = false;
    runCommand("leavePresent");
    await flush();
    expect(presentation.view.on).toBe(false);
  });

  it("does not start or end the presentation from under the About dialog", async () => {
    state.aboutOpen = true;
    runCommand("present");
    await flush();
    expect(presentation.view.on).toBe(false);
    state.aboutOpen = false;
    runCommand("present");
    await flush();
    state.aboutOpen = true;
    runCommand("present");
    runCommand("leavePresent");
    await flush();
    expect(presentation.view.on).toBe(true);
  });

  it("follows the system out of full screen", async () => {
    runCommand("present");
    await flush();
    win.fullscreen = false;
    await presentation.syncWithWindow();
    expect(presentation.view.on).toBe(false);
  });

  it("keeps the panel setting alone: P does nothing while the panel is hidden for the presentation", async () => {
    runCommand("present");
    await flush();
    runCommand("togglePanel");
    expect(state.panelOpen).toBe(true);
    runCommand("leavePresent");
    await flush();
    runCommand("togglePanel");
    expect(state.panelOpen).toBe(false);
  });

  it("lets the info line be switched while presenting", async () => {
    runCommand("present");
    await flush();
    runCommand("toggleInfoLine");
    expect(state.infoLine).toBe(true);
  });
});

describe("the area changes size around a zoomed view", () => {
  it("keeps a part of the image in reach when the area gets smaller (the presentation ends)", () => {
    state.dpr = 1;
    state.fitted = false;
    state.box = { w: 1920, h: 1080 };
    state.view = { scale: 1, x: 1800, y: 100 };
    setBox({ w: 900, h: 600 });
    expect(state.view.x).toBeLessThan(900);
    state.fitted = true;
  });
});
