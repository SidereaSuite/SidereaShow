import { describe, expect, it } from "vitest";
import {
  MAX_ZOOM,
  MIN_ZOOM,
  actualSize,
  clampPan,
  fitView,
  imagePixel,
  imagePosition,
  imageToScreen,
  liveTransform,
  renderRequest,
  tileCssSize,
  wheelFactor,
  zoomAt,
  type Size,
  type View,
} from "./viewport";

const box: Size = { w: 1000, h: 600 }; // CSS pixels
const image: Size = { w: 6248, h: 4176 };

describe("fitView", () => {
  it("fits the whole image into the area with the margin, centred, in device pixels per image pixel", () => {
    const v = fitView(box, image, 2, 16);
    // The height limits: (600 - 32) css px = 1136 device px for 4176 image px (the width would allow 1936 / 6248).
    expect(v.scale).toBeCloseTo(1136 / 4176, 10);
    expect(v.y).toBeCloseTo(16, 6);
    // Centred horizontally: the image is (6248 * scale / 2) css px wide.
    const cssW = (6248 * v.scale) / 2;
    expect(v.x).toBeCloseTo((1000 - cssW) / 2, 6);
  });

  it("never enlarges beyond the zoom limits", () => {
    const tiny = fitView(box, { w: 2, h: 2 }, 1);
    expect(tiny.scale).toBeLessThanOrEqual(MAX_ZOOM);
    const huge = fitView(box, { w: 1_000_000, h: 1_000_000 }, 1);
    expect(huge.scale).toBeGreaterThanOrEqual(MIN_ZOOM);
  });
});

describe("zoomAt", () => {
  it("keeps the image point under the cursor in place", () => {
    const view: View = { scale: 0.5, x: 40, y: 30 };
    const before = imagePosition(view, 300, 200, 2);
    const next = zoomAt(view, 3, 300, 200);
    const after = imagePosition(next, 300, 200, 2);
    expect(next.scale).toBeCloseTo(1.5, 10);
    expect(after.x).toBeCloseTo(before.x, 6);
    expect(after.y).toBeCloseTo(before.y, 6);
  });

  it("clamps the zoom and then keeps the cursor point still too", () => {
    const view: View = { scale: MAX_ZOOM / 2, x: 10, y: 10 };
    const before = imagePosition(view, 100, 100, 1);
    const next = zoomAt(view, 100, 100, 100);
    expect(next.scale).toBe(MAX_ZOOM);
    const after = imagePosition(next, 100, 100, 1);
    expect(after.x).toBeCloseTo(before.x, 6);
  });
});

describe("actualSize", () => {
  it("shows 100 % (one image pixel per device pixel) around the centre of the area", () => {
    const view = fitView(box, image, 2);
    const centre = imagePosition(view, 500, 300, 2);
    const next = actualSize(view, box);
    expect(next.scale).toBe(1);
    const after = imagePosition(next, 500, 300, 2);
    expect(after.x).toBeCloseTo(centre.x, 6);
    expect(after.y).toBeCloseTo(centre.y, 6);
  });
});

describe("screen and image coordinates (Retina)", () => {
  it("maps a cursor position to the image pixel at every zoom and device pixel ratio", () => {
    for (const dpr of [1, 1.25, 1.5, 2, 3]) {
      for (const scale of [0.03, 0.25, 0.5, 1, 2, 7.5, 40]) {
        const view: View = { scale, x: -123.5, y: 77.25 };
        for (const [px, py] of [
          [0, 0],
          [333.3, 481.7],
          [999.9, 599.9],
        ]) {
          const p = imagePosition(view, px, py, dpr);
          const back = imageToScreen(view, p.x, p.y, dpr);
          expect(back.x).toBeCloseTo(px, 6);
          expect(back.y).toBeCloseTo(py, 6);
        }
      }
    }
  });

  it("agrees with the pixel the render request draws under the cursor (sampling at pixel centres)", () => {
    // The core samples output pixel (i, j) at the image point (x0 + (i + 0.5) / scale, y0 + (j + 0.5) / scale).
    for (const dpr of [1, 1.5, 2]) {
      for (const scale of [0.1, 0.5, 1, 3, 16]) {
        const view: View = { scale, x: 41.5, y: -17.25 };
        const req = renderRequest(view, box, dpr);
        for (const [i, j] of [
          [0, 0],
          [17, 301],
          [req.outW - 1, req.outH - 1],
        ]) {
          // The cursor sits in the middle of device pixel (i, j).
          const cursor = imagePosition(view, (i + 0.5) / dpr, (j + 0.5) / dpr, dpr);
          expect(cursor.x).toBeCloseTo(req.x0 + (i + 0.5) / req.scale, 6);
          expect(cursor.y).toBeCloseTo(req.y0 + (j + 0.5) / req.scale, 6);
        }
      }
    }
  });

  it("returns the image pixel inside the image and null outside, including the edges", () => {
    const view: View = { scale: 2, x: 10, y: 10 }; // 2 device px per image px, dpr 2 => 1 css px per image px
    expect(imagePixel(view, { w: 100, h: 50 }, 10, 10, 2)).toEqual({ x: 0, y: 0 });
    expect(imagePixel(view, { w: 100, h: 50 }, 109.9, 59.9, 2)).toEqual({ x: 99, y: 49 });
    expect(imagePixel(view, { w: 100, h: 50 }, 110, 20, 2)).toBeNull();
    expect(imagePixel(view, { w: 100, h: 50 }, 9.9, 20, 2)).toBeNull();
  });
});

describe("renderRequest", () => {
  it("asks for the whole area in device pixels", () => {
    const req = renderRequest({ scale: 0.5, x: 100, y: 50 }, box, 2);
    expect(req.outW).toBe(2000);
    expect(req.outH).toBe(1200);
    expect(req.scale).toBe(0.5);
    // The image origin lies at css (100, 50) = device (200, 100): the area starts 400 image px left of it.
    expect(req.x0).toBeCloseTo(-400, 6);
    expect(req.y0).toBeCloseTo(-200, 6);
  });

  it("rounds a fractional device size up so the area is always covered", () => {
    const req = renderRequest({ scale: 1, x: 0, y: 0 }, { w: 1001, h: 600 }, 1.25);
    expect(req.outW).toBe(1252);
    expect(req.outH).toBe(750);
  });
});

describe("liveTransform", () => {
  it("is the identity for the view that was rendered", () => {
    const view: View = { scale: 0.5, x: 12, y: 34 };
    expect(liveTransform(view, view)).toEqual({ k: 1, tx: 0, ty: 0 });
  });

  it("moves the rendered tile so that every image point lands where the live view puts it", () => {
    const rendered: View = { scale: 0.25, x: 30, y: 20 };
    const live = zoomAt({ ...rendered, x: rendered.x + 55, y: rendered.y - 8 }, 2.5, 400, 250);
    const t = liveTransform(rendered, live);
    for (const dpr of [1, 2]) {
      for (const [cx, cy] of [
        [0, 0],
        [250, 100],
        [800, 500],
      ]) {
        // css point on the rendered tile -> image point (rendered view) -> css point in the live view
        const image = imagePosition(rendered, cx, cy, dpr);
        const expected = imageToScreen(live, image.x, image.y, dpr);
        expect(cx * t.k + t.tx).toBeCloseTo(expected.x, 6);
        expect(cy * t.k + t.ty).toBeCloseTo(expected.y, 6);
      }
    }
  });
});

describe("clampPan", () => {
  it("keeps part of the image in the area", () => {
    const far: View = { scale: 1, x: -50_000, y: 9_000 };
    const v = clampPan(far, box, image, 1);
    // At least 48 css px of the image stay visible on every side.
    expect(v.x + image.w * v.scale).toBeGreaterThanOrEqual(48);
    expect(v.y).toBeLessThanOrEqual(box.h - 48);
  });

  it("leaves a view that is fine alone", () => {
    const view = fitView(box, image, 1);
    expect(clampPan(view, box, image, 1)).toEqual(view);
  });
});

describe("wheelFactor", () => {
  it("zooms in for a wheel up and out for a wheel down, smoothly for a trackpad and by steps for a mouse", () => {
    expect(wheelFactor({ deltaY: -100, deltaMode: 0, ctrlKey: false })).toBeGreaterThan(1);
    expect(wheelFactor({ deltaY: 100, deltaMode: 0, ctrlKey: false })).toBeLessThan(1);
    expect(wheelFactor({ deltaY: -3, deltaMode: 1, ctrlKey: false })).toBeGreaterThan(1.1);
    // A pinch (ctrl + wheel) of the same size zooms more than a scroll.
    expect(wheelFactor({ deltaY: -5, deltaMode: 0, ctrlKey: true })).toBeGreaterThan(wheelFactor({ deltaY: -5, deltaMode: 0, ctrlKey: false }));
    expect(wheelFactor({ deltaY: 0, deltaMode: 0, ctrlKey: false })).toBe(1);
  });
});

describe("tileCssSize", () => {
  it("is the size of the device pixel tile in CSS pixels, so the bitmap is not resampled on a fractional pixel ratio", () => {
    for (const dpr of [1, 1.25, 1.5, 2, 2.75]) {
      for (const area of [
        { w: 1001, h: 600 },
        { w: 1000.4, h: 733.3 },
        { w: 1280, h: 800 },
      ]) {
        const req = renderRequest({ scale: 1, x: 0, y: 0 }, area, dpr);
        const css = tileCssSize(area, dpr);
        // One device pixel of the tile is exactly one device pixel on the screen ...
        expect(css.w * dpr).toBeCloseTo(req.outW, 6);
        expect(css.h * dpr).toBeCloseTo(req.outH, 6);
        // ... and the tile covers the area with less than one device pixel to spare.
        expect(css.w).toBeGreaterThanOrEqual(area.w - 1e-9);
        expect(css.w - area.w).toBeLessThan(1 / dpr + 1e-9);
      }
    }
  });
});
