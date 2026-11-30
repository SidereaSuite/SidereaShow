<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { installBlock, RELEASES_URL } from "../logic/updates";
import { openLink } from "../openLink";
import { state } from "../state";
import { updates } from "../updater";

// The dialog of a new version (SIDSHOW-19): what is new, then Install and Restart, Later or Skip This Version. The release notes
// are shown as plain text; they come from the release page and are never interpreted as HTML.
const flow = updates.state;
const update = computed(() => flow.update);
// The About dialog and the help have the window first: a version found while one is open is shown after it closes.
const visible = computed(() => update.value !== null && !state.aboutOpen && !state.helpOpen);
const block = computed(() => (update.value ? installBlock(update.value.canInstall) : null));
const progressText = computed(() => {
  if (flow.progress === null) return "Downloading…";
  return flow.progress >= 1 ? "Installing…" : `Downloading… ${Math.round(flow.progress * 100)} %`;
});

const root = ref<HTMLElement | null>(null);
const current = __APP_VERSION__;
let before: Element | null = null;

// While the dialog is open, Escape means Later and Tab stays inside it. The listener is on the window and runs first, so the keys of
// the window behind the dialog do not see these keys.
function onKey(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.stopPropagation();
    updates.later();
    return;
  }
  if (event.key !== "Tab" || !root.value) return;
  const buttons = [...root.value.querySelectorAll<HTMLElement>("button:not(:disabled), [tabindex='0']")];
  const first = buttons[0];
  const last = buttons[buttons.length - 1];
  if (!first || !last) return;
  const outside = !root.value.contains(document.activeElement);
  if (outside || (event.shiftKey && document.activeElement === first)) {
    event.preventDefault();
    (event.shiftKey ? last : first).focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}

// The focus goes to the first button that works when the dialog opens: Install and Restart, else Later. It returns to where it was afterwards.
watch(visible, async (shown) => {
  if (!shown) {
    window.removeEventListener("keydown", onKey, true);
    const target = before;
    void nextTick(() => target instanceof HTMLElement && target.focus());
    return;
  }
  before = document.activeElement;
  window.addEventListener("keydown", onKey, true);
  await nextTick();
  const buttons = [...(root.value?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
  (buttons.find((button) => button.classList.contains("next")) ?? buttons[0])?.focus();
});
onBeforeUnmount(() => window.removeEventListener("keydown", onKey, true));
</script>

<template>
  <div v-if="update && visible" class="scrim">
    <section ref="root" class="dialog" role="dialog" aria-modal="true" aria-labelledby="update-title">
      <h2 id="update-title">Siderea Show {{ update.version }} is available</h2>
      <p class="muted">You have version {{ current }}.</p>

      <div class="cap">What’s new</div>
      <div class="notes" tabindex="0" aria-label="Release notes">
        <template v-if="update.notes">{{ update.notes }}</template>
        <span v-else class="muted">This release has no notes.</span>
      </div>

      <p v-if="!update.canInstall" class="hint">
        This installation cannot update itself. Download the new version from
        <a :href="RELEASES_URL" @click.prevent="openLink(RELEASES_URL)">{{ RELEASES_URL }}</a>.
      </p>
      <p v-if="flow.error" class="hint">{{ flow.error }}</p>

      <div v-if="flow.installing" class="prog" role="status">
        <span>{{ progressText }}</span>
        <div class="bar"><i :style="{ width: `${(flow.progress ?? 0) * 100}%` }" /></div>
      </div>

      <div class="acts">
        <button type="button" class="btn ghost skip" :disabled="flow.installing" title="Do not offer this version again; a newer one will still be offered" @click="updates.skip()">
          Skip This Version
        </button>
        <button type="button" class="btn" :disabled="flow.installing" title="Ask again at the next check" @click="updates.later()">Later</button>
        <button
          type="button"
          class="btn next"
          :disabled="flow.installing || block !== null"
          :title="block ?? 'Download the update, install it and start Siderea Show again'"
          @click="updates.install()"
        >
          Install and Restart
        </button>
      </div>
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
.dialog {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: min(480px, calc(100vw - 48px));
  max-height: calc(100vh - 48px);
  padding: 20px 22px 16px;
  background: var(--panel);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-l);
  box-shadow: var(--shadow);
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
.cap {
  margin-top: 4px;
  font-size: var(--fs-s);
  color: var(--muted);
}
.notes {
  min-height: 48px;
  max-height: 220px;
  padding: 8px 10px;
  overflow-y: auto;
  line-height: 1.45;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  user-select: text;
  -webkit-user-select: text;
  background: var(--field);
  border: 1px solid var(--line-strong);
  border-radius: var(--r);
}
.hint {
  padding: 8px 10px 8px 13px;
  font-size: var(--fs-s);
  line-height: 1.4;
  overflow-wrap: anywhere;
  background: linear-gradient(to right, var(--accent) 3px, var(--accent-soft) 3px);
  border-radius: var(--r);
}
a {
  color: var(--accent-ink);
  cursor: pointer;
}
.prog {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: var(--fs-s);
  font-variant-numeric: tabular-nums;
  color: var(--muted);
}
.bar {
  height: 6px;
  overflow: hidden;
  background: var(--raised);
  border-radius: 3px;
}
.bar i {
  display: block;
  height: 100%;
  background: var(--accent);
  border-radius: 3px;
}
.acts {
  display: flex;
  gap: 8px;
  justify-content: flex-end;
  margin-top: 6px;
}
.skip {
  margin-right: auto;
}
/* Install and Restart is the one primary action of the dialog; locked, it loses the fill */
.next {
  color: var(--on-accent);
  background: var(--accent);
  border-color: var(--accent);
}
.next:hover:not(:disabled) {
  background: var(--accent-h);
}
.next:disabled {
  color: var(--off);
  background: transparent;
  border-color: var(--line-strong);
}
</style>
