import { describe, expect, it } from "vitest";
import { parseThumbnail } from "./thumbnail";

function body(width: number, height: number, pixels: number[]): ArrayBuffer {
  const bytes = new Uint8Array(8 + pixels.length);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, width, true);
  view.setUint32(4, height, true);
  bytes.set(pixels, 8);
  return bytes.buffer;
}

describe("parseThumbnail", () => {
  it("is pending for an empty body", () => {
    expect(parseThumbnail(new ArrayBuffer(0))).toEqual({ state: "pending" });
  });

  it("is failed for eight zero bytes", () => {
    expect(parseThumbnail(new ArrayBuffer(8))).toEqual({ state: "failed" });
  });

  it("reads the size and the pixels", () => {
    const parsed = parseThumbnail(body(2, 1, [1, 2, 3, 255, 4, 5, 6, 255]));
    expect(parsed.state).toBe("ready");
    if (parsed.state !== "ready") return;
    expect([parsed.width, parsed.height]).toEqual([2, 1]);
    expect(Array.from(parsed.rgba)).toEqual([1, 2, 3, 255, 4, 5, 6, 255]);
  });

  it("does not trust a body whose length does not fit its size", () => {
    expect(parseThumbnail(body(2, 2, [1, 2, 3, 255])).state).toBe("failed");
  });
});
