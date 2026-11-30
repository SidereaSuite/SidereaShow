<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { LICENSE_ID, LICENSE_URL, NOTICE_URL, SOURCE_URL, versionLabel } from "../logic/about";
import { openLink } from "../openLink";
import { state } from "../state";
import { checkForUpdates, updates } from "../updater";

// About: the version, the licence, the way to the source code and the licences of everything the app contains. The notice is
// app/public/third-party-licenses.html, written by `pnpm gen:licenses`; it is shown in a frame without scripts.
const version = versionLabel(__APP_VERSION__);
const view = ref<"about" | "licenses">("about");
const flow = updates.state;
const dialog = ref<HTMLElement | null>(null);
let before: Element | null = null;

function close(): void {
  state.aboutOpen = false;
}

// A new version that Check for Updates… found shows its own dialog at once, so About steps aside for it. One that the check at the
// start found while About is open waits: reading About is not interrupted, the dialog appears when About is closed (UpdateDialog.vue).
watch(
  () => flow.update,
  (update) => {
    if (update && flow.offeredManually) close();
  },
);

function setAuto(event: Event): void {
  updates.setAuto((event.target as HTMLInputElement).checked);
}

function onKey(event: KeyboardEvent): void {
  if (event.key !== "Escape") return;
  event.stopPropagation();
  if (view.value === "licenses") view.value = "about";
  else close();
}

onMounted(async () => {
  // An answer of an earlier check is old news by now.
  updates.clearNote();
  before = document.activeElement;
  // Capture phase: the Esc of this dialog must not also reach the help below it.
  window.addEventListener("keydown", onKey, true);
  await nextTick();
  dialog.value?.focus();
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey, true);
  const target = before;
  void nextTick(() => target instanceof HTMLElement && target.focus());
});
</script>

<template>
  <div class="scrim" @pointerdown.self="close">
    <section ref="dialog" class="about" :class="{ wide: view === 'licenses' }" role="dialog" aria-modal="true" aria-labelledby="about-title" tabindex="-1">
      <template v-if="view === 'about'">
        <h2 id="about-title">Siderea Show</h2>
        <p class="muted">{{ version }}</p>
        <p>A fast viewer for FITS, XISF and other astronomy images. It never changes a file.</p>
        <dl>
          <dt>License</dt>
          <dd>
            <a :href="LICENSE_URL" @click.prevent="openLink(LICENSE_URL)">{{ LICENSE_ID }}</a>
          </dd>
          <dt>Source code</dt>
          <dd>
            <a :href="SOURCE_URL" @click.prevent="openLink(SOURCE_URL)">{{ SOURCE_URL }}</a>
          </dd>
        </dl>
        <p class="muted">Siderea Show is free software: you may use, study, share and change it under the terms of the GNU General Public License, version 3 or later. It comes without any warranty.</p>
        <div class="updates">
          <button type="button" class="btn" :disabled="flow.checking" title="Look for a new version now" @click="checkForUpdates()">Check for Updates…</button>
          <label class="auto" title="Look for a new version when the app starts, at most once a day">
            <input type="checkbox" :checked="flow.auto" @change="setAuto" />Check for updates automatically
          </label>
          <p v-if="flow.checking" class="muted" role="status">Checking…</p>
          <p v-else-if="flow.note" class="answer" :class="{ failure: flow.note.failure }" role="status">{{ flow.note.text }}</p>
        </div>
        <div class="acts">
          <button type="button" class="btn" @click="view = 'licenses'">Third-party licenses</button>
          <button type="button" class="btn next" @click="close">Close</button>
        </div>
      </template>
      <template v-else>
        <h2 id="about-title" class="sr">Third-party licenses</h2>
        <iframe class="notice" title="Third-party licenses" sandbox="" :src="NOTICE_URL" />
        <div class="acts">
          <button type="button" class="btn" @click="view = 'about'">Back</button>
          <button type="button" class="btn next" @click="close">Close</button>
        </div>
      </template>
    </section>
  </div>
</template>

<style scoped>
.scrim {
  position: fixed;
  inset: 0;
  z-index: 100;
  display: grid;
  place-items: center;
  background: var(--scrim);
}
.about {
  display: flex;
  flex-direction: column;
  gap: 10px;
  width: min(460px, calc(100vw - 48px));
  max-height: calc(100vh - 48px);
  padding: 20px 22px 16px;
  background: var(--panel);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-l);
  box-shadow: var(--shadow);
  outline: none;
  user-select: text;
  -webkit-user-select: text;
}
.about.wide {
  width: min(820px, calc(100vw - 48px));
  height: calc(100vh - 48px);
}
.sr {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
}
h2 {
  margin: 0;
  font-size: var(--fs-l);
}
p {
  margin: 0;
}
.muted {
  color: var(--muted);
}
dl {
  display: grid;
  grid-template-columns: auto 1fr;
  gap: 4px 14px;
  margin: 4px 0;
}
dt {
  color: var(--muted);
}
dd {
  margin: 0;
  overflow-wrap: anywhere;
}
a {
  color: var(--accent-ink);
  cursor: pointer;
}
.updates {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 14px;
}
.auto {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--muted);
}
.answer {
  flex-basis: 100%;
}
.answer.failure {
  color: var(--warning);
}
.notice {
  flex: 1;
  min-height: 0;
  width: 100%;
  border: 1px solid var(--line-strong);
  border-radius: var(--r);
  background: var(--panel);
}
.acts {
  display: flex;
  gap: 8px;
  justify-content: flex-end;
  margin-top: 6px;
}
</style>
