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
        └─ zweiter Start:     tauri-plugin-single-instance       (laufende App; argv + Arbeitsordner des zweiten Starts)
        ▼
  opening.rs: nur vorhandene Dateien mit unterstützter Endung → Warteschlange (OpenedFiles) → Event `files-opened`
        ▼
  Fenster: beim Start und bei jedem `files-opened` → Command `take_opened_files` → die erste Datei öffnen (openFile)
```

- **Warteschlange:** Das Fenster existiert beim Kaltstart noch nicht, wenn die Anfrage kommt. Deshalb sammelt `opening.rs` die Pfade,
  und das Fenster leert die Warteschlange (`take_opened_files`, danach ist sie leer). `app/src/logic/openedFiles.ts` hört **zuerst** auf
  `files-opened` und fragt **danach** einmal ab, so geht keine Anfrage zwischen beiden verloren.
- **Filter:** `paths_from_args` überspringt Optionen (`-x`, `--x`, das `-psn_…` alter macOS-Starts), wandelt `file://`-Adressen in
  Pfade, löst relative Pfade gegen den Arbeitsordner des Starts auf (beim zweiten Start gegen dessen Ordner, nicht gegen den der
  laufenden App) und verwirft alles, was keine vorhandene Datei mit unterstützter Endung ist. Ein verirrtes Argument ersetzt so nie
  das Bild im Fenster durch eine Fehlermeldung.
- **Mehrere Dateien in einer Anfrage** (Auswahl im Finder, „Öffnen mit“): das Fenster öffnet die erste. Die übrigen sind ihre Nachbarn
  im Ordner; Pfeiltasten und Filmstreifen erreichen sie. Kommen mehrere Anfragen nacheinander, gewinnt die neueste (`openFile`
  ersetzt ältere Ladevorgänge, siehe `docs/ipc.md`).
- **Zweiter Start:** `tauri-plugin-single-instance` ist das **erste** Plugin im Builder. Ein zweiter Start öffnet kein zweites Fenster,
  sondern reicht seine Pfade an die laufende App weiter und holt deren Fenster nach vorn (`unminimize`, `set_focus`). Das Plugin hat
  keine JavaScript-Seite und braucht keine Capability.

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
liefert die Makros `NSIS_HOOK_POSTINSTALL` und `NSIS_HOOK_PREUNINSTALL`, die das Tauri-Template an den dafür vorgesehenen Stellen
einsetzt. Die Wurzel ist `SHCTX`, also `HKCU` bei einer Installation für den Benutzer und `HKLM` bei einer für alle (wie der Rest des
Tauri-Installers, `installMode: both`). Je Endung `E` in `fit fits fts fz xisf`:

| Schlüssel (unter `Software\Classes`) | Wert | Zweck |
|---|---|---|
| `.E\OpenWithProgids` | Wert `SidereaShow.E` = `""` | trägt das ProgID in „Öffnen mit“ ein; der Standardwert von `.E` bleibt unberührt |
| `SidereaShow.E` | Standardwert `Siderea Show .E file` | Name des Dateityps |
| `SidereaShow.E\DefaultIcon` | `"<INSTDIR>\show-app.exe",0` | Symbol |
| `SidereaShow.E\shell\open` | `Open with Siderea Show` | Text des Eintrags |
| `SidereaShow.E\shell\open\command` | `"<INSTDIR>\show-app.exe" "%1"` | der Pfad kommt als argv[1] |
| `Applications\show-app.exe\SupportedTypes` | Wert `.E` = `""` | „Andere App auswählen“ kennt die Endungen |

Dazu einmalig `Applications\show-app.exe` (`FriendlyAppName` = `Siderea Show`) und `Applications\show-app.exe\shell\open\command`
(`"<INSTDIR>\show-app.exe" "%1"`). `<INSTDIR>` und der Name der Exe (`show-app`) setzt das Template (`${MAINBINARYNAME}`). Danach ruft der
Hook das Template-Makro `UPDATEFILEASSOC` (`SHChangeNotify(SHCNE_ASSOCCHANGED)`), damit Explorer die Liste ohne neue Anmeldung kennt.

Beim **Deinstallieren** löscht der Hook genau das, was er geschrieben hat: den Wert `SidereaShow.E` unter `.E\OpenWithProgids`, den
Schlüssel `SidereaShow.E` und den Schlüssel `Applications\show-app.exe`. Der Schlüssel `.E` selbst bleibt (andere Programme hängen ihre
ProgIDs ebenfalls dort ein).

Der Wert unter `OpenWithProgids` ist ein leerer String (`REG_SZ`). Windows legt dort selbst `REG_NONE` an; NSIS kann `REG_NONE`
nicht schreiben, und Windows liest beide gleich (das Verfahren ist verbreitet). Das ist eine bewusste Abweichung.

**Nicht getestet:** Hier gab es keinen Windows-Rechner und kein `makensis`. Der Hook ist von Hand gegen das Template von
`tauri-bundler 2.11.0` geprüft (gleiche Makro-Namen, Quoting `$\"…$\"` wie in `installer.nsi`), aber nie übersetzt oder ausgeführt. Das
Review sollte besonders die Registry-Pfade und das Quoting ansehen; die Handprobe unten ist Pflicht, bevor ein Release rausgeht.

## Linux (deb, rpm, AppImage)

`app/src-tauri/tauri.linux.conf.json`: Tauri erzeugt die `.desktop`-Datei aus `fileAssociations`; je Eintrag zählt sein `mimeType`.
Erwartet wird (Vorlage `tauri-bundler/src/bundle/linux/freedesktop/main.desktop`, dort per Unit-Test belegt):

```
Exec=show-app %F
MimeType=image/fits;application/fits;application/x-xisf
```

`%F` reicht mehrere Dateien als argv. `image/fits` (`.fits .fit .fts`) kennt shared-mime-info bereits; `application/x-xisf` nicht.
`linux/siderea-show-mime.xml` wird als `/usr/share/mime/packages/siderea-show.xml` installiert (deb, rpm, und im AppImage) und

- ergänzt `image/fits` um `*.fz` (und `application/fits` als Alias), ohne den Typ umzubenennen,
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
4. Datei mit Leerzeichen und Umlaut im Pfad öffnen.
5. Deinstallieren: Eintrag aus „Öffnen mit“ weg, `reg query` findet weder `SidereaShow.fits` noch `Applications\show-app.exe`.

**Linux** (deb auf Debian/Ubuntu, AppImage mit AppImageLauncher)
1. `.deb` installieren, `grep -E '^(Exec|MimeType)' /usr/share/applications/*siderea*show*.desktop` (der Dateiname folgt dem Produktnamen)
   zeigt `Exec=show-app %F` und die drei MIME-Typen. `xdg-mime query filetype datei.xisf` meldet `application/x-xisf`,
   `xdg-mime query filetype datei.fz` meldet `image/fits`.
2. Im Dateimanager Rechtsklick auf eine `.fits` → „Öffnen mit“: Show steht in der Liste; `xdg-mime query default image/fits`
   nennt weiter das bisherige Programm.
3. Kaltstart und laufende App wie oben (zweiter Start → dasselbe Fenster).
4. `./Siderea-Show.AppImage datei.fits` im Terminal öffnet die Datei; ein zweiter Aufruf mit anderer Datei wechselt das Bild im
   laufenden Fenster.

Stand der Handproben: **macOS lokal geprüft** (Info.plist des Bundles, zweiter Start mit dem Binary; die App wurde nicht ins System
installiert und nicht bei Launch Services angemeldet), **Windows und Linux nicht** (siehe oben).
