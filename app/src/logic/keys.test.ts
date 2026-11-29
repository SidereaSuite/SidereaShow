import { describe, expect, it } from "vitest";
import { parseMenuId } from "./commands";
import { commandForKey, type KeyInput } from "./keys";
import { PANEL_MAX, PANEL_MIN, clampPanelWidth, parseStoredWidth } from "./panel";

const key = (k: string, mods: Partial<KeyInput> = {}): KeyInput => ({ key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods });

describe("commandForKey", () => {
  it("maps the plain keys of the viewer", () => {
    expect(commandForKey(key("0"), false)).toBe("zoomFit");
    expect(commandForKey(key("1"), false)).toBe("zoomActual");
    expect(commandForKey(key("+"), false)).toBe("zoomIn");
    expect(commandForKey(key("="), false)).toBe("zoomIn");
    expect(commandForKey(key("-"), false)).toBe("zoomOut");
    expect(commandForKey(key("a"), false)).toBe("toggleStretch");
    expect(commandForKey(key("A", { shiftKey: true }), false)).toBe("toggleStretch");
    expect(commandForKey(key("Tab"), false)).toBe("togglePanel");
    expect(commandForKey(key("Tab"), true)).toBe("togglePanel");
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

  it("ignores Alt combinations, Shift+Tab and keys that mean nothing", () => {
    expect(commandForKey(key("a", { altKey: true }), false)).toBeNull();
    expect(commandForKey(key("Tab", { shiftKey: true }), false)).toBeNull();
    expect(commandForKey(key("a", { ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(key("x"), false)).toBeNull();
    expect(commandForKey(key("Enter"), false)).toBeNull();
  });
});

describe("parseMenuId", () => {
  it("knows the ids of the menu items and nothing else", () => {
    expect(parseMenuId("open")).toBe("open");
    expect(parseMenuId("zoomFit")).toBe("zoomFit");
    expect(parseMenuId("togglePanel")).toBe("togglePanel");
    expect(parseMenuId("help")).toBeNull();
    expect(parseMenuId("")).toBeNull();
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

  it("reads a remembered width, and ignores garbage", () => {
    expect(parseStoredWidth("412")).toBe(412);
    expect(parseStoredWidth("9999")).toBe(560);
    expect(parseStoredWidth(null)).toBeNull();
    expect(parseStoredWidth("")).toBeNull();
    expect(parseStoredWidth("wide")).toBeNull();
    expect(parseStoredWidth("NaN")).toBeNull();
  });
});
