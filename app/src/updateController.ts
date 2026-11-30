// The flow of the updater (SIDSHOW-19): the check at the start and from the menu, the dialog with its three answers, Install and
// Restart. Everything the Tauri plugins, the clock and the storage do comes in through `UpdaterDeps`, so the flow is a unit test
// (updateController.test.ts) and updater.ts only supplies the real calls. The rules themselves are in logic/updates.ts.

import { reactive } from "vue";
import { checkFailureText, checkOutcome, installBlock, shouldCheckAtStart, type CheckMode } from "./logic/updates";

const KEY_AUTO = "show-update-auto";
const KEY_LAST_CHECK = "show-update-last-check";
const KEY_SKIPPED = "show-update-skipped";

/** The new version as the release feed describes it, with the two steps that fetch and install it. */
export interface AvailableUpdate {
  version: string;
  /** The release notes, plain text; empty when the release has none. */
  notes: string;
  /** Downloads the update; `onProgress` gets the share done (0..1), or null while the size is not known. */
  download(onProgress: (fraction: number | null) => void): Promise<void>;
  /** Installs what was downloaded. On Windows this ends the app, so it comes last before `relaunch`. */
  install(): Promise<void>;
  /** Lets go of what the plugin holds for this update; called when the dialog closes without installing. */
  close(): Promise<void> | void;
}

export interface KeyValueStore {
  get(key: string): string | null;
  set(key: string, value: string): void;
}

export interface UpdaterDeps {
  /** Asks the release feed; null when this version is the newest. Rejects when the feed cannot be reached (also: while it is not public yet). */
  check(): Promise<AvailableUpdate | null>;
  relaunch(): Promise<void>;
  /** Whether this installation can replace itself (false for a Linux .deb and the portable Windows EXE). */
  installSupported(): Promise<boolean>;
  now(): number;
  storage: KeyValueStore;
}

/** What a manual check tells besides the dialog: the app is up to date, or no information could be fetched. */
export interface UpdateNote {
  text: string;
  failure: boolean;
}

const errorMessage = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** Lets go of an update; a failure to do so is of no interest to anyone. */
function release(update: AvailableUpdate | null): void {
  if (update) void Promise.resolve(update.close()).catch(() => undefined);
}

export function createUpdater(deps: UpdaterDeps) {
  const state = reactive({
    /** About > Check for updates automatically. */
    auto: deps.storage.get(KEY_AUTO) !== "off",
    checking: false,
    installing: false,
    progress: null as number | null,
    /** The update the dialog shows; null = no dialog. */
    update: null as { version: string; notes: string; canInstall: boolean } | null,
    /** The dialog was asked for (Check for Updates…), not found by the check at the start; About steps aside only for the first. */
    offeredManually: false,
    /** Why the last install failed (shown in the dialog). */
    error: null as string | null,
    /** The answer of the last manual check, unless it opened the dialog. An automatic check never sets it. */
    note: null as UpdateNote | null,
  });
  let pending: AvailableUpdate | null = null;

  const lastCheck = (): number | null => {
    const stored = deps.storage.get(KEY_LAST_CHECK);
    return stored !== null && Number.isFinite(Number(stored)) ? Number(stored) : null;
  };

  async function check(mode: CheckMode): Promise<void> {
    if (state.checking || state.installing) return;
    state.checking = true;
    if (mode === "manual") state.note = null;
    // The attempt counts as the day's check, so a computer without a connection does not ask at every start.
    deps.storage.set(KEY_LAST_CHECK, String(deps.now()));
    try {
      const found = await deps.check();
      const outcome = checkOutcome(mode, found?.version ?? null, deps.storage.get(KEY_SKIPPED));
      if (outcome === "upToDate") state.note = { text: "Siderea Show is up to date.", failure: false };
      if (outcome === "show" && found) {
        release(pending);
        pending = found;
        state.error = null;
        state.progress = null;
        // A refused or missing command must not hide the version: it is then offered as one the app cannot install itself.
        const canInstall = await deps.installSupported().catch(() => false);
        state.offeredManually = mode === "manual";
        state.update = { version: found.version, notes: found.notes, canInstall };
      } else {
        release(found);
      }
    } catch {
      // An automatic check that fails is not worth a word (while the repository is private it always fails); a manual one says so.
      if (mode === "manual") state.note = { text: checkFailureText(), failure: true };
    } finally {
      state.checking = false;
    }
  }

  return {
    state,
    /** The check at the start of the app: only when it is on and a day has passed. */
    startCheck: async (): Promise<void> => {
      if (shouldCheckAtStart(state.auto, lastCheck(), deps.now())) await check("automatic");
    },
    /** Check for Updates…: always asks at once. */
    checkNow: (): Promise<void> => check("manual"),
    /** Install and Restart. */
    install: async (): Promise<void> => {
      if (!pending || !state.update || state.installing) return;
      if (installBlock(state.update.canInstall) !== null) return;
      state.installing = true;
      state.error = null;
      try {
        await pending.download((fraction) => (state.progress = fraction));
        await pending.install();
        await deps.relaunch();
      } catch (error) {
        state.error = `Could not install the update: ${errorMessage(error)}`;
        state.installing = false;
      }
    },
    /** Later: closes the dialog; the next automatic check offers the version again. */
    later: (): void => {
      if (state.installing) return;
      release(pending);
      pending = null;
      state.update = null;
    },
    /** Skip This Version: automatic checks keep quiet about it and older ones; a newer version is reported. */
    skip: (): void => {
      if (state.installing || !state.update) return;
      deps.storage.set(KEY_SKIPPED, state.update.version);
      release(pending);
      pending = null;
      state.update = null;
    },
    setAuto: (on: boolean): void => {
      state.auto = on;
      deps.storage.set(KEY_AUTO, on ? "on" : "off");
    },
    clearNote: (): void => {
      state.note = null;
    },
  };
}
