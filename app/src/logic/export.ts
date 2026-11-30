// Export of the view (SIDSHOW-21): what the Export menu offers, the request body of the backend commands and the look of the info line
// that is burnt into the image. Pure functions; drawing and the commands are in exportView.ts.

export type ExportFormat = "png" | "jpeg";
export type ExportAction = ExportFormat | "copy";

/** The JPEG quality of the export; there is no quality control in the window. */
export const JPEG_QUALITY = 90;

export const FORMAT_LABEL: Record<ExportFormat, string> = { png: "PNG", jpeg: "JPEG" };
export const FORMAT_EXTENSIONS: Record<ExportFormat, string[]> = { png: ["png"], jpeg: ["jpg", "jpeg"] };

export interface ExportMenuItem {
  id: ExportAction | "infoLine";
  label: string;
  enabled: boolean;
  /** Set for the one item that is a check box. */
  checked?: boolean;
  title?: string;
}

export interface ExportMenuInput {
  hasImage: boolean;
  /** An export is running: a second one would only compete for memory. */
  busy: boolean;
  /** The text of the info line as the image shows it; empty when nothing is pinned or the file has none of the pinned values. */
  infoText: string;
  /** What the user ticked. */
  includeInfoLine: boolean;
}

/** Whether the info line goes into the file: ticked, and there is something to write. */
export const burnsInfoLine = (includeInfoLine: boolean, infoText: string): boolean => includeInfoLine && infoText.trim() !== "";

/** The items of the Export menu with what is enabled. The check box shows as ticked only when it has an effect on this image. */
export function exportMenuItems(input: ExportMenuInput): ExportMenuItem[] {
  const usable = input.hasImage && !input.busy;
  const hasText = input.infoText.trim() !== "";
  return [
    { id: "png", label: "Save as PNG…", enabled: usable },
    { id: "jpeg", label: "Save as JPEG…", enabled: usable },
    { id: "copy", label: "Copy to clipboard", enabled: usable },
    {
      id: "infoLine",
      label: "Include info line",
      enabled: input.hasImage && hasText,
      checked: burnsInfoLine(input.includeInfoLine, input.infoText),
      title: hasText ? "Write the pinned values into the bottom left corner of the picture" : "Pin header values in the panel to have an info line",
    },
  ];
}

/** The line under the menu items while two images are compared: what is exported, in words. */
export function exportNote(comparing: boolean): string | null {
  return comparing ? "While comparing, the first image is exported." : null;
}

export interface ExportHeader {
  path?: string;
  format?: ExportFormat;
  quality?: number;
  /** The image the window meant (`view.imageId` of the document when the export started); the backend refuses another one. */
  imageId?: number;
}

export interface Overlay {
  width: number;
  height: number;
  /** Straight (not premultiplied) RGBA, `width * height * 4` bytes. */
  rgba: Uint8ClampedArray;
}

/**
 * The body of `export_view` and `copy_view` (the same layout as `parse_body` in src-tauri/src/export.rs reads): a little endian u32 with
 * the length of the JSON header, the header (`path`, `format`, `quality`, `imageId` and `overlay: { width, height }` when there is a picture of the
 * info line) and the RGBA bytes of that picture. Raw bytes, so a large picture does not go through JSON.
 */
export function packRequest(header: ExportHeader, overlay?: Overlay): Uint8Array<ArrayBuffer> {
  const json = new TextEncoder().encode(JSON.stringify({ ...header, overlay: overlay ? { width: overlay.width, height: overlay.height } : undefined }));
  const picture = overlay ? overlay.rgba.length : 0;
  const body = new Uint8Array(4 + json.length + picture);
  new DataView(body.buffer).setUint32(0, json.length, true);
  body.set(json, 4);
  if (overlay) body.set(overlay.rgba, 4 + json.length);
  return body;
}

/** How the plate of the info line is drawn on an image of this size: in step with the image, so it reads the same on a thumbnail-sized and on a 60 MP file. */
export interface OverlayStyle {
  fontPx: number;
  padX: number;
  padY: number;
  border: number;
  radius: number;
  /** The height of the whole plate; the backend keeps half of it as the distance to the edges. */
  plateHeight: number;
}

export function overlayStyle(imageWidth: number, imageHeight: number): OverlayStyle {
  const fontPx = Math.min(96, Math.max(13, Math.round(Math.max(imageWidth, imageHeight) * 0.011)));
  const padX = Math.round(fontPx * 0.8);
  const padY = Math.round(fontPx * 0.45);
  const border = Math.max(1, Math.round(fontPx / 13));
  return { fontPx, padX, padY, border, radius: Math.round(fontPx * 0.55), plateHeight: Math.round(fontPx * 1.35) + 2 * padY + 2 * border };
}

/** The widest the text may be so that the plate, with the margin the backend keeps on both sides, fits into the image. */
export function maxTextWidth(imageWidth: number, style: OverlayStyle): number {
  const margin = Math.floor(style.plateHeight / 2);
  return Math.max(0, imageWidth - 2 * margin - 2 * (style.padX + style.border));
}

/** `text`, or its longest start followed by an ellipsis that `measure` says fits into `maxWidth`. */
export function fitText(measure: (text: string) => number, text: string, maxWidth: number): string {
  if (measure(text) <= maxWidth) return text;
  const ellipsis = "…";
  let low = 0;
  let high = text.length;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (measure(text.slice(0, middle).trimEnd() + ellipsis) <= maxWidth) low = middle;
    else high = middle - 1;
  }
  return low === 0 ? ellipsis : text.slice(0, low).trimEnd() + ellipsis;
}

/** The last part of a path, for the message that names the file. */
export const baseName = (path: string): string => path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? path;
