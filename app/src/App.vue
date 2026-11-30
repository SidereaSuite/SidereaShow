<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import AboutDialog from "./components/AboutDialog.vue";
import Filmstrip from "./components/Filmstrip.vue";
import HelpView from "./components/HelpView.vue";
import ImageView from "./components/ImageView.vue";
import SidePanel from "./components/SidePanel.vue";
import StatusBar from "./components/StatusBar.vue";
import Toolbar from "./components/Toolbar.vue";
import UpdateDialog from "./components/UpdateDialog.vue";
import { watchExportMenu } from "./exportView";
import { parseMenuId, repeats } from "./logic/commands";
import { commandForKey, passesTextField } from "./logic/keys";
import { isMac } from "./logic/platform";
import { blinkActive, overlayOpen, presentation, runCommand, state, thumbnailReady, updateDialogVisible, watchFullscreen } from "./state";
import type { ThumbnailReadyDto } from "./types";

// The panel is part of the grid: a dragged width goes in as a custom property, the default is the token --side.
const mainStyle = computed(() => (state.panelWidth === null ? {} : { "--panel-w": `${state.panelWidth}px` }));

/** Keys that belong to a text field or a menu must reach it. */
function takesTyping(target: EventTarget | null): boolean {
  return target instanceof HTMLInputElement || target instanceof HTMLSelectElement || target instanceof HTMLTextAreaElement || (target instanceof HTMLElement && target.isContentEditable);
}

function onKeydown(event: KeyboardEvent): void {
  // The help and the About dialog have their own keys; the viewer's keys do not reach the window under them.
  if (overlayOpen()) return;
  if (event.defaultPrevented || event.isComposing || (takesTyping(event.target) && !passesTextField(event))) return;
  const command = commandForKey(event, isMac);
  // A held Space must not reach the control that has the focus either (it would scroll a list or press a button in some engines).
  if (command === "holdBlink" && event.repeat && blinkActive()) {
    event.preventDefault();
    return;
  }
  if (!command || (event.repeat && !repeats(command))) return;
  // Esc is a key of the presentation, the comparison and the menu of a tile only: outside of them, it stays with whatever else may want it.
  if (command === "leavePresent" && !presentation.view.on && !state.compare.on && state.tileMenu === null) return;
  // Space holds the blinking; at any other time it belongs to the control that has the focus (a button, a tile).
  if (command === "holdBlink") {
    if (!blinkActive()) return;
    spaceHeld = true;
  }
  event.preventDefault();
  runCommand(command);
}

// A button takes its click when Space is released: a Space that held the blink must not also press the button that has the focus.
let spaceHeld = false;
function onKeyup(event: KeyboardEvent): void {
  if (event.key === " " && spaceHeld) {
    spaceHeld = false;
    event.preventDefault();
  }
}

let unlisten: UnlistenFn | undefined;
let unlistenThumbnails: UnlistenFn | undefined;
let unlistenFullscreen: UnlistenFn | undefined;
onMounted(async () => {
  watchExportMenu();
  window.addEventListener("keydown", onKeydown);
  window.addEventListener("keyup", onKeyup);
  try {
    // The native menu bar of the Mac sends the id of the item that was clicked.
    unlisten = await listen<string>("menu-action", (event) => {
      const command = parseMenuId(event.payload);
      if (command) runCommand(command);
    });
    // The backend makes the thumbnails of the filmstrip in the background and says when one is there.
    unlistenThumbnails = await listen<ThumbnailReadyDto>("thumbnail-ready", (event) => thumbnailReady(event.payload));
  } catch {
    // Not running inside Tauri.
  }
  // The system can leave full screen by itself (the green button, Ctrl+Cmd+F): the presentation ends with it.
  unlistenFullscreen = await watchFullscreen();
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
  window.removeEventListener("keyup", onKeyup);
  unlisten?.();
  unlistenThumbnails?.();
  unlistenFullscreen?.();
});
</script>

<template>
  <!-- inert: while the help, the About dialog or the dialog of a new version is open, nothing behind it takes focus or clicks -->
  <div class="app" :class="{ present: presentation.view.on }" :inert="overlayOpen()">
    <!-- The presentation leaves only the image: no toolbar, panel, filmstrip or status bar (docs/design.md). The panel and the filmstrip
         stay mounted and are only hidden, so what they hold (the header filter, open rows, the strip's scroll position) is still there
         afterwards. -->
    <Toolbar v-if="!presentation.view.on" />
    <div class="main" :class="{ nopanel: !state.panelOpen || presentation.view.on }" :style="mainStyle">
      <div class="stage">
        <ImageView />
        <Filmstrip />
      </div>
      <SidePanel v-if="state.panelOpen" v-show="!presentation.view.on" />
    </div>
    <StatusBar v-if="!presentation.view.on" />
  </div>
  <!-- About opened from the help, and the dialog of a new version that Check for Updates… found, sit above it: the help is inert then, so Tab cannot leave them -->
  <HelpView v-if="state.helpOpen" :inert="state.aboutOpen || updateDialogVisible()" />
  <AboutDialog v-if="state.aboutOpen" />
  <!-- The dialog of a new version waits until the help and About are closed; it covers the window like they do -->
  <UpdateDialog />
</template>

<style scoped>
.app {
  display: grid;
  grid-template-rows: var(--toolbar) 1fr var(--status);
  height: 100vh;
}
.app.present {
  grid-template-rows: 1fr;
}
.main {
  display: grid;
  grid-template-columns: 1fr var(--panel-w, var(--side));
  min-height: 0;
}
.main.nopanel {
  grid-template-columns: 1fr;
}
.stage {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  grid-template-rows: 1fr auto;
  min-width: 0;
  min-height: 0;
}
</style>
