// Export of the view (SIDSHOW-21): save the picture as PNG or JPEG, or copy it to the clipboard. The backend renders the whole image at
// full resolution with the view state on screen (src-tauri/src/export.rs); this module asks where to save, draws the info line plate
// and reports the result in the status bar.

import { reactive, watch } from "vue";
import { save } from "@tauri-apps/plugin-dialog";
import * as api from "./api";
import { baseName, burnsInfoLine, FORMAT_EXTENSIONS, FORMAT_LABEL, fitText, JPEG_QUALITY, maxTextWidth, overlayStyle, packRequest, type ExportAction, type ExportFormat, type Overlay } from "./logic/export";
import { infoText } from "./logic/infoLine";
import { showNotice, state } from "./state";

const STORE_INFO_LINE = "show.export.infoLine";

function storedInfoLine(): boolean {
  try {
    return localStorage.getItem(STORE_INFO_LINE) === "1";
  } catch {
    return false;
  }
}

export const exportUi = reactive({
  /** An export is running (rendering takes a few seconds for a large image). */
  busy: false,
  /** The check box "Include info line" of the Export menu; a choice of its own, not the setting that shows the line in the window. */
  includeInfoLine: storedInfoLine(),
});

export function setIncludeInfoLine(on: boolean): void {
  exportUi.includeInfoLine = on;
  try {
    localStorage.setItem(STORE_INFO_LINE, on ? "1" : "0");
  } catch {
    // Not remembered; it still holds for this run.
  }
}

/** The text of the info line as the window shows it: the pinned values the file has. */
export const currentInfoText = (): string => infoText(state.pinned, state.header);

/** The value of a design token as the window has it now: the colours are read from the stylesheet, never repeated here. */
const cssVar = (name: string): string => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/**
 * The colours of the plate of the info line, from the tokens of the dark appearance: an exported file looks the same in the light
 * appearance and with Red Light on. The read happens on a hidden probe that carries `data-theme="dark"`, not on <html>.
 */
export function plateColours(): { chrome: string; line: string; text: string } {
  const probe = document.createElement("div");
  probe.dataset.theme = "dark";
  probe.hidden = true;
  document.body.appendChild(probe);
  try {
    const style = getComputedStyle(probe);
    const read = (name: string): string => style.getPropertyValue(name).trim();
    return { chrome: read("--canvas-chrome"), line: read("--canvas-line"), text: read("--on-canvas") };
  } finally {
    probe.remove();
  }
}

/**
 * The plate of the info line as a picture, drawn the way the window draws it over the image (translucent chrome, the text colour of the
 * image area, the same font), sized for the image. The web view has the fonts and the text shaping, so the backend only blends this picture in.
 */
function drawInfoLine(text: string, imageWidth: number, imageHeight: number): Overlay | null {
  const style = overlayStyle(imageWidth, imageHeight);
  const measuring = document.createElement("canvas").getContext("2d");
  if (!measuring) return null;
  // The plate is in the mono font, as over the image in the window.
  const font = `${style.fontPx}px ${cssVar("--font-mono")}`;
  measuring.font = font;
  const shown = fitText((t) => measuring.measureText(t).width, text, maxTextWidth(imageWidth, style));
  const textWidth = Math.ceil(measuring.measureText(shown).width);
  const width = textWidth + 2 * (style.padX + style.border);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = style.plateHeight;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  const half = style.border / 2;
  ctx.beginPath();
  ctx.roundRect(half, half, width - style.border, style.plateHeight - style.border, style.radius);
  const colours = plateColours();
  ctx.fillStyle = colours.chrome;
  ctx.fill();
  ctx.lineWidth = style.border;
  ctx.strokeStyle = colours.line;
  ctx.stroke();
  ctx.font = font;
  ctx.fillStyle = colours.text;
  ctx.textBaseline = "middle";
  ctx.fillText(shown, style.padX + style.border, style.plateHeight / 2 + style.fontPx * 0.04);
  return { width, height: style.plateHeight, rgba: ctx.getImageData(0, 0, width, canvas.height).data };
}

/** The picture of the info line when the box is ticked and the image has something to write; null otherwise. */
function infoOverlay(): Overlay | null {
  const text = currentInfoText();
  if (!state.doc || !burnsInfoLine(exportUi.includeInfoLine, text)) return null;
  return drawInfoLine(text, state.doc.image.width, state.doc.image.height);
}

async function saveAs(format: ExportFormat, imageId: number): Promise<void> {
  const suggestion = await api.exportSuggestion(format);
  const picked = await save({
    title: `Export the view as ${FORMAT_LABEL[format]}`,
    defaultPath: suggestion ?? undefined,
    filters: [{ name: `${FORMAT_LABEL[format]} image`, extensions: FORMAT_EXTENSIONS[format] }],
  });
  // Cancelled: nothing was chosen, so nothing is written and nothing is said.
  if (!picked) return;
  showNotice("Exporting the view…", 120_000, true);
  const overlay = infoOverlay() ?? undefined;
  const written = await api.exportView(packRequest({ path: picked, format, quality: format === "jpeg" ? JPEG_QUALITY : undefined, imageId }, overlay));
  showNotice(`Saved ${baseName(written)}`, 5000, true);
}

async function copyToClipboard(imageId: number): Promise<void> {
  // Read now: the notice says what was copied, and the comparison can be closed or opened while the copy runs.
  const comparing = state.compare.on;
  showNotice("Copying the view…", 120_000, true);
  await api.copyView(packRequest({ imageId }, infoOverlay() ?? undefined));
  showNotice(comparing ? "Copied the first image to the clipboard" : "Copied the view to the clipboard", 5000, true);
}

// The File menu of the Mac offers the export only with an image on screen. Elsewhere (a plain browser during UI work, Windows, Linux)
// the command does nothing or is not there.
export function watchExportMenu(): void {
  watch(
    () => !!state.doc,
    (hasImage) => void api.setExportEnabled(hasImage).catch(() => undefined),
    { immediate: true },
  );
}

/** One entry of the Export menu, the File menu of the Mac or Ctrl+Shift+C. A failure shows in the status bar and leaves the window as it was. */
export async function runExport(action: ExportAction): Promise<void> {
  if (!state.doc || exportUi.busy) return;
  exportUi.busy = true;
  // The image the user chose the export for: the backend refuses it when another one is on screen by the time it runs.
  const imageId = state.doc.view.imageId;
  try {
    if (action === "copy") await copyToClipboard(imageId);
    else await saveAs(action, imageId);
  } catch (error) {
    showNotice(api.errorText(error), 10_000);
  } finally {
    exportUi.busy = false;
  }
}
