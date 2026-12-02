# Öffnen mit Siderea Show (SIDSHOW-16)

FITS- und XISF-Dateien (`.fit`, `.fits`, `.fts`, `.fz`, `.xisf`) lassen sich aus Finder, Explorer und Dateimanager mit Show öffnen. Show
trägt sich dabei **nur** in die „Öffnen mit“-Liste ein und wird nirgends Standard-Programm: Wer Siril oder PixInsight für den
Doppelklick eingestellt hat, behält das. TIFF, PNG und JPEG sind nicht zugeordnet (dafür gibt es die Systemviewer); per Drag & Drop,
Öffnen-Dialog oder Kommandozeile öffnet Show sie trotzdem.

## Der Weg einer Datei

```
Finder / Explorer / Dateimanager / zweiter Start
        │
        ├─ macOS:             RunEvent::Opened { urls }          (Kaltstart und laufende App)
        ├─ Windows, Linux:    argv des Starts                    (Kaltstart)
        ├─ macOS:             ein zweites „Öffnen“ erreicht die laufende App ebenfalls als RunEvent::Opened
        └─ zweiter Start (Windows, Linux): tauri-plugin-single-instance (laufende App; argv + Arbeitsordner des zweiten Starts)
        ▼
  opening.rs: nur vorhandene Dateien mit unterstützter Endung → Warteschlange (OpenedFiles) → Event `files-opened`
        ▼
  Fenster: beim Start und bei jedem `files-opened` → Command `take_opened_files` → die erste Datei öffnen (openFile)
```

- **Warteschlange:** Das Fenster existiert beim Kaltstart noch nicht, wenn die Anfrage kommt. Deshalb sammelt `opening.rs` die Pfade,
  und das Fenster leert die Warteschlange (`take_opened_files`, danach ist sie leer). `app/src/logic/openedFiles.ts` hört **zuerst** auf
  `files-opened` und fragt **danach** einmal ab, so geht keine Anfrage zwischen beiden verloren.
- **Filter:** `paths_from_args` überspringt Optionen (`-x`, `--x`, das `-psn_…` alter macOS-Starts; ein einzelnes `--` beendet die Optionen,
  danach ist jedes Argument eine Datei, so lässt sich `-dark.fits` aus dem Terminal öffnen), wandelt `file://`-Adressen in
  Pfade, löst relative Pfade gegen den Arbeitsordner des Starts auf (beim zweiten Start gegen dessen Ordner, nicht gegen den der
  laufenden App) und verwirft alles, was weder ein Ordner (`open_path` öffnet dann das erste Bild darin, oder meldet, dass keines da ist) noch eine vorhandene Datei mit unterstützter Endung ist. Ein verirrtes Argument ersetzt so nie
  das Bild im Fenster durch eine Fehlermeldung. Die Argumente werden als `args_os` gelesen (`std::env::args` bricht bei einem Namen, der
  kein Unicode ist, mit einem Panic ab, die App startete dann nicht). Das Fenster nimmt Pfade als Text; ein Pfad, der kein Unicode ist
  (Latin-1-Name auf Linux), lässt sich deshalb nicht öffnen und wird mit einer Zeile auf stderr übersprungen.
- **Mehrere Dateien in einer Anfrage** (Auswahl im Finder, „Öffnen mit“): das Fenster öffnet die erste. Die übrigen sind ihre Nachbarn
  im Ordner; Pfeiltasten und Filmstreifen erreichen sie. Kommen mehrere Anfragen nacheinander, gewinnt die neueste (`openFile`
  ersetzt ältere Ladevorgänge, siehe `docs/ipc.md`). **Windows:** Explorer startet bei einer Mehrfachauswahl mit „Öffnen mit“ und dem
  Verb `"%1"` **einen Prozess je Datei**; die zweiten Starts reichen ihre Datei einzeln weiter, und welche zuletzt ankommt (und damit
  zu sehen ist), ist nicht festgelegt. Die übrigen erreicht man über den Ordner.
- **Hilfe und Info-Dialog:** Eine Datei von außen schließt beide (`openFromOutside`), damit das Bild zu sehen ist; ein Drop wird dagegen unter
  ihnen ignoriert.
- **Zweiter Start (Windows, Linux):** `tauri-plugin-single-instance` ist das **erste** Plugin im Builder. Ein zweiter Start öffnet kein zweites Fenster,
  sondern reicht seine Pfade an die laufende App weiter und holt deren Fenster nach vorn (`unminimize`, `set_focus`). Das Plugin hat
  keine JavaScript-Seite und braucht keine Capability. **Auf dem Mac ist es nicht eingebunden:** Launch Services hält von einem
  Bundle eine Instanz und liefert ein weiteres „Öffnen“ als `RunEvent::Opened` an sie. Das Plugin würde dort über einen festen Socket
  (`/tmp/<Bundle-ID>_si.sock`) jeden anderen Bau von Show (Dev-Lauf, anderer Checkout) still beenden, solange einer läuft. Nur der Start
  der Binärdatei aus dem Terminal kann so zwei Fenster ergeben, das ist für ein Entwicklerwerkzeug hinnehmbar.

## macOS

`app/src-tauri/tauri.macos.conf.json`: zwei Dokumenttypen („FITS image“: fit, fits, fts, fz; „XISF image“: xisf) mit `role: Viewer` und
`rank: Alternate`. Tauri schreibt daraus `CFBundleDocumentTypes` in die `Info.plist` mit `CFBundleTypeRole = Viewer` und
`LSHandlerRank = Alternate`: Show steht im Finder unter „Öffnen mit“, wird aber nie Standard (`Owner` und `Default` kommen nicht vor).

Es gibt **keine eigene UTI**: macOS kennt keine System-UTI für FITS (`mdls` zeigt eine dynamische UTI `dyn.…` unter `public.data`), und
Show soll den Typ nicht für sich beanspruchen. Die Zuordnung läuft über die Endungen (`CFBundleTypeExtensions`), wie bei Siderea Planets.

Dateien kommen als `RunEvent::Opened` (Muster aus Planets). Ein Start aus dem Terminal (`show-app foo.fits`) liefert den Pfad über argv,
auch dort wirkt die Warteschlange.

## Windows (NSIS)

**Warum nicht Tauris `fileAssociations`:** Das NSIS-Template von Tauri 2 (`installer.nsi`, Makro `APP_ASSOCIATE` aus
`FileAssociation.nsh`) schreibt je Endung

```
HKCU|HKLM\Software\Classes\.fits            (Standardwert) = <Name der Zuordnung>      ← setzt Show als Standard
HKCU|HKLM\Software\Classes\.fits            <Name>_backup  = <vorheriger Standardwert>
HKCU|HKLM\Software\Classes\<Name>\shell\open\command (Standardwert) = "…exe" "%1"
```

also den **Standardwert** der Endung. Das nähme Siril und PixInsight den Doppelklick weg und widerspräche dem Anti-Ziel der Spec. Deshalb
steht `fileAssociations` nur in `tauri.macos.conf.json` und `tauri.linux.conf.json`, **nicht** in `tauri.conf.json` und **nicht** in
`tauri.windows.conf.json`.

**Stattdessen** `bundle.windows.nsis.installerHooks` (`tauri.windows.conf.json` → `app/src-tauri/windows/open-with.nsh`). Der Hook
liefert die Makros `NSIS_HOOK_POSTINSTALL` und `NSIS_HOOK_POSTUNINSTALL`, die das Tauri-Template an den dafür vorgesehenen Stellen
einsetzt. Die Wurzel ist `SHCTX`, also `HKCU` bei einer Installation für den Benutzer und `HKLM` bei einer für alle (wie der Rest des
Tauri-Installers, `installMode: both`). Je Endung `E` in `fit fits fts fz xisf`:

| Schlüssel (unter `Software\Classes`) | Wert | Zweck |
|---|---|---|
| `.E\OpenWithProgids` | Wert `SidereaShow.E` = `""` | trägt das ProgID in „Öffnen mit“ ein; der Standardwert von `.E` bleibt unberührt |
| `SidereaShow.E` | Standardwert `FITS image` bzw. `XISF image` | Name des Dateityps |
| `SidereaShow.E\DefaultIcon` | `"<INSTDIR>\show-app.exe",0` | Symbol |
| `SidereaShow.E\shell\open` | `Open with Siderea Show` | Text des Eintrags |
| `SidereaShow.E\shell\open\command` | `"<INSTDIR>\show-app.exe" "%1"` | der Pfad kommt als argv[1] |
| `Applications\show-app.exe\SupportedTypes` | Wert `.E` = `""` | „Andere App auswählen“ kennt die Endungen |

Dazu einmalig `Applications\show-app.exe` (`FriendlyAppName` = `Siderea Show`) und `Applications\show-app.exe\shell\open\command`
(`"<INSTDIR>\show-app.exe" "%1"`). `<INSTDIR>` und der Name der Exe (`show-app`) setzt das Template (`${MAINBINARYNAME}`). Danach ruft der
Hook das Template-Makro `UPDATEFILEASSOC` (`SHChangeNotify(SHCNE_ASSOCCHANGED)`), damit Explorer die Liste ohne neue Anmeldung kennt.

Beim **Deinstallieren** löscht der Hook (nach dem Entfernen der Dateien, also erst nachdem die Abfrage „App läuft noch, schließen?“ bestanden ist; bricht der Nutzer dort ab, bleiben die Einträge für die installierte App) genau das, was er geschrieben hat: den Wert `SidereaShow.E` unter `.E\OpenWithProgids`, den
Schlüssel `SidereaShow.E` und den Schlüssel `Applications\show-app.exe`. Der Schlüssel `.E` selbst bleibt (andere Programme hängen ihre
ProgIDs ebenfalls dort ein).

Der Wert unter `OpenWithProgids` ist ein leerer String (`REG_SZ`). Windows legt dort selbst `REG_NONE` an; NSIS kann `REG_NONE`
nicht schreiben, und Windows liest beide gleich (das Verfahren ist verbreitet). Das ist eine bewusste Abweichung.

**Nicht getestet:** Hier gab es keinen Windows-Rechner und kein `makensis`. Der Hook ist von Hand gegen das Template von
`tauri-bundler 2.10.6` (die Version, die `tauri-cli 2.12.6` verwendet) und `2.11.0` geprüft (Hook-Stellen `Section Install`/`Section Uninstall`, `UPDATEFILEASSOC` in `FileAssociation.nsh` vor dem Hook eingebunden) (gleiche Makro-Namen, Quoting `$\"…$\"` wie in `installer.nsi`), aber nie übersetzt oder ausgeführt. Das
Review sollte besonders die Registry-Pfade und das Quoting ansehen; die Handprobe unten ist Pflicht, bevor ein Release rausgeht.

## Linux (deb, rpm, AppImage)

`app/src-tauri/tauri.linux.conf.json`: Tauri erzeugt die `.desktop`-Datei aus `fileAssociations`; je Eintrag zählt sein `mimeType`.
Erwartet wird (Vorlage `tauri-bundler/src/bundle/linux/freedesktop/main.desktop`, dort per Unit-Test belegt):

```
Exec=show-app %F
MimeType=image/fits;application/fits;application/x-xisf
```

`%F` reicht mehrere Dateien als argv. Das zweite `application/fits`-Element in `tauri.linux.conf.json` (Endung `fits`) gibt es nur, damit der Bundler zwei MIME-Typen in die `MimeType`-Zeile schreibt (er nimmt einen je Eintrag; JSON kennt keine Kommentare). Das aktuelle shared-mime-info kennt FITS als `application/fits` (`.fits .fit .fts`; `image/fits` und `image/x-fits` sind Aliase), ältere Versionen als `image/fits`; die `MimeType`-Zeile nennt deshalb beide. `application/x-xisf` kennt es nicht.
`linux/siderea-show-mime.xml` wird als `/usr/share/mime/packages/siderea-show.xml` installiert (deb, rpm, und im AppImage) und

- ergänzt `application/fits` um `*.fz`, ohne die Aliase neu zu deklarieren (auf älteren Systemen ohne `application/fits` entsteht so nur ein Typ mit `*.fz`; `.fits` bleibt dort `image/fits`),
- definiert `application/x-xisf` (`*.xisf`, Magic `XISF0100`).

dpkg und rpm aktualisieren die MIME-Datenbank selbst über den Trigger von shared-mime-info. Ein AppImage ist nicht installiert: sein
`.desktop` und die MIME-Datei wirken erst, wenn ein Werkzeug wie AppImageLauncher oder `appimaged` es einbindet. Ohne das öffnet
`./Siderea-Show.AppImage datei.fits` (argv) trotzdem.

Auch hier wird Show nie Standard: ein `.desktop` mit `MimeType` listet die App unter „Öffnen mit“; zum Standard macht sie nur eine
Auswahl des Nutzers (`mimeapps.list`), und die schreibt das Paket nicht.

## Handprobe (je Plattform, vor dem Release)

Alle drei: eine FITS-Datei (z. B. 16-bit mit `BZERO`), eine `.fz`, eine XISF-Datei und eine `.txt` zum Gegenprobe.

**macOS**
1. App aus dem Release-Bundle nach `/Applications` legen. Im Finder Rechtsklick auf eine `.fits` → „Öffnen mit“: **Siderea Show** steht
   in der Liste. „Informationen“ → „Öffnen mit“ zeigt weiter das bisherige Programm, nicht Show.
2. Kaltstart: App beenden, Datei per „Öffnen mit“ → Show startet und zeigt das Bild.
3. Laufende App, andere Datei per „Öffnen mit“ → dasselbe Fenster wechselt zum neuen Bild, kein zweites Fenster.
4. Mehrere Dateien markieren, „Öffnen mit“ → die erste erscheint, ←/→ blättert zu den anderen.
5. Auf das Dock-Symbol ziehen → öffnet.

**Windows** (Installer für den Benutzer **und** einer für alle, jeweils auf einem Rechner mit Siril oder PixInsight)
1. Vor der Installation notieren: Rechtsklick auf `.fits` → Eigenschaften → „Öffnet mit“ (Siril/PixInsight).
2. Installieren. Rechtsklick auf `.fits` → „Öffnen mit“: **Siderea Show** steht in der Liste; der Doppelklick öffnet **weiter** das
   alte Programm, Eigenschaften zeigen es unverändert. Mit `reg query "HKCU\Software\Classes\.fits"` prüfen: der Standardwert
   ist leer oder unverändert, `OpenWithProgids` enthält `SidereaShow.fits`.
3. Über „Öffnen mit“ → Show: Kaltstart zeigt das Bild. Bei laufender App eine zweite Datei öffnen → dasselbe Fenster, kein zweites.
4. Datei mit Leerzeichen und Umlaut im Pfad öffnen. Mehrere Dateien markieren, „Öffnen mit“: eine davon erscheint im selben Fenster, kein zweites.
5. Deinstallieren: Eintrag aus „Öffnen mit“ weg, `reg query` findet weder `SidereaShow.fits` noch `Applications\show-app.exe`.

**Linux** (deb auf Debian/Ubuntu, AppImage mit AppImageLauncher)
1. `.deb` installieren, `grep -E '^(Exec|MimeType)' /usr/share/applications/*siderea*show*.desktop` (der Dateiname folgt dem Produktnamen)
   zeigt `Exec=show-app %F` und die drei MIME-Typen. `xdg-mime query filetype datei.xisf` meldet `application/x-xisf`,
   `xdg-mime query filetype datei.fz` meldet `application/fits` (auf älteren Systemen ohne `application/fits` ebenfalls, über den neuen Typ).
2. Im Dateimanager Rechtsklick auf eine `.fits` → „Öffnen mit“: Show steht in der Liste; `xdg-mime query default image/fits`
   nennt weiter das bisherige Programm.
3. Kaltstart und laufende App wie oben (zweiter Start → dasselbe Fenster).
4. `./Siderea-Show.AppImage datei.fits` im Terminal öffnet die Datei; ein zweiter Aufruf mit anderer Datei wechselt das Bild im
   laufenden Fenster.

Stand der Handproben:

**macOS, 2026-12-02** (Release-Bundle 1.0.0 aus `pnpm tauri build --bundles app`, nach `~/Applications` kopiert, mit `lsregister -f` angemeldet, danach wieder abgemeldet und gelöscht; Standardprogramm für `.fits` war vorher und nachher PixInsight):

| Schritt | Ergebnis |
|---|---|
| Anmeldung bei Launch Services | ✅ Beide Ansprüche (FITS: `.fit .fits .fts .fz`, XISF: `.xisf`) mit Rolle Viewer und Rang Alternate, Standardprogramm unverändert |
| 1. Eintrag in der „Öffnen mit“-Liste des Finders | ⚠️ **nicht bestätigt**: `NSWorkspace.urlsForApplications(toOpen:)` und `LSCopyApplicationURLsForURL` nennen für eine `.fits`-Datei weder Show noch PixInsight, nur Terminal und TextMate — die Abfrage taugt hier nicht als Beleg. Im Finder von Hand ansehen. |
| 2. Kaltstart mit einer Datei (`open -a`) | ✅ Ein Fenster, Titel zeigt die Datei |
| 3. Laufende App, andere Datei | ✅ Dasselbe Fenster wechselt zur neuen Datei, kein zweites Fenster |
| 4. Mehrere Dateien auf einmal (Kaltstart und laufende App) | ✅ Die erste Datei erscheint, ein Fenster; das Blättern mit ←/→ wurde nicht geprüft |
| 5. Auf das Dock-Symbol ziehen | nicht geprüft |
| `.xisf`, `.fz`, `.txt` | nicht geprüft (keine Beispieldateien in `re-local/samples`) |

`open -a` löst dasselbe `RunEvent::Opened` aus wie „Öffnen mit“, ersetzt aber nicht die Sichtprüfung im Finder.

**Windows und Linux: nicht geprüft** (siehe oben).
