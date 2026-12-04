import { describe, expect, it } from "vitest";
import { dataTheme, imageAreaTheme, redLightFromSetting, settingFromRedLight } from "./theme";

describe("dataTheme", () => {
  it("follows the system while Red Light is off", () => {
    expect(dataTheme(false, true)).toBe("dark");
    expect(dataTheme(false, false)).toBe("light");
  });

  it("is red whatever the system shows while Red Light is on", () => {
    expect(dataTheme(true, true)).toBe("redlight");
    expect(dataTheme(true, false)).toBe("redlight");
  });
});

describe("the theme setting", () => {
  it("means Red Light only for the value redlight", () => {
    expect(redLightFromSetting("redlight")).toBe(true);
    expect(redLightFromSetting("system")).toBe(false);
  });

  it("treats every other stored value as the system, older files may hold dark or light", () => {
    for (const stored of ["dark", "light", "", "Redlight", "red", "nonsense"]) expect(redLightFromSetting(stored), stored).toBe(false);
  });

  it("is written as system or redlight", () => {
    expect(settingFromRedLight(true)).toBe("redlight");
    expect(settingFromRedLight(false)).toBe("system");
  });
});

describe("imageAreaTheme", () => {
  it("stays dark in the dark and the light appearance, and turns red with Red Light", () => {
    expect(imageAreaTheme(false)).toBe("dark");
    expect(imageAreaTheme(true)).toBe("redlight");
  });
});
