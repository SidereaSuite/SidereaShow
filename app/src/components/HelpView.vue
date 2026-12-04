<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import DocsView from "../docs/DocsView.vue";
import { state } from "../state";

// The help covers the whole window and is part of it, not a second window: it needs no extra permissions and works the same in
// every window mode. The window behind it is inert while the help is open (App.vue), so Tab and the keys stay inside.
const dialog = ref<HTMLElement | null>(null);
let before: Element | null = null;

function close(): void {
  state.helpOpen = false;
}

function onKey(event: KeyboardEvent): void {
  // The About dialog above takes its own Esc first.
  if (event.key === "Escape" && !state.aboutOpen) {
    event.preventDefault();
    close();
  }
}

onMounted(async () => {
  before = document.activeElement;
  window.addEventListener("keydown", onKey);
  await nextTick();
  dialog.value?.focus();
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  // The window behind becomes operable again in the same tick; give the focus back to what had it.
  const target = before;
  void nextTick(() => target instanceof HTMLElement && target.focus());
});
</script>

<template>
  <section ref="dialog" class="help" role="dialog" aria-modal="true" aria-label="Siderea Show Help" tabindex="-1">
    <header class="bar">
      <h1>Help</h1>
      <span class="grow"></span>
      <button type="button" class="btn" @click="state.aboutOpen = true">About</button>
      <button type="button" class="btn" title="Close the help (Esc)" @click="close">Close</button>
    </header>
    <DocsView />
  </section>
</template>

<style scoped>
.help {
  position: fixed;
  inset: 0;
  z-index: 50;
  display: grid;
  grid-template-rows: var(--toolbar) minmax(0, 1fr);
  background: var(--bg);
  outline: none;
}
.bar {
  display: flex;
  align-items: center;
  gap: var(--s-8);
  padding: 0 var(--s-12);
  background: var(--chrome);
  border-bottom: var(--hairline) solid var(--line);
}
h1 {
  margin: 0;
  font-size: var(--fs);
  font-weight: var(--fw-strong);
}
</style>
