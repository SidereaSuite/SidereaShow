<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { currentInfoText, exportUi, runExport, setIncludeInfoLine } from "../exportView";
import { exportMenuItems, exportNote, type ExportMenuItem } from "../logic/export";
import { isMac } from "../logic/platform";
import { state } from "../state";

// The Export button of the toolbar with its menu: save the view as PNG or JPEG, copy it to the clipboard, and the check box that writes
// the info line into the picture (SIDSHOW-21). The menu works like the copy menu of the Header list: arrow keys, Escape, a click outside closes it.

const open = ref(false);
const button = ref<HTMLButtonElement | null>(null);
const box = ref<HTMLElement | null>(null);
const at = ref({ x: 0, y: 0 });

const MENU_WIDTH = 216;
const items = computed(() =>
  exportMenuItems({ hasImage: !!state.doc, busy: exportUi.busy, infoText: currentInfoText(), includeInfoLine: exportUi.includeInfoLine }),
);
const note = computed(() => exportNote(state.compare.on));
const copyHint = computed(() => (isMac ? "⇧⌘C" : "Ctrl+Shift+C"));

function toggle(): void {
  if (open.value) return close(true);
  const rect = button.value?.getBoundingClientRect();
  if (!rect) return;
  at.value = { x: Math.max(8, Math.min(rect.right - MENU_WIDTH, window.innerWidth - MENU_WIDTH - 8)), y: rect.bottom + 4 };
  open.value = true;
  void nextTick(() => buttons()[0]?.focus());
}

function close(restoreFocus = false): void {
  open.value = false;
  if (restoreFocus) button.value?.focus();
}

const buttons = (): HTMLElement[] => Array.from(box.value?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? []);

function pick(item: ExportMenuItem): void {
  if (!item.enabled) return;
  if (item.id === "infoLine") {
    // A check box keeps the menu open: the next click is usually the save.
    setIncludeInfoLine(!exportUi.includeInfoLine);
    return;
  }
  close(true);
  void runExport(item.id);
}

function onKeydown(event: KeyboardEvent): void {
  const all = buttons();
  const index = all.indexOf(document.activeElement as HTMLElement);
  if (event.key === "Escape") close(true);
  else if (event.key === "ArrowDown") all[(index + 1) % all.length]?.focus();
  else if (event.key === "ArrowUp") all[(index - 1 + all.length) % all.length]?.focus();
  else if (event.key === "Home") all[0]?.focus();
  else if (event.key === "End") all[all.length - 1]?.focus();
  else if (event.key === "Tab") close(true);
  else return;
  event.preventDefault();
  event.stopPropagation();
}

const closeOutside = (event: Event): void => {
  const target = event.target as Node;
  if (!box.value?.contains(target) && !button.value?.contains(target)) close();
};
const closeNow = (): void => close();
watch(open, (now) => {
  const method = now ? "addEventListener" : "removeEventListener";
  window[method]("pointerdown", closeOutside, true);
  window[method]("blur", closeNow);
  window[method]("resize", closeNow);
});
onBeforeUnmount(() => {
  window.removeEventListener("pointerdown", closeOutside, true);
  window.removeEventListener("blur", closeNow);
  window.removeEventListener("resize", closeNow);
});
</script>

<template>
  <button
    ref="button"
    class="btn"
    :class="{ on: open }"
    :disabled="!state.doc || exportUi.busy"
    aria-haspopup="menu"
    :aria-expanded="open"
    :aria-busy="exportUi.busy"
    :title="`Save the view as an image or copy it (${copyHint} copies)`"
    @click="toggle"
  >
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M8 10V2.5M5 5l3-3 3 3" />
      <path d="M2.5 9v3.7c0 .5.4.8.8.8h9.4c.4 0 .8-.3.8-.8V9" />
    </svg>
    Export
  </button>
  <div v-if="open" ref="box" class="menu" role="menu" aria-label="Export" :aria-describedby="note ? 'export-note' : undefined" :style="{ left: `${at.x}px`, top: `${at.y}px`, width: `${MENU_WIDTH}px` }" @keydown="onKeydown" @contextmenu.prevent>
    <template v-for="item in items" :key="item.id">
      <span v-if="item.id === 'infoLine'" class="rule" role="separator"></span>
      <button
        :role="item.id === 'infoLine' ? 'menuitemcheckbox' : 'menuitem'"
        :aria-checked="item.id === 'infoLine' ? item.checked : undefined"
        :disabled="!item.enabled"
        :title="item.title"
        @click="pick(item)"
      >
        <span v-if="item.id === 'infoLine'" class="tick" aria-hidden="true">{{ item.checked ? "✓" : "" }}</span>
        {{ item.label }}
        <kbd v-if="item.id === 'copy'" class="mono">{{ copyHint }}</kbd>
      </button>
    </template>
    <p v-if="note" id="export-note" class="note" role="none">{{ note }}</p>
  </div>
</template>

<style scoped>
.menu {
  position: fixed;
  z-index: 10;
  display: flex;
  flex-direction: column;
  padding: 4px;
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-l);
  box-shadow: var(--shadow);
}
.menu button {
  display: flex;
  align-items: center;
  gap: 6px;
  height: var(--h-field);
  padding: 0 10px;
  border: 0;
  border-radius: var(--r);
  background: none;
  text-align: left;
  white-space: nowrap;
  cursor: pointer;
}
.menu button:hover:not(:disabled),
.menu button:focus-visible {
  background: var(--accent-soft);
}
.menu button:disabled {
  color: var(--off);
  cursor: default;
}
.tick {
  width: 12px;
  color: var(--accent-ink);
}
kbd {
  margin-left: auto;
  color: var(--muted);
  font-size: var(--fs-xs);
}
.note {
  margin: 4px 10px 2px;
  color: var(--muted);
  font-size: var(--fs-xs);
  white-space: normal;
}
.rule {
  height: 1px;
  margin: 4px 2px;
  background: var(--line-strong);
  opacity: 0.5;
}
</style>
