import { describe, expect, it } from "vitest";
import { formatBits, formatColour, formatNumber, formatPixelValue, formatPosition, formatSize, formatZoom, splitFileName } from "./format";

describe("status bar numbers", () => {
  it("writes the size with the multiplication sign", () => {
    expect(formatSize(6248, 4176)).toBe("6248 × 4176");
  });

  it("names the bit depth, and floating point data as such", () => {
    expect(formatBits(16, false)).toBe("16 bit");
    expect(formatBits(32, true)).toBe("32 bit float");
    expect(formatBits(8, false)).toBe("8 bit");
  });

  it("names mono, mono with a Bayer pattern, and colour", () => {
    expect(formatColour(1, null)).toBe("mono");
    expect(formatColour(1, "RGGB")).toBe("mono · Bayer RGGB");
    expect(formatColour(3, null)).toBe("RGB");
  });

  it("writes the pixel position", () => {
    expect(formatPosition(3120, 2088)).toBe("x 3120  y 2088");
  });
});

describe("formatNumber", () => {
  it("keeps integers as they are, rounds other values to six significant digits and uses a real minus", () => {
    expect(formatNumber(1832)).toBe("1832");
    expect(formatNumber(65535)).toBe("65535");
    expect(formatNumber(0.123456789)).toBe("0.123457");
    expect(formatNumber(1234.56789)).toBe("1234.57");
    expect(formatNumber(-12.5)).toBe("−12.5");
  });

  it("shows a dash for a value that is not finite", () => {
    expect(formatNumber(null)).toBe("—");
    expect(formatNumber(Number.NaN)).toBe("—");
  });
});

describe("formatPixelValue", () => {
  it("shows ADU and the normalised value for integer data", () => {
    expect(formatPixelValue({ raw: [1832], norm: [0.028] }, false)).toBe("1832 ADU (0.0280)");
  });

  it("shows no unit for floating point data, where the scale is not known", () => {
    expect(formatPixelValue({ raw: [0.5], norm: [0.5] }, true)).toBe("0.5 (0.5000)");
  });

  it("lists the three channels of a colour pixel", () => {
    expect(formatPixelValue({ raw: [10, 20, 30], norm: [0.1, 0.2, 0.3] }, false)).toBe("R 10 · G 20 · B 30 ADU (0.1000 · 0.2000 · 0.3000)");
  });

  it("marks a sample that is not finite", () => {
    expect(formatPixelValue({ raw: [null], norm: [null] }, true)).toBe("— (—)");
  });
});

describe("formatZoom", () => {
  it("rounds to whole percent from 10 % up and shows one decimal below", () => {
    expect(formatZoom(1)).toBe("100 %");
    expect(formatZoom(0.384)).toBe("38 %");
    expect(formatZoom(0.034)).toBe("3.4 %");
    expect(formatZoom(8)).toBe("800 %");
  });
});

describe("splitFileName", () => {
  it("keeps the end of a long name apart, so the middle can be cut by CSS", () => {
    expect(splitFileName("M31_L_300s_0012.fits")).toEqual({ head: "M31_L_300s", tail: "_0012.fits" });
    expect(splitFileName("a.fits", 10)).toEqual({ head: "", tail: "a.fits" });
  });
});
