// Number formats of the status bar and the toolbar.

export const formatSize = (w: number, h: number): string => `${w} × ${h}`;

export const formatBits = (bits: number, floating: boolean): string => `${bits} bit${floating ? " float" : ""}`;

/** "mono", "mono · Bayer RGGB" for a raw colour frame, "RGB". */
export function formatColour(channels: number, cfa: string | null): string {
  if (channels === 3) return "RGB";
  return cfa ? `mono · Bayer ${cfa}` : "mono";
}

export const formatPosition = (x: number, y: number): string => `x ${x}  y ${y}`;

/** Integers as they are, other values with six significant digits, a real minus sign, a dash for a value that is not finite. */
export function formatNumber(v: number | null): string {
  if (v === null || !Number.isFinite(v)) return "—";
  const text = Number.isInteger(v) ? String(v) : String(Number(v.toPrecision(6)));
  return text.replace("-", "−");
}

/** One pixel as the backend sends it: physical values and the normalised 0..1 values, `null` for NaN. */
export interface PixelReadout {
  raw: (number | null)[];
  norm: (number | null)[];
}

const normalised = (v: number | null): string => (v === null || !Number.isFinite(v) ? "—" : v.toFixed(4));

/**
 * "1832 ADU (0.0280)" for a mono pixel, "R 10 · G 20 · B 30 ADU (0.1000 · 0.2000 · 0.3000)" for colour. Only integer data are
 * camera ADU; floating point data carry no unit, because their scale is not known.
 */
export function formatPixelValue(pixel: PixelReadout, floating: boolean): string {
  const unit = floating ? "" : " ADU";
  if (pixel.raw.length === 3) {
    const raw = pixel.raw.map((v, i) => `${"RGB"[i]} ${formatNumber(v)}`).join(" · ");
    return `${raw}${unit} (${pixel.norm.map(normalised).join(" · ")})`;
  }
  return `${formatNumber(pixel.raw[0] ?? null)}${unit} (${normalised(pixel.norm[0] ?? null)})`;
}

/** The zoom (device pixels per image pixel) as a percentage: whole numbers from 10 % up, one decimal below. */
export function formatZoom(scale: number): string {
  const percent = scale * 100;
  return `${percent >= 10 ? Math.round(percent) : percent.toFixed(1)} %`;
}

/** A file name in two parts, so CSS can cut the middle: the head shrinks with an ellipsis, the tail (the end of the name) stays. */
export function splitFileName(name: string, tail = 10): { head: string; tail: string } {
  return name.length <= tail ? { head: "", tail: name } : { head: name.slice(0, name.length - tail), tail: name.slice(name.length - tail) };
}
