# Release

Ein Tag `v<version>` baut Siderea Show für macOS, Windows und Linux, signiert und notarisiert die Mac-App und legt alles als
**Entwurf** (Draft) in GitHub Releases ab. Philipp prüft den Entwurf und veröffentlicht ihn. Der Ablauf steht in
`.github/workflows/release.yml`; geprüft wird bei jedem Push von `.github/workflows/ci.yml`. Es gibt eine Version für alle drei
Plattformen und nur Tags `v<version>`.

**Stand (2026-11-30): noch nie gelaufen.** Das Repository ist privat, und macOS- und Windows-Runner sind dort teuer (macOS zählt
zehnfach). Deshalb wurde kein Tag gesetzt; `release.yml` ist nur mit `actionlint` und durch Lesen geprüft, der Mac-Bau lokal. Der
erste echte Lauf (ein Probe-Tag `v0.1.0-rc.1`, siehe unten) steht aus, bis Philipp ihn freigibt oder das Repository öffentlich ist.
Der Updater und die Projektseite sind gebaut (SIDSHOW-19); was beim Öffentlichmachen noch zu klicken ist, steht unter
„Repository öffentlich machen“.

## Was ein Release liefert

| Plattform | Dateien | Gebaut auf |
|---|---|---|
| macOS | `Siderea-Show_<version>_macOS-universal.dmg` (Apple Silicon und Intel), signiert und notarisiert; dazu `.app.tar.gz` und `.sig` | `macos-latest` |
| Windows | `…_Windows-x64-setup.exe` (NSIS), `…_Windows-x64-portable.zip` (die bloße Exe mit `CHANGELOG.md`) | `windows-latest` |
| Linux | `…_Linux-x64.AppImage` und `…_Linux-x64.deb` | `ubuntu-22.04` |
| alle | `latest.json` (für den Updater, siehe unten), `SHA256SUMS.txt` über alle Dateien | |

Die Namen setzt `releaseAssetNamePattern` in `release.yml` je Plattform; `latest.json` übernimmt sie. Linux baut auf 22.04, weil
AppImage und `.deb` gegen die glibc der Build-Maschine linken: ein Bau auf 22.04 (glibc 2.35) läuft auf mehr Distributionen als
einer auf 24.04 (glibc 2.39). Windows-Exe und Installer sind **nicht signiert** (SmartScreen warnt beim ersten Start); eine
Windows-Signatur gibt es noch nicht. `tauri.windows.conf.json` beschränkt die Windows-Bündel auf `nsis` (ohne sie würde `targets: "all"`
auch ein MSI bauen).

## Kennungen

| Was | Wert |
|---|---|
| Repository | `github.com/SidereaSuite/SidereaShow` (privat, wird öffentlich) |
| Projektseite | `https://sidereasuite.github.io/SidereaShow/` (GitHub Pages, erst ab öffentlichem Repository) |
| Bundle-ID | `de.kuhlmay.siderea.show` |
| Produktname | `Siderea Show` (Bündel `Siderea Show.app`) |
| Apple-Team | `75QWYYP7DB` (wie bei Planets) |
| Zertifikat App | `Developer ID Application: <Name> (75QWYYP7DB)` |
| Exe (Windows/Linux) | `show-app` (Crate `show-app`) |

## Einmal einrichten: GitHub-Secrets

Die Secrets von Planets liegen im Repo `SidereaPlanets` und gelten für Show nicht. Entweder als **Organisations-Secrets** in
`SidereaSuite` (Settings, Secrets and variables, Actions, mit Zugriff für `SidereaShow`) oder je Repository
(`gh secret set <NAME> --repo SidereaSuite/SidereaShow`). Ohne diese Secrets bricht der Release-Lauf vor dem langen Bau mit einer Liste
der fehlenden ab. Nichts davon gehört ins Repo. Apple-Zertifikat und App-Store-Connect-Schlüssel dürfen dieselben wie bei Planets sein
(sie hängen am Team, nicht an der App); den **Updater-Schlüssel nicht** wiederverwenden.

| Secret | Inhalt |
|---|---|
| `APPLE_CERTIFICATE` | Zertifikat „Developer ID Application“ mit privatem Schlüssel als `.p12`, base64-kodiert |
| `APPLE_CERTIFICATE_PASSWORD` | Kennwort, mit dem die `.p12` beim Export geschützt wurde |
| `APPLE_SIGNING_IDENTITY` | Name des Zertifikats: `Developer ID Application: <Name> (75QWYYP7DB)` |
| `APPLE_API_KEY` | Schlüssel-ID des App-Store-Connect-API-Schlüssels (zehn Zeichen) |
| `APPLE_API_ISSUER` | Issuer-ID desselben Schlüssels (UUID) |
| `APPLE_API_KEY_CONTENT` | Inhalt der `AuthKey_<ID>.p8`, samt `-----BEGIN PRIVATE KEY-----`-Zeilen |
| `TAURI_SIGNING_PRIVATE_KEY` | privater Updater-Schlüssel (Inhalt der Schlüsseldatei) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Kennwort des Updater-Schlüssels |

**Zertifikat exportieren.** Schlüsselbundverwaltung, Anmeldung, „Meine Zertifikate“: das Zertifikat „Developer ID Application: …
(75QWYYP7DB)“ aufklappen (der private Schlüssel muss darunter hängen), Rechtsklick, „Exportieren“, Format `.p12`, ein Kennwort
vergeben. Dann:

```bash
base64 -i Zertifikat.p12 | gh secret set APPLE_CERTIFICATE --repo SidereaSuite/SidereaShow
gh secret set APPLE_CERTIFICATE_PASSWORD --repo SidereaSuite/SidereaShow   # fragt nach dem Wert
security find-identity -v -p codesigning                                    # zeigt den Namen für APPLE_SIGNING_IDENTITY
```

Danach die `.p12` löschen.

**API-Schlüssel für die Notarisierung.** appstoreconnect.apple.com, Benutzer und Zugriff, Integrationen, App-Store-Connect-API,
Team-Schlüssel, „Schlüssel generieren“ mit der Rolle „Developer“. Die Schlüssel-ID steht in der Liste, die Issuer-ID darüber. Die
`.p8` lässt sich nur **einmal** laden; aufbewahren (Passwortverwaltung). Ist der Schlüssel von Planets noch zur Hand, genügt er.

```bash
gh secret set APPLE_API_KEY --repo SidereaSuite/SidereaShow                 # Schlüssel-ID
gh secret set APPLE_API_ISSUER --repo SidereaSuite/SidereaShow              # Issuer-ID
gh secret set APPLE_API_KEY_CONTENT --repo SidereaSuite/SidereaShow < AuthKey_XXXXXXXXXX.p8
```

**Updater-Schlüssel.** Ein eigenes Paar für Show, einmal erzeugen. `pnpm install` muss vorher in `app/` gelaufen sein, und das Kennwort
darf nicht leer sein: die Secret-Prüfung des Workflows weist ein leeres `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` ab.

```bash
cd app && pnpm install && pnpm tauri signer generate -w ~/.tauri/siderea-show.key   # fragt nach einem Kennwort (nicht leer lassen)
gh secret set TAURI_SIGNING_PRIVATE_KEY --repo SidereaSuite/SidereaShow < ~/.tauri/siderea-show.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo SidereaSuite/SidereaShow
```

Der Inhalt von `~/.tauri/siderea-show.key.pub` ist der öffentliche Schlüssel (nicht geheim). Er steht schon in `app/src-tauri/tauri.conf.json`
bei `plugins.updater.pubkey` (SIDSHOW-18). Ein Platzhalter dort bräche erst am Ende des langen Baus ab, weil `createUpdaterArtifacts` Tauri den
Schlüssel dann erst dekodieren lässt; der Workflow prüft das deshalb im ersten Job (`create-release`), noch vor dem Entwurf, und bricht mit einer
Fehlermeldung ab. **Den privaten Schlüssel sichern:** geht er verloren, kann keine installierte App mehr ein Update annehmen. Die Secrets
`TAURI_SIGNING_*` sind Pflicht, weil die Release-Bündel signierte Updater-Dateien enthalten.

## Updater

Seit SIDSHOW-19 ist der Updater **eingebaut und an**: `tauri-plugin-updater` und `tauri-plugin-process` (Neustart nach dem Update) sind in
`app/src-tauri/Cargo.toml` und `lib.rs` registriert, `app/src-tauri/capabilities/updater.json` erlaubt sie dem Fenster `main`, und
`plugins.updater` in `app/src-tauri/tauri.conf.json` trägt den Endpunkt und den öffentlichen Schlüssel (`pubkey`, der echte, kein Platzhalter).
Vorlage war Planets (PLANETS-13).

- **Endpunkt:** `https://github.com/SidereaSuite/SidereaShow/releases/latest/download/latest.json`. Ein Entwurf ist für diese Adresse
  unsichtbar; erst „Publish release“ macht ihn erreichbar. Eine Vorabversion zählt für GitHub nie als „latest“.
- **Solange das Repository privat ist**, antwortet die Adresse mit 404. Das ist gewollt und harmlos: die Prüfung beim Start schweigt,
  **Check for Updates…** sagt „No update information could be fetched.“ (Grund steht in der Konsole des Fensters). Es gibt nichts umzuschalten;
  mit dem ersten veröffentlichten Release läuft der Updater von selbst.
- **Release-Konfiguration:** `app/src-tauri/tauri.release.conf.json` schaltet nur `bundle.createUpdaterArtifacts` ein (die `.sig`-Dateien und
  Updater-Bündel) und wird mit `--config src-tauri/tauri.release.conf.json` an `tauri build` gegeben; lokale und CI-Builds brauchen den
  privaten Schlüssel deshalb nicht. Der Platzhalter-Schutz in `release.yml` (Schritt „Check the signing secrets and the updater public key“)
  liest `tauri.conf.json`; ein Test (`app/src/logic/updates.test.ts`) hält Endpunkt, Schlüssel und diesen Schutz zusammen.
- `TAURI_SIGNING_PRIVATE_KEY` signiert die Updater-Dateien (`.sig`), `tauri-action` lädt `latest.json` hoch (`uploadUpdaterJson`), und der Job
  „Checksums and completeness“ prüft sie: Version, und für `darwin-aarch64`, `darwin-x86_64` (beide vom Universal-Bau), `windows-x86_64` und
  `linux-x86_64` je eine URL und eine Signatur.
- **Oberfläche:** **Check for Updates…** im Menü „Siderea Show“ (Mac) und im About-Dialog (alle Systeme), dort auch das Häkchen **Check for updates
  automatically** (Standard an, in `localStorage`); die automatische Prüfung läuft fünf Sekunden nach dem Start, höchstens einmal am Tag.
  Eine neuere Version öffnet `UpdateDialog.vue` (Install and Restart, Later, Skip This Version). Hilfeseite: `app/src/docs/pages/updates.md`.
- **Nicht in Entwicklungsbuilds:** `pnpm tauri dev` macht keine automatische Prüfung, und `update_install_supported` ist dort `false` (ein Debug-Binary liegt in keinem App-Bündel). Jede Prüfung bricht nach 30 s ab, statt zu hängen.
- **Wer sich selbst ersetzen kann:** macOS-App, Windows-Installer (NSIS) und Linux-AppImage. Das `.deb` und das portable Windows-ZIP nicht
  (`update_install_supported` in `app/src-tauri/src/update_commands.rs`; ein AppImage erkennt es daran, dass die Exe im Mount von `APPDIR` liegt, nicht nur an der geerbten Variablen `APPIMAGE`); der Dialog nennt dann die Release-Seite.
- **Noch nicht in der echten Pipeline erprobt:** ein Probe-Release testet den ganzen Weg. GitHub zählt eine Vorabversion nie als „latest“,
  `releases/latest/download/latest.json` findet sie also nicht. Den rc-Release nach dem Veröffentlichen von Hand zum neuesten machen
  (`gh release edit v0.1.0-rc.1 --latest`), dann eine ältere Version installieren und die Prüfung auslösen.

## Projektseite (GitHub Pages)

`site/` baut mit `node site/build.ts` (Node ab 22.18, nach `cd app && pnpm install`) die Landing Page mit den Downloads und die
Benutzerdokumentation nach `site/dist`. Die Hilfeseiten kommen aus `app/src/docs/pages/` (dieselben Dateien wie in der App, dieselbe
Markdown-Bibliothek), Farben aus `docs/design/tokens.css`, das Icon aus `docs/design/icon/`. Die Downloadknöpfe füllt `site/assets/site.js`
beim Laden aus der GitHub-API (`releases/latest`) mit den Namen aus „Was ein Release liefert“; ohne JavaScript führen sie zur Release-Seite.

- `.github/workflows/ci.yml` baut die Seite bei jedem Push (Linux) mit und prüft die Typen von `site/*.ts` (`cd app && pnpm check:site`); ein Link auf eine Datei, die es auf der Seite nicht gibt, bricht den Bau ab. Die Repository-Adresse der Seite kommt aus `SOURCE_URL` der App (`site/config.ts`).
- `.github/workflows/pages.yml` veröffentlicht bei jedem Push auf `main`, der `site/`, die Hilfeseiten, den Docs-Parser, die Tokens oder das
  Icon berührt, und auf Knopfdruck (`workflow_dispatch`). Beide Jobs tragen `if: !github.event.repository.private`: solange das Repository
  privat ist, läuft nichts (und es kostet nichts).
- Es gibt noch keine Screenshots auf der Seite; die Landing Page kommt ohne aus. Kommen welche, in `site/landing.ts` einbauen.

## Repository öffentlich machen

Was Philipp klickt (der Rest steht auf `main` bereit):

1. **Vorher:** die Git-Historie ist bereinigt (SIDSHOW-19), die Secrets aus „Einmal einrichten“ stehen im Repository oder in der
   Organisation, und `RELEASES_ENABLED` ist noch **nicht** gesetzt (sonst startet ein Tag gleich den Release-Lauf).
2. Repository → Settings → General → Danger Zone → **Change visibility → Make public**.
3. Settings → **Pages** → Source: **GitHub Actions**. Erst jetzt kann `actions/deploy-pages` veröffentlichen. Die Schritte 2 und 3 am besten hintereinander: ein Push auf `main`, der die Seite berührt, dazwischen lässt den Pages-Lauf rot enden (harmlos, der Lauf von Schritt 4 holt es nach).
4. Actions → **Pages** → **Run workflow** (auf `main`): der Push, der das Repository öffentlich machte, hat die Seite nicht gebaut, weil der Lauf
   damals noch „privat“ sah. Danach erscheint die Seite unter `https://sidereasuite.github.io/SidereaShow/`; weitere Veröffentlichungen laufen
   bei jedem passenden Push von allein.
5. Ab jetzt läuft `ci.yml` bei Push und Pull Request auf macOS, Windows und Linux (die Matrix liest `github.event.repository.private`). Der erste
   Lauf auf Windows und macOS ist der erste überhaupt (bisher nur per `workflow_dispatch` vorgesehen): schlägt dort etwas fehl, ist es ein
   Befund, kein Fehler der Umschaltung.
6. Für den ersten Release: `RELEASES_ENABLED` setzen und den Probe-Tag nach „Veröffentlichen“ (unten) laufen lassen.

## Veröffentlichen

1. **Version setzen** in der `Cargo.toml` (`[workspace.package]`), `app/package.json` und `app/src-tauri/tauri.conf.json`, überall
   dieselbe Nummer. Der Release-Lauf bricht ab, wenn der Tag nicht zu allen dreien passt. Danach `cargo update --workspace`, damit
   `Cargo.lock` die neue Version trägt (sonst scheitert ein späterer `--locked`-Bau, und der getaggte Stand ist nicht stimmig).
2. **Changelog:** in `app/CHANGELOG.md` den Abschnitt `## Unreleased` zu `## <version> — <JJJJ-MM-TT>` machen, mit `### English` und
   `### Deutsch`, und darüber einen neuen, leeren `## Unreleased` stehen lassen (der nächste Probelauf braucht ihn als Rückfall). Genau dieser Abschnitt wird der Text des Releases (`scripts/changelog-section.sh <version>` zeigt ihn). Eine
   Vorabversion wie `0.1.0-rc.1` nimmt den Abschnitt `## 0.1.0-rc.1`, sonst den von `0.1.0`, sonst `## Unreleased`; ein Probelauf
   braucht also keinen extra Text. Für eine endgültige Version gibt es keinen Rückfall: ohne Abschnitt `## <version>` bricht das
   Skript ab.
3. **Prüfen**, wie die CI es tut: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace`, `cd app && pnpm build && pnpm test`.
4. **Committen und taggen:** ein Commit `[TASK] SIDSHOW-N - Release <version>` mit `Cargo.toml`, `Cargo.lock`, `app/package.json`,
   `app/src-tauri/tauri.conf.json` und `app/CHANGELOG.md`, dann `git tag -a v<version> -m "Siderea Show <version>"`.
5. **Pushen, nur nach Philipps OK:** `git push origin main v<version>`. Der Tag startet den Lauf (Actions, „Release“), **aber nur, wenn
   die Repository-Variable `RELEASES_ENABLED` auf `true` steht** (siehe „Der Schalter“). Solange das Repository privat ist, kostet ein
   Lauf macOS-Minuten; das ist der Grund, warum bisher keiner lief.
6. **Entwurf prüfen** (Releases, Entwurf `Siderea Show <version>`): alle Dateien der Tabelle oben da, Text aus dem Changelog,
   `SHA256SUMS.txt` vorhanden. Das `.dmg` auf einem Mac laden und öffnen: Gatekeeper darf nicht warnen
   (`spctl -a -vv -t exec "/Applications/Siderea Show.app"` nennt „Notarized Developer ID“). Den Installer unter Windows und das
   AppImage unter Linux zumindest starten.
7. **Veröffentlichen:** „Publish release“.

**Probelauf** mit einer Vorabversion: dieselben Schritte mit `0.1.0-rc.1` in allen drei Versionsdateien (Schritt 1; der Release
wird als Vorabversion markiert). Nach dem Test den Entwurf und den Tag löschen (`gh release delete v0.1.0-rc.1 --cleanup-tag`) und
die Version zurücksetzen.

**Der Schalter `RELEASES_ENABLED`.** `create-release` trägt `if: vars.RELEASES_ENABLED == 'true'`; ohne die Variable werden alle drei Jobs
übersprungen, ein versehentliches Pushen von Tags kostet also nichts. Anschalten (für einen Probelauf, oder wenn das Repository öffentlich
ist) und wieder ausschalten:

```bash
gh variable set RELEASES_ENABLED --body true -R SidereaSuite/SidereaShow
gh variable delete RELEASES_ENABLED -R SidereaSuite/SidereaShow
```

Wird sie erst nach dem Tag gesetzt, startet der Lauf nicht nachträglich: unter Actions, „Release“, „Re-run all jobs“ (die Bedingung wird
dann neu ausgewertet).

**Der Lauf ist rot.** Die Jobs sind unabhängig; „Re-run failed jobs“ wiederholt nur die roten und nutzt denselben Entwurf (Dateien mit
gleichem Namen werden ersetzt). Meldet der Job „Checksums and completeness“ eine fehlende Plattform in `latest.json`, haben sich zwei
Build-Jobs beim Schreiben überholt: die Build-Jobs noch einmal laufen lassen. Wurde die Notarisierung abgelehnt, steht die
Submission-ID im Protokoll; `xcrun notarytool log <id> --key … --key-id … --issuer …` nennt den Grund. Soll der Tag neu gesetzt werden:
Entwurf löschen, `git push origin :refs/tags/v<version>`, lokal `git tag -d v<version>`, neu taggen. Die Secret- und Schlüsselprüfung
läuft vor dem Entwurf; ein Lauf, der dort abbricht, hinterlässt keinen Entwurf. Brechen spätere Jobs ab, bleibt der (womöglich unvollständige)
Entwurf stehen und ist von Hand zu löschen oder durch „Re-run failed jobs“ zu vervollständigen.

## Wie der Lauf gebaut ist

- **Drei Stufen:** `create-release` prüft Tag gegen Versionsdateien, liest den Changelog-Abschnitt und legt den Entwurf einmal an;
  `build` (Matrix macOS, Windows, Linux) baut mit `tauri-apps/tauri-action` und lädt in diesen Entwurf; `checksums` lädt alle Dateien
  herunter, prüft, dass jede Plattform geliefert hat, und hängt `SHA256SUMS.txt` an. Wer den Entwurf nur einmal anlegt, vermeidet,
  dass drei Jobs gleichzeitig drei Entwürfe erzeugen.
- **Abbruch ohne Secrets:** `create-release` prüft vor dem Entwurf alle acht Secrets und den öffentlichen Updater-Schlüssel und bricht ab,
  bevor ein Runner für den Bau startet (auch der macOS-Runner, der zehnfach zählt). Ohne `APPLE_CERTIFICATE` würde Tauri still ein nur ad hoc signiertes Bündel
  bauen, das nur auf dem eigenen Mac läuft.
- **macOS:** `--target universal-apple-darwin --bundles app,dmg` baut beide Rust-Targets (`aarch64-apple-darwin`,
  `x86_64-apple-darwin`) und fügt sie zusammen. Tauri importiert `APPLE_CERTIFICATE` selbst in einen temporären Schlüsselbund,
  signiert mit Hardened Runtime und Zeitstempel und notarisiert mit dem API-Schlüssel (`APPLE_API_KEY_PATH` zeigt auf die aus dem
  Secret geschriebene `.p8`); der Lauf wartet auf das Ergebnis und heftet das Ticket an. Entitlements braucht die App nicht: die
  WebView (WKWebView) läuft in einem Apple-Prozess, im eigenen Prozess gibt es kein JIT, und sie ist nicht sandboxed (Download außerhalb
  des App Stores). Ändert sich das, kommt eine `Entitlements.plist` unter `app/src-tauri/` und `bundle.macOS.entitlements` in die
  Konfiguration.
- **Windows:** NSIS-Installer (`webviewInstallMode: embedBootstrapper` in `tauri.conf.json`); die ZIP-Datei baut der Workflow aus
  `target/release/show-app.exe` (nur die Exe plus `CHANGELOG.md`; das stimmt, solange `bundle.resources` leer ist; kommen Ressourcen
  hinzu, muss dieser Schritt mit).
- **Linux:** `--bundles appimage,deb` (kein `.rpm`).
- **Lizenztext:** `beforeBuildCommand` ruft `pnpm gen:licenses`, das `cargo-about` braucht; der Workflow installiert es in der
  festgelegten Version.

## Lokal prüfen

Ein unsignierter Mac-Bau beweist, dass die Bündel-Konfiguration trägt, ohne Secrets und ohne CI (geprüft am 2026-11-29: Bündel-ID
`de.kuhlmay.siderea.show`, Version 0.1.0):

```bash
cd app && pnpm tauri build --bundles app    # Ergebnis: target/release/bundle/macos/Siderea Show.app
```

Mit Updater-Dateien (so wie der Release-Lauf) braucht der Bau einen privaten Schlüssel; für einen Probebau genügt ein Wegwerf-Paar (Tauri
prüft beim Bau nicht, ob es zum öffentlichen Schlüssel in `tauri.conf.json` passt; eine so gebaute App würde das Update dagegen ablehnen):

```bash
cd app && pnpm tauri signer generate -w /tmp/wegwerf.key -p wegwerf --ci
TAURI_SIGNING_PRIVATE_KEY="$(cat /tmp/wegwerf.key)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD=wegwerf \
  pnpm tauri build --bundles app --config src-tauri/tauri.release.conf.json    # liefert .app.tar.gz und .app.tar.gz.sig
```

Von Hand signieren und notarisieren (falls ein Lauf scheitert): `codesign --force --deep --options runtime --timestamp --sign
"Developer ID Application: …" <App>`, `ditto -c -k --keepParent <App> app.zip`, `xcrun notarytool submit app.zip --wait`
(**`notarytool` endet auch bei einer Ablehnung mit Exit 0**, die Ausgabe auf `status: Accepted` prüfen), `xcrun stapler staple <App>`,
zuletzt `spctl -a -vv -t exec <App>`. Ein ad hoc signiertes Bündel (`codesign --sign -`) läuft nur auf dem eigenen Mac.
