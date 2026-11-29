import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  BLINK_DEFAULT_S,
  BLINK_MAX_S,
  BLINK_MIN_S,
  clampInterval,
  clampSize,
  createBlinker,
  escapeTarget,
  fitSize,
  paneOrigin,
  panePoint,
  paneSize,
  secondIndex,
  viewCentre,
  viewFromCentre,
} from "./compare";
import { fitView, imagePixel, type Size, type View } from "./viewport";

describe("clampInterval", () => {
  it("starts at one second and stays within half a second and two seconds, in steps of a tenth", () => {
    expect(BLINK_DEFAULT_S).toBe(1);
    expect(clampInterval(0.1)).toBe(BLINK_MIN_S);
    expect(clampInterval(7)).toBe(BLINK_MAX_S);
    expect(clampInterval(0.77)).toBe(0.8);
    expect(clampInterval(1.5)).toBe(1.5);
  });

  it("falls back to the default for a value that is no number", () => {
    expect(clampInterval(Number.NaN)).toBe(BLINK_DEFAULT_S);
    expect(clampInterval(Number.POSITIVE_INFINITY)).toBe(BLINK_DEFAULT_S);
  });
});

describe("the panes of the image area", () => {
  const full: Size = { w: 1001, h: 600 };

  it("splits side by side into two equal halves with a 1 px divider, and gives blinking and the single view the whole area", () => {
    expect(paneSize(full, "side")).toEqual({ w: 500, h: 600 });
    expect(paneSize(full, "blink")).toEqual(full);
    expect(paneSize(full, null)).toEqual(full);
  });

  it("starts the second pane after the first one and the divider", () => {
    expect(paneOrigin(full, "side", "a")).toEqual({ x: 0, y: 0 });
    expect(paneOrigin(full, "side", "b")).toEqual({ x: 501, y: 0 });
    expect(paneOrigin(full, "blink", "b")).toEqual({ x: 0, y: 0 });
    expect(paneOrigin(full, null, "a")).toEqual({ x: 0, y: 0 });
  });

  it("tells which pane a pointer is over and where in that pane", () => {
    expect(panePoint(full, "side", "a", 120, 40)).toEqual({ slot: "a", x: 120, y: 40 });
    expect(panePoint(full, "side", "a", 501 + 120, 40)).toEqual({ slot: "b", x: 120, y: 40 });
    // On the divider and next to it the pointer belongs to the nearer pane.
    expect(panePoint(full, "side", "a", 500.2, 5).slot).toBe("a");
    expect(panePoint(full, "side", "a", 500.8, 5).slot).toBe("b");
  });

  it("names the visible image when blinking, and A without a comparison", () => {
    expect(panePoint(full, "blink", "b", 700, 40)).toEqual({ slot: "b", x: 700, y: 40 });
    expect(panePoint(full, "blink", "a", 700, 40).slot).toBe("a");
    expect(panePoint(full, null, "b", 700, 40).slot).toBe("a");
  });
});

describe("linked zoom and pan", () => {
  const small: Size = { w: 1000, h: 800 };
  const large: Size = { w: 6248, h: 4176 };
  const view: View = { scale: 2, x: 30, y: 10 };
  const dpr = 2;

  it("puts both images on the same view, so the top-left pixels coincide and the same cursor reads the same pixel", () => {
    const a = imagePixel(view, small, 400, 300, dpr);
    const b = imagePixel(view, large, 400, 300, dpr);
    expect(a).toEqual(b);
    expect(a).toEqual({ x: 370, y: 290 });
  });

  it("reads the same pixel in the second pane as in the first one for the same place in the pane", () => {
    const full: Size = { w: 2001, h: 800 };
    const left = panePoint(full, "side", "a", 400, 300);
    const right = panePoint(full, "side", "a", 1000 + 1 + 400, 300);
    expect([left.slot, right.slot]).toEqual(["a", "b"]);
    expect(imagePixel(view, large, left.x, left.y, dpr)).toEqual(imagePixel(view, large, right.x, right.y, dpr));
  });

  it("ends the smaller image earlier: beyond its edge the pixel is none, in the larger image it still is one", () => {
    // Image x = 1500 lies at css x = 30 + 1500 * 2 / 2 = 1530.
    expect(imagePixel(view, small, 1530, 300, dpr)).toBeNull();
    expect(imagePixel(view, large, 1530, 300, dpr)).toEqual({ x: 1500, y: 290 });
  });

  it("fits the larger image so both are whole, and keeps part of the smaller one in reach when dragging", () => {
    expect(fitSize(small, large)).toEqual(large);
    expect(fitSize(large, small)).toEqual(large);
    expect(fitSize({ w: 100, h: 500 }, { w: 300, h: 200 })).toEqual({ w: 300, h: 500 });
    expect(clampSize(small, large)).toEqual(small);
    expect(clampSize({ w: 100, h: 500 }, { w: 300, h: 200 })).toEqual({ w: 100, h: 200 });
    expect(fitSize(small, null)).toEqual(small);
    expect(clampSize(small, null)).toEqual(small);
    // The fit of the pair shows the larger image completely: its scale is the one of the larger image alone.
    const pane = paneSize({ w: 2001, h: 800 }, "side");
    expect(fitView(pane, fitSize(small, large), 1).scale).toBe(fitView(pane, large, 1).scale);
  });

  it("keeps the image point in the middle of the area when the pane changes size", () => {
    const wide: Size = { w: 1001, h: 600 };
    const half = paneSize(wide, "side");
    const before: View = { scale: 1.5, x: -420, y: 35 };
    const centre = viewCentre(before, wide, 1);
    expect(centre).toEqual({ x: (500.5 + 420) / 1.5, y: (300 - 35) / 1.5 });
    const after = viewFromCentre(centre, before.scale, half, 1);
    expect(viewCentre(after, half, 1).x).toBeCloseTo(centre.x, 9);
    expect(viewCentre(after, half, 1).y).toBeCloseTo(centre.y, 9);
    expect(after.scale).toBe(1.5);
  });

  it("works in device pixels on a Retina display", () => {
    const box: Size = { w: 800, h: 600 };
    const v: View = { scale: 3, x: 100, y: 50 };
    const c = viewCentre(v, box, 2);
    expect(c).toEqual({ x: ((400 - 100) * 2) / 3, y: ((300 - 50) * 2) / 3 });
    const back = viewFromCentre(c, 3, box, 2);
    expect(back.scale).toBe(3);
    expect(back.x).toBeCloseTo(v.x, 9);
    expect(back.y).toBeCloseTo(v.y, 9);
  });
});

describe("the second image by default", () => {
  it("is the next file of the folder, the previous one at the end, and none for a lone file", () => {
    expect(secondIndex(2, 5)).toBe(3);
    expect(secondIndex(4, 5)).toBe(3);
    expect(secondIndex(0, 2)).toBe(1);
    expect(secondIndex(0, 1)).toBeNull();
    expect(secondIndex(0, 0)).toBeNull();
  });
});

describe("Esc", () => {
  it("closes the help or About first, then the comparison, then the presentation", () => {
    expect(escapeTarget({ overlay: true, compare: true, presenting: true })).toBe("overlay");
    expect(escapeTarget({ overlay: false, compare: true, presenting: true })).toBe("compare");
    expect(escapeTarget({ overlay: false, compare: false, presenting: true })).toBe("presentation");
    expect(escapeTarget({ overlay: false, compare: true, presenting: false })).toBe("compare");
    expect(escapeTarget({ overlay: false, compare: false, presenting: false })).toBeNull();
  });

  it("closes the menu of a tile before anything under it, but not before the help", () => {
    expect(escapeTarget({ overlay: false, menu: true, compare: true, presenting: true })).toBe("menu");
    expect(escapeTarget({ overlay: false, menu: true, compare: false, presenting: false })).toBe("menu");
    expect(escapeTarget({ overlay: true, menu: true, compare: true, presenting: true })).toBe("overlay");
    expect(escapeTarget({ overlay: false, menu: false, compare: true, presenting: true })).toBe("compare");
  });
});

describe("the blinker", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("flips once per interval while it runs and not before", () => {
    const flip = vi.fn();
    const blinker = createBlinker(flip);
    blinker.sync(true, 1);
    vi.advanceTimersByTime(999);
    expect(flip).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(flip).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(3000);
    expect(flip).toHaveBeenCalledTimes(4);
  });

  it("stops when told to, and again starts a full interval later", () => {
    const flip = vi.fn();
    const blinker = createBlinker(flip);
    blinker.sync(true, 0.5);
    vi.advanceTimersByTime(500);
    blinker.sync(false, 0.5);
    vi.advanceTimersByTime(5000);
    expect(flip).toHaveBeenCalledTimes(1);
    blinker.sync(true, 0.5);
    vi.advanceTimersByTime(499);
    expect(flip).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1);
    expect(flip).toHaveBeenCalledTimes(2);
  });

  it("is not restarted by a sync that changes nothing", () => {
    const flip = vi.fn();
    const blinker = createBlinker(flip);
    blinker.sync(true, 1);
    vi.advanceTimersByTime(900);
    blinker.sync(true, 1);
    vi.advanceTimersByTime(100);
    expect(flip).toHaveBeenCalledTimes(1);
  });

  it("takes a new interval at once", () => {
    const flip = vi.fn();
    const blinker = createBlinker(flip);
    blinker.sync(true, 2);
    vi.advanceTimersByTime(1500);
    blinker.sync(true, 0.5);
    vi.advanceTimersByTime(500);
    expect(flip).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(500);
    expect(flip).toHaveBeenCalledTimes(2);
  });

  it("leaves no timer behind once stopped", () => {
    const blinker = createBlinker(vi.fn());
    blinker.sync(true, 1);
    expect(vi.getTimerCount()).toBe(1);
    blinker.sync(false, 1);
    expect(vi.getTimerCount()).toBe(0);
  });
});
