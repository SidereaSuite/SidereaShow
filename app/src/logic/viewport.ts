// Zoom and pan of the image area.
//
// A view places the image in the area: `scale` is device pixels per image pixel (1 = 100 %, one image pixel on one screen pixel,
// whatever the pixel ratio of the display), `x` and `y` are the CSS pixel position of the image's top-left corner inside the area.
// Keeping the zoom in device pixels is what makes 100 % mean the same thing on a Retina display and on a plain one, and it is the
// scale the renderer in show-core takes (`ViewRequest.scale`). Everything that mixes the two units takes the device pixel ratio.

export interface View {
  scale: number;
  x: number;
  y: number;
}
export interface Size {
  w: number;
  h: number;
}

export const MARGIN = 16;
export const MIN_ZOOM = 0.01;
export const MAX_ZOOM = 64;
/** How many CSS pixels of the image must stay in the area when it is dragged away. */
export const KEEP_VISIBLE = 48;

const clampZoom = (s: number): number => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, s));

/** The whole image centred in the area with a margin around it. */
export function fitView(box: Size, image: Size, dpr: number, margin = MARGIN): View {
  const scale = clampZoom(Math.min(((box.w - 2 * margin) * dpr) / image.w, ((box.h - 2 * margin) * dpr) / image.h));
  return { scale, x: (box.w - (image.w * scale) / dpr) / 2, y: (box.h - (image.h * scale) / dpr) / 2 };
}

/** Zooms by `factor`, keeping the image point under the CSS position (px, py) in place. */
export function zoomAt(view: View, factor: number, px: number, py: number): View {
  const scale = clampZoom(view.scale * factor);
  const k = scale / view.scale;
  return { scale, x: px - (px - view.x) * k, y: py - (py - view.y) * k };
}

/** 100 %: one image pixel per device pixel, around the centre of the area. */
export function actualSize(view: View, box: Size): View {
  return zoomAt(view, 1 / view.scale, box.w / 2, box.h / 2);
}

/** The position in image pixels under a CSS position of the area, also outside the image and between pixels. */
export function imagePosition(view: View, px: number, py: number, dpr: number): { x: number; y: number } {
  return { x: ((px - view.x) * dpr) / view.scale, y: ((py - view.y) * dpr) / view.scale };
}

/** The image pixel under a CSS position of the area, or null outside the image. */
export function imagePixel(view: View, image: Size, px: number, py: number, dpr: number): { x: number; y: number } | null {
  const p = imagePosition(view, px, py, dpr);
  const x = Math.floor(p.x);
  const y = Math.floor(p.y);
  return x >= 0 && y >= 0 && x < image.w && y < image.h ? { x, y } : null;
}

/** The inverse of [`imagePosition`]: where an image position lies in the area, in CSS pixels. */
export function imageToScreen(view: View, ix: number, iy: number, dpr: number): { x: number; y: number } {
  return { x: view.x + (ix * view.scale) / dpr, y: view.y + (iy * view.scale) / dpr };
}

/**
 * The request for a tile that covers the whole area in device pixels. Output pixel (i, j) samples the image point
 * (x0 + (i + 0.5) / scale, y0 + (j + 0.5) / scale), so the pixel under a cursor in the middle of that device pixel is the one
 * `imagePosition` names.
 */
export function renderRequest(view: View, box: Size, dpr: number): { x0: number; y0: number; scale: number; outW: number; outH: number } {
  // The small allowance keeps 1000 * 1.1 = 1100.0000000000002 from asking for one pixel too many.
  const device = (css: number) => Math.ceil(css * dpr - 1e-6);
  return { x0: (-view.x * dpr) / view.scale, y0: (-view.y * dpr) / view.scale, scale: view.scale, outW: device(box.w), outH: device(box.h) };
}

/**
 * The CSS transform (origin top-left, `translate(tx, ty) scale(k)`) that makes a tile rendered for `rendered` look like `current`.
 * It is what the window shows while a sharp tile for the new view is still on its way.
 */
export function liveTransform(rendered: View, current: View): { k: number; tx: number; ty: number } {
  const k = current.scale / rendered.scale;
  return { k, tx: current.x - rendered.x * k, ty: current.y - rendered.y * k };
}

/** Keeps at least KEEP_VISIBLE CSS pixels of the image inside the area, so it cannot be dragged out of reach. */
export function clampPan(view: View, box: Size, image: Size, dpr: number): View {
  const w = (image.w * view.scale) / dpr;
  const h = (image.h * view.scale) / dpr;
  const keepX = Math.min(KEEP_VISIBLE, w);
  const keepY = Math.min(KEEP_VISIBLE, h);
  const x = Math.min(box.w - keepX, Math.max(keepX - w, view.x));
  const y = Math.min(box.h - keepY, Math.max(keepY - h, view.y));
  return x === view.x && y === view.y ? view : { ...view, x, y };
}

/**
 * The zoom factor of one wheel event: smooth for a trackpad (pixel deltas), a fixed step per notch for a mouse (line deltas),
 * and stronger for a pinch, which the web view sends as a wheel event with Ctrl held.
 */
export function wheelFactor(event: { deltaY: number; deltaMode: number; ctrlKey: boolean }): number {
  const rate = event.ctrlKey ? 0.01 : event.deltaMode === 1 ? 0.05 : event.deltaMode === 2 ? 0.5 : 0.002;
  return Math.exp(-event.deltaY * rate);
}

/**
 * The CSS size of a tile made for `renderRequest`. The tile has a whole number of device pixels, so its CSS size is that number over
 * the pixel ratio, not the size of the area: with a fractional ratio (1.25, 1.5) the two differ by a fraction of a pixel, and a bitmap
 * stretched by that fraction is resampled, which blurs the hard pixels of 100 % and up.
 */
export function tileCssSize(box: Size, dpr: number): Size {
  const req = renderRequest({ scale: 1, x: 0, y: 0 }, box, dpr);
  return { w: req.outW / dpr, h: req.outH / dpr };
}
