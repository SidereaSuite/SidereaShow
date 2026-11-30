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

  it("stays the time of the load when there is no backend to ask", async () => {
    const before = api.EPOCH;
    core.invoke.mockRejectedValueOnce(new Error("not in Tauri"));
    await api.registerPage();
    expect(api.EPOCH).toBe(before);
  });
});
