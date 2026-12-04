import { describe, expect, it } from "vitest";
import { parseMenuId, patternOf, repeats } from "./commands";
import { commandForKey, passesTextField, type KeyInput } from "./keys";
import { PANEL_MAX, PANEL_MIN, clampPanelWidth, panelWidthFromSetting } from "./panel";

const key = (k: string, mods: Partial<KeyInput> = {}): KeyInput => ({ key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods });

describe("commandForKey: copy the view", () => {
  it("copies the view with Ctrl+Shift+C on Windows and Linux, and leaves Ctrl+C to the text fields", () => {
    expect(commandForKey(key("C", { ctrlKey: true, shiftKey: true }), false)).toBe("copyView");
    expect(commandForKey(key("c", { ctrlKey: true, shiftKey: true }), false)).toBe("copyView");
    expect(commandForKey(key("c", { ctrlKey: true }), false)).toBeNull();
    // The plain letter is the comparison, not the copy.
    expect(commandForKey(key("c"), false)).toBe("toggleCompare");
  });

  it("leaves Cmd+Shift+C on the Mac to the menu item, so it does not run twice", () => {
    expect(commandForKey(key("C", { metaKey: true, shiftKey: true }), true)).toBeNull();
    expect(commandForKey(key("C", { ctrlKey: true, shiftKey: true }), true)).toBeNull();
  });

  it("is a menu command of the window, like the two exports", () => {
    for (const id of ["exportPng", "exportJpeg", "copyView"]) expect(parseMenuId(id)).toBe(id);
    expect(repeats("copyView")).toBe(false);
  });
});

describe("commandForKey", () => {
  it("maps the plain keys of the viewer", () => {
    expect(commandForKey(key("0"), false)).toBe("zoomFit");
    expect(commandForKey(key("1"), false)).toBe("zoomActual");
    expect(commandForKey(key("+"), false)).toBe("zoomIn");
    expect(commandForKey(key("="), false)).toBe("zoomIn");
    expect(commandForKey(key("-"), false)).toBe("zoomOut");
    expect(commandForKey(key("a"), false)).toBe("toggleAuto");
    expect(commandForKey(key("A", { shiftKey: true }), false)).toBe("toggleAuto");
    expect(commandForKey(key("l"), false)).toBe("toggleLinked");
    expect(commandForKey(key("d"), false)).toBe("toggleDebayer");
    expect(commandForKey(key("p"), false)).toBe("togglePanel");
    expect(commandForKey(key("i"), false)).toBe("toggleInfoLine");
    expect(commandForKey(key("I", { shiftKey: true }), true)).toBe("toggleInfoLine");
    expect(commandForKey(key("P", { shiftKey: true }), true)).toBe("togglePanel");
  });

  it("maps C to the comparison, B to blinking and Space to holding the blink", () => {
    for (const mac of [false, true]) {
      expect(commandForKey(key("c"), mac)).toBe("toggleCompare");
      expect(commandForKey(key("C", { shiftKey: true }), mac)).toBe("toggleCompare");
      expect(commandForKey(key("b"), mac)).toBe("toggleBlink");
      expect(commandForKey(key("B", { shiftKey: true }), mac)).toBe("toggleBlink");
      expect(commandForKey(key(" "), mac)).toBe("holdBlink");
    }
  });

  it("leaves C, B and Space with a modifier to the system (Cmd+C copies)", () => {
    expect(commandForKey(key("c", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("c", { ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(key("b", { altKey: true }), false)).toBeNull();
    expect(commandForKey(key(" ", { ctrlKey: true }), false)).toBeNull();
  });

  it("does not let a held C, B or Space repeat", () => {
    expect(repeats("toggleCompare")).toBe(false);
    expect(repeats("toggleBlink")).toBe(false);
    expect(repeats("holdBlink")).toBe(false);
  });

  it("knows the comparison commands by their menu ids", () => {
    expect(parseMenuId("toggleCompare")).toBe("toggleCompare");
    expect(parseMenuId("toggleBlink")).toBe("toggleBlink");
  });

  it("browses the folder with the arrow keys, Home and End, on every platform", () => {
    for (const mac of [false, true]) {
      expect(commandForKey(key("ArrowLeft"), mac)).toBe("previous");
      expect(commandForKey(key("ArrowRight"), mac)).toBe("next");
      expect(commandForKey(key("Home"), mac)).toBe("first");
      expect(commandForKey(key("End"), mac)).toBe("last");
    }
  });

  it("leaves the arrow keys with a modifier to the system and to the controls that use them", () => {
    for (const mods of [{ shiftKey: true }, { ctrlKey: true }, { altKey: true }, { metaKey: true }] as Partial<KeyInput>[]) {
      expect(commandForKey(key("ArrowRight", mods), false)).toBeNull();
      expect(commandForKey(key("Home", mods), true)).toBeNull();
    }
  });

  it("lets a held arrow key repeat, so a long press goes through the folder", () => {
    expect(repeats("next")).toBe(true);
    expect(repeats("previous")).toBe(true);
    expect(repeats("first")).toBe(false);
    expect(repeats("last")).toBe(false);
  });

  it("knows the browsing commands by their menu ids", () => {
    expect(parseMenuId("next")).toBe("next");
    expect(parseMenuId("last")).toBe("last");
  });

  it("opens the help with F1 or a question mark, on every platform", () => {
    expect(commandForKey(key("F1"), false)).toBe("help");
    expect(commandForKey(key("F1"), true)).toBe("help");
    expect(commandForKey(key("?", { shiftKey: true }), false)).toBe("help");
    expect(commandForKey(key("?", { shiftKey: true }), true)).toBe("help");
    expect(commandForKey(key("?", { metaKey: true, shiftKey: true }), true)).toBeNull();
  });

  it("presents with F and leaves the presentation with Esc, on every platform", () => {
    for (const mac of [false, true]) {
      expect(commandForKey(key("f"), mac)).toBe("present");
      expect(commandForKey(key("F", { shiftKey: true }), mac)).toBe("present");
      expect(commandForKey(key("Escape"), mac)).toBe("leavePresent");
    }
  });

  it("also presents with F11 on Windows and Linux, and leaves F11 to the system on the Mac", () => {
    expect(commandForKey(key("F11"), false)).toBe("present");
    expect(commandForKey(key("F11"), true)).toBeNull();
  });

  it("takes no F with Ctrl, Cmd or Alt, which belong to the system (find)", () => {
    expect(commandForKey(key("f", { ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(key("f", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("f", { ctrlKey: true, metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("f", { altKey: true }), false)).toBeNull();
  });

  it("knows the presentation commands by their menu ids, and lets a held F not flip it at key-repeat rate", () => {
    expect(parseMenuId("present")).toBe("present");
    expect(parseMenuId("leavePresent")).toBe("leavePresent");
    expect(repeats("present")).toBe(false);
    expect(repeats("leavePresent")).toBe(false);
  });

  it("leaves Tab to the keyboard focus", () => {
    expect(commandForKey(key("Tab"), false)).toBeNull();
    expect(commandForKey(key("Tab"), true)).toBeNull();
    expect(commandForKey(key("Tab", { shiftKey: true }), false)).toBeNull();
  });

  it("opens with Ctrl+O on Windows and Linux", () => {
    expect(commandForKey(key("o", { ctrlKey: true }), false)).toBe("open");
    expect(commandForKey(key("O", { ctrlKey: true }), false)).toBe("open");
  });

  it("leaves Cmd combinations on the Mac to the menu bar, so nothing runs twice", () => {
    expect(commandForKey(key("o", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("0", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("-", { metaKey: true }), true)).toBeNull();
  });

  it("zooms in with Cmd+= and Cmd+plus on the main keyboard of the Mac (the menu only binds the number pad plus)", () => {
    expect(commandForKey(key("=", { metaKey: true }), true)).toBe("zoomIn");
    expect(commandForKey(key("+", { metaKey: true, shiftKey: true }), true)).toBe("zoomIn");
    expect(commandForKey(key("=", { metaKey: true, altKey: true }), true)).toBeNull();
  });

  it("takes Ctrl+0, Ctrl+1 and Ctrl+plus/minus on Windows and Linux", () => {
    expect(commandForKey(key("0", { ctrlKey: true }), false)).toBe("zoomFit");
    expect(commandForKey(key("1", { ctrlKey: true }), false)).toBe("zoomActual");
    expect(commandForKey(key("+", { ctrlKey: true, shiftKey: true }), false)).toBe("zoomIn");
    expect(commandForKey(key("-", { ctrlKey: true }), false)).toBe("zoomOut");
  });

  it("ignores Alt combinations and keys that mean nothing, and takes no letter with Ctrl or Cmd", () => {
    expect(commandForKey(key("a", { altKey: true }), false)).toBeNull();
    expect(commandForKey(key("a", { ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(key("p", { ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(key("i", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("d", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("x"), false)).toBeNull();
    expect(commandForKey(key("Enter"), false)).toBeNull();
  });
});

describe("passesTextField", () => {
  it("lets F1 open the help from a text field, and no key that types", () => {
    expect(passesTextField(key("F1"))).toBe(true);
    for (const k of ["?", "a", "p", "0", "-", "Escape", "Tab"]) expect(passesTextField(key(k)), k).toBe(false);
  });
});

describe("parseMenuId", () => {
  it("knows the ids of the menu items and nothing else", () => {
    expect(parseMenuId("open")).toBe("open");
    expect(parseMenuId("zoomFit")).toBe("zoomFit");
    expect(parseMenuId("togglePanel")).toBe("togglePanel");
    expect(parseMenuId("toggleAuto")).toBe("toggleAuto");
    expect(parseMenuId("toggleLinked")).toBe("toggleLinked");
    expect(parseMenuId("toggleDebayer")).toBe("toggleDebayer");
    expect(parseMenuId("toggleInfoLine")).toBe("toggleInfoLine");
    expect(parseMenuId("toggleStretch")).toBeNull();
    expect(parseMenuId("help")).toBe("help");
    expect(parseMenuId("about")).toBe("about");
    expect(parseMenuId("")).toBeNull();
  });
});

describe("pattern commands and key repeat", () => {
  it("takes the four pattern items of the View menu", () => {
    expect(parseMenuId("debayerPattern:GRBG")).toBe("debayerPattern:GRBG");
    expect(parseMenuId("debayerPattern:XXXX")).toBeNull();
    expect(patternOf("debayerPattern:BGGR")).toBe("BGGR");
    expect(patternOf("toggleDebayer")).toBeNull();
  });

  it("lets a held key repeat zooming but not flip a switch", () => {
    expect(repeats("zoomIn")).toBe(true);
    expect(repeats("zoomOut")).toBe(true);
    for (const id of ["toggleAuto", "toggleLinked", "toggleDebayer", "togglePanel", "toggleInfoLine", "open", "help", "about"] as const) expect(repeats(id)).toBe(false);
  });
});

describe("panel width", () => {
  it("keeps the width between 260 and 560", () => {
    expect(PANEL_MIN).toBe(260);
    expect(PANEL_MAX).toBe(560);
    expect(clampPanelWidth(100)).toBe(260);
    expect(clampPanelWidth(400)).toBe(400);
    expect(clampPanelWidth(900)).toBe(560);
    expect(clampPanelWidth(Math.round(333.6))).toBe(334);
  });

  it("reads the width from the settings, and ignores garbage", () => {
    expect(panelWidthFromSetting(412)).toBe(412);
    expect(panelWidthFromSetting(9999)).toBe(560);
    expect(panelWidthFromSetting(0)).toBeNull();
    expect(panelWidthFromSetting(Number.NaN)).toBeNull();
  });
});

describe("Red Light", () => {
  it("is the key R, with or without Shift, on every platform", () => {
    for (const mac of [false, true]) {
      expect(commandForKey(key("r"), mac)).toBe("toggleRedLight");
      expect(commandForKey(key("R", { shiftKey: true }), mac)).toBe("toggleRedLight");
    }
  });

  it("leaves R with a modifier to the system (Cmd+R and Ctrl+R reload in a browser)", () => {
    expect(commandForKey(key("r"), false)).toBe("toggleRedLight");
    expect(commandForKey(key("r", { metaKey: true }), true)).toBeNull();
    expect(commandForKey(key("r", { ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(key("r", { altKey: true }), false)).toBeNull();
  });

  it("is a menu command and does not repeat on a held key", () => {
    expect(parseMenuId("toggleRedLight")).toBe("toggleRedLight");
    expect(repeats("toggleRedLight")).toBe(false);
  });
});
