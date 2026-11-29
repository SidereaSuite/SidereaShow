import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({
  SUPERSEDED: "superseded",
  EPOCH: 1,
  errorText: (error: unknown) => (typeof error === "string" ? error : String(error)),
  openPath: vi.fn(),
  openIndex: vi.fn(),
  folder: vi.fn(),
  requestThumbnails: vi.fn(),
  thumbnail: vi.fn(),
  getHeader: vi.fn(async () => null),
  getSettings: vi.fn(),
  setSettings: vi.fn(),
  pixelAt: vi.fn(async () => null),
}));

import * as api from "./api";
import { loadSettings, runCommand, state, toggleFilmstrip } from "./state";
import type { DocumentDto, FolderDto } from "./types";

const files = (count: number) => Array.from({ length: count }, (_, i) => ({ path: `/n/f_${i}.fits`, fileName: `f_${i}.fits` }));
const folderOf = (count: number, index: number, folderGen = 1): FolderDto => ({ index, folderGen, files: files(count) });

const documentOf = (index: number): DocumentDto =>
  ({
    path: `/n/f_${index}.fits`,
    fileName: `f_${index}.fits`,
    format: "FITS",
    hdus: [],
    hdu: 0,
    plane: 0,
    planeCount: 1,
    image: { width: 10, height: 10, channels: 1, bitsPerSample: 16, floatingPoint: false, cfa: null, nonlinear: false },
    view: { imageId: index, auto: true, linked: true, channel: "rgb", channels: 1, debayer: { available: false, enabled: false, pattern: null, fromHeader: false }, black: [0, 0, 0], white: [1, 1, 1] },
  }) as DocumentDto;

const ready = (width = 2, height = 2) => ({ state: "ready" as const, width, height, rgba: new Uint8ClampedArray(width * height * 4) });
const flush = async (): Promise<void> => {
  for (let i = 0; i < 5; i += 1) await Promise.resolve();
};

beforeEach(() => {
  vi.clearAllMocks();
  state.folder = folderOf(10, 4);
  state.thumbs = {};
  state.doc = documentOf(4);
  state.error = null;
});
afterEach(() => {
  state.folder = null;
  state.doc = null;
  state.thumbs = {};
  state.notice = null;
});

describe("stepping through the folder with the keys", () => {
  it("opens the next and the previous file and moves the position at once", async () => {
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(5));
    runCommand("next");
    expect(api.openIndex).toHaveBeenCalledWith(5, expect.any(Number));
    expect(state.folder?.index).toBe(5);
    await flush();
    expect(state.doc?.fileName).toBe("f_5.fits");
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(4));
    runCommand("previous");
    expect(api.openIndex).toHaveBeenLastCalledWith(4, expect.any(Number));
  });

  it("jumps to the first and the last file", () => {
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(0));
    runCommand("first");
    expect(api.openIndex).toHaveBeenLastCalledWith(0, expect.any(Number));
    runCommand("last");
    expect(api.openIndex).toHaveBeenLastCalledWith(9, expect.any(Number));
  });

  it("does not wrap around at either end", () => {
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(9));
    state.folder = folderOf(10, 9);
    runCommand("next");
    state.folder = folderOf(10, 0);
    runCommand("previous");
    expect(api.openIndex).not.toHaveBeenCalled();
    expect(state.folder?.index).toBe(0);
  });

  it("does nothing without a folder", () => {
    state.folder = null;
    runCommand("next");
    expect(api.openIndex).not.toHaveBeenCalled();
  });

  it("goes on from the position the last press reached, also while the first one is still loading", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.openIndex)
      .mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)))
      .mockResolvedValueOnce(documentOf(6));
    runCommand("next");
    runCommand("next");
    expect(vi.mocked(api.openIndex).mock.calls.map((call) => call[0])).toEqual([5, 6]);
    await flush();
    expect(state.doc?.fileName).toBe("f_6.fits");
    // The answer of the older press arrives late and is not shown.
    first(documentOf(5));
    await flush();
    expect(state.doc?.fileName).toBe("f_6.fits");
    expect(state.folder?.index).toBe(6);
  });

  it("shows the error state for a broken file and goes on from there", async () => {
    vi.mocked(api.openIndex).mockRejectedValueOnce("This FITS file is damaged.");
    runCommand("next");
    await flush();
    expect(state.error).toEqual({ message: "This FITS file is damaged.", file: "f_5.fits" });
    expect(state.doc).toBeNull();
    expect(state.folder?.index).toBe(5);
    expect(state.loading).toBe(false);
    vi.mocked(api.openIndex).mockResolvedValueOnce(documentOf(6));
    runCommand("next");
    await flush();
    expect(api.openIndex).toHaveBeenLastCalledWith(6, expect.any(Number));
    expect(state.error).toBeNull();
    expect(state.doc?.fileName).toBe("f_6.fits");
  });

  it("ignores a request that a newer one has overtaken", async () => {
    vi.mocked(api.openIndex).mockRejectedValueOnce("superseded");
    runCommand("next");
    await flush();
    expect(state.error).toBeNull();
  });

  it("leaves the keys alone while the help covers the window", () => {
    state.helpOpen = true;
    runCommand("next");
    state.helpOpen = false;
    expect(api.openIndex).not.toHaveBeenCalled();
  });
});

describe("the folder and its generation", () => {
  it("reads the folder and keeps the thumbnails while the generation stays", async () => {
    state.thumbs = { 2: ready() };
    vi.mocked(api.folder).mockResolvedValue(folderOf(10, 7, 1));
    await refresh();
    expect(state.folder?.index).toBe(7);
    expect(state.thumbs[2]).toBeDefined();
  });

  it("drops the thumbnails when the folder is another generation", async () => {
    state.thumbs = { 2: ready() };
    vi.mocked(api.folder).mockResolvedValue(folderOf(12, 0, 2));
    await refresh();
    expect(state.folder?.folderGen).toBe(2);
    expect(state.thumbs).toEqual({});
  });
});

async function refresh(): Promise<void> {
  const { refreshFolder } = await import("./state");
  await refreshFolder();
}

describe("thumbnails", () => {
  it("asks for the thumbnails of the tiles in view once and reads the ones that exist already", async () => {
    vi.mocked(api.requestThumbnails).mockResolvedValue(undefined);
    vi.mocked(api.thumbnail).mockImplementation(async (index) => (index === 3 ? ready() : { state: "pending" }));
    const { requestThumbnailRange } = await import("./state");
    requestThumbnailRange(2, 6);
    await flush();
    expect(api.requestThumbnails).toHaveBeenCalledTimes(1);
    expect(api.requestThumbnails).toHaveBeenCalledWith(2, 6, 1);
    expect(state.thumbs[3]?.state).toBe("ready");
    expect(state.thumbs[2]).toBeUndefined();
    // The same tiles again: nothing is asked twice.
    requestThumbnailRange(2, 6);
    await flush();
    expect(api.requestThumbnails).toHaveBeenCalledTimes(1);
    // A range that reaches further asks for the part that is new.
    requestThumbnailRange(4, 8);
    await flush();
    expect(api.requestThumbnails).toHaveBeenLastCalledWith(6, 8, 1);
  });

  it("takes a thumbnail when the backend says it is ready", async () => {
    vi.mocked(api.thumbnail).mockResolvedValue(ready(3, 2));
    const { thumbnailReady } = await import("./state");
    thumbnailReady({ index: 4, failed: false, folderGen: 1 });
    await flush();
    expect(api.thumbnail).toHaveBeenCalledWith(4, 1);
    expect(state.thumbs[4]).toMatchObject({ state: "ready", width: 3, height: 2 });
  });

  it("marks a file that could not be read", async () => {
    const { thumbnailReady } = await import("./state");
    thumbnailReady({ index: 4, failed: true, folderGen: 1 });
    await flush();
    expect(state.thumbs[4]).toEqual({ state: "failed" });
    expect(api.thumbnail).not.toHaveBeenCalled();
  });

  it("ignores an event of another folder generation", async () => {
    const { thumbnailReady } = await import("./state");
    thumbnailReady({ index: 4, failed: true, folderGen: 7 });
    thumbnailReady({ index: 5, failed: false, folderGen: 0 });
    await flush();
    expect(state.thumbs).toEqual({});
    expect(api.thumbnail).not.toHaveBeenCalled();
  });

  it("drops a thumbnail that arrives after the folder changed meanwhile", async () => {
    let answer: (value: ReturnType<typeof ready>) => void = () => undefined;
    vi.mocked(api.thumbnail).mockImplementation(() => new Promise((resolve) => (answer = resolve as typeof answer)));
    const { thumbnailReady } = await import("./state");
    thumbnailReady({ index: 4, failed: false, folderGen: 1 });
    state.folder = folderOf(10, 4, 2);
    answer(ready());
    await flush();
    expect(state.thumbs).toEqual({});
  });

  it("reads the folder again when the backend says the generation is gone", async () => {
    vi.mocked(api.requestThumbnails).mockRejectedValue("superseded");
    vi.mocked(api.folder).mockResolvedValue(folderOf(3, 0, 5));
    const { requestThumbnailRange } = await import("./state");
    requestThumbnailRange(0, 3);
    await flush();
    expect(api.folder).toHaveBeenCalled();
    expect(state.folder?.folderGen).toBe(5);
  });

  it("holds on to a few hundred thumbnails and lets go of the ones farthest from the current file", async () => {
    state.folder = folderOf(2000, 1000);
    vi.mocked(api.thumbnail).mockResolvedValue(ready(1, 1));
    const { thumbnailReady } = await import("./state");
    for (let i = 0; i < 700; i += 1) thumbnailReady({ index: i * 2, failed: false, folderGen: 1 });
    await flush();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(Object.keys(state.thumbs).length).toBeLessThanOrEqual(400);
    expect(state.thumbs[1000]).toBeDefined();
  });
});

describe("the filmstrip switch and the notice", () => {
  it("remembers whether the strip is folded in the settings", async () => {
    vi.mocked(api.getSettings).mockResolvedValue({ pinned: [], panelOpen: true, panelWidth: 0, filmstripOpen: true, infoLine: false, autoStretch: true, theme: "dark" });
    vi.mocked(api.setSettings).mockResolvedValue(undefined);
    await loadSettings();
    expect(state.filmstripOpen).toBe(true);
    toggleFilmstrip();
    expect(state.filmstripOpen).toBe(false);
    expect(api.setSettings).toHaveBeenLastCalledWith(expect.objectContaining({ filmstripOpen: false }));
  });

  it("starts folded when the settings say so", async () => {
    vi.mocked(api.getSettings).mockResolvedValue({ pinned: [], panelOpen: true, panelWidth: 0, filmstripOpen: false, infoLine: false, autoStretch: true, theme: "dark" });
    await loadSettings();
    expect(state.filmstripOpen).toBe(false);
  });

  it("tells that the settings could not be saved with a notice, not as a problem of the image", async () => {
    vi.mocked(api.getSettings).mockResolvedValue({ pinned: [], panelOpen: true, panelWidth: 0, filmstripOpen: true, infoLine: false, autoStretch: true, theme: "dark" });
    vi.mocked(api.setSettings).mockRejectedValue("The settings could not be saved: disk full.");
    await loadSettings();
    state.drawError = null;
    toggleFilmstrip();
    await flush();
    expect(state.notice).toBe("The settings could not be saved: disk full.");
    expect(state.drawError).toBeNull();
  });
});
