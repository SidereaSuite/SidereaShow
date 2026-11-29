import { describe, expect, it } from "vitest";
import type { CardDto, DerivedDto, HeaderDto } from "../types";
import { cardText, derivedEntry, derivedPin, dropIndex, findEntry, layoutHeader, matches, missingEntry, movePinned, pinLabel, shiftPinned, togglePinned, uniquePins } from "./header";

const card = (key: string, value: string, comment: string | null = null, kind: CardDto["kind"] = "text", source: CardDto["source"] = "fits"): CardDto => ({ key, value, kind, comment, source });

const scale: DerivedDto = { key: "Pixel scale", value: "1.41″/px", kind: "text", formula: "206.265 × XPIXSZ × XBINNING / FOCALLEN", sources: ["XPIXSZ", "XBINNING", "FOCALLEN"] };

const header: HeaderDto = {
  path: "/data/m31.fits",
  hdu: { index: 0, name: "PRIMARY" },
  cards: [
    card("SIMPLE", "T", "conforms to FITS standard", "bool"),
    card("OBJECT", "M 31", "Target"),
    card("HISTORY", "calibrated"),
    card("EXPTIME", "300.0", "[s] Exposure time", "float"),
    card("COMMENT", "taken at night"),
    card("HISTORY", "stacked 20 frames"),
    card("Instrument:Camera:Name", "ASI2600", null, "text", "xisfProperty"),
    card("ZCMPTYPE", "RICE_1", null, "text", "fitsCompression"),
  ],
  derived: [scale],
};

describe("layoutHeader", () => {
  it("keeps the file order, folds COMMENT and HISTORY into one row each and sets XISF and compression cards apart", () => {
    const layout = layoutHeader(header, [], "");
    const shape = layout.items.map((item) => (item.kind === "card" ? item.entry.label : `${item.key}×${item.entries.length}`));
    expect(shape).toEqual(["SIMPLE", "OBJECT", "HISTORY×2", "EXPTIME", "COMMENT×1"]);
    expect(layout.total).toBe(6);
    expect(layout.shown).toBe(6);
    expect(layout.xisf.map((e) => e.label)).toEqual(["Instrument:Camera:Name"]);
    expect(layout.compression.map((e) => e.label)).toEqual(["ZCMPTYPE"]);
    expect(layout.derived.map((e) => e.label)).toEqual(["Pixel scale"]);
  });

  it("filters by key, value and comment without regard to case, in every group", () => {
    expect(layoutHeader(header, [], "exp").items.map((i) => (i.kind === "card" ? i.entry.label : i.key))).toEqual(["EXPTIME"]);
    expect(layoutHeader(header, [], "m 31").items).toHaveLength(1);
    expect(layoutHeader(header, [], "TARGET").items).toHaveLength(1);
    expect(layoutHeader(header, [], "asi2600").xisf).toHaveLength(1);
    expect(layoutHeader(header, [], "rice").compression).toHaveLength(1);
    expect(layoutHeader(header, [], "pixel").derived).toHaveLength(1);
    expect(layoutHeader(header, [], "1.41").derived).toHaveLength(1);
    const none = layoutHeader(header, ["OBJECT"], "zzz");
    expect([none.items, none.derived, none.xisf, none.compression, none.pinned].every((rows) => rows.length === 0)).toBe(true);
    expect(none.shown).toBe(0);
    expect(none.total).toBe(6);
  });

  it("keeps only the matching lines of COMMENT and HISTORY and drops a row with none", () => {
    const layout = layoutHeader(header, [], "stacked");
    expect(layout.items).toHaveLength(1);
    const item = layout.items[0];
    expect(item?.kind === "lines" && item.entries.map((e) => e.value)).toEqual(["stacked 20 frames"]);
    expect(item?.kind === "lines" && item.total).toBe(2);
    expect(layout.shown).toBe(1);
  });

  it("puts the pinned rows first in pin order and shows a key the file lacks dimmed with a dash", () => {
    const layout = layoutHeader(header, ["EXPTIME", "GAIN", derivedPin("Pixel scale"), derivedPin("Field of view")], "");
    expect(layout.pinned.map((e) => [e.label, e.value, e.missing])).toEqual([
      ["EXPTIME", "300.0", false],
      ["GAIN", "—", true],
      ["Pixel scale", "1.41″/px", false],
      ["Field of view", "—", true],
    ]);
  });

  it("has only the pins for a file that is not open", () => {
    const layout = layoutHeader(null, ["OBJECT"], "");
    expect(layout.pinned.map((e) => e.missing)).toEqual([true]);
    expect(layout.items).toEqual([]);
  });
});

describe("row ids", () => {
  const dup: HeaderDto = {
    ...header,
    cards: [card("A", "1"), card("DATE", "x"), card("B", "2"), card("DATE", "y"), card("Instrument:Camera:Name", "ASI", null, "text", "xisfProperty")],
  };

  it("names every row by key and occurrence, so a filter does not change them", () => {
    const all = layoutHeader(dup, ["B"], "");
    const ids = all.items.map((i) => (i.kind === "card" ? i.entry.id : ""));
    expect(ids).toEqual(["c:A#0", "c:DATE#0", "c:B#0", "c:DATE#1"]);
    expect(all.pinned[0]?.id).toBe("p:B");
    expect(all.derived[0]?.id).toBe("d:Pixel scale");
    expect(all.xisf[0]?.id).toBe("x:Instrument:Camera:Name#0");
    // Filtering for the second DATE leaves it with the id it had before.
    const some = layoutHeader(dup, [], "y");
    expect(some.items.map((i) => (i.kind === "card" ? i.entry.id : ""))).toEqual(["c:DATE#1"]);
    expect(some.byId.get("c:DATE#1")?.value).toBe("y");
    expect(all.byId.get("p:B")?.pinKey).toBe("B");
  });
});

describe("entries", () => {
  it("finds a pinned keyword or derived value and nothing for COMMENT and HISTORY", () => {
    expect(findEntry(header, "OBJECT")?.value).toBe("M 31");
    expect(findEntry(header, derivedPin("Pixel scale"))?.derived).toBe(true);
    expect(findEntry(header, "COMMENT")).toBeNull();
    expect(findEntry(header, "NOPE")).toBeNull();
    expect(findEntry(null, "OBJECT")).toBeNull();
    // A keyword of the file never matches a derived pin and the other way round.
    expect(findEntry(header, "Pixel scale")).toBeNull();
    expect(pinLabel(derivedPin("Pixel scale"))).toBe("Pixel scale");
    expect(pinLabel("OBJECT")).toBe("OBJECT");
  });

  it("tells formula and sources in the tooltip of a derived value and shows UTC times in the local zone", () => {
    expect(derivedEntry(scale).title).toContain("206.265 × XPIXSZ × XBINNING / FOCALLEN");
    expect(derivedEntry(scale).title).toContain("From: XPIXSZ, XBINNING, FOCALLEN");
    const time = derivedEntry({ key: "Local time", value: "2026-11-21T22:41:07.512Z", kind: "utc", formula: "", sources: ["DATE-OBS"] });
    expect(time.value).toMatch(/^2026-11-2[12] \d\d:41$/);
    expect(missingEntry("GAIN").title).toBe("GAIN is not in this file");
  });

  it("matches the filter on trimmed text and everything on an empty one", () => {
    const entry = findEntry(header, "EXPTIME");
    expect(entry && matches(entry, "  exposure ")).toBe(true);
    expect(entry && matches(entry, "")).toBe(true);
    expect(entry && matches(entry, "gain")).toBe(false);
  });
});

describe("pins", () => {
  it("adds a new pin at the end and removes an existing one", () => {
    expect(togglePinned(["A", "B"], "C")).toEqual(["A", "B", "C"]);
    expect(togglePinned(["A", "B", "C"], "B")).toEqual(["A", "C"]);
    expect(togglePinned([], "A")).toEqual(["A"]);
  });

  it("moves a pin before another and keeps the others in order", () => {
    expect(movePinned(["A", "B", "C", "D"], 3, 1)).toEqual(["A", "D", "B", "C"]);
    expect(movePinned(["A", "B", "C", "D"], 0, 3)).toEqual(["B", "C", "A", "D"]);
    expect(movePinned(["A", "B", "C", "D"], 0, 4)).toEqual(["B", "C", "D", "A"]);
    expect(movePinned(["A", "B", "C"], 1, 1)).toEqual(["A", "B", "C"]);
    expect(movePinned(["A", "B", "C"], 1, 2)).toEqual(["A", "B", "C"]);
    expect(movePinned(["A", "B"], 5, 0)).toEqual(["A", "B"]);
  });

  it("shifts a pin one place with Alt+arrows and stops at the ends", () => {
    expect(shiftPinned(["A", "B", "C"], "B", -1)).toEqual(["B", "A", "C"]);
    expect(shiftPinned(["A", "B", "C"], "B", 1)).toEqual(["A", "C", "B"]);
    expect(shiftPinned(["A", "B", "C"], "A", -1)).toEqual(["A", "B", "C"]);
    expect(shiftPinned(["A", "B", "C"], "C", 1)).toEqual(["A", "B", "C"]);
    expect(shiftPinned(["A", "B", "C"], "X", 1)).toEqual(["A", "B", "C"]);
  });

  it("shifts a pin among the visible pins only, hopping over the ones a filter hides", () => {
    // B is hidden: A moves down past it, next to C.
    expect(shiftPinned(["A", "B", "C"], "A", 1, ["A", "C"])).toEqual(["B", "C", "A"]);
    expect(shiftPinned(["A", "B", "C"], "C", -1, ["A", "C"])).toEqual(["C", "A", "B"]);
    expect(shiftPinned(["A", "B", "C"], "A", -1, ["A", "C"])).toEqual(["A", "B", "C"]);
    expect(shiftPinned(["A", "B", "C"], "B", 1, ["A", "C"])).toEqual(["A", "B", "C"]);
  });

  it("drops repeats from the pins and keeps the first place", () => {
    expect(uniquePins(["A", "B", "A", "C", "B"])).toEqual(["A", "B", "C"]);
    expect(uniquePins([])).toEqual([]);
  });

  it("drops a dragged row before the first row whose middle is below the pointer", () => {
    const rows = [
      { top: 0, bottom: 24 },
      { top: 24, bottom: 48 },
      { top: 48, bottom: 72 },
    ];
    expect(dropIndex(rows, -5)).toBe(0);
    expect(dropIndex(rows, 11)).toBe(0);
    expect(dropIndex(rows, 13)).toBe(1);
    expect(dropIndex(rows, 40)).toBe(2);
    expect(dropIndex(rows, 100)).toBe(3);
    expect(dropIndex([], 10)).toBe(0);
  });
});

describe("cardText", () => {
  it("writes a card as a line of a FITS header", () => {
    expect(cardText(card("EXPTIME", "300.0", "[s] Exposure time", "float"))).toBe("EXPTIME  = 300.0 / [s] Exposure time");
    expect(cardText(card("OBJECT", "M 31", null))).toBe("OBJECT   = 'M 31'");
    expect(cardText(card("OBSERVER", "O'Brien", "who"))).toBe("OBSERVER = 'O''Brien' / who");
    expect(cardText(card("SIMPLE", "T", null, "bool"))).toBe("SIMPLE   = T");
    expect(cardText(card("PEDESTAL", "", null, "empty"))).toBe("PEDESTAL =");
    expect(cardText(card("HISTORY", "calibrated"))).toBe("HISTORY calibrated");
    expect(cardText(card("Instrument:Camera:Name", "ASI", null, "text", "xisfProperty"))).toBe("Instrument:Camera:Name = 'ASI'");
  });
});
