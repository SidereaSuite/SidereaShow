<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import Filmstrip from "./components/Filmstrip.vue";
import ImageView from "./components/ImageView.vue";
import SidePanel from "./components/SidePanel.vue";
import StatusBar from "./components/StatusBar.vue";
import Toolbar from "./components/Toolbar.vue";
import { parseMenuId } from "./logic/commands";
import { commandForKey } from "./logic/keys";
import { isMac } from "./logic/platform";
import { runCommand, state } from "./state";

// The panel is part of the grid: a dragged width goes in as a custom property, the default is the token --side.
const mainStyle = computed(() => (state.panelWidth === null ? {} : { "--panel-w": `${state.panelWidth}px` }));

/** Keys that belong to a text field or a menu must reach it. */
function takesTyping(target: EventTarget | null): boolean {
  return target instanceof HTMLInputElement || target instanceof HTMLSelectElement || target instanceof HTMLTextAreaElement || (target instanceof HTMLElement && target.isContentEditable);
}

function onKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing || takesTyping(event.target)) return;
  const command = commandForKey(event, isMac);
  if (!command) return;
  // Tab leaves the window's controls as usual; it toggles the panel only from the image area or from nothing.
  if (command === "togglePanel" && event.key === "Tab") {
    const target = event.target;
    const free = target === document.body || (target instanceof HTMLElement && target.closest(".view") !== null);
    if (!free) return;
  }
  event.preventDefault();
  runCommand(command);
}

let unlisten: UnlistenFn | undefined;
onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  try {
    // The native menu bar of the Mac sends the id of the item that was clicked.
    unlisten = await listen<string>("menu-action", (event) => {
      const command = parseMenuId(event.payload);
      if (command) runCommand(command);
    });
  } catch {
    // Not running inside Tauri.
  }
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
  unlisten?.();
});
</script>

<template>
  <div class="app">
    <Toolbar />
    <div class="main" :class="{ nopanel: !state.panelOpen }" :style="mainStyle">
      <div class="stage">
        <ImageView />
        <Filmstrip :visible="false" />
      </div>
      <SidePanel v-if="state.panelOpen" />
    </div>
    <StatusBar />
  </div>
</template>

<style scoped>
.app {
  display: grid;
  grid-template-rows: var(--toolbar) 1fr var(--status);
  height: 100vh;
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
  grid-template-rows: 1fr auto;
  min-width: 0;
  min-height: 0;
}
</style>
