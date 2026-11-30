import { describe, expect, it } from "vitest";
import { baseName, burnsInfoLine, exportMenuItems, exportNote, fitText, maxTextWidth, overlayStyle, packRequest, type ExportMenuInput } from "./export";

const input = (patch: Partial<ExportMenuInput> = {}): ExportMenuInput => ({ hasImage: true, busy: false, infoText: "300 s · Gain 100", includeInfoLine: false, ...patch });
const item = (id: string, patch?: Partial<ExportMenuInput>) => exportMenuItems(input(patch)).find((i) => i.id === id)!;

describe("exportMenuItems", () => {
  it("offers PNG, JPEG, the clipboard and the info line check box, in that order", () => {
    expect(exportMenuItems(input()).map((i) => [i.id, i.label])).toEqual([
      ["png", "Save as PNG…"],
      ["jpeg", "Save as JPEG…"],
      ["copy", "Copy to clipboard"],
      ["infoLine", "Include info line"],
    ]);
  });

  it("enables the three actions with an image and nothing running", () => {
    for (const id of ["png", "jpeg", "copy"]) expect(item(id).enabled).toBe(true);
  });

  it("disables everything but the check box without an image", () => {
    for (const id of ["png", "jpeg", "copy", "infoLine"]) expect(item(id, { hasImage: false }).enabled).toBe(false);
  });

  it("disables the actions while an export runs, so two do not compete for memory", () => {
    for (const id of ["png", "jpeg", "copy"]) expect(item(id, { busy: true }).enabled).toBe(false);
  });

  it("ticks the info line only when it is wanted and there is a text to write", () => {
    expect(item("infoLine", { includeInfoLine: true }).checked).toBe(true);
    expect(item("infoLine", { includeInfoLine: false }).checked).toBe(false);
    // Nothing is pinned (or the file has none of the pinned values): the box cannot be used and does not claim to be on.
    const without = item("infoLine", { includeInfoLine: true, infoText: "  " });
    expect(without.enabled).toBe(false);
    expect(without.checked).toBe(false);
    expect(without.title).toMatch(/pin/i);
  });
});

describe("exportNote", () => {
  it("says that a comparison exports the first image, and says nothing otherwise", () => {
    expect(exportNote(true)).toMatch(/first image/);
    expect(exportNote(false)).toBeNull();
  });
});

describe("burnsInfoLine", () => {
  it("needs the tick and a text", () => {
    expect(burnsInfoLine(true, "300 s")).toBe(true);
    expect(burnsInfoLine(false, "300 s")).toBe(false);
    expect(burnsInfoLine(true, "")).toBe(false);
  });
});

describe("packRequest", () => {
  const read = (body: Uint8Array) => {
    const length = new DataView(body.buffer).getUint32(0, true);
    return { header: JSON.parse(new TextDecoder().decode(body.subarray(4, 4 + length))) as Record<string, unknown>, rest: body.subarray(4 + length) };
  };

  it("starts with the length of the JSON header, then the header, then the picture bytes", () => {
    const rgba = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]);
    const { header, rest } = read(packRequest({ path: "/Users/me/M31-view.png", format: "png" }, { width: 2, height: 1, rgba }));
    expect(header).toEqual({ path: "/Users/me/M31-view.png", format: "png", overlay: { width: 2, height: 1 } });
    expect(Array.from(rest)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
  });

  it("has no overlay entry and no bytes after the header without a picture", () => {
    const { header, rest } = read(packRequest({ format: "jpeg", quality: 90 }));
    expect(header).toEqual({ format: "jpeg", quality: 90 });
    expect(rest.length).toBe(0);
  });

  it("carries the image the export was started for", () => {
    const { header } = read(packRequest({ format: "png", imageId: 12 }));
    expect(header).toEqual({ format: "png", imageId: 12 });
  });

  it("counts the header in bytes, not in characters: a path with umlauts", () => {
    const { header } = read(packRequest({ path: "/Bilder/Größe-Müller.png" }));
    expect(header.path).toBe("/Bilder/Größe-Müller.png");
  });
});

describe("overlayStyle", () => {
  it("grows with the image, between a readable minimum and a maximum", () => {
    expect(overlayStyle(320, 200).fontPx).toBe(13);
    expect(overlayStyle(6248, 4176).fontPx).toBe(69);
    expect(overlayStyle(40000, 30000).fontPx).toBe(96);
    expect(overlayStyle(4176, 6248).fontPx).toBe(69);
  });

  it("makes a plate that is the text height plus the padding and the border on both sides", () => {
    const s = overlayStyle(6248, 4176);
    expect(s.plateHeight).toBe(Math.round(s.fontPx * 1.35) + 2 * s.padY + 2 * s.border);
  });
});

describe("maxTextWidth", () => {
  it("leaves room for the margin on both sides and for the padding of the plate", () => {
    const style = overlayStyle(1000, 800);
    const margin = Math.floor(style.plateHeight / 2);
    expect(maxTextWidth(1000, style)).toBe(1000 - 2 * margin - 2 * (style.padX + style.border));
  });

  it("is never negative on a tiny image", () => {
    expect(maxTextWidth(10, overlayStyle(10, 10))).toBe(0);
  });
});

describe("fitText", () => {
  const measure = (text: string): number => text.length * 10;

  it("keeps a text that fits", () => {
    expect(fitText(measure, "300 s", 100)).toBe("300 s");
  });

  it("cuts the end and adds an ellipsis so that the result fits", () => {
    const fitted = fitText(measure, "300 s · Gain 100 · −10 °C", 100);
    expect(fitted).toBe("300 s · G…");
    expect(measure(fitted)).toBeLessThanOrEqual(100);
  });

  it("does not leave a space in front of the ellipsis", () => {
    expect(fitText(measure, "ab cd ef", 40)).toBe("ab…");
  });

  it("is the bare ellipsis when not even one character fits", () => {
    expect(fitText(measure, "300 s", 5)).toBe("…");
  });
});

describe("baseName", () => {
  it("names the file of a Mac, a Windows or a trailing-slash path", () => {
    expect(baseName("/Users/me/Pictures/M31-view.png")).toBe("M31-view.png");
    expect(baseName("C:\\Users\\me\\M31-view.jpg")).toBe("M31-view.jpg");
    expect(baseName("/a/b/")).toBe("b");
  });
});
