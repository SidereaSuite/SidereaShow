<script setup lang="ts">
import type { Entry } from "../logic/header";
import Icon from "./Icon.vue";

// One row of the Header section: star, key, value and comment on one line of 24 px. The star shows on hover and focus (and stays
// when the row is pinned); a click on it pins or unpins. The row itself is a stop of the keyboard (HeaderSection moves between rows).

defineProps<{
  entry: Entry;
  pinned: boolean;
  /** Whether this is the row that Tab reaches (the others are reached with the arrow keys). */
  tab: boolean;
  /** Pinned group: the row can be dragged to change the order. */
  draggable?: boolean;
  dragging?: boolean;
  /** Where a drag would drop: a line on the top or the bottom edge of this row. */
  dropEdge?: "before" | "after" | null;
}>();

const emit = defineEmits<{ toggle: []; menu: [x: number, y: number] }>();

function onContextMenu(event: MouseEvent): void {
  event.preventDefault();
  emit("menu", event.clientX, event.clientY);
}
</script>

<template>
  <div
    class="row"
    :class="{ pin: pinned, missing: entry.missing, draggable, dragging, before: dropEdge === 'before', after: dropEdge === 'after' }"
    role="listitem"
    data-row
    :tabindex="tab ? 0 : -1"
    :title="entry.title"
    :aria-label="`${entry.label}, ${entry.value}${entry.comment ? `, ${entry.comment}` : ''}${pinned ? ', pinned' : ''}`"
    @contextmenu="onContextMenu"
  >
    <button v-if="entry.pinKey" class="star" tabindex="-1" :aria-pressed="pinned" :aria-label="`${pinned ? 'Unpin' : 'Pin'} ${entry.label}`" @click.stop="emit('toggle')"><Icon name="star" /></button>
    <span v-else class="gap" aria-hidden="true"></span>
    <span class="k" :class="{ mono: !entry.derived }">{{ entry.label }}</span>
    <span class="body">
      <span class="v mono">{{ entry.value }}</span>
      <span v-if="entry.comment" class="c">{{ entry.comment }}</span>
    </span>
  </div>
</template>

<style scoped>
.row {
  position: relative;
  display: grid;
  grid-template-columns: var(--s-16) 96px minmax(0, 1fr);
  align-items: center;
  gap: var(--s-6);
  height: var(--h-row);
  padding: 0 var(--s-4);
  border-radius: var(--r);
}
.row:hover {
  background: var(--raised);
}
.row.pin {
  background: var(--accent-soft);
}
.row.draggable {
  cursor: grab;
}
.row.dragging {
  opacity: var(--o-pressed);
}
/* The drop mark of a drag in the Pinned group. */
.row.before::before,
.row.after::after {
  content: "";
  position: absolute;
  left: 0;
  right: 0;
  height: var(--focus-w);
  background: var(--accent);
}
.row.before::before {
  top: calc(var(--focus-w) / -2);
}
.row.after::after {
  bottom: calc(var(--focus-w) / -2);
}
.star {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--s-16);
  height: var(--s-16);
  padding: 0;
  border: 0;
  background: none;
  color: var(--icon);
  cursor: default;
  visibility: hidden;
}
.row:hover .star,
.row:focus-within .star,
.row:focus .star,
.row.pin .star {
  visibility: visible;
}
.row.pin .star {
  color: var(--accent-ink);
}
.k,
.v,
.c {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.body {
  display: flex;
  align-items: baseline;
  gap: var(--s-8);
  min-width: 0;
}
.v {
  flex: 0 1 auto;
}
.c {
  flex: 1 1 0;
  color: var(--muted);
  font-size: var(--fs-s);
}
.row.missing .k,
.row.missing .v {
  color: var(--off);
}
</style>
