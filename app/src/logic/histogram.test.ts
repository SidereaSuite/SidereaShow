import { describe, expect, it } from "vitest";
import { channelDash, curvePoints, describeHistogram, logHeight, markPositions, peakCount } from "./histogram";

describe("logHeight", () => {
  it("is 0 for an empty bin and 1 for the peak", () => {
    expect(logHeight(0, 1000)).toBe(0);
    expect(logHeight(1000, 1000)).toBe(1);
  });

  it("is logarithmic: 31 of 1023 stands halfway up, not at 3 %", () => {
    // log(1 + 31) / log(1 + 1023) = 5 ln2 / 10 ln2
    expect(logHeight(31, 1023)).toBeCloseTo(0.5, 10);
  });

  it("keeps a single pixel visible next to millions", () => {
    expect(logHeight(1, 5_000_000)).toBeGreaterThan(0.04);
  });

  it("is safe for an empty histogram and for nonsense", () => {
    expect(logHeight(5, 0)).toBe(0);
    expect(logHeight(Number.NaN, 10)).toBe(0);
    expect(logHeight(-3, 10)).toBe(0);
    expect(logHeight(20, 10)).toBe(1);
  });
});

describe("peakCount", () => {
  it("is the largest bin of any curve", () => {
    expect(peakCount([[1, 5, 2], [9, 0, 3]])).toBe(9);
    expect(peakCount([])).toBe(0);
  });
});

describe("curvePoints", () => {
  it("puts one point at the centre of every bin, full-height bars one pixel below the top", () => {
    const points = curvePoints([0, 10, 0, 10], 10, 100, 50);
    expect(points.map((p) => p.x)).toEqual([12.5, 37.5, 62.5, 87.5]);
    expect(points[0]?.y).toBe(49);
    expect(points[1]?.y).toBe(1);
  });

  it("lays out a flat zero curve along the bottom", () => {
    expect(curvePoints([0, 0], 0, 10, 20).every((p) => p.y === 19)).toBe(true);
  });
});

describe("markPositions", () => {
  it("gives one pair for a linked stretch", () => {
    expect(markPositions([0.25, 0.25, 0.25], [1, 1, 1], false, 200)).toEqual([50, 200]);
  });

  it("gives one mark per distinct value when the channels differ", () => {
    expect(markPositions([0.1, 0.2, 0.2], [1, 1, 0.9], true, 100)).toEqual([10, 20, 100, 90]);
  });

  it("keeps the marks inside the plot", () => {
    expect(markPositions([-1], [2], false, 100)).toEqual([0, 100]);
  });
});

describe("describeHistogram", () => {
  it("names the black and white point of an Auto stretch for the input histogram", () => {
    const text = describeHistogram("input", true, true, [0.031, 0.031, 0.031], [1, 1, 1], true);
    expect(text).toContain("values of the file");
    expect(text).toContain("red, green, blue and luminance");
    expect(text).toContain("black point 3.1 %");
    expect(text).toContain("white point 100 %");
  });

  it("names every channel when they are not linked", () => {
    expect(describeHistogram("input", true, true, [0.1, 0.2, 0.3], [1, 1, 1], false)).toContain("black point 10 % / 20 % / 30 %");
  });

  it("says nothing about the points without Auto or for the displayed values", () => {
    expect(describeHistogram("input", false, false, [0], [1], true)).not.toContain("black point");
    expect(describeHistogram("display", false, true, [0.5], [1], true)).toBe("Histogram of the displayed values, log scale, luminance.");
  });
});

describe("channelDash", () => {
  it("draws red solid, green dashed and blue dotted, so the curves differ without colour (Red Light has one hue)", () => {
    expect(channelDash(0)).toEqual([]);
    expect(channelDash(1).length).toBeGreaterThanOrEqual(2);
    expect(channelDash(2).length).toBeGreaterThanOrEqual(2);
    const [dash = 0] = channelDash(1);
    const [dot = 0] = channelDash(2);
    expect(dot).toBeLessThan(dash);
  });
});
