import { describe, expect, it } from "vitest";
import { parseMenuId } from "./commands";
import menuSource from "../../src-tauri/src/menu.rs?raw";

describe("parseMenuId", () => {
  it("knows the update check of the app menu", () => {
    expect(parseMenuId("checkForUpdates")).toBe("checkForUpdates");
  });

  it("knows the Red Light switch of the View menu", () => {
    expect(parseMenuId("toggleRedLight")).toBe("toggleRedLight");
  });

  it("knows the pattern commands and rejects an id that is no command", () => {
    expect(parseMenuId("debayerPattern:RGGB")).toBe("debayerPattern:RGGB");
    expect(parseMenuId("quit")).toBeNull();
  });

  it("knows every id that menu.rs gives to an item of the menu bar", () => {
    const ids = [...menuSource.matchAll(/item\("([A-Za-z:]+)"/g)].map((match) => match[1]);
    expect(ids).toContain("checkForUpdates");
    expect(ids).toContain("toggleRedLight");
    expect(ids.filter((id) => parseMenuId(id) === null)).toEqual([]);
  });
});
