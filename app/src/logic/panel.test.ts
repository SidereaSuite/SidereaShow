import { describe, expect, it } from "vitest";
import { PANEL_MAX, PANEL_MIN, panelWidthFromSetting, panelWidthToSetting } from "./panel";

describe("panel width in the settings", () => {
  it("treats 0 as the default width", () => {
    expect(panelWidthFromSetting(0)).toBeNull();
    expect(panelWidthToSetting(null)).toBe(0);
  });

  it("round-trips a dragged width", () => {
    expect(panelWidthFromSetting(panelWidthToSetting(340))).toBe(340);
  });

  it("clamps a width from a hand-edited file into the range the drag allows", () => {
    expect(panelWidthFromSetting(5)).toBe(PANEL_MIN);
    expect(panelWidthFromSetting(5000)).toBe(PANEL_MAX);
  });

  it("ignores a value that is not a number", () => {
    expect(panelWidthFromSetting(Number.NaN)).toBeNull();
  });
});
