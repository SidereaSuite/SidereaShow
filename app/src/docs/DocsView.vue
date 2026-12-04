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
      <input v-model="query" class="field search" type="search" placeholder="Search the help" aria-label="Search the help" @keydown="onSearchKey" />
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
  gap: var(--s-2);
  padding: var(--s-12);
  overflow-y: auto;
  background: var(--panel);
  border-right: var(--hairline) solid var(--line);
}
.search {
  flex: none;
  margin-bottom: var(--s-12);
  user-select: text;
  -webkit-user-select: text;
  cursor: text;
}
.group {
  display: flex;
  flex-direction: column;
  gap: var(--s-2);
  margin-bottom: var(--s-12);
}
.group h2 {
  margin: 0;
  padding: var(--s-4) var(--s-8);
  font-size: var(--fs-s);
  font-weight: var(--fw);
  color: var(--muted);
}
.entry {
  height: var(--h-row);
  padding: 0 var(--s-8);
  text-align: left;
  background: none;
  border: 0;
  border-radius: var(--r);
  cursor: default;
}
.entry:hover {
  background: var(--raised);
}
.entry[aria-current="page"] {
  font-weight: var(--fw-strong);
  color: var(--accent-ink);
  background: var(--accent-soft);
}
.none {
  margin: var(--s-4) var(--s-8);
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
  padding: var(--s-32) clamp(var(--s-16), 5vw, var(--s-32)) var(--s-32);
}
.crumb {
  margin: 0 0 var(--s-12);
  font-size: var(--fs-s);
  color: var(--muted);
}
.text {
  user-select: text;
  -webkit-user-select: text;
  cursor: auto;
}
.text :deep(h1) {
  margin: 0 0 var(--s-16);
  font-size: var(--fs-xl);
  font-weight: var(--fw-strong);
  line-height: var(--lh);
}
.text :deep(h1 + p) {
  font-size: var(--fs-l);
  line-height: var(--lh-text);
  color: var(--muted);
}
.text :deep(h2) {
  margin: var(--s-32) 0 var(--s-12);
  font-size: var(--fs-l);
  font-weight: var(--fw-strong);
  line-height: var(--lh);
}
.text :deep(p),
.text :deep(li) {
  font-size: var(--fs-text);
  line-height: var(--lh-text);
}
.text :deep(p) {
  margin: 0 0 var(--s-16);
}
.text :deep(ol),
.text :deep(ul) {
  margin: 0 0 var(--s-16);
  padding-left: var(--s-24);
}
.text :deep(li) {
  margin-bottom: var(--s-8);
}
.text :deep(a) {
  color: var(--accent-ink);
  cursor: pointer;
}
.text :deep(table) {
  width: 100%;
  margin: 0 0 var(--s-16);
  border-collapse: separate;
  border-spacing: 0;
  overflow: hidden;
  background: var(--panel);
  border: var(--hairline) solid var(--line-strong);
  border-radius: var(--r-l);
}
.text :deep(th) {
  height: var(--h-row);
  padding: 0 var(--s-12);
  font-size: var(--fs-s);
  font-weight: var(--fw-strong);
  text-align: left;
  color: var(--muted);
  background: var(--raised);
}
.text :deep(td) {
  padding: var(--s-8) var(--s-12);
  font-size: var(--fs-text);
  line-height: var(--lh-text);
  vertical-align: top;
  border-top: var(--hairline) solid var(--line-strong);
}
.text :deep(code) {
  font-family: var(--font-mono);
}
</style>
