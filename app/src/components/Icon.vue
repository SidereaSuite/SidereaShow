<script setup lang="ts">
// The symbols of the window (docs/design.md, Symbole): stroke icons on a 16 grid, never filled. Size, stroke width, round caps and
// the colour of the text around them come from the class `ic` (styles/base.css), so a symbol carries nothing but its paths.

const ICONS = {
  folder: ["M2 12.5V4h4l1.5 1.8H14v6.7z"],
  export: ["M8 10V2.5M5 5l3-3 3 3", "M2.5 9v3.7c0 .5.4.8.8.8h9.4c.4 0 .8-.3.8-.8V9"],
  moon: ["M13 9.6A5.6 5.6 0 0 1 6.4 3a5.6 5.6 0 1 0 6.6 6.6z"],
  panel: ["M3 2.5h10A1.5 1.5 0 0 1 14.5 4v8a1.5 1.5 0 0 1-1.5 1.5H3A1.5 1.5 0 0 1 1.5 12V4A1.5 1.5 0 0 1 3 2.5z", "M10 2.5v11", "M11.8 5h1M11.8 7h1M11.8 9h1"],
  chevronDown: ["M4 6l4 4 4-4"],
  chevronUp: ["M4 10l4-4 4 4"],
  chevronRight: ["M6 4l4 4-4 4"],
  chevronLeft: ["M10 4L6 8l4 4"],
  star: ["M8 2l1.8 3.8 4.2.5-3.1 2.9.8 4.1L8 11.3l-3.7 2 .8-4.1L2 6.3l4.2-.5z"],
  check: ["M3 8.5l3.2 3.2L13 4.8"],
  warning: ["M8 2.5l6 10.5H2z", "M8 6.8v3M8 11.6v.1"],
  minus: ["M3.5 8h9"],
  plus: ["M3.5 8h9M8 3.5v9"],
} as const;

export type IconName = keyof typeof ICONS;

defineProps<{ name: IconName }>();
</script>

<template>
  <svg class="ic" viewBox="0 0 16 16" aria-hidden="true">
    <path v-for="d in ICONS[name]" :key="d" :d="d" />
  </svg>
</template>
