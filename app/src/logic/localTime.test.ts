import { describe, expect, it } from "vitest";
import { formatLocalTime } from "./localTime";

describe("formatLocalTime", () => {
  it("shows a UTC time in the given time zone", () => {
    expect(formatLocalTime("2026-11-21T22:41:07.512Z", "Europe/Berlin")).toBe("2026-11-21 23:41");
    expect(formatLocalTime("2026-07-21T22:41:07Z", "Europe/Berlin")).toBe("2026-07-22 00:41");
    expect(formatLocalTime("2026-11-21T22:41:07Z", "UTC")).toBe("2026-11-21 22:41");
    expect(formatLocalTime("2026-11-21T22:41:07Z", "America/Los_Angeles")).toBe("2026-11-21 14:41");
  });

  it("writes midnight as 00, not 24", () => {
    expect(formatLocalTime("2026-11-21T23:05:00Z", "Europe/Berlin")).toBe("2026-11-22 00:05");
  });

  it("gives text that is no time back unchanged", () => {
    expect(formatLocalTime("sometime")).toBe("sometime");
  });
});
