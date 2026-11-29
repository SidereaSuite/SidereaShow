// The info line on the image: the pinned values in the order of the panel, joined by " · ", with friendly wording for the usual keys.

import type { HeaderDto } from "../types";
import { findEntry, type Entry } from "./header";

const MINUS = "−";

/** A number without trailing zeros (`300.0` is `300`, `-9.87` with one decimal is `-9.9`). */
function plain(value: string, decimals: number): string | null {
  const n = Number(value);
  if (value.trim() === "" || !Number.isFinite(n)) return null;
  return String(Number(n.toFixed(decimals))).replace("-", MINUS);
}

/** One pinned value as the info line writes it: `300 s`, `Gain 100`, `−10 °C`; everything else as it stands. */
export function infoValue(entry: Entry): string {
  const key = entry.card?.key;
  const value = entry.value;
  switch (key) {
    case "EXPTIME":
    case "EXPOSURE": {
      const n = plain(value, 3);
      return n === null ? value : `${n} s`;
    }
    case "GAIN": {
      const n = plain(value, 2);
      return n === null ? value : `Gain ${n}`;
    }
    case "CCD-TEMP":
    case "CCD_TEMP": {
      const n = plain(value, 1);
      return n === null ? value : `${n} °C`;
    }
    default:
      return value;
  }
}

/** The text of the line. A pinned key the file lacks, and an empty value, are left out: a gap would only confuse while paging through files. */
export function infoText(pinned: readonly string[], header: HeaderDto | null): string {
  const parts: string[] = [];
  for (const key of pinned) {
    const entry = findEntry(header, key);
    if (!entry || entry.value.trim() === "") continue;
    parts.push(infoValue(entry));
  }
  return parts.join(" · ");
}
