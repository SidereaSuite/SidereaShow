// The body of the `thumbnail` command (src-tauri/src/dto.rs `thumbnail_bytes`): empty while the thumbnail is not made, eight zero bytes
// when the file could not be read, otherwise width and height (u32, little endian) and width * height * 4 bytes RGBA.

export type ThumbnailBytes = { state: "pending" } | { state: "failed" } | { state: "ready"; width: number; height: number; rgba: Uint8ClampedArray<ArrayBuffer> };

export function parseThumbnail(bytes: ArrayBuffer): ThumbnailBytes {
  if (bytes.byteLength < 8) return { state: "pending" };
  const view = new DataView(bytes);
  const width = view.getUint32(0, true);
  const height = view.getUint32(4, true);
  if (width === 0 || height === 0) return { state: "failed" };
  if (bytes.byteLength !== 8 + width * height * 4) return { state: "failed" };
  return { state: "ready", width, height, rgba: new Uint8ClampedArray(bytes, 8) };
}
