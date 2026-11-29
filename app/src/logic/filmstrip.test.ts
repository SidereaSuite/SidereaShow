import { describe, expect, it } from "vitest";
import { GAP, PAD, canOpenTileMenu, clickAction, isCompareKey, PITCH, TILE, extensionOf, tabStop, farthest, isCurrentGeneration, middleTruncate, missing, scrollToShow, stepTarget, tileLeft, trackWidth, visibleRange } from "./filmstrip";

describe("stepTarget", () => {
  it("goes to the neighbour and does not wrap around at the ends", () => {
    expect(stepTarget("next", 3, 10)).toBe(4);
    expect(stepTarget("previous", 3, 10)).toBe(2);
    expect(stepTarget("next", 9, 10)).toBeNull();
    expect(stepTarget("previous", 0, 10)).toBeNull();
  });

  it("jumps to the first and the last file, and stays put when already there", () => {
    expect(stepTarget("first", 5, 10)).toBe(0);
    expect(stepTarget("last", 5, 10)).toBe(9);
    expect(stepTarget("first", 0, 10)).toBeNull();
    expect(stepTarget("last", 9, 10)).toBeNull();
  });

  it("has nowhere to go without files", () => {
    expect(stepTarget("next", 0, 0)).toBeNull();
    expect(stepTarget("last", 0, 0)).toBeNull();
  });
});

describe("the layout of the tiles", () => {
  it("puts tile i one pitch after tile i-1 and ends the track after the last tile", () => {
    expect(PITCH).toBe(TILE + GAP);
    expect(tileLeft(0)).toBe(PAD);
    expect(tileLeft(3) - tileLeft(2)).toBe(PITCH);
    expect(trackWidth(3)).toBe(PAD + 3 * PITCH - GAP + PAD);
    expect(trackWidth(0)).toBe(0);
  });
});

describe("visibleRange", () => {
  it("lists the tiles that touch the viewport", () => {
    // 400 px of viewport at the start: tiles 0 to 4 (tile 5 starts at 12 + 400 = 412, outside).
    expect(visibleRange(0, 400, 100)).toEqual({ start: 0, end: 5 });
    const scrolled = visibleRange(800, 400, 100);
    expect(scrolled.start).toBeLessThanOrEqual(Math.floor((800 - PAD) / PITCH));
    expect(scrolled.end).toBeGreaterThanOrEqual(Math.floor((1200 - PAD) / PITCH));
    expect(scrolled.end - scrolled.start).toBeLessThanOrEqual(7);
  });

  it("widens the range by a margin on both sides and clips it to the folder", () => {
    const plain = visibleRange(800, 400, 100);
    const wide = visibleRange(800, 400, 100, 3);
    expect(wide.start).toBe(plain.start - 3);
    expect(wide.end).toBe(plain.end + 3);
    expect(visibleRange(0, 400, 4, 3)).toEqual({ start: 0, end: 4 });
    expect(visibleRange(100000, 400, 10, 3).end).toBe(10);
  });

  it("has no tiles for a viewport without width (the strip is folded away) or an empty folder", () => {
    expect(visibleRange(0, 0, 100, 3)).toEqual({ start: 0, end: 0 });
    expect(visibleRange(0, 400, 0, 3)).toEqual({ start: 0, end: 0 });
  });
});

describe("scrollToShow", () => {
  it("leaves the strip alone while the current tile is in view with room around it", () => {
    expect(scrollToShow(0, 800, 3, 100)).toBe(0);
  });

  it("scrolls right just far enough, keeping one tile of room after the current one", () => {
    const at = scrollToShow(0, 800, 12, 100);
    expect(at).toBe(tileLeft(12) + TILE + PITCH - 800);
    expect(at).toBeGreaterThan(0);
  });

  it("scrolls left to a tile behind the viewport", () => {
    expect(scrollToShow(2000, 800, 5, 100)).toBe(tileLeft(5) - PITCH);
  });

  it("never scrolls past the ends of the track", () => {
    expect(scrollToShow(500, 800, 0, 100)).toBe(0);
    expect(scrollToShow(0, 800, 99, 100)).toBe(trackWidth(100) - 800);
  });

  it("does not move a strip that has no width", () => {
    expect(scrollToShow(37, 0, 5, 100)).toBe(37);
  });
});

describe("names on the tiles", () => {
  it("cuts a long name in the middle and keeps the end", () => {
    const cut = middleTruncate("M31_L_300s_0012.fits", 12);
    expect(cut.length).toBe(12);
    expect(cut).toContain("…");
    expect(cut.endsWith("12.fits")).toBe(true);
    expect(cut.startsWith("M31")).toBe(true);
  });

  it("leaves a short name alone", () => {
    expect(middleTruncate("a.fits", 12)).toBe("a.fits");
    expect(middleTruncate("exactly12chr", 12)).toBe("exactly12chr");
  });

  it("names the extension for the placeholder", () => {
    expect(extensionOf("M31_0001.fits")).toBe("FITS");
    expect(extensionOf("sky.tar.xisf")).toBe("XISF");
    expect(extensionOf("noextension")).toBe("");
    expect(extensionOf(".hidden")).toBe("");
    expect(extensionOf("ends.")).toBe("");
  });
});

describe("thumbnails by folder generation", () => {
  it("accepts only an event of the generation of the folder the window knows", () => {
    expect(isCurrentGeneration(4, 4)).toBe(true);
    expect(isCurrentGeneration(3, 4)).toBe(false);
    expect(isCurrentGeneration(5, 4)).toBe(false);
    expect(isCurrentGeneration(1, null)).toBe(false);
  });

  it("finds what is still missing in a range", () => {
    const have = new Set([2, 3]);
    expect(missing(1, 6, (i) => have.has(i))).toEqual([1, 4, 5]);
    expect(missing(4, 4, () => false)).toEqual([]);
  });

  it("lets go of the thumbnails farthest from the current file", () => {
    const held = [0, 1, 2, 50, 51, 52, 100];
    expect(farthest(held, 50, 4).sort((a, b) => a - b)).toEqual([0, 1, 100]);
    expect(farthest(held, 50, 10)).toEqual([]);
  });
});

describe("tabStop", () => {
  it("is the current tile while it is rendered", () => {
    expect(tabStop(12, 8, 20)).toBe(12);
  });

  it("is the first rendered tile while the current one is scrolled out, so Tab still reaches the strip", () => {
    expect(tabStop(2, 8, 20)).toBe(8);
    expect(tabStop(40, 8, 20)).toBe(8);
    expect(tabStop(20, 8, 20)).toBe(8);
  });
});

describe("the gestures that choose the second image of a comparison", () => {
  it("makes Option+click on the Mac the second image, and every other click an open", () => {
    expect(clickAction({ altKey: true }, true)).toBe("compare");
    expect(clickAction({ altKey: false }, true)).toBe("open");
  });

  it("leaves Alt+click to the window manager on Windows and Linux: it opens like a click", () => {
    expect(clickAction({ altKey: true }, false)).toBe("open");
    expect(clickAction({ altKey: false }, false)).toBe("open");
  });

  it("takes Shift+Enter on a focused tile and no other Enter", () => {
    const enter = { key: "Enter", shiftKey: false, altKey: false, ctrlKey: false, metaKey: false };
    expect(isCompareKey({ ...enter, shiftKey: true })).toBe(true);
    expect(isCompareKey(enter)).toBe(false);
    expect(isCompareKey({ ...enter, shiftKey: true, ctrlKey: true })).toBe(false);
    expect(isCompareKey({ ...enter, shiftKey: true, altKey: true })).toBe(false);
    expect(isCompareKey({ ...enter, shiftKey: true, metaKey: true })).toBe(false);
    expect(isCompareKey({ key: " ", shiftKey: true, altKey: false, ctrlKey: false, metaKey: false })).toBe(false);
  });
});

describe("the menu of a tile", () => {
  it("opens for every tile but the one of the first image, which would have an item nobody can use", () => {
    expect(canOpenTileMenu(4, 3)).toBe(true);
    expect(canOpenTileMenu(2, 3)).toBe(true);
    expect(canOpenTileMenu(3, 3)).toBe(false);
  });
});
