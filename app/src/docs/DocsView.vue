<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { openLink } from "../openLink";
import { groupPages, loadPages, renderBody, searchPages } from "./docs";

// Every Markdown file in ./pages is one page; the file name is its slug, the front matter gives title, group and position.
const files = import.meta.glob("./pages/*.md", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
const pages = loadPages(files);
const groups = groupPages(pages);

const query = ref("");
const results = computed(() => searchPages(pages, query.value));
const searching = computed(() => query.value.trim() !== "");

const slug = ref(pages[0]?.slug ?? "");
const page = computed(() => pages.find((p) => p.slug === slug.value));
const html = computed(() => (page.value ? renderBody(page.value.body) : ""));

const content = ref<HTMLElement | null>(null);

function open(target: string): void {
  if (pages.some((p) => p.slug === target)) slug.value = target;
  query.value = "";
}

// A new page starts at the top of its text.
watch(slug, async () => {
  await nextTick();
  content.value?.scrollTo({ top: 0 });
});

function onContentClick(event: MouseEvent): void {
  const link = (event.target as HTMLElement).closest<HTMLAnchorElement>("a");
  if (!link) return;
  event.preventDefault();
  if (link.dataset.page) open(link.dataset.page);
  else if (link.dataset.external) void openLink(link.href);
}

/** Esc in a filled search field empties it; only in an empty one it falls through and closes the help. */
function onSearchKey(event: KeyboardEvent): void {
  if (event.key === "Escape" && query.value !== "") {
    query.value = "";
    event.stopPropagation();
  }
}
</script>

<template>
  <div class="docs">
    <nav class="list" aria-label="Help pages">
      <input v-model="query" class="search" type="search" placeholder="Search the help" aria-label="Search the help" @keydown="onSearchKey" />
      <template v-if="searching">
        <p v-if="results.length === 0" class="none">No page matches.</p>
        <button v-for="p in results" :key="p.slug" type="button" class="entry" :aria-current="p.slug === slug ? 'page' : undefined" @click="open(p.slug)">
          {{ p.title }}
        </button>
      </template>
      <template v-else>
        <div v-for="g in groups" :key="g.name" class="group">
          <h2>{{ g.name }}</h2>
          <button v-for="p in g.pages" :key="p.slug" type="button" class="entry" :aria-current="p.slug === slug ? 'page' : undefined" @click="open(p.slug)">
            {{ p.title }}
          </button>
        </div>
      </template>
    </nav>

    <!-- Focusable so that the arrow keys, Page Down and Space scroll the text without a mouse -->
    <div ref="content" class="content" tabindex="0" role="region" :aria-label="page?.title ?? 'Help page'">
      <article v-if="page" class="page">
        <p class="crumb">{{ page.group }}</p>
        <!-- The text comes from the bundled pages and is rendered by renderBody, which lets no raw HTML through (docs.ts). -->
        <div class="text" @click="onContentClick" v-html="html" />
      </article>
    </div>
  </div>
</template>

<style scoped>
.docs {
  display: grid;
  grid-template-columns: var(--side) minmax(0, 1fr);
  min-height: 0;
  height: 100%;
  background: var(--bg);
  color: var(--text);
}

/* page list */
.list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 12px;
  overflow-y: auto;
  background: var(--panel);
  border-right: 1px solid var(--line);
}
.search {
  height: var(--h-btn);
  padding: 0 8px;
  margin-bottom: 12px;
  background: var(--field);
  border: 1px solid var(--line-strong);
  border-radius: var(--r);
  user-select: text;
  -webkit-user-select: text;
  cursor: text;
}
.search::placeholder {
  color: var(--muted);
}
.group {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-bottom: 10px;
}
.group h2 {
  margin: 0;
  padding: 4px 8px;
  font-size: var(--fs-s);
  font-weight: 400;
  color: var(--muted);
}
.entry {
  height: var(--h-row);
  padding: 0 8px;
  text-align: left;
  background: none;
  border: 0;
  border-radius: var(--r);
  cursor: pointer;
}
.entry:hover {
  background: var(--raised);
}
.entry[aria-current="page"] {
  font-weight: 600;
  color: var(--accent-ink);
  background: var(--accent-soft);
}
.none {
  margin: 4px 8px;
  color: var(--muted);
}

/* text */
.content {
  overflow-y: auto;
}
.page {
  width: 100%;
  max-width: var(--measure);
  margin: 0 auto;
  padding: 36px clamp(16px, 5vw, 48px) 48px;
}
.crumb {
  margin: 0 0 14px;
  font-size: var(--fs-s);
  color: var(--muted);
}
.text {
  user-select: text;
  -webkit-user-select: text;
  cursor: auto;
}
.text :deep(h1) {
  margin: 0 0 14px;
  font-size: var(--fs-xl);
  font-weight: 600;
  line-height: 1.3;
}
.text :deep(h1 + p) {
  font-size: var(--fs-l);
  line-height: 1.45;
  color: var(--muted);
}
.text :deep(h2) {
  margin: 28px 0 14px;
  font-size: var(--fs-l);
  font-weight: 600;
  line-height: 1.45;
}
.text :deep(p),
.text :deep(li) {
  font-size: var(--fs);
  line-height: 1.55;
}
.text :deep(p) {
  margin: 0 0 14px;
}
.text :deep(ol),
.text :deep(ul) {
  margin: 0 0 14px;
  padding-left: 22px;
}
.text :deep(li) {
  margin-bottom: 8px;
}
.text :deep(a) {
  color: var(--accent-ink);
  cursor: pointer;
}
.text :deep(table) {
  width: 100%;
  margin: 0 0 14px;
  border-collapse: separate;
  border-spacing: 0;
  overflow: hidden;
  background: var(--panel);
  border: 1px solid var(--line-strong);
  border-radius: var(--r-l);
}
.text :deep(th) {
  height: 32px;
  padding: 0 12px;
  font-size: var(--fs-s);
  font-weight: 600;
  text-align: left;
  color: var(--muted);
  background: var(--raised);
}
.text :deep(td) {
  padding: 9px 12px;
  font-size: var(--fs);
  line-height: 1.55;
  vertical-align: top;
  border-top: 1px solid var(--line-strong);
}
.text :deep(code) {
  font-family: var(--font-mono);
  font-size: var(--fs-s);
}
</style>
