// Builds the project site into site/dist: the landing page, the user docs and the assets.
//
// The docs are rendered from the same Markdown files the app shows (app/src/docs/pages/), with the same parser and
// the same markdown library (`marked`, resolved from app/node_modules). Run after `cd app && pnpm install`:
//   node site/build.ts
// Needs Node 22.18 or newer, which runs TypeScript files directly. The build fails when a page links to a file that
// the site does not have, so a broken site fails CI (ci.yml) before it can reach Pages.
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { groupPages, parsePage, renderBody, type DocPage } from "../app/src/docs/docs.ts";
import { SITE_NAME } from "./config.ts";
import { escapeHtml, layout } from "./layout.ts";
import { landingBody } from "./landing.ts";

const siteDir = dirname(fileURLToPath(import.meta.url));
const repoDir = join(siteDir, "..");
const outDir = join(siteDir, "dist");
const pagesDir = join(repoDir, "app", "src", "docs", "pages");

function write(path: string, content: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

function loadDocs(): DocPage[] {
  return readdirSync(pagesDir)
    .filter((file) => file.endsWith(".md"))
    .map((file) => parsePage(file.replace(/\.md$/, ""), readFileSync(join(pagesDir, file), "utf8")));
}

function docsNav(pages: DocPage[], base: string, activeSlug: string | null): string {
  const groups = groupPages(pages)
    .map((group) => {
      const items = group.pages
        .map((p) => {
          const current = p.slug === activeSlug ? ' aria-current="page"' : "";
          return `<li><a href="${base}docs/${p.slug}/"${current}>${escapeHtml(p.title)}</a></li>`;
        })
        .join("");
      return `<h2>${escapeHtml(group.name)}</h2><ul>${items}</ul>`;
    })
    .join("");
  return `<nav class="docs-nav" aria-label="Documentation">${groups}</nav>`;
}

function renderDocPage(page: DocPage, pages: DocPage[]): string {
  const base = "../../";
  // The app links pages as "#slug"; on the site they are real pages.
  const html = renderBody(page.body).replace(/<a href="#([a-z0-9-]+)" data-page="[a-z0-9-]+">/g, `<a href="${base}docs/$1/">`);
  const ordered = groupPages(pages).flatMap((g) => g.pages);
  const index = ordered.findIndex((p) => p.slug === page.slug);
  const prev = ordered[index - 1];
  const next = ordered[index + 1];
  const pager = `<nav class="pager" aria-label="Previous and next page">${
    prev ? `<a class="prev" href="${base}docs/${prev.slug}/"><span>Previous</span>${escapeHtml(prev.title)}</a>` : "<span></span>"
  }${next ? `<a class="next" href="${base}docs/${next.slug}/"><span>Next</span>${escapeHtml(next.title)}</a>` : ""}</nav>`;
  const body = `<div class="wrap docs">
${docsNav(pages, base, page.slug)}
<article class="doc">
${html}
${pager}
</article>
</div>`;
  return layout({ title: `${page.title} – ${SITE_NAME} documentation`, description: `${page.title}: ${SITE_NAME} user documentation.`, base, section: "docs", body });
}

function renderDocsIndex(pages: DocPage[]): string {
  const base = "../";
  const groups = groupPages(pages)
    .map(
      (group) => `<section><h2>${escapeHtml(group.name)}</h2><ul>${group.pages
        .map((p) => `<li><a href="${p.slug}/">${escapeHtml(p.title)}</a></li>`)
        .join("")}</ul></section>`,
    )
    .join("\n");
  const body = `<div class="wrap docs-index">
<h1>Documentation</h1>
<p class="section-lead">How to use ${SITE_NAME}, from opening a file to presenting it. The same pages are available in the app under Help.</p>
<div class="cards">
${groups}
</div>
</div>`;
  return layout({ title: `Documentation – ${SITE_NAME}`, description: `User documentation of ${SITE_NAME}.`, base, section: "docs", body });
}

/** Every `.html` file below `dir`. */
function htmlFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return htmlFiles(path);
    return path.endsWith(".html") ? [path] : [];
  });
}

/** The links and files a page of the site refers to that the site does not have (relative ones only; an address with a scheme is not checked). */
function brokenReferences(): string[] {
  const missing: string[] = [];
  for (const file of htmlFiles(outDir)) {
    const html = readFileSync(file, "utf8");
    for (const match of html.matchAll(/\b(?:href|src)="([^"]*)"/g)) {
      const target = match[1].split("#")[0].split("?")[0];
      if (target === "" || /^[a-z][a-z0-9+.-]*:/i.test(target) || target.startsWith("//")) continue;
      const path = resolve(dirname(file), target);
      const found = existsSync(path) && statSync(path).isDirectory() ? existsSync(join(path, "index.html")) : existsSync(path);
      if (!found) missing.push(`${relative(outDir, file)} -> ${match[1]}`);
    }
  }
  return missing;
}

rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });

// Assets: everything in site/assets, plus the design tokens and the app icon straight from their single sources.
cpSync(join(siteDir, "assets"), join(outDir, "assets"), { recursive: true });
// The comments of tokens.css are internal design notes, so they are not published.
write(
  join(outDir, "assets", "tokens.css"),
  readFileSync(join(repoDir, "docs", "design", "tokens.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/[ \t]+$/gm, "").replace(/\n{2,}/g, "\n"),
);
cpSync(join(repoDir, "docs", "design", "icon", "icon.svg"), join(outDir, "assets", "icon.svg"));
cpSync(join(repoDir, "docs", "design", "icon", "icon-1024.png"), join(outDir, "assets", "icon.png"));

write(
  join(outDir, "index.html"),
  layout({
    title: `${SITE_NAME} – a fast viewer for FITS and XISF images`,
    description: "Free, open-source viewer for FITS, XISF and other astronomy images: auto stretch, histogram, header, folder browsing, comparison and full-screen presentation. For macOS, Windows and Linux.",
    base: "",
    section: "home",
    body: landingBody(),
  }),
);

const pages = loadDocs();
write(join(outDir, "docs", "index.html"), renderDocsIndex(pages));
for (const page of pages) write(join(outDir, "docs", page.slug, "index.html"), renderDocPage(page, pages));

const broken = brokenReferences();
if (broken.length > 0) {
  console.error(`The site refers to files it does not have:\n${broken.map((line) => `  ${line}`).join("\n")}`);
  process.exit(1);
}

console.log(`Built ${pages.length} doc pages and the landing page into ${outDir}`);
