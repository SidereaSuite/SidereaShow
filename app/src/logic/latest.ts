// "Only the newest request counts", for the window's side of the races (the backend has the same rule, see src-tauri/src/latest.rs).

export interface Latest {
  /** Starts a request and makes it the newest; returns its id. */
  next(): number;
  /** Whether no newer request has been started since. */
  isCurrent(id: number): boolean;
}

export function createLatest(): Latest {
  let newest = 0;
  return {
    next: () => ++newest,
    isCurrent: (id) => id === newest,
  };
}

export interface Coalescer<T> {
  push(value: T): void;
}

/**
 * Runs `run` for the pushed values, one at a time. While a job runs, the values that arrive are not queued up: only the last one is
 * kept and runs next. It is what keeps the pixel read-out from piling up requests while the pointer moves. A job that fails does not
 * stop the following ones.
 */
export function createCoalescer<T>(run: (value: T) => Promise<void>): Coalescer<T> {
  let busy = false;
  let pending: { value: T } | null = null;

  async function drain(): Promise<void> {
    busy = true;
    try {
      while (pending) {
        const { value } = pending;
        pending = null;
        try {
          await run(value);
        } catch {
          // The next value gets its turn.
        }
      }
    } finally {
      busy = false;
    }
  }

  return {
    push(value) {
      pending = { value };
      if (!busy) void drain();
    },
  };
}
