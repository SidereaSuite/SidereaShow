import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const api = vi.hoisted(() => ({
  SUPERSEDED: "superseded",
  EPOCH: 1,
  errorText: (error: unknown) => (error instanceof Error ? error.message : String(error)),
  getHeader: vi.fn(async () => null),
  setSettings: vi.fn(async () => undefined),
  exportSuggestion: vi.fn(),
  exportView: vi.fn(),
  copyView: vi.fn(),
  setExportEnabled: vi.fn(async () => undefined),
}));
vi.mock("./api", () => api);
const dialog = vi.hoisted(() => ({ save: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import { plateColours, runExport } from "./exportView";
import { state } from "./state";
import type { DocumentDto } from "./types";

const headerOf = (body: Uint8Array): Record<string, unknown> => {
  const length = new DataView(body.buffer).getUint32(0, true);
  return JSON.parse(new TextDecoder().decode(body.subarray(4, 4 + length))) as Record<string, unknown>;
};

beforeEach(() => {
  vi.clearAllMocks();
  state.doc = { path: "/n/a.fits", fileName: "a.fits", image: { width: 100, height: 80 }, view: { imageId: 41 } } as DocumentDto;
  state.compare.on = false;
  state.notice = null;
});
afterEach(() => {
  state.doc = null;
  state.compare.on = false;
  state.notice = null;
});

describe("copying the view", () => {
  it("names the image it was started for, so the backend can refuse another one", async () => {
    api.copyView.mockResolvedValue(undefined);
    await runExport("copy");
    expect(headerOf(api.copyView.mock.calls[0]?.[0] as Uint8Array)).toEqual({ imageId: 41 });
  });

  it("tells what was copied from the moment the copy started, not from the moment it ended", async () => {
    let done: () => void = () => undefined;
    api.copyView.mockImplementation(() => new Promise<void>((resolve) => (done = resolve)));
    const running = runExport("copy");
    // The comparison is switched on while the copy runs: the picture is the plain view.
    state.compare.on = true;
    done();
    await running;
    expect(state.notice).toBe("Copied the view to the clipboard");
  });

  it("says the first image when the comparison was on from the start", async () => {
    state.compare.on = true;
    api.copyView.mockResolvedValue(undefined);
    await runExport("copy");
    expect(state.notice).toBe("Copied the first image to the clipboard");
  });
});

describe("saving the view", () => {
  it("sends the image id of the moment the menu entry was chosen, not of the moment the dialog closed", async () => {
    api.exportSuggestion.mockResolvedValue(null);
    // Another image comes on screen while the save dialog is open.
    dialog.save.mockImplementation(async () => {
      state.doc = { ...(state.doc as DocumentDto), view: { imageId: 42 } } as DocumentDto;
      return "/out/a-view.png";
    });
    api.exportView.mockResolvedValue("/out/a-view.png");
    await runExport("png");
    expect(headerOf(api.exportView.mock.calls[0]?.[0] as Uint8Array)).toMatchObject({ path: "/out/a-view.png", format: "png", imageId: 41 });
  });

  it("shows the refusal of the backend in the status bar", async () => {
    api.exportSuggestion.mockResolvedValue(null);
    dialog.save.mockResolvedValue("/out/a-view.png");
    api.exportView.mockRejectedValue(new Error("The image changed while the dialog was open. Export again."));
    await runExport("png");
    expect(state.notice).toBe("The image changed while the dialog was open. Export again.");
  });
});

describe("the plate of the info line in an exported picture", () => {
  // The web view is not there: a document whose elements carry a data-theme and a stylesheet that answers per appearance.
  const TOKENS: Record<string, Record<string, string>> = {
    dark: { "--canvas-chrome": "dark-chrome", "--canvas-line": "dark-line", "--on-canvas": "dark-text" },
    light: { "--canvas-chrome": "light-chrome", "--canvas-line": "light-line", "--on-canvas": "light-text" },
    redlight: { "--canvas-chrome": "red-chrome", "--canvas-line": "red-line", "--on-canvas": "red-text" },
  };
  const attached = new Set<{ dataset: { theme?: string } }>();

  const stubDocument = (pageTheme: string): void => {
    const root = { dataset: { theme: pageTheme } };
    vi.stubGlobal("document", {
      documentElement: root,
      body: { appendChild: (el: { dataset: { theme?: string } }) => attached.add(el) },
      createElement: () => ({ dataset: {} as { theme?: string }, remove() {}, style: {} }),
    });
    vi.stubGlobal("getComputedStyle", (el: { dataset: { theme?: string } }) => ({
      getPropertyValue: (name: string) => ` ${TOKENS[el.dataset.theme ?? "dark"]?.[name] ?? ""} `,
    }));
  };
  afterEach(() => {
    vi.unstubAllGlobals();
    attached.clear();
  });

  it("has the colours of the dark appearance in the light appearance of the window", () => {
    stubDocument("light");
    expect(plateColours()).toEqual({ chrome: "dark-chrome", line: "dark-line", text: "dark-text" });
  });

  it("has the colours of the dark appearance with Red Light on, so the file looks the same", () => {
    stubDocument("redlight");
    expect(plateColours()).toEqual({ chrome: "dark-chrome", line: "dark-line", text: "dark-text" });
  });
});
