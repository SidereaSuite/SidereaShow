import { describe, expect, it } from "vitest";
import { LICENSE_ID, LICENSE_URL, NOTICE_URL, SOURCE_URL, versionLabel } from "./about";

describe("about", () => {
  it("names the licence and the one place where the source lives", () => {
    expect(LICENSE_ID).toBe("GPL-3.0-or-later");
    expect(SOURCE_URL).toBe("https://github.com/SidereaSuite/SidereaShow");
    expect(LICENSE_URL).toBe("https://www.gnu.org/licenses/gpl-3.0.html");
  });

  it("serves the third-party notice from the file that `pnpm gen:licenses` writes", () => {
    expect(NOTICE_URL).toBe("third-party-licenses.html");
  });

  it("shows the version the way the bug report template asks for it", () => {
    expect(versionLabel("0.1.0")).toBe("Version 0.1.0");
    expect(versionLabel("0.1.0-rc.1")).toBe("Version 0.1.0-rc.1");
  });

  it("does not make up a version when there is none", () => {
    expect(versionLabel("")).toBe("Version unknown");
  });
});
