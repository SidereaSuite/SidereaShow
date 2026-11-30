import { describe, expect, it } from "vitest";
import {
  CHECK_INTERVAL_MS,
  RELEASES_URL,
  checkFailureText,
  checkOutcome,
  compareVersions,
  installBlock,
  isCheckDue,
  parseVersion,
  shouldCheckAtStart,
} from "./updates";
import { SOURCE_URL } from "./about";
import releaseConfig from "../../src-tauri/tauri.release.conf.json?raw";
import releaseWorkflow from "../../../.github/workflows/release.yml?raw";
import tauriConfig from "../../src-tauri/tauri.conf.json?raw";
import updaterCapability from "../../src-tauri/capabilities/updater.json?raw";

const sign = (n: number): number => Math.sign(n);

describe("parseVersion", () => {
  it("reads major, minor, patch and the pre-release identifiers", () => {
    expect(parseVersion("1.2.3")).toEqual({ major: 1, minor: 2, patch: 3, prerelease: [] });
    expect(parseVersion("1.0.0-rc.1")).toEqual({ major: 1, minor: 0, patch: 0, prerelease: ["rc", "1"] });
  });

  it("accepts a leading v and ignores build metadata", () => {
    expect(parseVersion("v0.2.0")).toEqual({ major: 0, minor: 2, patch: 0, prerelease: [] });
    expect(parseVersion("1.0.0+abc123")).toEqual({ major: 1, minor: 0, patch: 0, prerelease: [] });
  });

  it("rejects anything that is not a version", () => {
    expect(parseVersion("")).toBeNull();
    expect(parseVersion("1.2")).toBeNull();
    expect(parseVersion("latest")).toBeNull();
    expect(parseVersion("1.2.3-")).toBeNull();
  });
});

describe("compareVersions", () => {
  it("compares the numbers as numbers, not as text", () => {
    expect(sign(compareVersions("0.1.0", "0.1.0"))).toBe(0);
    expect(sign(compareVersions("0.10.0", "0.9.0"))).toBe(1);
    expect(sign(compareVersions("1.0.0", "2.0.0"))).toBe(-1);
    expect(sign(compareVersions("1.2.10", "1.2.9"))).toBe(1);
  });

  it("puts a pre-release before its release: rc.1 < rc.2 < 1.0.0", () => {
    expect(sign(compareVersions("1.0.0-rc.1", "1.0.0-rc.2"))).toBe(-1);
    expect(sign(compareVersions("1.0.0-rc.2", "1.0.0"))).toBe(-1);
    expect(sign(compareVersions("1.0.0", "1.0.0-rc.2"))).toBe(1);
    expect(sign(compareVersions("1.0.0-rc.10", "1.0.0-rc.9"))).toBe(1);
  });

  it("follows the pre-release order of semver", () => {
    const ordered = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0"];
    for (let i = 1; i < ordered.length; i++) expect(sign(compareVersions(ordered[i - 1], ordered[i]))).toBe(-1);
  });

  it("does not let build metadata change the order", () => {
    expect(sign(compareVersions("1.0.0+1", "1.0.0+2"))).toBe(0);
  });

  it("throws on a text that is not a version", () => {
    expect(() => compareVersions("1.0", "1.0.0")).toThrow();
  });
});

describe("isCheckDue", () => {
  const now = 1_700_000_000_000;

  it("is due when there was no check yet", () => {
    expect(isCheckDue(null, now)).toBe(true);
  });

  it("is not due within a day of the last check and due from a day on", () => {
    expect(isCheckDue(now - 60_000, now)).toBe(false);
    expect(isCheckDue(now - CHECK_INTERVAL_MS + 1, now)).toBe(false);
    expect(isCheckDue(now - CHECK_INTERVAL_MS, now)).toBe(true);
  });

  it("checks when the last check lies in the future, as after a clock change", () => {
    expect(isCheckDue(now + 60_000, now)).toBe(true);
  });
});

describe("shouldCheckAtStart", () => {
  const now = 1_700_000_000_000;

  it("never checks when the automatic check is off", () => {
    expect(shouldCheckAtStart(false, null, now)).toBe(false);
    expect(shouldCheckAtStart(false, now - 2 * CHECK_INTERVAL_MS, now)).toBe(false);
  });

  it("checks when it is on and a day has passed", () => {
    expect(shouldCheckAtStart(true, null, now)).toBe(true);
    expect(shouldCheckAtStart(true, now - 2 * CHECK_INTERVAL_MS, now)).toBe(true);
    expect(shouldCheckAtStart(true, now - 1000, now)).toBe(false);
  });
});

describe("checkOutcome", () => {
  it("tells a manual check that nothing is new, and an automatic one nothing at all", () => {
    expect(checkOutcome("manual", null, null)).toBe("upToDate");
    expect(checkOutcome("automatic", null, null)).toBe("silent");
  });

  it("shows a new version to both kinds of check when none was skipped", () => {
    expect(checkOutcome("manual", "1.1.0", null)).toBe("show");
    expect(checkOutcome("automatic", "1.1.0", null)).toBe("show");
  });

  it("does not report a skipped version again to an automatic check, but still to a manual one", () => {
    expect(checkOutcome("automatic", "1.1.0", "1.1.0")).toBe("silent");
    expect(checkOutcome("manual", "1.1.0", "1.1.0")).toBe("show");
  });

  it("reports a version newer than the skipped one to an automatic check", () => {
    expect(checkOutcome("automatic", "1.1.1", "1.1.0")).toBe("show");
    expect(checkOutcome("automatic", "1.0.0", "1.0.0-rc.2")).toBe("show");
    expect(checkOutcome("automatic", "1.0.0-rc.2", "1.0.0-rc.1")).toBe("show");
  });

  it("keeps quiet about an older version than the skipped one", () => {
    expect(checkOutcome("automatic", "1.0.0-rc.1", "1.0.0-rc.2")).toBe("silent");
    expect(checkOutcome("automatic", "1.0.0-rc.2", "1.0.0")).toBe("silent");
  });

  it("ignores a stored skip that is not a version", () => {
    expect(checkOutcome("automatic", "1.1.0", "garbage")).toBe("show");
  });
});

describe("installBlock", () => {
  it("lets the update install when the installation can replace itself", () => {
    expect(installBlock(true)).toBeNull();
  });

  it("blocks it for an installation that cannot update itself, and says why", () => {
    expect(installBlock(false)).toMatch(/cannot update itself/i);
  });
});

describe("checkFailureText", () => {
  it("says plainly that no update information could be fetched", () => {
    expect(checkFailureText()).toMatch(/^No update information could be fetched\./);
  });
});

describe("the release location", () => {
  it("is the repository of the About dialog", () => {
    expect(RELEASES_URL).toBe(`${SOURCE_URL}/releases`);
  });

  it("is the one the updater endpoint of tauri.conf.json points to", () => {
    const config = JSON.parse(tauriConfig) as { plugins: { updater: { endpoints: string[] } } };
    expect(config.plugins.updater.endpoints).toEqual([`${RELEASES_URL}/latest/download/latest.json`]);
  });

  it("comes with the real public key of the updater, not the placeholder", () => {
    const config = JSON.parse(tauriConfig) as { plugins: { updater: { pubkey: string } } };
    expect(config.plugins.updater.pubkey).not.toMatch(/PLACEHOLDER/);
    // A minisign public key file: its first line is a comment that names it.
    expect(atob(config.plugins.updater.pubkey)).toMatch(/^untrusted comment: minisign public key: /);
    // The key of Siderea Show (private half: TAURI_SIGNING_PRIVATE_KEY). Another key, Planets' or a throwaway, would make every
    // installed app refuse every update.
    expect(atob(config.plugins.updater.pubkey)).toMatch(/^untrusted comment: minisign public key: 3D9D408D2BE2914E\n/);
  });

  it("is configured once: the release overlay only switches on the updater files", () => {
    expect(JSON.parse(releaseConfig)).toEqual({ bundle: { createUpdaterArtifacts: true } });
  });

  it("is where the release workflow looks for the placeholder key", () => {
    expect(releaseWorkflow).toMatch(/grep -q PLACEHOLDER app\/src-tauri\/tauri\.conf\.json/);
    expect(releaseWorkflow).not.toMatch(/grep -q PLACEHOLDER app\/src-tauri\/tauri\.release\.conf\.json/);
  });
});

describe("the permissions of the updater", () => {
  const permissions = (JSON.parse(updaterCapability) as { permissions: string[] }).permissions;

  it("let the window check, download and install, and restart", () => {
    expect(permissions).toEqual(expect.arrayContaining(["updater:default", "process:allow-restart"]));
  });

  it("let it release an update it does not use: Update.close() is the core command resources|close, which the ACL refuses without this", () => {
    expect(permissions).toContain("core:resources:allow-close");
  });
});
