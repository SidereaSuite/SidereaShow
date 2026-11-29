import { createApp } from "vue";
import App from "./App.vue";
import { openDroppedFiles, openQueuedFiles } from "./openFromOutside";
import { followSystemTheme } from "./theme";
import "./styles/tokens.css";
import "./styles/base.css";

followSystemTheme();
createApp(App).mount("#app");
openDroppedFiles();
void openQueuedFiles();
