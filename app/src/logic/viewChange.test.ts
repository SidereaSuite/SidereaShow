import { describe, expect, it } from "vitest";
import type { ViewStateDto } from "../types";
import { createViewControl, optimisticDebayer } from "./viewChange";

const view = (patch: Partial<ViewStateDto> = {}): ViewStateDto => ({
  imageId: 1,
  auto: true,
  linked: true,
  channel: "rgb",
  channels: 3,
  debayer: { available: true, enabled: true, pattern: "RGGB", fromHeader: true, failed: false },
  compareChannels: null,
  black: [0, 0, 0],
  white: [1, 1, 1],
  ...patch,
});

/** A window with one document; `calls` are the requests that reached the "backend", answered when the test says so. */
function setup(initial: ViewStateDto | null = view()) {
  const log = { applied: [] as ViewStateDto[], failures: [] as string[] };
  const document = { view: initial };
  const control = createViewControl({
    current: () => document.view,
    apply: (v) => {
      document.view = v;
      log.applied.push(v);
    },
    fail: (m) => log.failures.push(m),
    reread: async () => view({ auto: false }),
    errorText: (e) => (e instanceof Error ? e.message : String(e)),
    superseded: "superseded",
  });
  const pending: { resolve: (v: ViewStateDto) => void; reject: (e: Error) => void; started: boolean }[] = [];
  const call = () =>
    new Promise<ViewStateDto>((resolve, reject) => {
      pending.push({ resolve, reject, started: true });
    });
  return { control, document, log, pending, call };
}

const tick = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

describe("optimisticDebayer", () => {
  it("switches on only when there is a pattern, and a pick sets it", () => {
    const v = view({ debayer: { available: true, enabled: false, pattern: null, fromHeader: false, failed: false } });
    optimisticDebayer(v, true);
    expect(v.debayer.enabled).toBe(false);
    optimisticDebayer(v, true, "GRBG");
    expect(v.debayer).toMatchObject({ enabled: true, pattern: "GRBG" });
    optimisticDebayer(v, false);
    expect(v.debayer.enabled).toBe(false);
  });
});

describe("createViewControl", () => {
  it("follows the click at once, so a second click reads what the first one made", async () => {
    const { control, document, call } = setup();
    void control.change((v) => (v.auto = false), call);
    expect(document.view?.auto).toBe(false);
    void control.change((v) => (v.auto = !v.auto), call);
    expect(document.view?.auto).toBe(true);
  });

  it("sends the changes in the order they were made, one after the other", async () => {
    const { control, pending, call } = setup();
    void control.change((v) => (v.auto = false), call);
    void control.change((v) => (v.linked = false), call);
    await tick();
    expect(pending).toHaveLength(1);
    pending[0]?.resolve(view({ auto: false }));
    await tick();
    expect(pending).toHaveLength(2);
  });

  it("applies the answer of the newest change only", async () => {
    const { control, log, pending, call } = setup();
    void control.change((v) => (v.auto = false), call);
    void control.change((v) => (v.linked = false), call);
    await tick();
    pending[0]?.resolve(view({ auto: false }));
    await tick();
    pending[1]?.resolve(view({ auto: false, linked: false }));
    await tick();
    expect(log.applied).toEqual([view({ auto: false, linked: false })]);
  });

  it("drops the answer for an image that has been replaced meanwhile", async () => {
    const { control, document, log, pending, call } = setup();
    void control.change((v) => (v.auto = false), call);
    await tick();
    // The next file arrives (another image id) before the answer of the change on the old one.
    const next = view({ imageId: 2, channels: 1 });
    document.view = next;
    pending[0]?.resolve(view({ imageId: 1, auto: false }));
    await tick();
    expect(log.applied).toEqual([]);
    expect(document.view).toBe(next);
  });

  it("ignores a change that was overtaken in the backend", async () => {
    const { control, log, pending, call } = setup();
    void control.change((v) => (v.auto = false), call);
    await tick();
    pending[0]?.reject(new Error("superseded"));
    await tick();
    expect(log.failures).toEqual([]);
    expect(log.applied).toEqual([]);
  });

  it("shows another failure and reads the state again", async () => {
    const { control, log, pending, call } = setup();
    void control.change((v) => (v.auto = false), call);
    await tick();
    pending[0]?.reject(new Error("The debayer failed."));
    await tick();
    expect(log.failures).toEqual(["The debayer failed."]);
    expect(log.applied).toEqual([view({ auto: false })]);
  });

  it("does nothing without a document", async () => {
    const { control, pending, call } = setup(null);
    await control.change(() => {}, call);
    expect(pending).toHaveLength(0);
  });
});
