# Siderea Show

Ein schneller **Viewer** für FITS-, XISF- und andere Astronomie-Bilder in **Rust**: öffnen, gestreckt ansehen, Histogramm und Header
lesen, einen Ordner durchblättern, im Vollbild zeigen. **Kein Bearbeiten** — die App verändert nie eine Datei. Gehört zur Suite um
Siderea Stack und Siderea Planets, übernimmt die Technik von Planets und das gemeinsame Design Carbon (`SidereaDesign`).

**Name:** Die App heißt **Siderea Show** (macOS, Windows, Linux). Repo und Ordner `SidereaShow`, Rust-Crates `show-*`, Tickets
`SIDSHOW-N` in Jira, Bundle-ID `de.kuhlmay.siderea.show`.

## Status

**Version 0.1.0 ist gebaut, vor dem ersten Release** (Stand 2026-11-30): Rechenkern, alle Leser (FITS inkl. `.fz`, XISF, TIFF/PNG/JPEG), Session mit Ordner, Cache, Vorabladen und Vorschaubildern, das App-Fenster mit Stretch- und Header-Panel, Filmstreifen, Vollbild, „Öffnen mit“, Hilfe, Bildvergleich und Export der Ansicht stehen; die Release-Pipeline ist vorbereitet, aber noch nicht gelaufen. Verbindlich sind:

- `docs/superpowers/specs/2026-11-29-siderea-show-design.md` — Absicht, Ziele, Nicht-Ziele, Architektur, getroffene Entscheidungen
- `docs/design.md` — Oberfläche: Aufbau und Verhalten der App. Farben, Schrift, Abstände und Bausteine sind das gemeinsame Design **Carbon** aus dem Schwesterrepository `SidereaDesign` (`DESIGN.md`, Referenz `reference/index.html`)

Weitere Arbeit läuft über Tickets in Jira **SIDSHOW**.

## Tech Stack

- Rust stable (Edition 2024), Cargo-Workspace, `unsafe_code` verboten (Workspace-Lint), Toolchain in `rust-toolchain.toml`
- App-Shell: **Tauri 2** (Rust-Kern + Web-UI), Frontend **Vue 3 + TypeScript + Vite** (`pnpm`) — wie Siderea Planets
- Plattformen: **macOS, Windows, Linux** aus derselben App `app/`; der Rechenkern (`crates/`) ist plattformunabhängig
- Leser in reinem Rust (kein cfitsio): FITS inkl. kachelkomprimiert (`.fz`), XISF, TIFF/PNG/JPEG (`image`-Crate)
- Parallelität über `rayon`, Fehler über `thiserror`

## Dev-Commands

```
cargo test --workspace                       # Rechenkern, Leser, Session
cargo clippy --workspace --all-targets       # soll ohne Warnungen laufen
cargo fmt --all
cargo deny check                             # Lizenzen, Advisories, Quellen (deny.toml)
cd app && pnpm install && pnpm tauri dev     # App mit Hot-Reload (Vite-Port 1430; Planets belegt 1420)
cd app && pnpm build                         # Frontend bauen (vue-tsc + vite)
cd app && pnpm test                          # Frontend-Tests (vitest)
cd app && pnpm check:licenses                # npm-Lizenzen gegen die GPL-Liste
node site/build.ts                           # Projektseite bauen (nach pnpm install in app/); CI prüft das bei jedem Push
cd app && pnpm check:site                    # Typen von site/*.ts prüfen (tsc -p ../site/tsconfig.json)
actionlint                                   # Workflows prüfen
```

Nicht `target/debug/…` direkt starten: der Debug-Build erwartet den Vite-Server. Immer `pnpm tauri dev`.
`@tauri-apps/api` und `@tauri-apps/cli` stehen auf `~2.12`, damit sie zur `tauri`-Crate in `Cargo.lock` passen (sonst meldet `tauri dev`
„version mismatched Tauri packages“); beim Aktualisieren npm und Crate zusammen anheben. `docs/ipc.md` beschreibt die Commands,
`docs/gui-toolkit.md` die Messung der Bildübertragung. `docs/design/tokens.css` ist die eingecheckte Kopie der Carbon-Tokens aus `SidereaDesign`
(nie von Hand ändern; `cd app && pnpm sync:design` schreibt sie neu und nennt den Commit im Kopf), `app/src/styles/tokens.css` importiert sie. Icon neu bauen: `scripts/make-icons.sh` (Quelle `docs/design/icon/icon.svg`). Nach einem Commit auf `main` startet
`.githooks/post-commit` (einmal `git config core.hooksPath .githooks`) `scripts/deploy-debug.sh`; `DEPLOY_DEBUG=0` schaltet es ab.

## Verzeichnisstruktur

```
crates/core/    show-core: Bildtyp, Statistik, Histogramm, Stretch (Auto-STF, Linear, Asinh, Log), Debayer, Ausschnitt rendern — GUI-frei
crates/io/      show-io: Leser FITS (+ .fz), XISF, TIFF/PNG/JPEG; einheitliches Metadatenmodell (HeaderCard)
crates/session/ show-session: offene Datei, Ordnerliste, Vorabladen, Cache, Vorschaubilder, Einstellungen — GUI-frei
app/            Tauri-App: app/src = Vue-Frontend, app/src-tauri = dünne Rust-Shell mit Commands
docs/           Design-Spec, Oberflächen-Design, Formate, Stretch, release.md (Secrets, Ablauf, Updater)
site/           Projektseite (Landing Page + Hilfeseiten aus app/src/docs/pages/), `node site/build.ts` → site/dist
scripts/        deploy-debug.sh, changelog-section.sh, make-icons.sh (aus Planets)
.github/        ci.yml, release.yml, pages.yml (Pages und die volle CI-Matrix laufen erst, wenn das Repo öffentlich ist)
re-local/       Lokal, nicht in Git: Beispieldateien (FITS/XISF verschiedener Kameras und Programme)
.claude/        Lokal, nicht in Git: claude-kit (Hooks, Skills, Design)
```

## Vorbild Siderea Planets

Das Schwesterrepository **Siderea Planets** (`SidereaPlanets`, lokal neben diesem Checkout; der Lesezugriff ist in `.claude/kit/config.yaml`
freigegeben) ist die technische Vorlage: CI/Release-Workflows, `deny.toml`/`about.toml`, Lizenzskripte, Tauri-Konfiguration je Plattform, Updater, Hilfe-Ansicht aus Markdown,
Histogramm-Karte, Deploy-Hook. Übernehmen und anpassen, **nicht** Planets' Bundle-ID, Updater-Schlüssel oder Secrets wiederverwenden.
In Planets wird nichts geändert. Das Design kommt nicht aus Planets, sondern aus `SidereaDesign` (lokal neben diesem Checkout, privat).

## Repo und Release

- GitHub: `github.com/SidereaSuite/SidereaShow`, **privat**, wird später öffentlich. Planets zieht später ebenfalls nach `SidereaSuite`.
- Updater ist eingebaut (`tauri.conf.json`, `capabilities/updater.json`); solange das Repo privat ist, antwortet die Release-Adresse mit 404 und die Prüfung schweigt (von Hand: „No update information could be fetched“). Projektseite: `site/` (`node site/build.ts`), `pages.yml` und die volle CI-Matrix laufen erst bei öffentlichem Repo (`github.event.repository.private`). Was Philipp beim Öffentlichmachen klickt: `docs/release.md`.
- Release per Tag `v<version>` → `release.yml` baut, signiert (macOS) und legt einen Draft an. Pushen und Taggen nur nach Philipps OK.
- Secrets (`APPLE_*`, `TAURI_SIGNING_*`) müssen im Repo bzw. in der Organisation neu hinterlegt werden.

## Lizenz

**GPL-3.0-or-later** (`LICENSE`). Neue Abhängigkeiten müssen GPL-kompatibel sein (`cargo deny check`, `pnpm check:licenses`).

## Tickets und Commits

- Jira-Projekt **SIDSHOW**; Instanz und MCP-Zugang stehen in der lokalen claude-kit-Konfiguration (`.claude/kit/config.yaml`). Akzeptanzkriterien stehen im Ticket, nicht im Repo.
- Commits: `[TYPE] SIDSHOW-N - Message in English`, direkt auf `main` (siehe `.claude/kit/config.yaml`).

## Konventionen

- **Nur ansehen:** kein Code-Pfad schreibt in eine geöffnete Datei oder ihren Ordner.
- Leser geben bei kaputten Dateien Fehler zurück, nie Panic; Größen aus dem Header werden vor dem Reservieren gegen die Dateigröße geprüft.
- Rechenkern GUI-frei und per Unit-Test prüfbar; Tests mit im Test erzeugten Dateien, echte Beispiele in `re-local/` (Tests überspringen sich ohne sie).
- Leistungsziele: 26-MP-FITS in < 1 s sichtbar, Blättern mit Vorabladen < 150 ms.
- Oberfläche nur mit Tokens aus `docs/design/tokens.css` und den Bausteinen aus `app/src/styles/base.css`, Symbole über `app/src/components/Icon.vue`; kein Wert wird ausgeschrieben (`node .claude/skills/carbon-angleichen/scripts/literals.ts --check app/src site` meldet 0, Ausnahmen tragen `carbon-ok` mit Grund). Texte der App auf Englisch.
- Zu jeder Funktion gehört eine Hilfeseite in der App (`app/src/docs/pages/`), im selben Commit gepflegt.
- `clippy` ohne Warnungen, `cargo fmt`; kein `unsafe`.
