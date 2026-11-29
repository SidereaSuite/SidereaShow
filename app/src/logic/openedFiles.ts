// Files the system asks the app to open (Finder, Explorer, a second start): the backend queues them (src-tauri/src/opening.rs), the
// window empties the queue at startup and whenever the `files-opened` event says there is something new.

export interface OpenedFilesDeps {
  /** Calls `handler` for every `files-opened` event from now on. */
  listen: (handler: () => void) => Promise<unknown>;
  /** The queued paths, oldest first; the backend's queue is empty afterwards. */
  take: () => Promise<string[]>;
  open: (path: string) => Promise<void>;
}

/**
 * Takes the queue and opens one file of it. Several files in one request (a selection opened from Finder) open the first one: the
 * others are its neighbours in the folder and the arrow keys and the filmstrip reach them. Never rejects: outside Tauri there is
 * no queue, and a file that does not open shows its error in the window.
 */
export async function openQueued(deps: Pick<OpenedFilesDeps, "take" | "open">): Promise<void> {
  try {
    const first = (await deps.take())[0];
    if (first) await deps.open(first);
  } catch {
    // Not running inside Tauri.
  }
}

/**
 * Listens first, then empties the queue once: a request that arrives between the two is announced by an event and found by the
 * take at the latest, none is lost; a file taken twice cannot happen, as taking empties the queue.
 */
export async function watchOpenedFiles(deps: OpenedFilesDeps): Promise<void> {
  try {
    await deps.listen(() => void openQueued(deps));
  } catch {
    // Not running inside Tauri, or the event is not allowed: the start still finds what was queued before it.
  }
  await openQueued(deps);
}
