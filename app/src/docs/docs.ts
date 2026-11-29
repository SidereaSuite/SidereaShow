import { Marked, type Tokens } from "marked";

export interface DocPage {
  slug: string;
  title: string;
  group: string;
  order: number;
  body: string;
}

export interface DocGroup {
  name: string;
  pages: DocPage[];
}

// A page starts with a small front matter block: title, group and order (position in the whole list).
const frontMatter = /^---\r?\n([\s\S]*?)\r?\n---\r?\n([\s\S]*)$/;

export function parsePage(slug: string, raw: string): DocPage {
  const match = frontMatter.exec(raw);
  if (!match) throw new Error(`Doc page "${slug}" has no front matter`);
  const fields = new Map<string, string>();
  for (const line of match[1].split(/\r?\n/)) {
    const colon = line.indexOf(":");
    if (colon > 0) fields.set(line.slice(0, colon).trim(), line.slice(colon + 1).trim());
  }
  const title = fields.get("title");
  if (!title) throw new Error(`Doc page "${slug}" has no title`);
  const order = Number(fields.get("order"));
  if (!Number.isFinite(order)) throw new Error(`Doc page "${slug}" has no numeric order`);
  return { slug, title, group: fields.get("group") ?? "", order, body: match[2].replace(/\r\n/g, "\n") };
}

/** Every Markdown file `./pages/<slug>.md` as a page, in the order of the front matter. `files` maps paths to the raw text. */
export function loadPages(files: Record<string, string>): DocPage[] {
  const pages: DocPage[] = [];
  for (const [path, raw] of Object.entries(files)) {
    const match = /\/([a-z0-9-]+)\.md$/.exec(path);
    if (match) pages.push(parsePage(match[1], raw));
  }
  return pages.sort((a, b) => a.order - b.order);
}

/** The pages by group, in the order of each group's first page. */
export function groupPages(pages: DocPage[]): DocGroup[] {
  const groups: DocGroup[] = [];
  for (const page of [...pages].sort((a, b) => a.order - b.order)) {
    let group = groups.find((g) => g.name === page.group);
    if (!group) groups.push((group = { name: page.group, pages: [] }));
    group.pages.push(page);
  }
  return groups;
}

/** Every word must appear in the title or the text; pages with a hit in the title come first. */
export function searchPages(pages: DocPage[], query: string): DocPage[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return pages;
  const hits = pages.filter((p) => {
    const text = `${p.title}\n${p.body}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
  const inTitle = (p: DocPage) => words.some((w) => p.title.toLowerCase().includes(w));
  return [...hits.filter(inTitle), ...hits.filter((p) => !inTitle(p))];
}

const escapes: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
const escape = (text: string): string => text.replace(/[&<>"']/g, (c) => escapes[c]);

// The pages are bundled with the app, but the renderer still lets through only what they need: Markdown. Raw HTML is shown as text,
// images are not loaded, and a link is either another page ("[Viewing](viewing)": no scheme, no slash) or an https address that the
// app opens in the browser (data-external). Anything else (javascript:, file:, relative paths) stays plain text.
const marked = new Marked({
  renderer: {
    html: ({ text }: Tokens.HTML | Tokens.Tag) => escape(text),
    image: ({ text }: Tokens.Image) => escape(text),
    link(this, { href, tokens }: Tokens.Link) {
      const text = this.parser.parseInline(tokens);
      if (/^[a-z0-9-]+$/.test(href)) return `<a href="#${href}" data-page="${href}">${text}</a>`;
      if (/^https:\/\/[^\s"'<>]+$/i.test(href)) return `<a href="${escape(href)}" data-external="true">${text}</a>`;
      return text;
    },
  },
});

/** The page as HTML. */
export function renderBody(markdown: string): string {
  return marked.parse(markdown, { async: false });
}
