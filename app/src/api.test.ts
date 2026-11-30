import { beforeEach, describe, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => core);

import * as api from "./api";

beforeEach(() => {
  core.invoke.mockReset();
});

describe("the epoch of a page load", () => {
  it("comes from the backend and goes with every request", async () => {
    core.invoke.mockResolvedValueOnce(7);
    await api.registerPage();
    expect(core.invoke).toHaveBeenCalledWith("register_page");
    expect(api.EPOCH).toBe(7);
    core.invoke.mockResolvedValue(null);
    await api.openPath("/n/a.fits", 3);
    expect(core.invoke).toHaveBeenLastCalledWith("open_path", { path: "/n/a.fits", epoch: 7, requestId: 3 });
  });

  it("is 0 without an answer from the backend: below every epoch it hands out, so this page can never outrank a later one", async () => {
    vi.resetModules();
    const fresh = await import("./api");
    expect(fresh.EPOCH).toBe(0);
    core.invoke.mockRejectedValueOnce(new Error("not in Tauri"));
    await fresh.registerPage();
    expect(fresh.EPOCH).toBe(0);
  });
});
