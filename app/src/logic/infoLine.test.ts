import { describe, expect, it } from "vitest";
import type { CardDto, HeaderDto } from "../types";
import { derivedPin } from "./header";
import { infoText } from "./infoLine";

const card = (key: string, value: string, kind: CardDto["kind"] = "text"): CardDto => ({ key, value, kind, comment: null, source: "fits" });

const header: HeaderDto = {
  path: "/data/m31.fits",
  hdu: { index: 0, name: "PRIMARY" },
  cards: [card("OBJECT", "M 31"), card("EXPTIME", "300.0", "float"), card("GAIN", "100", "int"), card("CCD-TEMP", "-10.0", "float"), card("FILTER", "L-Pro"), card("OFFSET", "50", "int"), card("EMPTY", "", "empty")],
  derived: [{ key: "Pixel scale", value: "1.41″/px", kind: "text", formula: "", sources: [] }],
};

describe("infoText", () => {
  it("writes the usual keys in friendly words, in pin order", () => {
    expect(infoText(["OBJECT", "EXPTIME", "GAIN", "CCD-TEMP"], header)).toBe("M 31 · 300 s · Gain 100 · −10 °C");
    expect(infoText(["CCD-TEMP", "OBJECT"], header)).toBe("−10 °C · M 31");
  });

  it("leaves other keys as they stand and takes derived values as computed", () => {
    expect(infoText(["FILTER", "OFFSET", derivedPin("Pixel scale")], header)).toBe("L-Pro · 50 · 1.41″/px");
  });

  it("rounds temperatures to a tenth and keeps fractions of a second", () => {
    const warm: HeaderDto = { ...header, cards: [card("CCD-TEMP", "-9.87", "float"), card("EXPOSURE", "0.5", "float"), card("GAIN", "0.0", "float")] };
    expect(infoText(["CCD-TEMP", "EXPOSURE", "GAIN"], warm)).toBe("−9.9 °C · 0.5 s · Gain 0");
  });

  it("gives text it cannot read as a number back unchanged", () => {
    const odd: HeaderDto = { ...header, cards: [card("EXPTIME", "n/a"), card("GAIN", "high"), card("CCD-TEMP", "")] };
    expect(infoText(["EXPTIME", "GAIN", "CCD-TEMP"], odd)).toBe("n/a · high");
  });

  it("leaves out keys the file lacks and empty values, and is empty without pins or a file", () => {
    expect(infoText(["OBJECT", "MISSING", "EMPTY", "GAIN"], header)).toBe("M 31 · Gain 100");
    expect(infoText([], header)).toBe("");
    expect(infoText(["OBJECT"], null)).toBe("");
    expect(infoText([derivedPin("Field of view")], header)).toBe("");
  });
});
