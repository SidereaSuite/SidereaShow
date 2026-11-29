<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from "vue";
import { cardText, dropIndex, layoutHeader, valueText, type Entry } from "../logic/header";
import { clipboardFailed, movePin, shiftPin, state, togglePin } from "../state";
import HeaderRow from "./HeaderRow.vue";

// The body of the Header section (docs/design.md, "Abschnitt Header"): a filter field and the groups Pinned, Derived, all cards of the
// HDU in file order, then XISF properties and FITS compression cards folded away. The pinned keys are global and give the info line on
// the image. Rows are reached with Tab (one stop) and the arrow keys; Enter pins, Alt+↑/↓ moves a pinned row, the menu key or a right
// click copies.

const query = ref("");
const searching = computed(() => query.value.trim() !== "");
const layout = computed(() => layoutHeader(state.header, state.pinned, query.value));

const hasRows = computed(() => {
  const l = layout.value;
  return l.pinned.length + l.derived.length + l.items.length + l.xisf.length + l.compression.length > 0;
});

/** The groups that fold: COMMENT, HISTORY, XISF properties, compression. A filter opens them, so a hit is never hidden. */
const open = reactive(new Set<string>());
const isOpen = (key: string): boolean => searching.value || open.has(key);
function fold(key: string): void {
  if (!open.delete(key)) open.add(key);
}

const isPinned = (entry: Entry): boolean => entry.pinKey !== null && state.pinned.includes(entry.pinKey);

const mainTitle = computed(() => {
  const l = layout.value;
  const name = state.header?.hdu.name ?? "";
  return searching.value ? `${name} · ${l.shown} of ${l.total} cards` : `${name} · ${l.total} ${l.total === 1 ? "card" : "cards"}`;
});

// ---- keyboard ----------------------------------------------------------------------------------------------------------

const list = ref<HTMLElement | null>(null);
/** The row Tab reaches: the one that had the focus last, else the first. */
const active = ref<string | null>(null);

/** The id of every row in the order of the panel, so the row Tab reaches always exists. */
const rowIds = computed(() => {
  const l = layout.value;
  const ids = [...l.pinned, ...l.derived].map((e) => e.id);
  for (const item of l.items) if (item.kind === "card") ids.push(item.entry.id);
  if (isOpen("xisf")) ids.push(...l.xisf.map((e) => e.id));
  if (isOpen("compression")) ids.push(...l.compression.map((e) => e.id));
  return ids;
});
const tabbable = computed(() => (active.value && rowIds.value.includes(active.value) ? active.value : (rowIds.value[0] ?? null)));

function rows(): HTMLElement[] {
  return list.value ? Array.from(list.value.querySelectorAll<HTMLElement>("[data-row]")) : [];
}

function onFocusIn(event: FocusEvent): void {
  const row = (event.target as HTMLElement).closest<HTMLElement>("[data-row]");
  if (row?.dataset.rid) active.value = row.dataset.rid;
}

/** Said by the screen reader after a pin moved (a polite live region; the text is reset first so the same sentence can come twice). */
const announcement = ref("");
async function announce(text: string): Promise<void> {
  announcement.value = "";
  await nextTick();
  announcement.value = text;
}

function onKeydown(event: KeyboardEvent): void {
  const row = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>("[data-row]") : null;
  if (!row || event.target !== row) return;
  // A fold button works as a button: Enter and Space click it.
  if (row.tagName === "BUTTON" && (event.key === "Enter" || event.key === " ")) return;
  const all = rows();
  const at = all.indexOf(row);
  const rid = row.dataset.rid ?? "";
  const entry = layout.value.byId.get(rid) ?? null;
  if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
    // Alt+↑/↓ puts a pinned row one place up or down among the visible pins; the focus stays on it.
    if (rid.startsWith("p:") && entry?.pinKey) {
      const key = entry.pinKey;
      shiftPin(key, event.key === "ArrowUp" ? -1 : 1, layout.value.pinned.map((e) => e.pinKey ?? ""));
      void nextTick(() => {
        list.value?.querySelector<HTMLElement>(`[data-rid="${CSS.escape(rid)}"]`)?.focus();
        const place = layout.value.pinned.findIndex((e) => e.pinKey === key) + 1;
        void announce(`${entry.label} moved to position ${place} of ${layout.value.pinned.length}`);
      });
    }
  } else if (event.key === "ArrowDown") all[at + 1]?.focus();
  else if (event.key === "ArrowUp") all[at - 1]?.focus();
  else if (event.key === "Home") all[0]?.focus();
  else if (event.key === "End") all[all.length - 1]?.focus();
  else if (event.key === "Enter" || event.key === " ") {
    if (entry?.pinKey) togglePin(entry.pinKey);
  } else if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
    if (entry) {
      const box = row.getBoundingClientRect();
      openMenu(entry, box.left + 24, box.bottom, row);
    }
  } else return;
  event.preventDefault();
}

// ---- dragging the pinned rows ------------------------------------------------------------------------------------------

/** A drag of a pinned row: from its place in the pins to the place before which it lands (in the visible rows). */
const drag = ref<{ from: number; before: number } | null>(null);
let press: { index: number; y: number; target: HTMLElement; pointerId: number } | null = null;

function onPinnedDown(event: PointerEvent, index: number): void {
  if (event.button !== 0 || (event.target as HTMLElement).closest(".star")) return;
  const target = event.currentTarget as HTMLElement;
  press = { index, y: event.clientY, target, pointerId: event.pointerId };
  target.setPointerCapture(event.pointerId);
  window.addEventListener("keydown", onDragKey, true);
}

function pinnedBoxes(): { top: number; bottom: number }[] {
  return Array.from(list.value?.querySelectorAll<HTMLElement>('[data-rid^="p:"]') ?? []).map((row) => row.getBoundingClientRect());
}

function onPinnedMove(event: PointerEvent): void {
  if (!press || (!drag.value && Math.abs(event.clientY - press.y) < 4)) return;
  drag.value = { from: press.index, before: dropIndex(pinnedBoxes(), event.clientY) };
}

/** Ends the gesture without changing anything: Escape, a cancelled pointer (focus lost, a system gesture), the panel going away. */
function abortDrag(): void {
  if (press?.target.hasPointerCapture(press.pointerId)) press.target.releasePointerCapture(press.pointerId);
  press = null;
  drag.value = null;
  window.removeEventListener("keydown", onDragKey, true);
}

function onDragKey(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    event.stopPropagation();
    abortDrag();
  }
}

function onPinnedUp(): void {
  const moved = drag.value;
  abortDrag();
  if (!moved) return;
  // The rows on screen may be fewer than the pins (a filter): both ends are looked up by key.
  const visible = layout.value.pinned;
  const key = visible[moved.from]?.pinKey;
  if (!key) return;
  const beforeKey = visible[moved.before]?.pinKey;
  movePin(state.pinned.indexOf(key), beforeKey ? state.pinned.indexOf(beforeKey) : state.pinned.length);
}

function dropEdge(index: number): "before" | "after" | null {
  const d = drag.value;
  if (!d || d.before === d.from || d.before === d.from + 1) return null;
  if (d.before === index) return "before";
  return d.before === layout.value.pinned.length && index === d.before - 1 ? "after" : null;
}

// ---- context menu ------------------------------------------------------------------------------------------------------

const menu = ref<{ x: number; y: number; entry: Entry; from: HTMLElement | null } | null>(null);
const menuBox = ref<HTMLElement | null>(null);

function openMenu(entry: Entry, x: number, y: number, from: HTMLElement | null = null): void {
  menu.value = { x: Math.min(x, window.innerWidth - 172), y: Math.min(y, window.innerHeight - 76), entry, from };
  void nextTick(() => menuBox.value?.querySelector<HTMLElement>("button:not(:disabled)")?.focus());
}

function closeMenu(restoreFocus = false): void {
  const from = menu.value?.from;
  menu.value = null;
  if (restoreFocus) from?.focus();
}

async function copy(text: string): Promise<void> {
  closeMenu(true);
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // The clipboard can be refused (no focus, no permission) or missing: say so in the status bar, the menu is gone already.
    clipboardFailed();
  }
}

function onMenuKeydown(event: KeyboardEvent): void {
  const items = Array.from(menuBox.value?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? []);
  const at = items.indexOf(document.activeElement as HTMLElement);
  if (event.key === "Escape") closeMenu(true);
  else if (event.key === "ArrowDown") items[(at + 1) % items.length]?.focus();
  else if (event.key === "ArrowUp") items[(at - 1 + items.length) % items.length]?.focus();
  else if (event.key === "Tab") closeMenu();
  else return;
  event.preventDefault();
}

const closeOutside = (event: Event): void => {
  if (!menuBox.value?.contains(event.target as Node)) closeMenu();
};
const closeNow = (): void => closeMenu();
watch(menu, (now, before) => {
  if (now && !before) {
    window.addEventListener("pointerdown", closeOutside, true);
    window.addEventListener("blur", closeNow);
    window.addEventListener("resize", closeNow);
    window.addEventListener("scroll", closeNow, true);
  } else if (!now && before) removeMenuListeners();
});
function removeMenuListeners(): void {
  window.removeEventListener("pointerdown", closeOutside, true);
  window.removeEventListener("blur", closeNow);
  window.removeEventListener("resize", closeNow);
  window.removeEventListener("scroll", closeNow, true);
}
onBeforeUnmount(() => {
  removeMenuListeners();
  abortDrag();
});

const menuCard = computed(() => menu.value?.entry.card ?? null);
</script>

<template>
  <div class="header">
    <div class="find">
      <input v-model="query" class="search" type="text" placeholder="Filter keywords" aria-label="Filter keywords" spellcheck="false" autocomplete="off" @keydown.esc="query = ''" />
    </div>

    <p v-if="!state.doc" class="note">No image</p>
    <p v-else-if="!state.header" class="note">The header is not available.</p>
    <p v-else-if="!hasRows" class="note">No keyword matches.</p>

    <div v-if="state.doc && hasRows" ref="list" class="list" role="group" aria-label="Header" @focusin="onFocusIn" @keydown="onKeydown">
      <template v-if="layout.pinned.length">
        <div id="hdr-pinned" class="grp">Pinned</div>
        <div role="list" aria-labelledby="hdr-pinned" aria-description="Enter pins or unpins a row. Alt plus arrow up or down moves a pinned row.">
          <HeaderRow
            v-for="(entry, i) in layout.pinned"
            :key="entry.id"
            :entry="entry"
            :pinned="true"
            :tab="tabbable === entry.id"
            draggable
            :dragging="drag?.from === i"
            :drop-edge="dropEdge(i)"
            :data-rid="entry.id"
            @toggle="entry.pinKey && togglePin(entry.pinKey)"
            @menu="(x, y) => openMenu(entry, x, y)"
            @pointerdown="onPinnedDown($event, i)"
            @pointermove="onPinnedMove"
            @pointerup="onPinnedUp"
            @pointercancel="abortDrag"
          />
        </div>
      </template>

      <template v-if="layout.derived.length">
        <div id="hdr-derived" class="grp">Derived</div>
        <div role="list" aria-labelledby="hdr-derived">
          <HeaderRow
            v-for="entry in layout.derived"
            :key="entry.id"
            :entry="entry"
            :pinned="isPinned(entry)"
            :tab="tabbable === entry.id"
            :data-rid="entry.id"
            @toggle="entry.pinKey && togglePin(entry.pinKey)"
            @menu="(x, y) => openMenu(entry, x, y)"
          />
        </div>
      </template>

      <template v-if="layout.items.length">
        <div id="hdr-cards" class="grp">{{ mainTitle }}</div>
        <div role="list" aria-labelledby="hdr-cards">
          <template v-for="item in layout.items" :key="item.kind === 'card' ? item.entry.id : `lines:${item.key}`">
            <HeaderRow
              v-if="item.kind === 'card'"
              :entry="item.entry"
              :pinned="isPinned(item.entry)"
              :tab="tabbable === item.entry.id"
              :data-rid="item.entry.id"
              @toggle="item.entry.pinKey && togglePin(item.entry.pinKey)"
              @menu="(x, y) => openMenu(item.entry, x, y)"
            />
            <div v-else role="listitem">
              <button class="fold" data-row :aria-expanded="isOpen(item.key)" @click="fold(item.key)">
                <span class="chev" aria-hidden="true">{{ isOpen(item.key) ? "▾" : "▸" }}</span>
                <span class="k mono">{{ item.key }}</span>
                <span class="count">{{ item.total }} {{ item.total === 1 ? "line" : "lines" }}</span>
              </button>
              <div v-if="isOpen(item.key)" class="lines">
                <p v-for="(line, n) in item.entries" :key="n" class="line mono" @contextmenu.prevent="openMenu(line, $event.clientX, $event.clientY)">{{ line.value }}</p>
              </div>
            </div>
          </template>
        </div>
      </template>

      <template v-for="group in [{ id: 'xisf', title: 'XISF properties', entries: layout.xisf }, { id: 'compression', title: 'FITS compression', entries: layout.compression }]" :key="group.id">
        <template v-if="group.entries.length">
          <button class="grp fold-grp" data-row :aria-expanded="isOpen(group.id)" @click="fold(group.id)">
            <span class="chev" aria-hidden="true">{{ isOpen(group.id) ? "▾" : "▸" }}</span>
            {{ group.title }} · {{ group.entries.length }}
          </button>
          <div v-if="isOpen(group.id)" role="list" :aria-label="group.title">
            <HeaderRow
              v-for="entry in group.entries"
              :key="entry.id"
              :entry="entry"
              :pinned="isPinned(entry)"
              :tab="tabbable === entry.id"
              :data-rid="entry.id"
              @toggle="entry.pinKey && togglePin(entry.pinKey)"
              @menu="(x, y) => openMenu(entry, x, y)"
            />
          </div>
        </template>
      </template>
    </div>

    <div class="sr-only" role="status" aria-live="polite">{{ announcement }}</div>

    <div v-if="menu" ref="menuBox" class="menu" role="menu" aria-label="Copy" :style="{ left: `${menu.x}px`, top: `${menu.y}px` }" @keydown="onMenuKeydown" @contextmenu.prevent>
      <button role="menuitem" :disabled="menu.entry.missing" @click="copy(valueText(menu.entry))">Copy value</button>
      <button role="menuitem" :disabled="!menuCard" @click="menuCard && copy(cardText(menuCard))">Copy card</button>
    </div>
  </div>
</template>

<style scoped>
.header {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
/* The field stays at the top of the panel while a long header scrolls. */
.find {
  position: sticky;
  top: 0;
  z-index: 1;
  margin: -12px -12px 0;
  padding: 12px 12px 4px;
  background: var(--panel);
}
.search {
  width: 100%;
  height: var(--h-field);
  padding: 0 8px;
  background: var(--field);
  border: 1px solid var(--line-strong);
  border-radius: var(--r);
  user-select: text;
  -webkit-user-select: text;
}
.search::placeholder {
  color: var(--muted);
}
.note {
  margin: 8px 0 0;
  color: var(--muted);
}
.list {
  display: flex;
  flex-direction: column;
}
/* Group titles: lines only between the groups. */
.grp {
  margin: 8px 0 0;
  padding: 10px 4px 4px;
  border: 0;
  border-top: 1px solid var(--line);
  background: none;
  color: var(--muted);
  font-size: var(--fs-s);
  text-align: left;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}
.grp:first-child {
  margin-top: 0;
  padding-top: 4px;
  border-top: 0;
}
.fold-grp {
  display: flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
}
.chev {
  width: 12px;
  color: var(--muted);
}
/* COMMENT and HISTORY: one row that unfolds into the lines. */
.fold {
  display: grid;
  grid-template-columns: 18px 96px minmax(0, 1fr);
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 4px;
  border: 0;
  border-radius: var(--r);
  background: none;
  text-align: left;
  cursor: pointer;
}
.fold:hover {
  background: var(--raised);
}
.fold .chev {
  text-align: center;
}
.fold .count {
  color: var(--muted);
  font-size: var(--fs-s);
}
.lines {
  padding: 2px 4px 6px 28px;
}
.line {
  margin: 0;
  padding: 1px 0;
  overflow-wrap: anywhere;
  user-select: text;
  -webkit-user-select: text;
}
/* Read by screen readers only. */
.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}
.menu {
  position: fixed;
  z-index: 10;
  display: flex;
  flex-direction: column;
  min-width: 160px;
  padding: 4px;
  background: var(--raised);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-l);
  box-shadow: 0 4px 16px rgba(0, 0, 0, 0.4);
}
.menu button {
  height: var(--h-field);
  padding: 0 10px;
  border: 0;
  border-radius: var(--r);
  background: none;
  text-align: left;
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
</style>
