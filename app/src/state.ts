// The state of the window and the actions on it. Components read `state` and call these functions; the pure rules live in logic/.

import { markRaw, reactive } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "./api";
import { patternOf, type CommandId } from "./logic/commands";
import { baseName } from "./logic/export";
import { NO_IMAGE_IN_FOLDER } from "./logic/folderDrop";
import { movePinned, shiftPinned, togglePinned, uniquePins } from "./logic/header";
import { canOpenTileMenu, farthest, isCurrentGeneration, missing, stepTarget, type Step } from "./logic/filmstrip";
import { createCoalescer, createLatest } from "./logic/latest";
import {
  BLINK_DEFAULT_S,
  clampInterval,
  clampSize,
  createBlinker,
  escapeTarget,
  fitSize,
  paneSize,
  secondIndex,
  viewCentre as imageCentre,
  viewFromCentre,
  type Layout,
  type Slot,
} from "./logic/compare";
import { runExport } from "./exportView";
import { checkForUpdates, updates } from "./updater";
import { createPresentation } from "./logic/presentation";
import { redLightFromSetting, settingFromRedLight } from "./logic/theme";
import { showRedLight } from "./theme";
import { clampPanelWidth, panelWidthFromSetting, panelWidthToSetting } from "./logic/panel";
import { createViewControl, optimisticDebayer } from "./logic/viewChange";
import { actualSize, clampPan, fitView, imagePixel, zoomAt, type Size, type View } from "./logic/viewport";
import type { ChannelName, CompareDto, DocumentDto, FolderDto, HeaderDto, PatternName, PixelDto, SettingsDto, ThumbnailReadyDto, ViewStateDto } from "./types";

// Panel open and width live in settings.json of the app config folder (see "settings" below); only the folded sections stay here.
const STORE_SECTIONS = "show.panel.sections";

/** The file types the open dialog offers; the backend decides by content what it can read (show_io::supported_extension). */
const EXTENSIONS = ["fit", "fits", "fts", "fz", "xisf", "tif", "tiff", "png", "jpg", "jpeg"];

function remembered(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function remember(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Storage can be blocked; the panel then starts as the default next time.
  }
}

function rememberedSections(): { stretch: boolean; header: boolean } {
  try {
    const parsed: unknown = JSON.parse(remembered(STORE_SECTIONS) ?? "null");
    if (parsed && typeof parsed === "object") {
      const { stretch, header } = parsed as Record<string, unknown>;
      return { stretch: stretch !== false, header: header !== false };
    }
  } catch {
    // Not JSON: both sections start open.
  }
  return { stretch: true, header: true };
}

/** What the filmstrip knows of a thumbnail that is not pending: the pixels, or that the file could not be read. */
export type ThumbEntry = { state: "failed" } | { state: "ready"; width: number; height: number; rgba: Uint8ClampedArray<ArrayBuffer> };

/** The state of the comparison; see `state.compare`. */
export interface CompareState {
  on: boolean;
  layout: Layout;
  b: CompareDto | null;
  error: { message: string; file: string } | null;
  loading: boolean;
  /** A problem while drawing B (the status bar shows it next to the one of A). */
  drawError: string | null;
  shows: Slot;
  held: boolean;
  interval: number;
  generation: number;
  drawn: number;
}

export interface HoverPixel {
  x: number;
  y: number;
  value: PixelDto | null;
  slot: Slot;
}

export const state = reactive({
  doc: null as DocumentDto | null,
  /** A file is being opened; the previous image stays on screen meanwhile. */
  loading: false,
  /** The last open failed: what went wrong and with which file. */
  error: null as { message: string; file: string } | null,
  /** Counts up with every image shown (open, HDU or plane); a tile rendered for an older one is dropped. */
  imageGeneration: 0,
  /** Counts up with every change of how the image is shown (Auto, Linked, channel, Debayer): the tile and the histogram are made again. */
  viewGeneration: 0,
  view: { scale: 1, x: 0, y: 0 } as View,
  /** The view follows the size of the area (Fit) until the user zooms or drags. */
  fitted: true,
  box: { w: 0, h: 0 } as Size,
  dpr: typeof window === "undefined" ? 1 : window.devicePixelRatio || 1,
  hover: null as HoverPixel | null,
  /** A file is being dragged over the window. */
  dropping: false,
  panelOpen: true,
  /** Null: the default width of the CSS token --side. */
  panelWidth: null as number | null,
  sections: rememberedSections(),
  /** The header of the image on screen (cards and derived values); null without an image. */
  header: null as HeaderDto | null,
  /** The pinned header keys in pin order (`derived:<name>` for a derived value), from settings.json. */
  pinned: [] as string[],
  /** The info line on the image is on. */
  infoLine: false,
  /** Red Light is on: the interface is red on near-black (settings.json: `theme` is `redlight`); off follows the system. */
  redLight: false,
  /** Which histogram the Stretch section plots. */
  histogramKind: "input" as "input" | "display",
  /** A problem while drawing (a view the renderer refused), shown in the status bar. */
  drawError: null as string | null,
  /** The help pages cover the window (Help menu, the ? button, F1). */
  helpOpen: false,
  /** The About dialog is open (the App menu of the Mac, or the About button of the help). */
  aboutOpen: false,
  /** The files of the folder of the open file and the position of the current one; null before the first file. */
  folder: null as FolderDto | null,
  /** The thumbnails the window holds, by index into `folder.files` (only for the generation of `folder`). */
  thumbs: {} as Record<number, ThumbEntry>,
  /** The filmstrip is unfolded (settings.json: `filmstripOpen`). */
  filmstripOpen: true,
  /** The menu of a filmstrip tile is open: where, and for which file. */
  tileMenu: null as { x: number; y: number; index: number } | null,
  /** A short message that goes away by itself (a settings file that could not be written); it is no error of the image. */
  notice: null as string | null,
  /** The notice reports progress or success (neutral colour) rather than a problem (warning colour). */
  noticeNeutral: false,
  /** The comparison of two images (docs/design.md, "Vergleich"); `on` is off for the ordinary single view. */
  compare: {
    on: false,
    layout: "side",
    /** The second image (B) as the backend has it; null before it arrives and when it could not be read. */
    b: null,
    /** B could not be read: what went wrong and with which file (shown in the place of B). */
    error: null,
    /** B is being opened. */
    loading: false,
    drawError: null,
    /** Which image is visible while blinking. */
    shows: "a",
    /** The blinking is held (Space). */
    held: false,
    /** Seconds per image while blinking. */
    interval: BLINK_DEFAULT_S,
    /** Counts up with every image put in the second slot; the tile of B is drawn for one of them. */
    generation: 0,
    /** The generation whose tile has been drawn: blinking waits for it, so it never flashes an empty pane. */
    drawn: 0,
  } as CompareState,
});

const sizeOf = (image: { width: number; height: number }): Size => ({ w: image.width, h: image.height });

/** The size of the image of a slot, null when there is none. */
function slotImage(slot: Slot): Size | null {
  if (slot === "b") return state.compare.on && state.compare.b ? sizeOf(state.compare.b.image) : null;
  return state.doc ? sizeOf(state.doc.image) : null;
}

/** What Fit has to show: with a comparison both images whole (they sit on each other at the top-left pixel). */
function fitImage(): Size | null {
  const a = slotImage("a");
  return a ? fitSize(a, slotImage("b")) : null;
}

/** What panning keeps in reach: with a comparison the part both images have, so neither can be dragged out of the area. */
function clampImage(): Size | null {
  const a = slotImage("a");
  return a ? clampSize(a, slotImage("b")) : null;
}

// ---- view --------------------------------------------------------------------------------------------------------------

function setView(view: View): void {
  const image = clampImage();
  state.view = image ? clampPan(view, state.box, image, state.dpr) : view;
  refreshHover();
}

export function fit(): void {
  const image = fitImage();
  if (!image || state.box.w === 0) return;
  state.view = fitView(state.box, image, state.dpr);
  state.fitted = true;
  refreshHover();
}

export function showActualSize(): void {
  if (!state.doc) return;
  setView(actualSize(state.view, state.box));
  state.fitted = false;
}

/** Zooms by `factor` around a CSS position of the area (the centre when none is given). */
export function zoomBy(factor: number, at?: { x: number; y: number }): void {
  if (!state.doc) return;
  setView(zoomAt(state.view, factor, at?.x ?? state.box.w / 2, at?.y ?? state.box.h / 2));
  state.fitted = false;
}

export function panTo(x: number, y: number): void {
  if (!state.doc) return;
  setView({ ...state.view, x, y });
  state.fitted = false;
}

export function setBox(box: Size): void {
  state.box = box;
  if (state.fitted) fit();
  // A zoomed view in a smaller area (leaving the presentation) must keep a part of the image in reach.
  else if (state.doc) setView(state.view);
}

/** The size of the whole image area; the pane the images are drawn in follows from it and from the layout of the comparison. */
let full: Size = { w: 0, h: 0 };
/** The layout the box was last made for: null for the single view. */
let appliedLayout: Layout | null = null;

/** The window reports the size of the whole image area (CSS pixels). */
export function setFullSize(size: Size): void {
  full = size;
  applyBox();
}

/**
 * Sets the box (the size of one pane) from the area and the layout. A change of layout keeps the image point in the middle of the pane
 * where it was (or fits again, when the view is fitted); a plain resize of the window behaves as it does without a comparison.
 */
function applyBox(): void {
  const layout = state.compare.on ? state.compare.layout : null;
  const box = paneSize(full, layout);
  if (layout === appliedLayout || full.w === 0) {
    appliedLayout = layout;
    setBox(box);
    return;
  }
  appliedLayout = layout;
  const centre = imageCentre(state.view, state.box, state.dpr);
  state.box = box;
  if (state.fitted) fit();
  else if (state.doc) setView(viewFromCentre(centre, state.view.scale, box, state.dpr));
}

export function setDpr(dpr: number): void {
  state.dpr = dpr;
  if (state.fitted) fit();
}

// ---- hover and pixel read-out -------------------------------------------------------------------------------------------

/** The newest `render_view` request; a tile that comes back for an older one is dropped (ImageView.vue). */
export const renders = createLatest();
/** The newest `render_view_b` request (the second image of a comparison counts apart from the first). */
export const rendersB = createLatest();

/** Where the pointer rests, in CSS pixels of the area; null when it is outside the window or has not moved yet. */
let lastPointer: { x: number; y: number } | null = null;

/** The slot the pointer last pointed at, for a refresh after the view moved under it. */
let lastSlot: Slot | undefined;

// Only one `pixel_at` runs at a time, and after it only the last position that arrived meanwhile.
const pixelReader = createCoalescer<{ x: number; y: number; slot: Slot }>(async ({ x, y, slot }) => {
  const generation = state.imageGeneration;
  const secondGeneration = state.compare.generation;
  const viewGeneration = state.viewGeneration;
  const value = await (slot === "b" ? api.pixelAtB : api.pixelAt)(x + 0.5, y + 0.5).catch(() => null);
  const current = state.hover;
  // An answer that was asked for before a view change (Debayer) is of the old view: the new one is on its way.
  if (generation === state.imageGeneration && secondGeneration === state.compare.generation && viewGeneration === state.viewGeneration && current && current.x === x && current.y === y && current.slot === slot) {
    state.hover = { x, y, value, slot };
  }
});

/** The image the pointer reads: with a comparison the one in the pane it is over, while blinking the visible one; A without one. */
function hoverSlot(slot: Slot | undefined): Slot {
  if (!state.compare.on) return "a";
  return state.compare.layout === "blink" ? state.compare.shows : (slot ?? "a");
}

/**
 * Where the pointer is, in CSS pixels of its pane, or null when it left; `slot` is the pane (side by side). Asks for the pixel value
 * without piling up requests.
 */
export function hoverAt(point: { x: number; y: number } | null, slot?: Slot): void {
  lastPointer = point;
  lastSlot = slot;
  const target = hoverSlot(slot);
  const image = slotImage(target);
  const pixel = point && image ? imagePixel(state.view, image, point.x, point.y, state.dpr) : null;
  if (!pixel) {
    state.hover = null;
    return;
  }
  const same = state.hover && state.hover.x === pixel.x && state.hover.y === pixel.y && state.hover.slot === target;
  state.hover = { x: pixel.x, y: pixel.y, slot: target, value: same && state.hover ? state.hover.value : null };
  pixelReader.push({ ...pixel, slot: target });
}

/** After the view moved under a resting pointer (a key, a button, Fit) the pixel under it is another one. */
function refreshHover(): void {
  if (lastPointer) hoverAt(lastPointer, lastSlot);
}

// ---- files -------------------------------------------------------------------------------------------------------------

async function showTitle(): Promise<void> {
  try {
    await getCurrentWindow().setTitle(state.doc ? `${state.doc.fileName} — Siderea Show` : "Siderea Show");
  } catch {
    // Not running inside Tauri.
  }
}

function showDocument(doc: DocumentDto, keepView: boolean): void {
  const before = state.doc;
  state.doc = doc;
  state.error = null;
  selectParked = null;
  state.hover = null;
  state.imageGeneration += 1;
  state.viewGeneration += 1;
  const sameSize = before && before.image.width === doc.image.width && before.image.height === doc.image.height;
  if (!keepView || !sameSize) fit();
  void showTitle();
  void loadHeader();
}

/** The newest header request; the header of a file that has been replaced meanwhile is dropped. */
const headers = createLatest();

/** Asks for the header of the image on screen. The panel keeps the old rows until the new ones are there. */
async function loadHeader(): Promise<void> {
  const token = headers.next();
  try {
    const header = await api.getHeader();
    if (!headers.isCurrent(token)) return;
    // The backend answers for the image it holds now, which may already be a newer one than the window shows: that answer is dropped
    // (the newer image asks for its own). The header is read-only data of a few hundred cards: no reason to make it deeply reactive.
    if (header && (!state.doc || header.path !== state.doc.path || header.hdu.index !== state.doc.hdu)) return;
    state.header = header ? markRaw(header) : null;
  } catch {
    // Not running inside Tauri, or the image went away: no header rather than a stale one.
    if (headers.isCurrent(token)) state.header = null;
  }
}

/** The newest open or select; the answer of an older one is dropped, as the backend does not install it either. */
const loads = createLatest();

/**
 * Opens a file. A failure shows the error state; the app never goes down with a bad file. After an error the window shows no
 * document, although the session may still hold the previous image (it stays open when an open fails).
 */
export async function openFile(path: string): Promise<void> {
  const token = loads.next();
  state.loading = true;
  browsingTo = null;
  indexPending = null;
  try {
    const doc = await api.openPath(path, token);
    if (!loads.isCurrent(token)) {
      // The backend arrived at this file anyway (the answer was overtaken only in the window): its folder may not be the one shown.
      void refreshFolder();
      return;
    }
    showDocument(doc, doc.path === state.doc?.path);
    void refreshFolder();
  } catch (error) {
    const message = api.errorText(error);
    if (!loads.isCurrent(token) || message === api.SUPERSEDED) return;
    // A folder without an image is not a broken file: the image on screen stays, the folder position did not move.
    if (message === NO_IMAGE_IN_FOLDER && state.doc) {
      showNotice(message);
      keptByOpen = token;
      resumeSelection();
      return;
    }
    showFailure(message, baseName(path));
    // The backend moved to the folder of this file all the same, so browsing goes on from here.
    void refreshFolder();
  } finally {
    if (loads.isCurrent(token)) state.loading = false;
  }
}

/** The error state of the image area. The session may still hold the previous image, the window shows none. */
function showFailure(message: string, file: string): void {
  state.error = { message, file };
  state.doc = null;
  headers.next();
  state.header = null;
  state.hover = null;
  state.imageGeneration += 1;
  void showTitle();
}

// ---- folder and filmstrip ----------------------------------------------------------------------------------------------

/** Most thumbnails the window holds; the ones farthest from the tiles in view go first. */
const THUMBS_KEPT = 400;

/** The indices of the folder (this generation) whose thumbnail has been read from the backend once; the event follows for a pending one. */
let read = new Set<number>();
/** The range last sent to the backend: the same one is not sent twice in a row. */
let lastAsked: { gen: number; start: number; end: number } | null = null;
/** The middle of the tiles in view: the thumbnails far from it are let go first. */
let viewCentre: number | null = null;
/** The position of a file that is being opened from the folder: until it is there, a folder read must not move the position back. */
let browsingTo: number | null = null;
/** The newest `folder` read; an older answer is dropped. */
const folderReads = createLatest();

/** Forgets what is known of the thumbnails (the folder is another one). */
export function resetThumbnails(): void {
  state.thumbs = {};
  read = new Set();
  lastAsked = null;
  viewCentre = null;
}

/** Reads the folder of the open file. Another generation means another list: the thumbnails of the old one are dropped. */
export async function refreshFolder(): Promise<void> {
  const token = folderReads.next();
  try {
    const folder = await api.folder();
    if (!folderReads.isCurrent(token)) return;
    if (folder.folderGen !== state.folder?.folderGen) resetThumbnails();
    // The list of a big folder is read-only data: no reason to make it deeply reactive.
    state.folder = { ...folder, index: browsingTo ?? folder.index, files: markRaw(folder.files) };
  } catch {
    // Not running inside Tauri: no folder, no filmstrip.
  }
}

/** At most one `open_index` is on its way; the position a later key press asked for waits here (only the latest counts). */
let indexBusy = false;
let indexPending: number | null = null;

/**
 * The file at `index` of the folder. The position moves at once (the strip shows it, the next key press goes on from it); the file
 * follows. A key that is held does not start a decode per repeat: while one request is on its way only the latest position is kept, and it
 * is sent when the answer is there.
 */
async function openIndex(index: number): Promise<void> {
  const folder = state.folder;
  if (!folder?.files[index]) return;
  folder.index = index;
  browsingTo = index;
  if (indexBusy) {
    indexPending = index;
    return;
  }
  indexBusy = true;
  try {
    let target: number | null = index;
    while (target !== null) {
      await loadIndex(target);
      target = indexPending;
      indexPending = null;
    }
  } finally {
    indexBusy = false;
    browsingTo = null;
  }
}

/** One `open_index`. */
async function loadIndex(index: number): Promise<void> {
  const folder = state.folder;
  const entry = folder?.files[index];
  if (!folder || !entry) return;
  const token = loads.next();
  state.loading = true;
  try {
    const doc = await api.openIndex(index, folder.folderGen, token);
    // Frames of one night have one size: the view (zoom, position) stays, so a star can be followed from frame to frame.
    if (loads.isCurrent(token)) showDocument(doc, true);
  } catch (error) {
    const message = api.errorText(error);
    if (!loads.isCurrent(token)) return;
    // "superseded" for a request that is still the newest means the folder is another one by now: read it again.
    if (message === api.SUPERSEDED) void refreshFolder();
    // The backend moved to this file although it could not show it: the position stays, and the next key goes on from here.
    else showFailure(message, entry.fileName);
  } finally {
    if (loads.isCurrent(token)) state.loading = false;
  }
}

/** Opens the file of a tile of the filmstrip (a click). */
export const openFolderFile = (index: number): Promise<void> => openIndex(index);

/** The files before and after the current one (the arrow keys, Home and End); nothing happens at the ends. */
function browse(step: Step): void {
  const folder = state.folder;
  if (!folder) return;
  const target = stepTarget(step, folder.index, folder.files.length);
  if (target !== null) void openIndex(target);
}

/**
 * Asks for the thumbnails of the tiles `[start, end)`. The range goes to the backend whenever it differs from the last one sent, and
 * the backend puts it in front of everything asked before: tiles that come back into view are made first, not after what was
 * scrolled past. A tile that has a thumbnail is not asked for; one that failed is (the backend retries a failure that was only a read
 * problem). What the backend had made before is not announced again, so a tile is read once when it is first asked for.
 */
export function requestThumbnailRange(start: number, end: number): void {
  const folder = state.folder;
  if (!folder) return;
  const gen = folder.folderGen;
  const from = Math.max(0, start);
  const to = Math.min(end, folder.files.length);
  viewCentre = (from + to) >> 1;
  const wanted = missing(from, to, (i) => state.thumbs[i]?.state === "ready");
  const first = wanted[0];
  const last = wanted[wanted.length - 1];
  if (first === undefined || last === undefined) return;
  if (lastAsked && lastAsked.gen === gen && lastAsked.start === first && lastAsked.end === last + 1) return;
  lastAsked = { gen, start: first, end: last + 1 };
  const toRead = wanted.filter((i) => !read.has(i));
  for (const i of toRead) read.add(i);
  api
    .requestThumbnails(first, last + 1, gen)
    .then(() => {
      if (state.folder?.folderGen === gen) for (const i of toRead) void takeThumbnail(i, gen);
    })
    .catch((error) => {
      // Not asked after all: the next scroll may ask again.
      for (const i of toRead) read.delete(i);
      lastAsked = null;
      folderChanged(error);
    });
}

/** The backend refused a call for a folder generation that is gone: read the folder again. */
function folderChanged(error: unknown): void {
  if (api.errorText(error) === api.SUPERSEDED) void refreshFolder();
}

/** Reads one thumbnail from the backend. Pending stays unknown (the event follows); an answer for a folder that has changed meanwhile is dropped. */
async function takeThumbnail(index: number, gen: number): Promise<void> {
  try {
    const thumb = await api.thumbnail(index, gen);
    if (state.folder?.folderGen !== gen || thumb.state === "pending" || state.thumbs[index]?.state === "ready") return;
    if (thumb.state === "failed") markFailed(index);
    else {
      state.thumbs[index] = markRaw({ state: "ready", width: thumb.width, height: thumb.height, rgba: thumb.rgba });
      letGoOfFarThumbnails();
    }
  } catch (error) {
    folderChanged(error);
  }
}

/** A tile that failed is shown with the error marker, and asked for again when it is next in view. */
function markFailed(index: number): void {
  state.thumbs[index] = { state: "failed" };
  read.delete(index);
}

/** The event `thumbnail-ready`: a thumbnail of the folder generation the window knows is made, or failed. */
export function thumbnailReady(event: ThumbnailReadyDto): void {
  const folder = state.folder;
  if (!folder || !isCurrentGeneration(event.folderGen, folder.folderGen) || event.index < 0 || event.index >= folder.files.length) return;
  if (event.failed) markFailed(event.index);
  else void takeThumbnail(event.index, folder.folderGen);
}

/** Keeps the thumbnails nearest to the tiles in view (to the current file while nothing has been asked for yet). */
function letGoOfFarThumbnails(): void {
  const held = Object.keys(state.thumbs).map(Number);
  for (const index of farthest(held, viewCentre ?? state.folder?.index ?? 0, THUMBS_KEPT)) {
    delete state.thumbs[index];
    read.delete(index);
  }
}

export function toggleFilmstrip(): void {
  state.filmstripOpen = !state.filmstripOpen;
  saveSettings({ filmstripOpen: state.filmstripOpen });
}

// ---- presentation ------------------------------------------------------------------------------------------------------

/** The full-screen presentation: `presentation.view.on` hides the chrome, `.bar` shows the bar with the position and Exit. */
export const presentation = createPresentation({
  window: { isFullscreen: () => getCurrentWindow().isFullscreen(), setFullscreen: (on) => getCurrentWindow().setFullscreen(on) },
  canPresent: () => state.doc !== null,
  fail: (message) => (state.drawError = message),
});

/** Follows the window out of full screen when the system does it (the green button, Ctrl+Cmd+F, F11): every resize is checked. */
export async function watchFullscreen(): Promise<UnlistenFn | undefined> {
  try {
    return await getCurrentWindow().onResized(() => void presentation.syncWithWindow());
  } catch {
    // Not running inside Tauri.
    return undefined;
  }
}

// ---- comparison --------------------------------------------------------------------------------------------------------

/** The newest `compare_open` or `compare_close`; the answer of an older one is dropped, as the backend does not install it either. */
const secondLoads = createLatest();

/** Flips the visible image while blinking. */
function flip(): void {
  state.compare.shows = state.compare.shows === "a" ? "b" : "a";
  // The pointer now rests on the other image.
  refreshHover();
}

const blinker = createBlinker(flip);

/** Makes the blink timer match the state: it runs only while blinking, not held, and with the second image drawn. */
function syncBlink(): void {
  const c = state.compare;
  blinker.sync(c.on && c.layout === "blink" && !c.held && c.b !== null && c.drawn === c.generation, c.interval);
}

/** The tile of the second image for `generation` is on the screen: blinking may begin. A tile of an image that has been replaced is ignored. */
export function markSecondDrawn(generation: number): void {
  if (generation !== state.compare.generation) return;
  state.compare.drawn = generation;
  syncBlink();
}

/** Takes up a layout: blinking starts with A and not held. */
function useLayout(layout: Layout): void {
  const c = state.compare;
  c.on = true;
  c.layout = layout;
  c.shows = "a";
  c.held = false;
  applyBox();
  syncBlink();
  refreshHover();
}

/** After the second image arrived or went: Fit follows the sizes of both. */
function refit(): void {
  if (state.fitted) fit();
  else if (state.doc) setView(state.view);
}

/** Opens a file as the second image. The first image and its view stay; a file that cannot be read shows its error in the place of B. */
async function loadSecond(index: number): Promise<void> {
  const folder = state.folder;
  const entry = folder?.files[index];
  if (!folder || !entry) return;
  const token = secondLoads.next();
  const c = state.compare;
  c.loading = true;
  try {
    const b = await api.compareOpen(index, folder.folderGen, token);
    if (!secondLoads.isCurrent(token)) return;
    c.b = b;
    c.error = null;
    c.drawError = null;
    c.generation += 1;
    refit();
    syncBlink();
  } catch (error) {
    // "superseded" for a request that is still the newest means the folder is another one by now: the position means nothing.
    const message = api.errorText(error) === api.SUPERSEDED && secondLoads.isCurrent(token) ? "The folder changed. Choose the second image again." : api.errorText(error);
    if (!secondLoads.isCurrent(token) || message === api.SUPERSEDED) return;
    c.b = null;
    c.drawError = null;
    c.error = { message, file: entry.fileName };
    refit();
    syncBlink();
  } finally {
    if (secondLoads.isCurrent(token)) c.loading = false;
  }
}

/** Starts the comparison in `layout`; the second image is `index` of the folder, by default the one after the current file. */
async function startCompare(layout: Layout, index?: number): Promise<void> {
  if (!state.doc) return;
  const folder = state.folder;
  const target = index ?? secondIndex(folder?.index ?? 0, folder?.files.length ?? 0);
  const entry = target === null ? undefined : folder?.files[target];
  if (target === null || !entry) {
    showNotice("Compare needs a second image: this folder has only one file.");
    return;
  }
  useLayout(layout);
  await loadSecond(target);
}

/** The comparison on or off (C, the Compare button, the View menu). */
export function toggleCompare(): void {
  if (state.compare.on) leaveCompare();
  else void startCompare("side");
}

/** Blinking on or off (B): without a comparison it starts one that blinks, with one it changes between blinking and side by side. */
export function toggleBlink(): void {
  if (!state.compare.on) void startCompare("blink");
  else setCompareLayout(state.compare.layout === "blink" ? "side" : "blink");
}

/** Side by side or blinking. */
export function setCompareLayout(layout: Layout): void {
  if (!state.compare.on || layout === state.compare.layout) return;
  useLayout(layout);
}

/** Holds the blinking, or lets it go on (Space); nothing outside blinking. */
export function holdBlink(): void {
  const c = state.compare;
  if (!c.on || c.layout !== "blink") return;
  c.held = !c.held;
  syncBlink();
}

/** Whether Space means something right now: only while blinking, so a button that has the focus keeps its Space otherwise. */
export const blinkActive = (): boolean => state.compare.on && state.compare.layout === "blink";

/** Time per image of the blink in seconds, kept within 0.5 and 2. */
export function setBlinkInterval(seconds: number): void {
  state.compare.interval = clampInterval(seconds);
  syncBlink();
}

/** Ends the comparison: one image again, the second slot of the backend is emptied (Esc, C, Exit). */
export function leaveCompare(): void {
  const c = state.compare;
  if (!c.on) return;
  c.on = false;
  c.b = null;
  c.error = null;
  c.loading = false;
  c.drawError = null;
  c.shows = "a";
  c.held = false;
  const token = secondLoads.next();
  void api.compareClose(token).catch(() => undefined);
  // The compare bar goes with the comparison, possibly under the pointer, which then never reports that it left: the bar of the
  // presentation must not stay held for good.
  presentation.hold(false);
  applyBox();
  syncBlink();
  refreshHover();
}

/** Opens the menu of a tile at a position of the window; not for the tile of the first image. */
export function openTileMenu(index: number, x: number, y: number): void {
  if (!canOpenTileMenu(index, state.folder?.index ?? -1)) return;
  state.tileMenu = { x, y, index };
}

export function closeTileMenu(): void {
  state.tileMenu = null;
}

/** The file at `index` of the folder becomes the second image (Shift+Enter, the tile menu, Option+click on the Mac); it starts the comparison when there is none. */
export async function setCompareImage(index: number): Promise<void> {
  const entry = state.folder?.files[index];
  // The first image compared with itself shows nothing: the menu does not offer it, and the other ways to choose are ignored too.
  if (!state.doc || !entry || index === state.folder?.index) return;
  if (state.compare.on) await loadSecond(index);
  else await startCompare("side", index);
}

// ---- notice ------------------------------------------------------------------------------------------------------------

let noticeTimer: ReturnType<typeof setTimeout> | undefined;

/** A short message in the status bar that goes away by itself: for what is no problem of the image (a settings file that could not be written). */
export function showNotice(text: string, ms = 8000, neutral = false): void {
  state.notice = text;
  state.noticeNeutral = neutral;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => (state.notice = null), ms);
}

/** The open dialog (Cmd/Ctrl+O, the Open button, File > Open). */
export async function openDialog(): Promise<void> {
  let picked: string | null = null;
  try {
    picked = await open({ multiple: false, directory: false, filters: [{ name: "Images", extensions: EXTENSIONS }] });
  } catch {
    return;
  }
  if (picked) await openFile(picked);
}

/** At most one `select_hdu` is on its way; the plane a later slider step asked for waits here (only the latest counts). */
let selectBusy = false;
let selectPending: { hdu: number; plane: number } | null = null;
/** The plane a slider step waited for when an open began; given back if that open ends with the image kept (see `resumeSelection`). */
let selectParked: { path: string; hdu: number; plane: number } | null = null;
/** The token of the last open that ended in a folder without an image: the image stayed, so a plane of it is still wanted. */
let keptByOpen: number | null = null;

/** Sends the waiting plane again when the open that took it away ended without replacing the image. */
function resumeSelection(): void {
  const parked = selectParked;
  selectParked = null;
  if (parked && state.doc?.path === parked.path) void selectImage(parked.hdu, parked.plane);
}

/**
 * Another image HDU or another plane of a cube. Dragging the plane slider asks for every plane it passes, and each one is a full decode,
 * so while one request is on its way only the latest wish is kept and sent when the answer is there (as `openIndex` does for a held key).
 */
export async function selectImage(hdu: number, plane: number): Promise<void> {
  if (!state.doc) return;
  selectParked = null;
  if (selectBusy) {
    selectPending = { hdu, plane };
    return;
  }
  selectBusy = true;
  const path = state.doc.path;
  try {
    let target: { hdu: number; plane: number } | null = { hdu, plane };
    while (target) {
      const token = await loadSelection(target.hdu, target.plane);
      // Another file came on screen meanwhile, or another open or step has begun (it took a newer token): a plane of the old file is not
      // wanted any more, and sent now it would make the backend drop that newer request. An open that ended with the image kept (a
      // folder without an image) is no such reason; one that is still on its way may yet end like that, so the plane waits aside.
      const onScreen = state.doc?.path === path;
      const overtaken = !loads.isCurrent(token) && !(keptByOpen !== null && loads.isCurrent(keptByOpen));
      target = onScreen && !overtaken ? selectPending : null;
      if (onScreen && overtaken && selectPending) selectParked = { path, ...selectPending };
      selectPending = null;
    }
  } finally {
    selectBusy = false;
    selectPending = null;
  }
}

/** One `select_hdu`; answers its token (`loads.isCurrent(token)`: nothing newer has been asked since). */
async function loadSelection(hdu: number, plane: number): Promise<number> {
  const token = loads.next();
  if (!state.doc) return token;
  state.loading = true;
  try {
    const doc = await api.selectHdu(hdu, plane, token);
    if (loads.isCurrent(token)) showDocument(doc, true);
  } catch (error) {
    const message = api.errorText(error);
    // The previous image stays; the problem shows where draw problems show.
    if (loads.isCurrent(token) && message !== api.SUPERSEDED) state.drawError = message;
  } finally {
    if (loads.isCurrent(token)) state.loading = false;
  }
  return token;
}

/** Takes a view state the backend answered with: the controls, the status bar and the tile follow it. */
function applyView(view: ViewStateDto): void {
  if (!state.doc) return;
  state.doc.view = view;
  state.doc.image.channels = view.channels;
  // Debayer changes the second image too: the status bar tells its colour from here.
  if (state.compare.b && view.compareChannels !== null) state.compare.b.image.channels = view.compareChannels;
  state.viewGeneration += 1;
  refreshHover();
}

const views = createViewControl({
  current: () => state.doc?.view ?? null,
  apply: applyView,
  fail: (message) => (state.drawError = message),
  reread: () => api.getViewState(),
  errorText: api.errorText,
  superseded: api.SUPERSEDED,
});

export const setAuto = (on: boolean): Promise<void> =>
  views.change(
    (view) => (view.auto = on),
    () => api.setAutoStretch(on),
  );
export const setLinked = (on: boolean): Promise<void> =>
  views.change(
    (view) => (view.linked = on),
    () => api.setLinked(on),
  );
export const setChannel = (channel: ChannelName): Promise<void> =>
  views.change(
    (view) => (view.channel = channel),
    () => api.setChannelView(channel),
  );
export const setDebayer = (enabled: boolean, pattern?: PatternName): Promise<void> =>
  views.change(
    (view) => optimisticDebayer(view, enabled, pattern),
    () => api.setDebayer(enabled, pattern),
  );

/** Whether the image has colour planes: Linked and the channel view mean something only then. */
export const isColour = (): boolean => (state.doc?.view.channels ?? 1) === 3;

/** Whether the image is a mosaic with a pattern (from the header or picked): the Debayer switch of the toolbar. */
export const hasBayer = (): boolean => !!state.doc?.view.debayer.available && state.doc.view.debayer.pattern !== null;

/** Registers this page load with the backend (`api.registerPage`) and says in the image area when that did not work. */
export async function registerThisPage(): Promise<void> {
  if ((await api.registerPage()) || !isTauri()) return;
  // Without an epoch every request of this page ranks below the one of the page it replaced and is dropped as superseded: a window
  // that shows nothing and says nothing would be the alternative.
  state.error = { message: "The window could not reach the app, so no file can be opened. Close Siderea Show and open it again.", file: "" };
}

// ---- settings ----------------------------------------------------------------------------------------------------------

/** The settings as last read from or written to settings.json; a change patches it and writes the whole thing. */
let settings: SettingsDto | null = null;
let saveTimer: ReturnType<typeof setTimeout> | undefined;

/** Reads settings.json (missing or broken gives the defaults, the backend sees to that) and applies it. Call before the first paint. */
export async function loadSettings(): Promise<void> {
  try {
    settings = await api.getSettings();
  } catch {
    // Not running inside Tauri (a plain browser during UI work): the window keeps its built-in defaults and saves nothing.
    return;
  }
  state.panelOpen = settings.panelOpen;
  state.panelWidth = panelWidthFromSetting(settings.panelWidth);
  state.pinned = uniquePins(settings.pinned);
  state.infoLine = settings.infoLine;
  state.filmstripOpen = settings.filmstripOpen;
  state.redLight = redLightFromSetting(settings.theme);
  showRedLight(state.redLight);
}

/** Changes settings and writes them. `delayed` waits for a quiet moment first, for changes that come in streams (dragging the width). */
function saveSettings(patch: Partial<SettingsDto>, delayed = false): void {
  if (!settings) return;
  settings = { ...settings, ...patch };
  clearTimeout(saveTimer);
  const write = (): void => {
    if (settings) void api.setSettings(settings).catch((error) => showNotice(api.errorText(error)));
  };
  if (delayed) saveTimer = setTimeout(write, 300);
  else write();
}

// ---- panel -------------------------------------------------------------------------------------------------------------

export function togglePanel(): void {
  state.panelOpen = !state.panelOpen;
  saveSettings({ panelOpen: state.panelOpen });
}

/** A dragged width; null puts the default back. */
export function setPanelWidth(width: number | null): void {
  state.panelWidth = width === null ? null : clampPanelWidth(width);
  saveSettings({ panelWidth: panelWidthToSetting(state.panelWidth) }, true);
}

// ---- header pins and info line -----------------------------------------------------------------------------------------

/** Pins or unpins a header key (or `derived:<name>`); the pins are global and stay for the next start. */
export function togglePin(key: string): void {
  setPinned(togglePinned(state.pinned, key));
}

/** Moves the pin at `from` before the pin at `before` (a drag in the Pinned group). */
export function movePin(from: number, before: number): void {
  setPinned(movePinned(state.pinned, from, before));
}

/** Moves a pin one place up or down among the pins `visible` on screen (Alt+arrows on a focused pinned row). */
export function shiftPin(key: string, delta: -1 | 1, visible: readonly string[]): void {
  setPinned(shiftPinned(state.pinned, key, delta, visible));
}

function setPinned(pinned: string[]): void {
  state.pinned = pinned;
  saveSettings({ pinned });
}

/** Tells the user that a copy did not work: the clipboard can be refused by the web view (no permission, no focus). */
export function clipboardFailed(): void {
  state.drawError = "Could not copy to the clipboard.";
}

export function toggleInfoLine(): void {
  state.infoLine = !state.infoLine;
  saveSettings({ infoLine: state.infoLine });
}

/** Red Light on or off; the choice stays for the next start (`theme` of the settings, "system" when off). */
export function toggleRedLight(): void {
  state.redLight = !state.redLight;
  showRedLight(state.redLight);
  saveSettings({ theme: settingFromRedLight(state.redLight) });
}

export function toggleSection(name: "stretch" | "header"): void {
  state.sections[name] = !state.sections[name];
  remember(STORE_SECTIONS, JSON.stringify(state.sections));
}

// ---- commands ----------------------------------------------------------------------------------------------------------

/** The help, the About dialog or the dialog of a new version covers the window. */
export const overlayOpen = (): boolean => state.helpOpen || state.aboutOpen || updates.state.update !== null;

/**
 * Whether the dialog of a new version is on screen. About always has the window first. A version that the check at the start found
 * also waits for the help; one that Check for Updates… found shows above it: on Windows and Linux About is opened from the help, which
 * stays open under it, so waiting would leave the user at the help page with no sign that a version was found.
 */
export const updateDialogVisible = (): boolean =>
  updates.state.update !== null && !state.aboutOpen && (!state.helpOpen || updates.state.offeredManually);

const CHECKING = "Checking for updates…";

/** Check for Updates… of the menu bar: asks at once and says in the status bar what came of it (a new version opens its dialog instead). */
async function checkForUpdatesFromMenu(): Promise<void> {
  // A check that already runs (the one at the start, or an earlier click) answers for itself; a second click starts nothing.
  if (updates.state.checking) return;
  // A slow network must not look like a menu item that did nothing.
  showNotice(CHECKING, 35_000, true);
  await checkForUpdates();
  const note = updates.state.note;
  if (note) showNotice(note.text, 8000, !note.failure);
  // Only its own notice goes: another one that appeared meanwhile (a settings file that could not be written) stays.
  else if (state.notice === CHECKING) state.notice = null;
}

/** One command of the menu bar or the keys. */
export function runCommand(id: CommandId): void {
  // The help, the About dialog and the dialog of a new version sit above the window: what lies under them is not operated through the keys or the menu bar.
  // Check for Updates… also works from there (its answer shows in About, or the dialog of a new version waits for them), but not
  // while that dialog is open.
  const passes = id === "help" || id === "about" || (id === "checkForUpdates" && updates.state.update === null);
  if (overlayOpen() && !passes) return;
  switch (id) {
    case "help":
      state.helpOpen = true;
      break;
    case "about":
      state.aboutOpen = true;
      break;
    case "checkForUpdates":
      void checkForUpdatesFromMenu();
      break;
    case "open":
      void openDialog();
      break;
    case "zoomFit":
      fit();
      break;
    case "zoomActual":
      showActualSize();
      break;
    case "zoomIn":
      zoomBy(1.25);
      break;
    case "zoomOut":
      zoomBy(1 / 1.25);
      break;
    case "togglePanel":
      // The panel is hidden for the presentation: a key now would change the setting where nobody sees it.
      if (!presentation.view.on) togglePanel();
      break;
    case "present":
      void presentation.toggle();
      break;
    case "leavePresent": {
      // Esc closes the innermost thing first (the help and About took it above already): the comparison, then the presentation.
      const target = escapeTarget({ overlay: overlayOpen(), menu: state.tileMenu !== null, compare: state.compare.on, presenting: presentation.view.on });
      if (target === "menu") closeTileMenu();
      else if (target === "compare") leaveCompare();
      else if (target === "presentation") void presentation.leave();
      break;
    }
    case "toggleCompare":
      toggleCompare();
      break;
    case "toggleBlink":
      toggleBlink();
      break;
    case "holdBlink":
      holdBlink();
      break;
    case "toggleAuto":
      if (state.doc) void setAuto(!state.doc.view.auto);
      break;
    case "toggleLinked":
      if (state.doc && isColour() && state.doc.view.auto) void setLinked(!state.doc.view.linked);
      break;
    case "toggleInfoLine":
      toggleInfoLine();
      break;
    case "toggleRedLight":
      toggleRedLight();
      break;
    case "exportPng":
      void runExport("png");
      break;
    case "exportJpeg":
      void runExport("jpeg");
      break;
    case "copyView":
      void runExport("copy");
      break;
    case "toggleDebayer":
      if (state.doc && hasBayer()) void setDebayer(!state.doc.view.debayer.enabled);
      break;
    case "previous":
    case "next":
    case "first":
    case "last":
      browse(id);
      break;
    default: {
      // A pattern from the View menu, for a frame the header does not call Bayer.
      const pattern = patternOf(id);
      if (pattern && state.doc) void setDebayer(true, pattern);
    }
  }
}
