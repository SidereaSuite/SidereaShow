import { describe, expect, it } from "vitest";
import { createCoalescer, createLatest, createSerial } from "./latest";

describe("createLatest", () => {
  it("counts up and only the newest request is current", () => {
    const latest = createLatest();
    const a = latest.next();
    expect(latest.isCurrent(a)).toBe(true);
    const b = latest.next();
    expect(b).toBeGreaterThan(a);
    expect(latest.isCurrent(a)).toBe(false);
    expect(latest.isCurrent(b)).toBe(true);
  });

  it("keeps two counters apart", () => {
    const renders = createLatest();
    const loads = createLatest();
    const r = renders.next();
    loads.next();
    loads.next();
    expect(renders.isCurrent(r)).toBe(true);
  });
});

describe("createCoalescer", () => {
  it("runs one job at a time and, after it, only the last value that arrived meanwhile", async () => {
    const seen: number[] = [];
    let release: () => void = () => undefined;
    const coalescer = createCoalescer<number>(
      (value) =>
        new Promise<void>((resolve) => {
          seen.push(value);
          release = resolve;
        }),
    );
    coalescer.push(1);
    coalescer.push(2);
    coalescer.push(3);
    coalescer.push(4);
    expect(seen).toEqual([1]);
    release();
    await Promise.resolve();
    await Promise.resolve();
    expect(seen).toEqual([1, 4]);
    release();
    await Promise.resolve();
    await Promise.resolve();
    // Nothing is pending any more: no third job.
    expect(seen).toEqual([1, 4]);
  });

  it("goes on after a job that failed", async () => {
    const seen: number[] = [];
    const coalescer = createCoalescer<number>(async (value) => {
      seen.push(value);
      if (value === 1) throw new Error("boom");
    });
    coalescer.push(1);
    await new Promise((resolve) => setTimeout(resolve, 0));
    coalescer.push(2);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(seen).toEqual([1, 2]);
  });
});

describe("createSerial", () => {
  it("starts a job only after the one before it has finished, in the order they came", async () => {
    const serial = createSerial();
    const log: string[] = [];
    let release: () => void = () => {};
    const first = serial(async () => {
      log.push("first start");
      await new Promise<void>((resolve) => (release = resolve));
      log.push("first end");
    });
    const second = serial(async () => {
      log.push("second");
    });
    await Promise.resolve();
    expect(log).toEqual(["first start"]);
    release();
    await Promise.all([first, second]);
    expect(log).toEqual(["first start", "first end", "second"]);
  });

  it("keeps going after a job that throws", async () => {
    const serial = createSerial();
    let ran = false;
    await serial(async () => {
      throw new Error("boom");
    });
    await serial(async () => {
      ran = true;
    });
    expect(ran).toBe(true);
  });
});
