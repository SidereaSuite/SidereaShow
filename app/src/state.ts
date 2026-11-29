// The state of the window and the actions on it. Components read `state` and call these functions; the pure rules live in logic/.

import { reactive } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "./api";
import type { CommandId } from "./logic/commands";
import { createCoalescer, createLatest, createSerial } from "./logic/latest";
import { clampPanelWidth, panelWidthFromSetting, panelWidthToSetting } from "./logic/panel";
import { actualSize, clampPan, fitView, imagePixel, zoomAt, type Size, type View } from "./logic/viewport";
import type { ChannelName, DocumentDto, PatternName, PixelDto, SettingsDto, ViewStateDto } from "./types";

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

export interface HoverPixel {
  x: number;
  y: number;
  value: PixelDto | null;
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
  /** Which histogram the Stretch section plots. */
  histogramKind: "input" as "input" | "display",
  /** A problem while drawing (a view the renderer refused), shown in the status bar. */
  drawError: null as string | null,
});

const imageSize = (): Size | null => (state.doc ? { w: state.doc.image.width, h: state.doc.image.height } : null);

// ---- view --------------------------------------------------------------------------------------------------------------

function setView(view: View): void {
  const image = imageSize();
  state.view = image ? clampPan(view, state.box, image, state.dpr) : view;
  refreshHover();
}

export function fit(): void {
  const image = imageSize();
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
}

export function setDpr(dpr: number): void {
  state.dpr = dpr;
  if (state.fitted) fit();
}

// ---- hover and pixel read-out -------------------------------------------------------------------------------------------

/** The newest `render_view` request; a tile that comes back for an older one is dropped (ImageView.vue). */
export const renders = createLatest();

/** Where the pointer rests, in CSS pixels of the area; null when it is outside the window or has not moved yet. */
let lastPointer: { x: number; y: number } | null = null;

// Only one `pixel_at` runs at a time, and after it only the last position that arrived meanwhile.
const pixelReader = createCoalescer<{ x: number; y: number }>(async ({ x, y }) => {
  const generation = state.imageGeneration;
  const value = await api.pixelAt(x + 0.5, y + 0.5).catch(() => null);
  if (generation === state.imageGeneration && state.hover && state.hover.x === x && state.hover.y === y) state.hover = { x, y, value };
});

/** Where the pointer is, in CSS pixels of the area, or null when it left. Asks for the pixel value without piling up requests. */
export function hoverAt(point: { x: number; y: number } | null): void {
  lastPointer = point;
  const image = imageSize();
  const pixel = point && image ? imagePixel(state.view, image, point.x, point.y, state.dpr) : null;
  if (!pixel) {
    state.hover = null;
    return;
  }
  state.hover = { x: pixel.x, y: pixel.y, value: state.hover && state.hover.x === pixel.x && state.hover.y === pixel.y ? state.hover.value : null };
  pixelReader.push(pixel);
}

/** After the view moved under a resting pointer (a key, a button, Fit) the pixel under it is another one. */
function refreshHover(): void {
  if (lastPointer) hoverAt(lastPointer);
}

// ---- files -------------------------------------------------------------------------------------------------------------

function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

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
  state.hover = null;
  state.imageGeneration += 1;
  state.viewGeneration += 1;
  const sameSize = before && before.image.width === doc.image.width && before.image.height === doc.image.height;
  if (!keepView || !sameSize) fit();
  void showTitle();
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
  try {
    const doc = await api.openPath(path, token);
    if (!loads.isCurrent(token)) return;
    showDocument(doc, doc.path === state.doc?.path);
  } catch (error) {
    const message = api.errorText(error);
    if (!loads.isCurrent(token) || message === api.SUPERSEDED) return;
    state.error = { message, file: baseName(path) };
    state.doc = null;
    state.hover = null;
    state.imageGeneration += 1;
    void showTitle();
  } finally {
    if (loads.isCurrent(token)) state.loading = false;
  }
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

/** Another image HDU or another plane of a cube. Dragging the plane slider starts many of these; only the newest is shown. */
export async function selectImage(hdu: number, plane: number): Promise<void> {
  if (!state.doc) return;
  const token = loads.next();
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
}

/** The newest view change; the answer of an older one is dropped (the backend drops it as well). */
const viewChanges = createLatest();

/** Takes a view state the backend answered with: the controls, the status bar and the tile follow it. */
function applyView(view: ViewStateDto): void {
  if (!state.doc) return;
  state.doc.view = view;
  state.doc.image.channels = view.channels;
  state.viewGeneration += 1;
}

/** The view changes run one after the other, in the order they were made: two changes sent together could reach the backend swapped. */
const inOrder = createSerial();

/**
 * Changes how the image is shown. The controls follow at once (`optimistic`), so a second click right after the first reads the
 * state the first one made and not the stale one; the answer of the newest change then brings the real state, with the tile and the
 * histogram to match. If a change fails, the state is read again from the backend.
 */
function changeView(optimistic: (view: ViewStateDto) => void, change: () => Promise<ViewStateDto>): Promise<void> {
  if (!state.doc) return Promise.resolve();
  const token = viewChanges.next();
  optimistic(state.doc.view);
  const run = async (): Promise<void> => {
    try {
      const view = await change();
      if (viewChanges.isCurrent(token)) applyView(view);
    } catch (error) {
      const message = api.errorText(error);
      if (!viewChanges.isCurrent(token) || message === api.SUPERSEDED) return;
      state.drawError = message;
      const view = await api.getViewState().catch(() => null);
      if (view && viewChanges.isCurrent(token)) applyView(view);
    }
  };
  return inOrder(run);
}

export const setAuto = (on: boolean): Promise<void> =>
  changeView(
    (view) => (view.auto = on),
    () => api.setAutoStretch(on),
  );
export const setLinked = (on: boolean): Promise<void> =>
  changeView(
    (view) => (view.linked = on),
    () => api.setLinked(on),
  );
export const setChannel = (channel: ChannelName): Promise<void> =>
  changeView(
    (view) => (view.channel = channel),
    () => api.setChannelView(channel),
  );
export const setDebayer = (enabled: boolean, pattern?: PatternName): Promise<void> =>
  changeView(
    (view) => {
      if (pattern) view.debayer.pattern = pattern;
      view.debayer.enabled = enabled && view.debayer.pattern !== null;
    },
    () => api.setDebayer(enabled, pattern),
  );

/** Whether the image has colour planes: Linked and the channel view mean something only then. */
export const isColour = (): boolean => (state.doc?.view.channels ?? 1) === 3;

/** Whether the image is a mosaic with a pattern (from the header or picked): the Debayer switch of the toolbar. */
export const hasBayer = (): boolean => !!state.doc?.view.debayer.available && state.doc.view.debayer.pattern !== null;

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
}

/** Changes settings and writes them. `delayed` waits for a quiet moment first, for changes that come in streams (dragging the width). */
function saveSettings(patch: Partial<SettingsDto>, delayed = false): void {
  if (!settings) return;
  settings = { ...settings, ...patch };
  clearTimeout(saveTimer);
  const write = (): void => {
    if (settings) void api.setSettings(settings).catch((error) => (state.drawError = api.errorText(error)));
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

export function toggleSection(name: "stretch" | "header"): void {
  state.sections[name] = !state.sections[name];
  remember(STORE_SECTIONS, JSON.stringify(state.sections));
}

// ---- commands ----------------------------------------------------------------------------------------------------------

/** One command of the menu bar or the keys. */
export function runCommand(id: CommandId): void {
  switch (id) {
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
      togglePanel();
      break;
    case "toggleAuto":
      if (state.doc) void setAuto(!state.doc.view.auto);
      break;
    case "toggleLinked":
      if (state.doc && isColour()) void setLinked(!state.doc.view.linked);
      break;
    case "toggleDebayer":
      if (state.doc && hasBayer()) void setDebayer(!state.doc.view.debayer.enabled);
      break;
  }
}
