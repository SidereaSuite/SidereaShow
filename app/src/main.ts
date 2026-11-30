import { createApp } from "vue";
import App from "./App.vue";
import { openDroppedFiles, watchOpenedFiles } from "./openFromOutside";
import { loadSettings, registerThisPage } from "./state";
import { followSystemTheme } from "./theme";
import { startUpdateCheck } from "./updater";
import "./styles/tokens.css";
import "./styles/base.css";

async function start(): Promise<void> {
  followSystemTheme();
  // Before the first request: every request carries the epoch of this page load.
  await registerThisPage();
  // The panel opens as it was left: the settings come before the first paint, so it does not jump.
  await loadSettings();
  createApp(App).mount("#app");
  openDroppedFiles();
  void watchOpenedFiles();
  startUpdateCheck();
  if (import.meta.env.DEV) void import("./devTiming").then((timing) => timing.installDevTiming());
}

void start();
