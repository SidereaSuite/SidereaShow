import { LATEST_RELEASE_URL, RELEASES_URL, REPO_URL } from "./config.ts";

const steps: [string, string][] = [
  ["Open", "Double-click a file, use Open With, drag a file or a folder onto the window, or press Cmd/Ctrl+O."],
  ["Look", "The image opens stretched, so that faint detail shows. Zoom, pan and read the value under the pointer."],
  ["Read the header", "Every keyword of the file, with a filter. Pin the values you care about and see them on every file."],
  ["Browse", "Step through the folder with the arrow keys. The next image is usually ready before you press the key."],
  ["Compare", "Two images side by side, or blinking in the same place, with one shared zoom and position."],
  ["Show", "Go full screen with only the image, save the view as a PNG or JPEG, or copy it to the clipboard."],
];

const features: [string, string][] = [
  ["Made to look, not to edit", "Siderea Show never changes a file or its folder. Open anything without a second thought."],
  ["Properly stretched", "Automatic screen stretch that you switch on or off, linked or per channel, with the histogram of the values and of what the screen shows."],
  ["Colour cameras", "Raw frames with a Bayer pattern are shown in colour. Switch to the raw mosaic whenever you want to."],
  ["Every header value", "All keywords with search, pinned favourites on an info line over the image, and derived values such as pixel scale, field of view and total exposure."],
  ["Fast on a whole night", "A filmstrip and the arrow keys take you through a folder; neighbouring images are loaded ahead of time."],
  ["Free and open source", "Licensed under the GPL-3.0-or-later. Read the code, build it yourself, report problems on GitHub."],
];

export function landingBody(): string {
  return `
<section class="hero">
  <div class="wrap">
    <h1>See your astronomy images the moment you open them</h1>
    <p class="lead">Siderea Show is a fast viewer for FITS, XISF and other astronomy images, with the stretch, the histogram and the header one click away. Free and open source, for macOS, Windows and Linux.</p>
    <p class="cta">
      <a class="btn primary" href="#download" data-hero-download>Download</a>
      <a class="btn" href="docs/">Read the documentation</a>
    </p>
    <p class="hint" data-hero-hint>Pick your system below.</p>
  </div>
</section>

<section id="how" aria-labelledby="how-title">
  <div class="wrap">
    <h2 id="how-title">From the file manager to the screen</h2>
    <p class="section-lead">Show your friends last night&rsquo;s frames without starting a processing program.</p>
    <ol class="steps">
      ${steps.map(([name, text]) => `<li><strong>${name}</strong><span>${text}</span></li>`).join("\n      ")}
    </ol>
  </div>
</section>

<section id="features" aria-labelledby="features-title">
  <div class="wrap">
    <h2 id="features-title">What it does</h2>
    <div class="cards">
      ${features.map(([title, text]) => `<article class="card"><h3>${title}</h3><p>${text}</p></article>`).join("\n      ")}
    </div>
    <p class="formats"><strong>Reads</strong> FITS (<code>.fit</code>, <code>.fits</code>, <code>.fts</code> and tile-compressed <code>.fz</code>), XISF, TIFF, PNG and JPEG. See <a href="docs/supported-formats/">Supported formats</a>. Part of the Siderea suite, next to Siderea Stack and Siderea Planets.</p>
  </div>
</section>

<section id="download" aria-labelledby="download-title">
  <div class="wrap">
    <h2 id="download-title">Download</h2>
    <p class="release" data-release>The newest version is on <a href="${LATEST_RELEASE_URL}">the releases page</a>.</p>
    <div class="platforms">
      <article class="platform" data-platform="mac">
        <h3>macOS</h3>
        <p class="badge" hidden>Recommended for your system</p>
        <p>One universal app for Apple silicon and Intel Macs. Signed and notarised by Apple, so it opens without a warning.</p>
        <div class="buttons" data-kind="dmg"><a class="btn primary" href="${LATEST_RELEASE_URL}">Download the .dmg</a></div>
        <p class="note">Open the disk image and drag Siderea Show to the Applications folder. The app updates itself.</p>
      </article>
      <article class="platform" data-platform="windows">
        <h3>Windows</h3>
        <p class="badge" hidden>Recommended for your system</p>
        <p>A standard setup installer, or a portable ZIP with just the program.</p>
        <div class="buttons" data-kind="exe"><a class="btn primary" href="${LATEST_RELEASE_URL}">Download the installer</a></div>
        <div class="buttons" data-kind="zip"><a class="btn" href="${LATEST_RELEASE_URL}">Download the portable ZIP</a></div>
        <p class="note"><strong>SmartScreen warning:</strong> the files are not code-signed yet, so Windows may show &ldquo;Windows protected your PC&rdquo;. Choose <strong>More info</strong>, then <strong>Run anyway</strong>. The installed app updates itself; the portable ZIP does not.</p>
      </article>
      <article class="platform" data-platform="linux">
        <h3>Linux</h3>
        <p class="badge" hidden>Recommended for your system</p>
        <p>An AppImage that runs on most distributions, and a .deb package for Debian and Ubuntu.</p>
        <div class="buttons" data-kind="appimage"><a class="btn primary" href="${LATEST_RELEASE_URL}">Download the AppImage</a></div>
        <div class="buttons" data-kind="deb"><a class="btn" href="${LATEST_RELEASE_URL}">Download the .deb</a></div>
        <p class="note">Make the AppImage executable first: <code>chmod +x Siderea*.AppImage</code>, then start it. Install the .deb with <code>sudo apt install ./&lt;file&gt;.deb</code>. The AppImage updates itself; the .deb does not.</p>
      </article>
    </div>
    <p class="all-releases">Older versions and release notes: <a href="${RELEASES_URL}">all releases</a>. The source code is on <a href="${REPO_URL}">GitHub</a>.</p>
  </div>
</section>
`;
}
