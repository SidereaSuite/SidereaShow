// The backend commands (src-tauri/src/lib.rs), one function each. Errors arrive as the sentence the window shows.

import { invoke } from "@tauri-apps/api/core";
import { parseThumbnail, type ThumbnailBytes } from "./logic/thumbnail";
import type { ChannelName, CompareDto, DocumentDto, FolderDto, HeaderDto, HistogramDto, PatternName, PixelDto, SettingsDto, ViewRequestDto, ViewStateDto } from "./types";

/** What a request rejects with when a newer one has arrived meanwhile. */
export const SUPERSEDED = "superseded";

/**
 * Unique per page load. Every request carries it next to its counter, so the backend can tell the counter of a reloaded page (which
 * starts at 1 again) from the old page's requests, which it then drops (src-tauri/src/latest.rs). The backend hands it out
 * (`registerPage`), a counter that only goes up; the clock would break the order when it is set back between two page loads. Until
 * then (and outside Tauri, where there is no backend) it is 0: below every number the backend hands out, so a page that never registered
 * can never outrank one that did.
 */
export let EPOCH = 0;

/**
 * Takes the epoch of this page load from the backend; call it before the first request. Asks a second time when the first answer is an
 * error, and answers whether it got one: without it every request of a reloaded page ranks below the old page's and is dropped as
 * superseded (outside Tauri there is no backend, and nothing else answers either).
 */
export async function registerPage(): Promise<boolean> {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      EPOCH = await invoke<number>("register_page");
      return true;
    } catch {
      // Try once more, then give up.
    }
  }
  return false;
}

/** The message of a rejected command as text. */
export const errorText = (error: unknown): string => (typeof error === "string" ? error : error instanceof Error ? error.message : String(error));

export const openPath = (path: string, requestId: number): Promise<DocumentDto> => invoke("open_path", { path, epoch: EPOCH, requestId });
export const selectHdu = (hdu: number, plane: number, requestId: number): Promise<DocumentDto> =>
  invoke("select_hdu", { hdu, plane, epoch: EPOCH, requestId });
/**
 * The file at a position of the folder with the generation `folderGen` (arrow keys, filmstrip); superseded like `openPath`, also when
 * the folder is another one by now.
 */
export const openIndex = (index: number, folderGen: number, requestId: number): Promise<DocumentDto> =>
  invoke("open_index", { index, folderGen, epoch: EPOCH, requestId });
export const folder = (): Promise<FolderDto> => invoke("folder");
/** Rejects with `superseded` when the folder changed since `folderGen` was read: ask `folder()` again. */
export const requestThumbnails = (start: number, end: number, folderGen: number): Promise<void> =>
  invoke("request_thumbnails", { start, end, folderGen });
export const getSettings = (): Promise<SettingsDto> => invoke("get_settings");
export const setSettings = (settings: SettingsDto): Promise<void> => invoke("set_settings", { settings });
export const pixelAt = (x: number, y: number): Promise<PixelDto | null> => invoke("pixel_at", { x, y });
/** The pixel of the second image of a comparison at an image position, `null` outside it. */
export const pixelAtB = (x: number, y: number): Promise<PixelDto | null> => invoke("pixel_at_b", { x, y });
/**
 * Puts the file at a position of the folder with the generation `folderGen` into the second slot of a comparison; superseded by a newer
 * `compareOpen` or `compareClose`, and also when the folder is another one by now. The file goes by position, as with `openIndex`: a
 * path would have to travel as text, which a file name that is not Unicode does not survive.
 */
export const compareOpen = (index: number, folderGen: number, requestId: number): Promise<CompareDto> =>
  invoke("compare_open", { index, folderGen, epoch: EPOCH, requestId });
/** Ends the comparison: the slot is emptied and an open that is still on its way is not installed. */
export const compareClose = (requestId: number): Promise<void> => invoke("compare_close", { epoch: EPOCH, requestId });
export const getViewState = (): Promise<ViewStateDto | null> => invoke("get_view_state");
/** The histogram of the image on screen, `null` without one. */
export const getHistogram = (kind: HistogramDto["kind"]): Promise<HistogramDto | null> => invoke("get_histogram", { kind });
/** The header of the image on screen, `null` without one. */
export const getHeader = (): Promise<HeaderDto | null> => invoke("get_header");
// The view changes answer with the whole new view state, or reject with "superseded" when a newer change took over.
export const setAutoStretch = (on: boolean): Promise<ViewStateDto> => invoke("set_auto_stretch", { on });
export const setLinked = (on: boolean): Promise<ViewStateDto> => invoke("set_linked", { on });
export const setChannelView = (view: ChannelName): Promise<ViewStateDto> => invoke("set_channel_view", { view });
/** `pattern` is the pick for a file without a header pattern; omit it to leave the pattern as it is. */
export const setDebayer = (enabled: boolean, pattern?: PatternName): Promise<ViewStateDto> => invoke("set_debayer", { enabled, pattern: pattern ?? null });
/** Where the save dialog of the export starts (never the folder of the open file), `null` without an image. */
export const exportSuggestion = (format: "png" | "jpeg"): Promise<string | null> => invoke("export_suggestion", { format });
/** Switches the export items of the Mac's File menu (nothing happens elsewhere). */
export const setExportEnabled = (enabled: boolean): Promise<void> => invoke("set_export_enabled", { enabled });
/** Writes the view to the file the user picked (`body` from `packRequest`); answers with the path written. */
export const exportView = (body: Uint8Array<ArrayBuffer>): Promise<string> => invoke("export_view", body);
/** Puts the view on the system clipboard (`body` from `packRequest`). */
export const copyView = (body: Uint8Array<ArrayBuffer>): Promise<void> => invoke("copy_view", body);
export const takeOpenedFiles = (): Promise<string[]> => invoke("take_opened_files");

/** Dev builds measure the time from a key press to the drawn tile (`devTiming.ts`): this is called when a tile has arrived. */
export const hooks: { tileArrived?: () => void } = {};

/** The visible part of the image: `outW * outH * 4` bytes of RGBA, as the raw body of the response. */
export async function renderView(request: Omit<ViewRequestDto, "epoch">): Promise<Uint8ClampedArray<ArrayBuffer>> {
  const bytes = await invoke<ArrayBuffer>("render_view", { request: { ...request, epoch: EPOCH } });
  hooks.tileArrived?.();
  return new Uint8ClampedArray(bytes);
}

/** The visible part of the second image of a comparison, like `renderView`; it has its own request counter. */
export async function renderViewB(request: Omit<ViewRequestDto, "epoch">): Promise<Uint8ClampedArray<ArrayBuffer>> {
  return new Uint8ClampedArray(await invoke<ArrayBuffer>("render_view_b", { request: { ...request, epoch: EPOCH } }));
}

/**
 * The thumbnail of the file at `index` of the folder with the generation `folderGen`: pending (ask `requestThumbnails`, wait for
 * `thumbnail-ready`), failed or pixels. Rejects with `superseded` when the folder changed since `folderGen` was read.
 */
export async function thumbnail(index: number, folderGen: number): Promise<ThumbnailBytes> {
  return parseThumbnail(await invoke<ArrayBuffer>("thumbnail", { index, folderGen }));
}
