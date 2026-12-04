import { describe, expect, it } from "vitest";
import { groupPages, loadPages, parsePage, renderBody, searchPages, type DocPage } from "./docs";

const page = (slug: string, title: string, group: string, order: number, body = ""): DocPage => ({ slug, title, group, order, body });

describe("parsePage", () => {
  it("reads title, group and order and strips the front matter from the body", () => {
    const raw = "---\ntitle: Getting started\ngroup: Basics\norder: 2\n---\n# Getting started\n\nText.\n";
    expect(parsePage("getting-started", raw)).toEqual({
      slug: "getting-started",
      title: "Getting started",
      group: "Basics",
      order: 2,
      body: "# Getting started\n\nText.\n",
    });
  });

  it("copes with Windows line endings", () => {
    const page = parsePage("a", "---\r\ntitle: A\r\ngroup: G\r\norder: 1\r\n---\r\nBody\r\n");
    expect(page.title).toBe("A");
    expect(page.body).toBe("Body\n");
  });

  it("keeps a colon inside the title", () => {
    expect(parsePage("a", "---\ntitle: Pixels: values\ngroup: G\norder: 1\n---\nBody").title).toBe("Pixels: values");
  });

  it("rejects a page without front matter, naming the page", () => {
    expect(() => parsePage("broken", "# No header")).toThrow(/broken/);
  });

  it("rejects a page without a title", () => {
    expect(() => parsePage("untitled", "---\ngroup: G\norder: 1\n---\nBody")).toThrow(/title/);
  });

  it("rejects an order that is not a number", () => {
    expect(() => parsePage("odd", "---\ntitle: T\ngroup: G\norder: soon\n---\nBody")).toThrow(/order/);
  });
});

describe("loadPages", () => {
  it("takes the slug from the file name and ignores other paths", () => {
    const files = {
      "./pages/viewing.md": "---\ntitle: Viewing\ngroup: Basics\norder: 2\n---\nBody",
      "./pages/getting-started.md": "---\ntitle: Getting started\ngroup: Basics\norder: 1\n---\nBody",
      "./pages/notes.txt": "not a page",
    };
    expect(loadPages(files).map((p) => p.slug)).toEqual(["getting-started", "viewing"]);
  });

  it("sorts by order, not by file name", () => {
    const files = {
      "./pages/a.md": "---\ntitle: A\ngroup: G\norder: 3\n---\nx",
      "./pages/b.md": "---\ntitle: B\ngroup: G\norder: 1\n---\nx",
      "./pages/c.md": "---\ntitle: C\ngroup: G\norder: 2\n---\nx",
    };
    expect(loadPages(files).map((p) => p.title)).toEqual(["B", "C", "A"]);
  });
});

describe("groupPages", () => {
  it("groups by name in the order of each group's first page, pages sorted by order", () => {
    const pages = [
      page("formats", "Supported formats", "Reference", 10),
      page("viewing", "Viewing", "Basics", 2),
      page("start", "Getting started", "Basics", 1),
    ];
    expect(groupPages(pages).map((g) => [g.name, g.pages.map((p) => p.slug)])).toEqual([
      ["Basics", ["start", "viewing"]],
      ["Reference", ["formats"]],
    ]);
  });
});

describe("searchPages", () => {
  const pages = [
    page("start", "Getting started", "Basics", 1, "Open a FITS file, see the supported formats."),
    page("stretch", "Auto stretch", "Basics", 2, "The histogram shows the pixel values."),
    page("formats", "Supported formats", "Reference", 3, "FITS files may be compressed."),
  ];

  it("returns every page for an empty query", () => {
    expect(searchPages(pages, "  ")).toHaveLength(3);
  });

  it("needs every word, in the title or the text, in any case", () => {
    expect(searchPages(pages, "fits compressed").map((p) => p.slug)).toEqual(["formats"]);
    expect(searchPages(pages, "fits").map((p) => p.slug)).toEqual(["start", "formats"]);
    expect(searchPages(pages, "HISTOGRAM").map((p) => p.slug)).toEqual(["stretch"]);
  });

  it("lists title hits before text hits", () => {
    expect(searchPages(pages, "formats").map((p) => p.slug)).toEqual(["formats", "start"]);
  });
});

describe("renderBody", () => {
  it("renders Markdown", () => {
    const html = renderBody("# Title\n\nSome **bold** text and `code`.\n\n- one\n- two\n");
    expect(html).toContain("<h1>Title</h1>");
    expect(html).toContain("<strong>bold</strong>");
    expect(html).toContain("<code>code</code>");
    expect(html).toContain("<li>one</li>");
  });

  it("turns a link without scheme or slash into a link to another page", () => {
    const html = renderBody("See [Viewing](viewing).");
    expect(html).toContain('<a href="#viewing" data-page="viewing">Viewing</a>');
  });

  it("marks an https link as external and leaves others as plain text", () => {
    expect(renderBody("[Stack](https://example.org/stack)")).toContain('<a href="https://example.org/stack" data-external="true">Stack</a>');
    const html = renderBody("[bad](javascript:alert(1)) and [also bad](file:///etc/passwd)");
    expect(html).not.toContain("<a ");
    expect(html).toContain("bad");
  });

  it("shows raw HTML as text instead of passing it on", () => {
    const html = renderBody("Before <script>alert(1)</script> after\n\n<img src=x onerror=alert(1)>\n");
    expect(html).not.toContain("<script");
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;script&gt;");
  });

  it("does not load images", () => {
    const html = renderBody("![a picture](https://example.org/x.png)");
    expect(html).not.toContain("<img");
    expect(html).toContain("a picture");
  });

  it("escapes what a link text or a table cell contains", () => {
    expect(renderBody("[<b>x</b>](viewing)")).not.toContain("<b>");
    expect(renderBody("| a |\n|---|\n| <i>x</i> |\n")).not.toContain("<i>");
  });
});

describe("the pages of the app", () => {
  const files = import.meta.glob("./pages/*.md", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
  const pages = loadPages(files);

  it("has one page for every feature of the viewer", () => {
    expect(pages.map((p) => p.slug)).toEqual([
      "getting-started",
      "viewing",
      "auto-stretch-and-histogram",
      "header-and-pinned-values",
      "browsing-a-folder",
      "presenting",
      "sharing-a-view",
      "comparing-two-images",
      "red-light",
      "supported-formats",
      "keyboard-shortcuts",
      "updates",
    ]);
  });

  it("gives each page its own position, a title that heads the text and a group", () => {
    expect(new Set(pages.map((p) => p.order)).size).toBe(pages.length);
    for (const p of pages) {
      expect(p.group, p.slug).not.toBe("");
      expect(p.body.startsWith(`# ${p.title}\n`), p.slug).toBe(true);
    }
  });

  it("links only to pages that exist", () => {
    const slugs = new Set(pages.map((p) => p.slug));
    for (const p of pages) {
      for (const match of p.body.matchAll(/\]\(([a-z0-9-]+)\)/g)) expect(slugs.has(match[1]), `${p.slug} -> ${match[1]}`).toBe(true);
    }
  });

  it("renders without raw HTML getting through", () => {
    for (const p of pages) expect(renderBody(p.body), p.slug).not.toMatch(/<(script|img|iframe)/);
  });
});
