import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const plugin = vi.hoisted(() => ({ check: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn() }));
vi.mock("@tauri-apps/plugin-updater", () => ({ check: plugin.check }));

import { checkRelease, startUpdateCheck } from "./updater";

type DownloadEvent = { event: "Started"; data: { contentLength?: number } } | { event: "Progress"; data: { chunkLength: number } } | { event: "Finished" };

/** What the plugin hands back for a new version: it plays `events` while it downloads. */
function pluginUpdate(events: DownloadEvent[], overrides: { body?: string } = {}) {
  return {
    version: "0.2.0",
    body: "Notes",
    ...overrides,
    download: vi.fn(async (onEvent: (event: DownloadEvent) => void) => events.forEach(onEvent)),
    install: vi.fn(async () => undefined),
    close: vi.fn(async () => undefined),
  };
}

beforeEach(() => {
  plugin.check.mockReset();
  vi.restoreAllMocks();
});

describe("checkRelease", () => {
  it("answers null when this version is the newest", async () => {
    plugin.check.mockResolvedValue(null);
    expect(await checkRelease()).toBeNull();
  });

  it("hands on the version and the release notes, and an empty text when the release has none", async () => {
    plugin.check.mockResolvedValue(pluginUpdate([], { body: "What is new" }));
    const found = await checkRelease();
    expect([found?.version, found?.notes]).toEqual(["0.2.0", "What is new"]);
    plugin.check.mockResolvedValue(pluginUpdate([], { body: undefined }));
    expect((await checkRelease())?.notes).toBe("");
  });

  it("reports the share of the download that is done, and null while the size is not known", async () => {
    const shares: (number | null)[] = [];
    plugin.check.mockResolvedValue(
      pluginUpdate([{ event: "Started", data: { contentLength: 200 } }, { event: "Progress", data: { chunkLength: 50 } }, { event: "Progress", data: { chunkLength: 150 } }, { event: "Finished" }]),
    );
    await (await checkRelease())?.download((share) => shares.push(share));
    expect(shares).toEqual([0, 0.25, 1, 1]);

    const unknown: (number | null)[] = [];
    plugin.check.mockResolvedValue(pluginUpdate([{ event: "Started", data: {} }, { event: "Progress", data: { chunkLength: 50 } }]));
    await (await checkRelease())?.download((share) => unknown.push(share));
    expect(unknown).toEqual([null, null]);
  });

  it("gives up on a connection that stalls after 30 seconds, so the check always answers", async () => {
    plugin.check.mockResolvedValue(null);
    await checkRelease();
    expect(plugin.check).toHaveBeenCalledWith({ timeout: 30_000 });
  });

  it("lets go of the plugin's update when asked to", async () => {
    const update = pluginUpdate([]);
    plugin.check.mockResolvedValue(update);
    await (await checkRelease())?.close();
    expect(update.close).toHaveBeenCalledOnce();
  });

  it("installs through the plugin", async () => {
    const update = pluginUpdate([]);
    plugin.check.mockResolvedValue(update);
    await (await checkRelease())?.install();
    expect(update.install).toHaveBeenCalledOnce();
  });

  it("logs why the release feed could not be read and passes the failure on", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const failure = new Error("Request failed with status code 404");
    plugin.check.mockRejectedValue(failure);
    await expect(checkRelease()).rejects.toBe(failure);
    expect(warn).toHaveBeenCalledWith("The check for updates failed:", failure);
  });
});

describe("startUpdateCheck", () => {
  const timers: { scheduled: number } = { scheduled: 0 };

  beforeEach(() => {
    timers.scheduled = 0;
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {}, setTimeout: () => void timers.scheduled++ });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it("schedules the check in a release build of the app", () => {
    vi.stubEnv("DEV", false);
    startUpdateCheck();
    expect(timers.scheduled).toBe(1);
  });

  it("does not check in a development build, which is not an installed release", () => {
    vi.stubEnv("DEV", true);
    startUpdateCheck();
    expect(timers.scheduled).toBe(0);
  });

  it("does not check in a plain browser", () => {
    vi.stubEnv("DEV", false);
    vi.stubGlobal("window", { setTimeout: () => void timers.scheduled++ });
    startUpdateCheck();
    expect(timers.scheduled).toBe(0);
  });
});
