import { describe, expect, it } from "vitest";
import { openQueued, watchOpenedFiles } from "./openedFiles";

/** Fake backend: a queue that `take` empties, and a way to fire the event. */
function fake(initial: string[] = []) {
  const queue = [...initial];
  const opened: string[] = [];
  const calls: string[] = [];
  let fire: () => void = () => undefined;
  return {
    queue,
    opened,
    calls,
    fire: () => fire(),
    deps: {
      listen: (handler: () => void) => {
        calls.push("listen");
        fire = handler;
        return Promise.resolve();
      },
      take: () => {
        calls.push("take");
        return Promise.resolve(queue.splice(0));
      },
      open: (path: string) => {
        opened.push(path);
        return Promise.resolve();
      },
    },
  };
}

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("openQueued", () => {
  it("opens the file of the queue", async () => {
    const f = fake(["/data/m31.fits"]);
    await openQueued(f.deps);
    expect(f.opened).toEqual(["/data/m31.fits"]);
  });

  it("opens the first file of a request with several and leaves the rest to the folder", async () => {
    const f = fake(["/data/a.fits", "/data/b.fits"]);
    await openQueued(f.deps);
    expect(f.opened).toEqual(["/data/a.fits"]);
  });

  it("opens nothing for an empty queue", async () => {
    const f = fake();
    await openQueued(f.deps);
    expect(f.opened).toEqual([]);
  });

  it("does not reject when there is no backend", async () => {
    const opened: string[] = [];
    await expect(
      openQueued({ take: () => Promise.reject(new Error("no tauri")), open: (p) => (opened.push(p), Promise.resolve()) }),
    ).resolves.toBeUndefined();
    expect(opened).toEqual([]);
  });
});

describe("watchOpenedFiles", () => {
  it("listens before it takes, so no request falls between the two", async () => {
    const f = fake(["/data/cold.fits"]);
    await watchOpenedFiles(f.deps);
    expect(f.calls).toEqual(["listen", "take"]);
    expect(f.opened).toEqual(["/data/cold.fits"]);
  });

  it("opens a file that arrives while the window is running", async () => {
    const f = fake();
    await watchOpenedFiles(f.deps);
    f.queue.push("/data/warm.fits");
    f.fire();
    await settle();
    expect(f.opened).toEqual(["/data/warm.fits"]);
  });

  it("opens each request once", async () => {
    const f = fake(["/data/one.fits"]);
    await watchOpenedFiles(f.deps);
    f.fire();
    await settle();
    expect(f.opened).toEqual(["/data/one.fits"]);
  });

  it("does not reject when the event cannot be listened to", async () => {
    const f = fake(["/data/m31.fits"]);
    await expect(watchOpenedFiles({ ...f.deps, listen: () => Promise.reject(new Error("no tauri")) })).resolves.toBeUndefined();
    // Without the event the queue is still taken once, so a cold start works.
    expect(f.opened).toEqual(["/data/m31.fits"]);
  });
});
