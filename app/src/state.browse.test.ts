import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({
  SUPERSEDED: "superseded",
  EPOCH: 1,
  errorText: (error: unknown) => (typeof error === "string" ? error : String(error)),
  openPath: vi.fn(),
  openIndex: vi.fn(),
  selectHdu: vi.fn(),
  folder: vi.fn(),
  requestThumbnails: vi.fn(),
  thumbnail: vi.fn(),
  getHeader: vi.fn(async () => null),
  getSettings: vi.fn(),
  setSettings: vi.fn(),
  pixelAt: vi.fn(async () => null),
}));

import * as api from "./api";
import { loadSettings, openFile, resetThumbnails, runCommand, selectImage, state, toggleFilmstrip } from "./state";
import { NO_IMAGE_IN_FOLDER as SENTENCE } from "./logic/folderDrop";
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
    view: { imageId: index, auto: true, linked: true, channel: "rgb", channels: 1, debayer: { available: false, enabled: false, pattern: null, fromHeader: false, failed: false }, compareChannels: null, black: [0, 0, 0], white: [1, 1, 1] },
  }) as DocumentDto;

const ready = (width = 2, height = 2) => ({ state: "ready" as const, width, height, rgba: new Uint8ClampedArray(width * height * 4) });
const flush = async (): Promise<void> => {
  for (let i = 0; i < 5; i += 1) await Promise.resolve();
};

beforeEach(() => {
  vi.clearAllMocks();
  state.folder = folderOf(10, 4);
  resetThumbnails();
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
    expect(api.openIndex).toHaveBeenCalledWith(5, 1, expect.any(Number));
    expect(state.folder?.index).toBe(5);
    await flush();
    expect(state.doc?.fileName).toBe("f_5.fits");
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(4));
    runCommand("previous");
    expect(api.openIndex).toHaveBeenLastCalledWith(4, 1, expect.any(Number));
  });

  it("jumps to the first and the last file", async () => {
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(0));
    runCommand("first");
    expect(api.openIndex).toHaveBeenLastCalledWith(0, 1, expect.any(Number));
    await flush();
    runCommand("last");
    expect(api.openIndex).toHaveBeenLastCalledWith(9, 1, expect.any(Number));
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

  it("sends one request at a time while a key is held: the first press and the latest one, nothing between", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.openIndex)
      .mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)))
      .mockResolvedValueOnce(documentOf(7));
    runCommand("next");
    runCommand("next");
    runCommand("next");
    // The position moves with every press, the backend hears of the first only.
    expect(state.folder?.index).toBe(7);
    expect(vi.mocked(api.openIndex).mock.calls.map((call) => call[0])).toEqual([5]);
    first(documentOf(5));
    await flush();
    expect(vi.mocked(api.openIndex).mock.calls.map((call) => call[0])).toEqual([5, 7]);
    expect(state.doc?.fileName).toBe("f_7.fits");
    expect(state.folder?.index).toBe(7);
    expect(state.loading).toBe(false);
  });

  it("goes on from the position the last press reached", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.openIndex).mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve))).mockResolvedValueOnce(documentOf(6));
    runCommand("next");
    runCommand("next");
    first(documentOf(5));
    await flush();
    runCommand("next");
    expect(api.openIndex).toHaveBeenLastCalledWith(7, 1, expect.any(Number));
  });

  it("drops the key that waits when another file is opened meanwhile", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.openIndex).mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)));
    vi.mocked(api.openPath).mockResolvedValue(documentOf(0));
    vi.mocked(api.folder).mockResolvedValue(folderOf(10, 0, 1));
    runCommand("next");
    runCommand("next");
    const { openFile } = await import("./state");
    void openFile("/n/f_0.fits");
    first(documentOf(5));
    await flush();
    expect(api.openIndex).toHaveBeenCalledTimes(1);
    expect(state.doc?.fileName).toBe("f_0.fits");
  });

  it("reads the folder again when the backend says the folder is another one by now", async () => {
    vi.mocked(api.openIndex).mockRejectedValueOnce("superseded");
    vi.mocked(api.folder).mockResolvedValue(folderOf(3, 1, 9));
    runCommand("next");
    await flush();
    expect(api.folder).toHaveBeenCalled();
    expect(state.folder?.folderGen).toBe(9);
    expect(state.error).toBeNull();
  });

  it("reads the folder again when an open is overtaken, because the backend may have moved to its folder anyway", async () => {
    let answer: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.openPath).mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (answer = resolve)));
    vi.mocked(api.openIndex).mockResolvedValue(documentOf(5));
    vi.mocked(api.folder).mockResolvedValue(folderOf(3, 0, 4));
    const { openFile } = await import("./state");
    void openFile("/b/f_0.fits");
    runCommand("next");
    answer(documentOf(0));
    await flush();
    expect(api.folder).toHaveBeenCalled();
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
    expect(api.openIndex).toHaveBeenLastCalledWith(6, 1, expect.any(Number));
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
  it("asks for the thumbnails of the tiles in view and reads the ones that exist already", async () => {
    vi.mocked(api.requestThumbnails).mockResolvedValue(undefined);
    vi.mocked(api.thumbnail).mockImplementation(async (index) => (index === 3 ? ready() : { state: "pending" }));
    const { requestThumbnailRange } = await import("./state");
    requestThumbnailRange(2, 6);
    await flush();
    expect(api.requestThumbnails).toHaveBeenCalledTimes(1);
    expect(api.requestThumbnails).toHaveBeenCalledWith(2, 6, 1);
    expect(state.thumbs[3]?.state).toBe("ready");
    expect(state.thumbs[2]).toBeUndefined();
    // The same tiles again: nothing is sent twice in a row, and nothing is read twice.
    const reads = vi.mocked(api.thumbnail).mock.calls.length;
    requestThumbnailRange(2, 6);
    await flush();
    expect(api.requestThumbnails).toHaveBeenCalledTimes(1);
    expect(vi.mocked(api.thumbnail).mock.calls.length).toBe(reads);
  });

  it("asks again for tiles that come back into view, so they go to the front of the backend queue", async () => {
    vi.mocked(api.requestThumbnails).mockResolvedValue(undefined);
    vi.mocked(api.thumbnail).mockResolvedValue({ state: "pending" });
    state.folder = folderOf(100, 4);
    const { requestThumbnailRange } = await import("./state");
    requestThumbnailRange(0, 5);
    requestThumbnailRange(50, 55);
    requestThumbnailRange(0, 5);
    await flush();
    expect(vi.mocked(api.requestThumbnails).mock.calls.map((call) => [call[0], call[1]])).toEqual([
      [0, 5],
      [50, 55],
      [0, 5],
    ]);
    // Only the first read of a pending tile is made: the event follows.
    expect(vi.mocked(api.thumbnail).mock.calls.filter((call) => call[0] === 0)).toHaveLength(1);
  });

  it("asks again for a tile that failed, the backend retries a failure that was only a read problem", async () => {
    vi.mocked(api.requestThumbnails).mockResolvedValue(undefined);
    vi.mocked(api.thumbnail).mockResolvedValue({ state: "pending" });
    const { requestThumbnailRange, thumbnailReady } = await import("./state");
    thumbnailReady({ index: 2, failed: true, folderGen: 1 });
    requestThumbnailRange(0, 4);
    await flush();
    expect(api.requestThumbnails).toHaveBeenCalledWith(0, 4, 1);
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

describe("the thumbnails the window keeps", () => {
  it("keeps the ones around the tiles in view, not around the current file", async () => {
    state.folder = folderOf(3000, 0);
    vi.mocked(api.requestThumbnails).mockResolvedValue(undefined);
    vi.mocked(api.thumbnail).mockResolvedValue(ready(1, 1));
    const { requestThumbnailRange, thumbnailReady } = await import("./state");
    // The strip is scrolled to tile 1500 while the current file is tile 0, and the thumbnails arrive for what is in view.
    requestThumbnailRange(1490, 1510);
    for (let i = 1000; i < 2000; i += 1) thumbnailReady({ index: i, failed: false, folderGen: 1 });
    await flush();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(Object.keys(state.thumbs).length).toBeLessThanOrEqual(400);
    for (let i = 1490; i < 1510; i += 1) expect(state.thumbs[i], `tile ${i}`).toBeDefined();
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

describe("dragging the cube-plane slider", () => {
  const planeDoc = (plane: number): DocumentDto => ({ ...documentOf(4), plane, planeCount: 20 });

  it("sends one request at a time: the first plane and the latest one, nothing between", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.selectHdu)
      .mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)))
      .mockResolvedValueOnce(planeDoc(9));
    void selectImage(0, 1);
    void selectImage(0, 4);
    void selectImage(0, 7);
    void selectImage(0, 9);
    // The backend hears of the first plane only while it is busy with it.
    expect(vi.mocked(api.selectHdu).mock.calls.map((call) => call[1])).toEqual([1]);
    first(planeDoc(1));
    await flush();
    expect(vi.mocked(api.selectHdu).mock.calls.map((call) => call[1])).toEqual([1, 9]);
    expect(state.doc?.plane).toBe(9);
    expect(state.loading).toBe(false);
  });

  it("asks for nothing more when the last plane is the one that was asked for first", async () => {
    vi.mocked(api.selectHdu).mockResolvedValue(planeDoc(3));
    await selectImage(0, 3);
    await selectImage(0, 3);
    expect(api.selectHdu).toHaveBeenCalledTimes(2);
    expect(state.loading).toBe(false);
  });

  it("drops the waiting plane when another file came on screen meanwhile", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.selectHdu).mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)));
    void selectImage(0, 2);
    void selectImage(0, 6);
    // The answer that arrives is the one of a file that was opened meanwhile.
    first({ ...documentOf(5), plane: 2 });
    await flush();
    expect(vi.mocked(api.selectHdu).mock.calls.map((call) => call[1])).toEqual([2]);
  });

  it("drops the waiting plane when an open began meanwhile: it would make the backend drop that open", async () => {
    let first: (doc: DocumentDto) => void = () => undefined;
    vi.mocked(api.selectHdu).mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)));
    vi.mocked(api.openPath).mockImplementation(() => new Promise<DocumentDto>(() => undefined));
    void selectImage(0, 2);
    void selectImage(0, 6);
    // A file is dropped while the first plane is still being decoded; its answer has not come yet.
    void openFile("/n/dropped.fits");
    first(planeDoc(2));
    await flush();
    expect(vi.mocked(api.selectHdu).mock.calls.map((call) => call[1])).toEqual([2]);
  });

  it("goes on after a plane that failed", async () => {
    let first: (error: string) => void = () => undefined;
    vi.mocked(api.selectHdu)
      .mockImplementationOnce(() => new Promise<DocumentDto>((_, reject) => (first = reject)))
      .mockResolvedValueOnce(planeDoc(5));
    void selectImage(0, 2);
    void selectImage(0, 5);
    first("The plane could not be read.");
    await flush();
    expect(state.doc?.plane).toBe(5);
    expect(state.loading).toBe(false);
  });
});

describe("dropping a folder without an image", () => {

  it("says so in the status bar and keeps the image that is on screen", async () => {
    vi.mocked(api.openPath).mockRejectedValue(SENTENCE);
    await openFile("/n/empty-folder");
    expect(state.doc?.fileName).toBe("f_4.fits");
    expect(state.error).toBeNull();
    expect(state.notice).toBe(SENTENCE);
    expect(state.loading).toBe(false);
  });

  it("is the error of the image area when there is no image to keep", async () => {
    state.doc = null;
    vi.mocked(api.openPath).mockRejectedValue(SENTENCE);
    await openFile("/n/empty-folder");
    expect(state.error?.message).toBe(SENTENCE);
  });

  describe("in the middle of a plane slider drag", () => {
    const planeDoc = (plane: number): DocumentDto => ({ ...documentOf(4), plane, planeCount: 20 });
    const planesAsked = () => vi.mocked(api.selectHdu).mock.calls.map((call) => call[1]);

    it("still asks for the plane that was waiting when the folder is refused before the plane in flight is answered", async () => {
      let first: (doc: DocumentDto) => void = () => undefined;
      vi.mocked(api.selectHdu)
        .mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)))
        .mockResolvedValueOnce(planeDoc(6));
      vi.mocked(api.openPath).mockRejectedValue(SENTENCE);
      void selectImage(0, 2);
      void selectImage(0, 6);
      await openFile("/n/empty-folder");
      first(planeDoc(2));
      await flush();
      expect(planesAsked()).toEqual([2, 6]);
      expect(state.doc?.plane).toBe(6);
      expect(state.notice).toBe(SENTENCE);
      expect(state.loading).toBe(false);
    });

    it("still asks for the plane that was waiting when the folder is refused after the plane in flight is answered", async () => {
      let first: (doc: DocumentDto) => void = () => undefined;
      let refuse: (message: string) => void = () => undefined;
      vi.mocked(api.selectHdu)
        .mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)))
        .mockResolvedValueOnce(planeDoc(6));
      vi.mocked(api.openPath).mockImplementation(() => new Promise<DocumentDto>((_, reject) => (refuse = reject)));
      void selectImage(0, 2);
      void selectImage(0, 6);
      const opening = openFile("/n/empty-folder");
      first(planeDoc(2));
      await flush();
      expect(planesAsked()).toEqual([2]);
      refuse(SENTENCE);
      await opening;
      await flush();
      expect(planesAsked()).toEqual([2, 6]);
      expect(state.doc?.plane).toBe(6);
    });

    it("does not ask for it when the open that took it away shows another file", async () => {
      let first: (doc: DocumentDto) => void = () => undefined;
      vi.mocked(api.selectHdu).mockImplementationOnce(() => new Promise<DocumentDto>((resolve) => (first = resolve)));
      vi.mocked(api.openPath).mockResolvedValue(documentOf(7));
      void selectImage(0, 2);
      void selectImage(0, 6);
      await openFile("/n/f_7.fits");
      first(planeDoc(2));
      await flush();
      expect(planesAsked()).toEqual([2]);
    });
  });

  it("names the folder in the error of the image area also when its path ends in a separator", async () => {
    state.doc = null;
    vi.mocked(api.openPath).mockRejectedValue(SENTENCE);
    await openFile("/n/night/");
    expect(state.error?.file).toBe("night");
    await openFile("C:\\n\\night2\\");
    expect(state.error?.file).toBe("night2");
  });

  it("does not spare a file that fails to open: that one replaces the image with its error", async () => {
    vi.mocked(api.openPath).mockRejectedValue("The file could not be read.");
    await openFile("/n/broken.fits");
    expect(state.doc).toBeNull();
    expect(state.error?.message).toBe("The file could not be read.");
  });
});
