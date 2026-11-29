// The state of the window and the actions on it. Components read `state` and call these functions; the pure rules live in logic/.

import { reactive } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import * as api from "./api";
import type { CommandId } from "./logic/commands";
import { parseStoredWidth, clampPanelWidth } from "./logic/panel";
import { actualSize, clampPan, fitView, imagePixel, zoomAt, type Size, type View } from "./logic/viewport";
import type { DocumentDto, PixelDto, StretchModeName } from "./types";

const STORE_PANEL_WIDTH = "show.panel.width";
const STORE_PANEL_OPEN = "show.panel.open";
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
  /** Counts up with every stretch change. */
  stretchGeneration: 0,
  view: { scale: 1, x: 0, y: 0 } as View,
  /** The view follows the size of the area (Fit) until the user zooms or drags. */
  fitted: true,
  box: { w: 0, h: 0 } as Size,
  dpr: typeof window === "undefined" ? 1 : window.devicePixelRatio || 1,
  hover: null as HoverPixel | null,
  /** A file is being dragged over the window. */
  dropping: false,
  panelOpen: remembered(STORE_PANEL_OPEN) !== "0",
  /** Null: the default width of the CSS token --side. */
  panelWidth: parseStoredWidth(remembered(STORE_PANEL_WIDTH)),
  sections: rememberedSections(),
  /** A problem while drawing (a view the renderer refused), shown in the status bar. */
  drawError: null as string | null,
});

const imageSize = (): Size | null => (state.doc ? { w: state.doc.image.width, h: state.doc.image.height } : null);

// ---- view --------------------------------------------------------------------------------------------------------------

function setView(view: View): void {
  const image = imageSize();
  state.view = image ? clampPan(view, state.box, image, state.dpr) : view;
}

export function fit(): void {
  const image = imageSize();
  if (!image || state.box.w === 0) return;
  state.view = fitView(state.box, image, state.dpr);
  state.fitted = true;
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

let pixelBusy = false;
let pixelPending: { x: number; y: number } | null = null;

/** Where the pointer is, in CSS pixels of the area, or null when it left. Asks for the pixel value without piling up requests. */
export function hoverAt(point: { x: number; y: number } | null): void {
  const image = imageSize();
  if (!point || !image) {
    state.hover = null;
    pixelPending = null;
    return;
  }
  const pixel = imagePixel(state.view, image, point.x, point.y, state.dpr);
  if (!pixel) {
    state.hover = null;
    pixelPending = null;
    return;
  }
  state.hover = { x: pixel.x, y: pixel.y, value: state.hover && state.hover.x === pixel.x && state.hover.y === pixel.y ? state.hover.value : null };
  pixelPending = pixel;
  if (!pixelBusy) void drainPixel();
}

async function drainPixel(): Promise<void> {
  pixelBusy = true;
  try {
    while (pixelPending) {
      const { x, y } = pixelPending;
      pixelPending = null;
      const generation = state.imageGeneration;
      const value = await api.pixelAt(x + 0.5, y + 0.5).catch(() => null);
      if (generation === state.imageGeneration && state.hover && state.hover.x === x && state.hover.y === y) state.hover = { x, y, value };
    }
  } finally {
    pixelBusy = false;
  }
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
  state.stretchGeneration += 1;
  const sameSize = before && before.image.width === doc.image.width && before.image.height === doc.image.height;
  if (!keepView || !sameSize) fit();
  void showTitle();
}

/** Opens a file. A failure shows the error state; the app never goes down with a bad file. */
export async function openFile(path: string): Promise<void> {
  state.loading = true;
  try {
    const doc = await api.openPath(path);
    showDocument(doc, doc.path === state.doc?.path);
  } catch (error) {
    state.error = { message: api.errorText(error), file: baseName(path) };
    state.doc = null;
    state.hover = null;
    state.imageGeneration += 1;
    void showTitle();
  } finally {
    state.loading = false;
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

/** Another image HDU or another plane of a cube. */
export async function selectImage(hdu: number, plane: number): Promise<void> {
  if (!state.doc) return;
  state.loading = true;
  try {
    showDocument(await api.selectHdu(hdu, plane), true);
  } catch (error) {
    // The previous image stays; the problem shows where draw problems show.
    state.drawError = api.errorText(error);
  } finally {
    state.loading = false;
  }
}

export async function setStretchMode(mode: StretchModeName): Promise<void> {
  if (!state.doc) return;
  try {
    const stretch = await api.setStretchMode(mode);
    if (state.doc) state.doc.stretch = stretch;
    state.stretchGeneration += 1;
  } catch (error) {
    state.drawError = api.errorText(error);
  }
}

// ---- panel -------------------------------------------------------------------------------------------------------------

export function togglePanel(): void {
  state.panelOpen = !state.panelOpen;
  remember(STORE_PANEL_OPEN, state.panelOpen ? "1" : "0");
}

/** A dragged width; null puts the default back. */
export function setPanelWidth(width: number | null): void {
  state.panelWidth = width === null ? null : clampPanelWidth(width);
  remember(STORE_PANEL_WIDTH, state.panelWidth === null ? null : String(state.panelWidth));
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
    case "toggleStretch":
      if (state.doc) void setStretchMode(state.doc.stretch.mode === "autoStf" ? "linear" : "autoStf");
      break;
  }
}
