// The rules of the Header section: which rows there are, how the filter cuts them, how pins are kept and what a copy puts on the
// clipboard. Everything here is pure; HeaderSection.vue only draws it.

import type { CardDto, DerivedDto, HeaderDto } from "../types";
import { formatLocalTime } from "./localTime";

/** Derived values are pinned under `derived:<name>`, so they cannot collide with a keyword of the file. */
export const DERIVED_PREFIX = "derived:";

/** The keys whose cards are lines of running text: each is one expandable row instead of dozens. */
const TEXT_KEYS = ["COMMENT", "HISTORY"];

/** One row of the panel: a card, a derived value, or a pinned key the file does not have. */
export interface Entry {
  /** Names the row in the panel (keys, focus, drag): it stays the same when a filter changes which rows there are. Set by `layoutHeader`. */
  id: string;
  /** What a pin stores: the keyword, or `derived:<name>`. Null for the lines of COMMENT and HISTORY, which cannot be pinned. */
  pinKey: string | null;
  /** The key column. */
  label: string;
  /** The value as the panel shows it (`—` for a pinned key the file lacks). */
  value: string;
  comment: string | null;
  /** The tooltip of the whole row. */
  title: string;
  derived: boolean;
  /** The card behind the row; null for derived values and missing keys. */
  card: CardDto | null;
  missing: boolean;
}

export const derivedPin = (name: string): string => DERIVED_PREFIX + name;

/** The key column of a pin: the name of a derived value without its prefix. */
export const pinLabel = (pinKey: string): string => (pinKey.startsWith(DERIVED_PREFIX) ? pinKey.slice(DERIVED_PREFIX.length) : pinKey);

export function cardEntry(card: CardDto): Entry {
  const lines = TEXT_KEYS.includes(card.key);
  return {
    id: "",
    pinKey: lines ? null : card.key,
    label: card.key,
    value: card.value,
    comment: card.comment,
    title: [`${card.key}  ${card.value}`.trimEnd(), card.comment ?? ""].filter(Boolean).join("\n"),
    derived: false,
    card,
    missing: false,
  };
}

export function derivedEntry(derived: DerivedDto): Entry {
  const value = derived.kind === "utc" ? formatLocalTime(derived.value) : derived.value;
  const from = derived.sources.join(", ");
  return {
    id: "",
    pinKey: derivedPin(derived.key),
    label: derived.key,
    value,
    comment: `from ${from}`,
    title: `${derived.key}  ${value}\n${derived.formula}\nFrom: ${from}`,
    derived: true,
    card: null,
    missing: false,
  };
}

/** A pinned key the open file does not have: dimmed, with a dash. */
export function missingEntry(pinKey: string): Entry {
  const label = pinLabel(pinKey);
  return { id: "", pinKey, label, value: "—", comment: null, title: `${label} is not in this file`, derived: pinKey.startsWith(DERIVED_PREFIX), card: null, missing: true };
}

/** The row a pin stands for in this header, or null when the file lacks it (a derived value needs its inputs, a keyword its card). */
export function findEntry(header: HeaderDto | null, pinKey: string): Entry | null {
  if (!header) return null;
  if (pinKey.startsWith(DERIVED_PREFIX)) {
    const name = pinLabel(pinKey);
    const derived = header.derived.find((d) => d.key === name);
    return derived ? derivedEntry(derived) : null;
  }
  if (TEXT_KEYS.includes(pinKey)) return null;
  const card = header.cards.find((c) => c.key === pinKey);
  return card ? cardEntry(card) : null;
}

/** Whether a row passes the filter: the text is in the key, the value or the comment, upper or lower case. */
export function matches(entry: Entry, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (q === "") return true;
  return entry.label.toLowerCase().includes(q) || entry.value.toLowerCase().includes(q) || (entry.comment ?? "").toLowerCase().includes(q);
}

/** The lines of COMMENT or HISTORY as one row. */
export interface LinesItem {
  kind: "lines";
  key: string;
  /** The lines that pass the filter. */
  entries: Entry[];
  /** All lines of the file. */
  total: number;
}
export interface CardItem {
  kind: "card";
  entry: Entry;
}

export interface HeaderLayout {
  pinned: Entry[];
  derived: Entry[];
  /** The cards of the main group in file order, COMMENT and HISTORY folded into one row each (at their first line). */
  items: (CardItem | LinesItem)[];
  /** Cards of the main group that pass the filter, and all of them. */
  shown: number;
  total: number;
  /** XISF properties and the compression cards of a FITS file: groups of their own at the end. */
  xisf: Entry[];
  compression: Entry[];
  /** Every row that has an `id`, for the keyboard. */
  byId: Map<string, Entry>;
}

const withId = (entry: Entry, id: string): Entry => ({ ...entry, id });

/** The rows of the panel for a header, the pins in their order and a filter text. */
export function layoutHeader(header: HeaderDto | null, pinned: readonly string[], query: string): HeaderLayout {
  const layout: HeaderLayout = { pinned: [], derived: [], items: [], shown: 0, total: 0, xisf: [], compression: [], byId: new Map() };
  layout.pinned = pinned
    .map((key) => withId(findEntry(header, key) ?? missingEntry(key), `p:${key}`))
    .filter((entry) => matches(entry, query));
  if (header) {
    layout.derived = header.derived.map((d) => withId(derivedEntry(d), `d:${d.key}`)).filter((entry) => matches(entry, query));

    const lines = new Map<string, LinesItem>();
    // The n-th card of a key is `<key>#n`, so a row keeps its id when others come and go.
    const seen = new Map<string, number>();
    for (const card of header.cards) {
      const n = seen.get(card.key) ?? 0;
      seen.set(card.key, n + 1);
      const entry = withId(cardEntry(card), `${card.source === "xisfProperty" ? "x" : card.source === "fitsCompression" ? "z" : "c"}:${card.key}#${n}`);
      const pass = matches(entry, query);
      if (card.source === "xisfProperty") {
        if (pass) layout.xisf.push(entry);
        continue;
      }
      if (card.source === "fitsCompression") {
        if (pass) layout.compression.push(entry);
        continue;
      }
      layout.total += 1;
      if (pass) layout.shown += 1;
      if (TEXT_KEYS.includes(card.key)) {
        let item = lines.get(card.key);
        if (!item) {
          item = { kind: "lines", key: card.key, entries: [], total: 0 };
          lines.set(card.key, item);
          layout.items.push(item);
        }
        item.total += 1;
        if (pass) item.entries.push(entry);
      } else if (pass) {
        layout.items.push({ kind: "card", entry });
      }
    }
    layout.items = layout.items.filter((item) => item.kind === "card" || item.entries.length > 0);
  }
  const rows = [...layout.pinned, ...layout.derived, ...layout.xisf, ...layout.compression];
  for (const item of layout.items) if (item.kind === "card") rows.push(item.entry);
  for (const entry of rows) layout.byId.set(entry.id, entry);
  return layout;
}

// ---- pins ------------------------------------------------------------------------------------------------------------

/** Pins or unpins a key; a new pin goes to the end. */
export const togglePinned = (pinned: readonly string[], key: string): string[] => (pinned.includes(key) ? pinned.filter((k) => k !== key) : [...pinned, key]);

/** Moves the pin at `from` so that it sits before the pin that is at `before` now (`pinned.length` for the end). */
export function movePinned(pinned: readonly string[], from: number, before: number): string[] {
  if (from < 0 || from >= pinned.length) return [...pinned];
  const to = Math.min(Math.max(before, 0), pinned.length);
  const result = [...pinned];
  const [moved] = result.splice(from, 1);
  if (moved === undefined) return [...pinned];
  result.splice(to > from ? to - 1 : to, 0, moved);
  return result;
}

/** The pins without repeats (a hand-edited settings file can have them), first one wins. */
export const uniquePins = (pinned: readonly string[]): string[] => pinned.filter((key, i) => pinned.indexOf(key) === i);

/**
 * Moves a pin one place up or down among the pins that are on screen (Alt+↑ / Alt+↓): with a filter active the pin hops over the hidden
 * ones, so the row visibly moves. At the end of the list nothing changes.
 */
export function shiftPinned(pinned: readonly string[], key: string, delta: -1 | 1, visible: readonly string[] = pinned): string[] {
  const from = pinned.indexOf(key);
  const neighbour = visible[visible.indexOf(key) + delta];
  if (from < 0 || neighbour === undefined || !visible.includes(key)) return [...pinned];
  const at = pinned.indexOf(neighbour);
  return movePinned(pinned, from, delta < 0 ? at : at + 1);
}

/** Where a dragged row lands: before the first row whose middle is below the pointer, or at the end. */
export function dropIndex(rows: readonly { top: number; bottom: number }[], y: number): number {
  const index = rows.findIndex((row) => y < (row.top + row.bottom) / 2);
  return index < 0 ? rows.length : index;
}

// ---- copy ------------------------------------------------------------------------------------------------------------

/** The card as a line of a FITS header: `EXPTIME  = 300.0 / [s] Exposure time`; text is quoted, COMMENT and HISTORY have no `=`. */
export function cardText(card: CardDto): string {
  if (TEXT_KEYS.includes(card.key)) return `${card.key} ${card.value}`.trimEnd();
  const value = card.kind === "text" ? `'${card.value.replace(/'/g, "''")}'` : card.value;
  const key = card.key.length <= 8 ? card.key.padEnd(8) : card.key;
  return `${key} = ${value}${card.comment ? ` / ${card.comment}` : ""}`.replace(/ = $/, " =");
}

/** What "Copy value" puts on the clipboard: the value as the panel shows it. */
export const valueText = (entry: Entry): string => entry.value;
