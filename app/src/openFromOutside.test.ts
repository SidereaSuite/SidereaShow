import { afterEach, describe, expect, it, vi } from "vitest";

// The open itself is the backend's; here only what the window does around it.
vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  openPath: vi.fn(() => Promise.reject("The file could not be read.")),
}));

import { openFromOutside } from "./openFromOutside";
import { state } from "./state";

afterEach(() => {
  state.helpOpen = false;
  state.aboutOpen = false;
});

describe("a file that comes from outside", () => {
  it("closes the help and the About dialog so the image shows", async () => {
    state.helpOpen = true;
    state.aboutOpen = true;
    await openFromOutside("/data/m31.fits");
    expect(state.helpOpen).toBe(false);
    expect(state.aboutOpen).toBe(false);
  });
});
