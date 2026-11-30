import { beforeEach, describe, expect, it, vi } from "vitest";

const tauri = vi.hoisted(() => ({ isTauri: vi.fn(() => true) }));
vi.mock("@tauri-apps/api/core", () => tauri);
vi.mock("./api", () => ({
  SUPERSEDED: "superseded",
  EPOCH: 0,
  errorText: (error: unknown) => String(error),
  registerPage: vi.fn(),
  getHeader: vi.fn(async () => null),
  pixelAt: vi.fn(async () => null),
}));

import * as api from "./api";
import { registerThisPage, state } from "./state";

beforeEach(() => {
  vi.clearAllMocks();
  state.error = null;
});

describe("a page that could not register with the backend", () => {
  it("says so in the image area instead of leaving every request to be dropped as superseded", async () => {
    vi.mocked(api.registerPage).mockResolvedValue(false);
    await registerThisPage();
    expect(state.error?.message).toMatch(/could not reach/i);
  });

  it("says nothing when it registered", async () => {
    vi.mocked(api.registerPage).mockResolvedValue(true);
    await registerThisPage();
    expect(state.error).toBeNull();
  });

  it("says nothing outside Tauri, where there is no backend to register with", async () => {
    vi.mocked(api.registerPage).mockResolvedValue(false);
    tauri.isTauri.mockReturnValueOnce(false);
    await registerThisPage();
    expect(state.error).toBeNull();
  });
});
