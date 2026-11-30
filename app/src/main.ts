import { createApp } from "vue";
import App from "./App.vue";
import { registerPage } from "./api";
import { openDroppedFiles, watchOpenedFiles } from "./openFromOutside";
import { loadSettings } from "./state";
import { followSystemTheme } from "./theme";
import "./styles/tokens.css";
import "./styles/base.css";

async function start(): Promise<void> {
  followSystemTheme();
  // Before the first request: every request carries the epoch of this page load.
  await registerPage();
  // The panel opens as it was left: the settings come before the first paint, so it does not jump.
  await loadSettings();
  createApp(App).mount("#app");
  openDroppedFiles();
  void watchOpenedFiles();
  if (import.meta.env.DEV) void import("./devTiming").then((timing) => timing.installDevTiming());
}

void start();
