import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const win = vi.hoisted(() => ({
  fullscreen: false,
  setTitle: async () => undefined,
  isFullscreen: async () => win.fullscreen,
  setFullscreen: async (on: boolean) => {
    win.fullscreen = on;
  },
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));

/** What `compare_open` answers for a path: a 200 x 40 image named after the file. */
const second = (path: string, imageId = 1) => ({
  path,
  fileName: path.split("/").pop() ?? path,
  image: { width: 200, height: 40, channels: 1, bitsPerSample: 16, floatingPoint: false, cfa: null, nonlinear: false },
  imageId,
});
const api = vi.hoisted(() => ({
  SUPERSEDED: "superseded",
  EPOCH: 1,
  errorText: (error: unknown) => (error instanceof Error ? error.message : String(error)),
  getHeader: vi.fn(async () => null),
  setSettings: vi.fn(async () => undefined),
  pixelAt: vi.fn(async (): Promise<unknown> => null),
  pixelAtB: vi.fn(async (): Promise<unknown> => null),
  compareOpen: vi.fn(),
  compareClose: vi.fn(async () => undefined),
  setDebayer: vi.fn(),
}));
vi.mock("./api", () => api);

import { escapeTarget, paneSize, viewCentre } from "./logic/compare";
import { BAR_MS } from "./logic/presentation";
import { fitView } from "./logic/viewport";
import { closeTileMenu, hoverAt, holdBlink, openTileMenu, leaveCompare, markSecondDrawn, presentation, runCommand, setBlinkInterval, setCompareImage, setDebayer, setFullSize, state } from "./state";
import type { DocumentDto, ViewStateDto } from "./types";

const flush = async (): Promise<void> => {
  for (let i = 0; i < 12; i += 1) await Promise.resolve();
};

const files = ["/n/a.fits", "/n/b.fits", "/n/c.fits"].map((path) => ({ path, fileName: path.split("/").pop() ?? path }));

beforeEach(() => {
  api.compareOpen.mockReset();
  api.compareOpen.mockImplementation(async (index: number) => second(files[index]?.path ?? "/n/missing.fits"));
  api.compareClose.mockClear();
  api.pixelAtB.mockClear();
  api.pixelAt.mockClear();
  win.fullscreen = false;
  state.doc = { path: "/n/a.fits", fileName: "a.fits", image: { width: 100, height: 80 } } as DocumentDto;
  state.folder = { index: 0, folderGen: 1, files };
  state.fitted = true;
  state.dpr = 1;
  setFullSize({ w: 1001, h: 600 });
});
afterEach(async () => {
  leaveCompare();
  await flush();
  state.compare.interval = 1;
  await presentation.leave();
  vi.useRealTimers();
  state.doc = null;
  state.folder = null;
  state.helpOpen = false;
  state.aboutOpen = false;
  state.notice = null;
});

describe("the colour of the second image", () => {
  const view = (enabled: boolean, compareChannels: number | null): ViewStateDto => ({
    imageId: 1,
    auto: true,
    linked: true,
    channel: "rgb",
    channels: enabled ? 3 : 1,
    debayer: { available: true, enabled, pattern: "RGGB", fromHeader: true, failed: false },
    compareChannels,
    black: [0, 0, 0],
    white: [1, 1, 1],
  });

  it("follows Debayer in the status bar: the answer of the change says how many planes the second image has now", async () => {
    runCommand("toggleCompare");
    await flush();
    state.doc = { ...(state.doc as DocumentDto), view: view(true, 3) };
    if (state.compare.b) state.compare.b.image.channels = 3;
    api.setDebayer.mockResolvedValue(view(false, 1));
    await setDebayer(false);
    expect(state.compare.b?.image.channels).toBe(1);
    api.setDebayer.mockResolvedValue(view(true, 3));
    await setDebayer(true);
    expect(state.compare.b?.image.channels).toBe(3);
  });

  it("reads the pixel under a resting pointer again after Debayer changed what the pixel is", async () => {
    state.doc = { ...(state.doc as DocumentDto), view: view(false, null) };
    state.fitted = false;
    state.view = { scale: 1, x: 0, y: 0 };
    api.pixelAt.mockResolvedValueOnce({ x: 10, y: 5, raw: [500], norm: [0.5] });
    hoverAt({ x: 10.2, y: 5.7 }, "a");
    await flush();
    expect(state.hover?.value?.raw).toEqual([500]);
    // The mosaic value was one channel; debayered the same pixel has three.
    api.pixelAt.mockResolvedValueOnce({ x: 10, y: 5, raw: [500, 480, 450], norm: [0.5, 0.48, 0.45] });
    api.setDebayer.mockResolvedValue(view(true, null));
    await setDebayer(true);
    await flush();
    expect(api.pixelAt).toHaveBeenCalledTimes(2);
    expect(state.hover?.value?.raw).toEqual([500, 480, 450]);
  });

  it("keeps what the second image said when the answer has no comparison in it", async () => {
    runCommand("toggleCompare");
    await flush();
    state.doc = { ...(state.doc as DocumentDto), view: view(true, null) };
    if (state.compare.b) state.compare.b.image.channels = 3;
    api.setDebayer.mockResolvedValue(view(false, null));
    await setDebayer(false);
    expect(state.compare.b?.image.channels).toBe(3);
  });
});

describe("entering and leaving the comparison", () => {
  it("C starts it side by side with the next file of the folder as the second image", async () => {
    runCommand("toggleCompare");
    await flush();
    expect(state.compare.on).toBe(true);
    expect(state.compare.layout).toBe("side");
    expect(api.compareOpen).toHaveBeenCalledWith(1, 1, expect.any(Number));
    expect(state.compare.b?.fileName).toBe("b.fits");
  });

  it("takes the previous file when the current one is the last", async () => {
    state.folder = { index: 2, folderGen: 1, files };
    runCommand("toggleCompare");
    await flush();
    expect(api.compareOpen).toHaveBeenCalledWith(1, 1, expect.any(Number));
  });

  it("does not start with a folder of one file, and says why", async () => {
    state.folder = { index: 0, folderGen: 1, files: files.slice(0, 1) };
    runCommand("toggleCompare");
    await flush();
    expect(state.compare.on).toBe(false);
    expect(api.compareOpen).not.toHaveBeenCalled();
    expect(state.notice).toMatch(/second image/i);
  });

  it("does not start without an image", async () => {
    state.doc = null;
    runCommand("toggleCompare");
    await flush();
    expect(state.compare.on).toBe(false);
  });

  it("C again ends it, empties the backend slot and drops the second image", async () => {
    runCommand("toggleCompare");
    await flush();
    runCommand("toggleCompare");
    await flush();
    expect(state.compare.on).toBe(false);
    expect(state.compare.b).toBeNull();
    expect(api.compareClose).toHaveBeenCalledTimes(1);
  });

  it("B starts it blinking, and B again goes back to side by side", async () => {
    runCommand("toggleBlink");
    await flush();
    expect(state.compare.on).toBe(true);
    expect(state.compare.layout).toBe("blink");
    runCommand("toggleBlink");
    expect(state.compare.on).toBe(true);
    expect(state.compare.layout).toBe("side");
  });

  it("does not react to the commands of the comparison under the help", async () => {
    state.helpOpen = true;
    runCommand("toggleCompare");
    await flush();
    expect(state.compare.on).toBe(false);
  });
});

describe("choosing the second image", () => {
  it("Alt+click on a tile starts the comparison with that file", async () => {
    await setCompareImage(2);
    expect(state.compare.on).toBe(true);
    expect(api.compareOpen).toHaveBeenCalledWith(2, 1, expect.any(Number));
    expect(state.compare.b?.fileName).toBe("c.fits");
  });

  it("replaces the second image while the comparison is on", async () => {
    runCommand("toggleCompare");
    await flush();
    await setCompareImage(2);
    expect(state.compare.b?.fileName).toBe("c.fits");
    expect(api.compareClose).not.toHaveBeenCalled();
  });

  it("takes only the newest of two quick choices", async () => {
    let finishFirst: (value: ReturnType<typeof second>) => void = () => undefined;
    api.compareOpen.mockImplementationOnce(() => new Promise((resolve) => (finishFirst = resolve)));
    const first = setCompareImage(1);
    await flush();
    const newest = setCompareImage(2);
    await newest;
    finishFirst(second("/n/b.fits", 7));
    await first;
    expect(state.compare.b?.fileName).toBe("c.fits");
  });

  it("shows the error of a file that cannot be read in the place of the second image, and keeps the comparison", async () => {
    api.compareOpen.mockRejectedValueOnce(new Error("This FITS file is damaged."));
    await setCompareImage(1);
    expect(state.compare.on).toBe(true);
    expect(state.compare.b).toBeNull();
    expect(state.compare.error).toEqual({ message: "This FITS file is damaged.", file: "b.fits" });
    // Another choice recovers.
    await setCompareImage(2);
    expect(state.compare.error).toBeNull();
    expect(state.compare.b?.fileName).toBe("c.fits");
  });

  it("does not show the answer of an overtaken request as an error", async () => {
    let overtaken: (error: Error) => void = () => undefined;
    api.compareOpen.mockImplementationOnce(() => new Promise((_, reject) => (overtaken = reject)));
    const first = setCompareImage(1);
    await setCompareImage(2);
    overtaken(new Error("superseded"));
    await first;
    expect(state.compare.error).toBeNull();
    expect(state.compare.b?.fileName).toBe("c.fits");
  });

  it("says so when the folder is another one by now: the position the request went by means nothing", async () => {
    api.compareOpen.mockRejectedValueOnce(new Error("superseded"));
    await setCompareImage(1);
    expect(state.compare.error?.message).toBe("The folder changed. Choose the second image again.");
    expect(state.compare.loading).toBe(false);
  });
});

describe("Esc", () => {
  it("leaves the comparison first and the presentation with the next Esc", async () => {
    runCommand("toggleCompare");
    await flush();
    runCommand("present");
    await flush();
    expect(presentation.view.on).toBe(true);
    runCommand("leavePresent");
    await flush();
    expect(state.compare.on).toBe(false);
    expect(presentation.view.on).toBe(true);
    runCommand("leavePresent");
    await flush();
    expect(presentation.view.on).toBe(false);
  });

  it("leaves a comparison outside the presentation too, and does nothing when there is none", async () => {
    runCommand("leavePresent");
    await flush();
    expect(state.compare.on).toBe(false);
    runCommand("toggleCompare");
    await flush();
    runCommand("leavePresent");
    await flush();
    expect(state.compare.on).toBe(false);
  });

  it("is closed by the help first: the commands of the window do not reach through it", async () => {
    runCommand("toggleCompare");
    await flush();
    state.helpOpen = true;
    runCommand("leavePresent");
    await flush();
    expect(state.compare.on).toBe(true);
    expect(escapeTarget({ overlay: state.helpOpen, compare: state.compare.on, presenting: false })).toBe("overlay");
  });

  it("works in the presentation like outside of it: C, B and Space", async () => {
    runCommand("present");
    await flush();
    runCommand("toggleBlink");
    await flush();
    expect(state.compare.on).toBe(true);
    expect(state.compare.layout).toBe("blink");
    expect(presentation.view.on).toBe(true);
  });
});

describe("blinking", () => {
  /** Blinking with the second image drawn, on fake timers. */
  async function blinking(): Promise<void> {
    vi.useFakeTimers();
    runCommand("toggleBlink");
    await vi.advanceTimersByTimeAsync(0);
    markSecondDrawn(state.compare.generation);
  }

  it("shows A and B in turn at the interval, starting with A", async () => {
    await blinking();
    expect(state.compare.shows).toBe("a");
    await vi.advanceTimersByTimeAsync(1000);
    expect(state.compare.shows).toBe("b");
    await vi.advanceTimersByTimeAsync(1000);
    expect(state.compare.shows).toBe("a");
  });

  it("waits until the second image has been drawn, so it never flashes an empty pane", async () => {
    vi.useFakeTimers();
    runCommand("toggleBlink");
    await vi.advanceTimersByTimeAsync(5000);
    expect(state.compare.shows).toBe("a");
    markSecondDrawn(state.compare.generation);
    await vi.advanceTimersByTimeAsync(1000);
    expect(state.compare.shows).toBe("b");
  });

  it("ignores a drawing of an image that has been replaced", async () => {
    vi.useFakeTimers();
    runCommand("toggleBlink");
    await vi.advanceTimersByTimeAsync(0);
    markSecondDrawn(state.compare.generation - 1);
    await vi.advanceTimersByTimeAsync(3000);
    expect(state.compare.shows).toBe("a");
  });

  it("holds on Space and goes on with the next Space, keeping the image that was visible", async () => {
    await blinking();
    await vi.advanceTimersByTimeAsync(1000);
    expect(state.compare.shows).toBe("b");
    runCommand("holdBlink");
    expect(state.compare.held).toBe(true);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(state.compare.shows).toBe("b");
    runCommand("holdBlink");
    expect(state.compare.held).toBe(false);
    await vi.advanceTimersByTimeAsync(1000);
    expect(state.compare.shows).toBe("a");
  });

  it("takes the interval between half a second and two seconds, and uses it at once", async () => {
    await blinking();
    setBlinkInterval(0.5);
    expect(state.compare.interval).toBe(0.5);
    await vi.advanceTimersByTimeAsync(500);
    expect(state.compare.shows).toBe("b");
    setBlinkInterval(99);
    expect(state.compare.interval).toBe(2);
    setBlinkInterval(0);
    expect(state.compare.interval).toBe(0.5);
  });

  it("does not blink side by side, and Space holds nothing there", async () => {
    vi.useFakeTimers();
    runCommand("toggleCompare");
    await vi.advanceTimersByTimeAsync(0);
    markSecondDrawn(state.compare.generation);
    runCommand("holdBlink");
    expect(state.compare.held).toBe(false);
    await vi.advanceTimersByTimeAsync(5000);
    expect(state.compare.shows).toBe("a");
    expect(vi.getTimerCount()).toBe(0);
  });

  it("stops the timer when the comparison ends and starts from A again the next time", async () => {
    await blinking();
    await vi.advanceTimersByTimeAsync(1000);
    expect(state.compare.shows).toBe("b");
    runCommand("toggleCompare");
    await vi.advanceTimersByTimeAsync(0);
    expect(vi.getTimerCount()).toBe(0);
    runCommand("toggleBlink");
    await vi.advanceTimersByTimeAsync(0);
    expect(state.compare.shows).toBe("a");
    expect(state.compare.held).toBe(false);
  });

  it("starts a hold-free blink when the layout changes back to blinking", async () => {
    await blinking();
    runCommand("holdBlink");
    runCommand("toggleBlink");
    runCommand("toggleBlink");
    expect(state.compare.held).toBe(false);
    expect(state.compare.shows).toBe("a");
  });
});

describe("the area of the images", () => {
  it("halves around the divider side by side and is whole again without the comparison", async () => {
    runCommand("toggleCompare");
    await flush();
    expect(state.box).toEqual(paneSize({ w: 1001, h: 600 }, "side"));
    expect(state.box).toEqual({ w: 500, h: 600 });
    runCommand("toggleBlink");
    expect(state.box).toEqual({ w: 1001, h: 600 });
    runCommand("toggleCompare");
    await flush();
    expect(state.box).toEqual({ w: 1001, h: 600 });
  });

  it("fits the larger of the two images, which differ in size", async () => {
    runCommand("toggleCompare");
    await flush();
    // A is 100 x 80, B 200 x 40: both must be whole in the pane.
    expect(state.view.scale).toBeCloseTo(fitView({ w: 500, h: 600 }, { w: 200, h: 80 }, 1).scale, 9);
  });

  it("keeps the image point in the middle of the area when a zoomed view changes between the layouts", async () => {
    state.fitted = false;
    state.view = { scale: 1, x: 300, y: 100 };
    const before = viewCentre(state.view, state.box, 1);
    runCommand("toggleCompare");
    await flush();
    const side = viewCentre(state.view, state.box, 1);
    expect(side.x).toBeCloseTo(before.x, 6);
    expect(side.y).toBeCloseTo(before.y, 6);
    runCommand("toggleCompare");
    await flush();
    const back = viewCentre(state.view, state.box, 1);
    expect(back.x).toBeCloseTo(before.x, 6);
    expect(state.view.scale).toBe(1);
  });
});

describe("the pixel under the pointer", () => {
  it("is read from A, or from B in the pane of B", async () => {
    runCommand("toggleCompare");
    await flush();
    state.fitted = false;
    state.view = { scale: 1, x: 0, y: 0 };
    hoverAt({ x: 10.2, y: 5.7 }, "a");
    await flush();
    expect(api.pixelAt).toHaveBeenCalledWith(10.5, 5.5);
    expect(state.hover?.slot).toBe("a");
    hoverAt({ x: 150.4, y: 3.1 }, "b");
    await flush();
    expect(api.pixelAtB).toHaveBeenCalledWith(150.5, 3.5);
    expect(state.hover?.slot).toBe("b");
  });

  it("is none beyond the edge of the smaller image: A is 100 wide, B 200", async () => {
    runCommand("toggleCompare");
    await flush();
    state.fitted = false;
    state.view = { scale: 1, x: 0, y: 0 };
    hoverAt({ x: 150, y: 5 }, "a");
    expect(state.hover).toBeNull();
    hoverAt({ x: 150, y: 5 }, "b");
    expect(state.hover).not.toBeNull();
  });

  it("follows the visible image while blinking", async () => {
    runCommand("toggleBlink");
    await flush();
    state.fitted = false;
    state.view = { scale: 1, x: 0, y: 0 };
    state.compare.shows = "b";
    hoverAt({ x: 150, y: 5 });
    expect(state.hover?.slot).toBe("b");
  });
});

describe("holdBlink outside a blink", () => {
  it("is a no-op", () => {
    holdBlink();
    expect(state.compare.held).toBe(false);
  });
});

describe("the bar of the presentation", () => {
  it("is not held for good when the comparison ends under the pointer (Exit on the compare bar)", async () => {
    vi.useFakeTimers();
    runCommand("present");
    await vi.advanceTimersByTimeAsync(0);
    runCommand("toggleCompare");
    await vi.advanceTimersByTimeAsync(0);
    // The pointer rests on the compare bar, which holds the bar of the position.
    presentation.hold(true);
    await vi.advanceTimersByTimeAsync(BAR_MS * 3);
    expect(presentation.view.bar).toBe(true);
    // Exit: the compare bar is gone, no pointerleave will come.
    leaveCompare();
    await vi.advanceTimersByTimeAsync(BAR_MS + 1);
    expect(presentation.view.bar).toBe(false);
  });
});

describe("the problems of drawing", () => {
  it("keeps a draw error of B apart from the one of A, and drops it with the comparison", async () => {
    runCommand("toggleCompare");
    await flush();
    api.compareOpen.mockRejectedValueOnce(new Error("This FITS file is damaged."));
    await setCompareImage(2);
    expect(state.compare.b).toBeNull();
    state.drawError = "A problem";
    state.compare.drawError = "B problem";
    leaveCompare();
    expect(state.compare.drawError).toBeNull();
    expect(state.drawError).toBe("A problem");
    state.drawError = null;
  });
});

describe("the menu of a tile", () => {
  afterEach(() => closeTileMenu());

  it("does not open for the tile of the first image", () => {
    state.folder = { index: 1, folderGen: 1, files };
    openTileMenu(1, 10, 20);
    expect(state.tileMenu).toBeNull();
    openTileMenu(2, 10, 20);
    expect(state.tileMenu).toEqual({ x: 10, y: 20, index: 2 });
  });

  it("closes with Esc before the comparison and the presentation, which stay", async () => {
    runCommand("toggleCompare");
    await flush();
    runCommand("present");
    await flush();
    openTileMenu(2, 0, 0);
    runCommand("leavePresent");
    await flush();
    expect(state.tileMenu).toBeNull();
    expect(state.compare.on).toBe(true);
    expect(presentation.view.on).toBe(true);
    runCommand("leavePresent");
    await flush();
    expect(state.compare.on).toBe(false);
  });
});

describe("choosing the first image again as the second", () => {
  it("is ignored: A would be compared with itself", async () => {
    await setCompareImage(0);
    expect(api.compareOpen).not.toHaveBeenCalled();
    expect(state.compare.on).toBe(false);
  });
});

describe("a second image that cannot be read after a draw problem", () => {
  it("does not keep the draw problem of the old one in the status bar", async () => {
    runCommand("toggleCompare");
    await flush();
    state.compare.drawError = "old B problem";
    api.compareOpen.mockRejectedValueOnce(new Error("damaged"));
    await setCompareImage(2);
    expect(state.compare.drawError).toBeNull();
  });
});
