import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({
  SUPERSEDED: "superseded",
  EPOCH: 1,
  errorText: (error: unknown) => String(error),
  getHeader: vi.fn(async () => null),
  getSettings: vi.fn(),
  setSettings: vi.fn(async () => undefined),
}));

import * as api from "./api";
import { loadSettings, runCommand, state } from "./state";
import type { SettingsDto } from "./types";

const settingsWith = (theme: string): SettingsDto => ({ pinned: [], panelOpen: true, panelWidth: 0, filmstripOpen: true, infoLine: false, autoStretch: true, theme });

beforeEach(() => {
  vi.clearAllMocks();
  state.redLight = false;
});
afterEach(() => {
  state.redLight = false;
  state.helpOpen = false;
  state.aboutOpen = false;
});

describe("Red Light", () => {
  it("is switched on and off by the command", async () => {
    vi.mocked(api.getSettings).mockResolvedValue(settingsWith("system"));
    await loadSettings();
    runCommand("toggleRedLight");
    expect(state.redLight).toBe(true);
    runCommand("toggleRedLight");
    expect(state.redLight).toBe(false);
  });

  it("is remembered in the theme setting, whole settings object as for the other switches", async () => {
    vi.mocked(api.getSettings).mockResolvedValue(settingsWith("system"));
    await loadSettings();
    runCommand("toggleRedLight");
    expect(api.setSettings).toHaveBeenLastCalledWith(expect.objectContaining({ theme: "redlight", panelOpen: true }));
    runCommand("toggleRedLight");
    expect(api.setSettings).toHaveBeenLastCalledWith(expect.objectContaining({ theme: "system" }));
  });

  it("starts on when the settings say redlight", async () => {
    vi.mocked(api.getSettings).mockResolvedValue(settingsWith("redlight"));
    await loadSettings();
    expect(state.redLight).toBe(true);
  });

  it("starts off for system and for any other stored value, older files may hold dark or light", async () => {
    for (const stored of ["system", "dark", "light", "nonsense"]) {
      state.redLight = true;
      vi.mocked(api.getSettings).mockResolvedValue(settingsWith(stored));
      await loadSettings();
      expect(state.redLight, stored).toBe(false);
    }
  });

  it("is left alone while the help covers the window, like the other switches", async () => {
    vi.mocked(api.getSettings).mockResolvedValue(settingsWith("system"));
    await loadSettings();
    state.helpOpen = true;
    runCommand("toggleRedLight");
    expect(state.redLight).toBe(false);
    state.helpOpen = false;
    runCommand("toggleRedLight");
    expect(state.redLight).toBe(true);
  });
});
