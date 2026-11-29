# GUI-Toolkit und Bildübertragung

Siderea Show nutzt wie Siderea Planets **Tauri 2** (Rust-Kern, Web-Oberfläche mit Vue 3 + TypeScript + Vite). Die Toolkit-Entscheidung und
der Spike dazu stehen in `docs/gui-toolkit.md` von Siderea Planets (Entscheidung vom 2026-11-10); hier steht nur, was Show zusätzlich
gemessen hat: **wie das gerenderte Bild aus Rust in die Webview kommt**.

## Ausgangslage

Planets hat die Übertragung per `invoke` gemessen (Windows, WebView2: 16,8 MB in rund 150 ms, also 80–120 MB/s) und ein eigenes
URI-Schema als Alternative nur vermutet, nicht gemessen. Show schickt nie das ganze Bild, sondern nur den **sichtbaren Ausschnitt in
Gerätepixeln** (`docs/rendering.md`); bei einem Retina-Fenster sind das einige MB je Anfrage und bei jedem scharfen Nachladen nach Zoom
oder Pan eine.

## Messung

Zwei Wege, beide mit denselben Bytes (RGBA, 8 Bit, oberste Zeile zuerst):

1. **IPC-Antwort:** Command `render_view` gibt `tauri::ipc::Response` mit den rohen Bytes zurück (kein JSON, kein Base64); das Frontend
   bekommt ein `ArrayBuffer`.
2. **URI-Schema:** `show://localhost/render?x0=…&y0=…&scale=…&w=…&h=…`, Handler per `register_asynchronous_uri_scheme_protocol`,
   Abruf mit `fetch(...).arrayBuffer()`; Antwort mit `Access-Control-Allow-Origin: *`, weil die Seite von `http://localhost` kommt.

**Messaufbau:** Mac mit WKWebView (Tauri-Dev-Build, die Rechenkern-Crates mit `opt-level = 3`), Beispieldatei 6248 × 4176 (32 Bit Float,
Mono mit Bayer RGGB), Ausschnitt **2560 × 1440 Pixel = 14,7 MB RGBA** (ein 1280 × 720-Fenster auf Retina), Maßstab Fit (34 %). Je Weg
40 Anfragen hintereinander nach 4 Aufwärmläufen, angegeben ist die mittlere Zeit je Anfrage von `invoke`/`fetch` bis zu den Bytes im
JavaScript, ohne und mit `putImageData` auf ein Canvas. Drei Runden. Die Zeit enthält das **Rendern in Rust** (Pyramide, Stretch-Tabelle,
rayon), das den größten Teil ausmacht; ein Unterschied zwischen den Wegen ist die Übertragung.

| Runde | IPC-Antwort | + Zeichnen | URI-Schema | + Zeichnen |
|---|---|---|---|---|
| 1 (kalt) | 9,9 ms | 9,6 ms | 10,3 ms | 8,4 ms |
| 2 | 7,4 ms | 8,8 ms | 7,0 ms | 8,1 ms |
| 3 | 7,2 ms | 8,5 ms | 6,9 ms | 8,3 ms |

Die Bytes beider Wege sind identisch. Die Messung ist auf den Zehntelmillisekunden verrauscht (WebKit rundet Zeitstempel grob und
`putImageData` läuft teils asynchron zur Anzeige), die Aussage ist trotzdem eindeutig: **Auf dem Mac ist die Übertragung kein Engpass**
(14,7 MB in weniger als 10 ms einschließlich Rechnung, mindestens 1,5 GB/s) und beide Wege liegen innerhalb der Streuung.

## Entscheidung

**IPC-Antwort (`tauri::ipc::Response`).** Das URI-Schema ist nicht messbar schneller, bringt aber Nachteile: ein CORS-Header, eine
andere Adresse je Plattform (`show://localhost` auf macOS und Linux, `http://show.localhost` unter Windows), eine eigene Parameter-
Auswertung im Handler und keine Anbindung an das Absageverfahren der Commands (`requestId`: eine neuere Anfrage lässt eine ältere
abbrechen, bevor sie rechnet). Der Code für das URI-Schema ist wieder entfernt.

Offene Punkte der Messung: Windows (WebView2) und Linux (WebKitGTK) sind nicht gemessen; Planets' 150 ms für 16,8 MB unter Windows
sprechen dafür, dort nachzumessen. Sollte die IPC-Antwort dort der Engpass sein, ist das URI-Schema der erste Kandidat (der Handler
braucht nur `Session::render`).

## Wie das Fenster davon profitiert

- Zoom und Pan wirken sofort per CSS-Transform auf die letzte Kachel; die scharfe Kachel für den neuen Ausschnitt wird nach 80 ms Ruhe
  angefordert, ältere Anfragen werden verworfen (Frontend: nur die neueste zählt; Backend: `requestId`).
- Das Canvas hat Gerätepixelgröße (`devicePixelRatio`); 100 % heißt ein Bildpixel auf einem Bildschirmpixel, auch auf Retina.
- Öffnen und Rendern laufen in `spawn_blocking`; die Session ist nur für das Vertauschen des Bildes gesperrt, nicht für das Dekodieren.

## Reproduzieren

Die Messung war ein temporärer Aufsatz (ein Command mit Umgebungsvariablen für Datei und Ausgabe, ein Handler für das Schema und ein
Frontend-Skript, das beide Wege im Fenster misst, einen Bericht schreibt und die App beendet); er ist nicht im Repository. Den Aufbau
zeigt die Beschreibung oben; neu messen lohnt sich nach größeren Änderungen am Rendern oder bei einem Wechsel des Webview-Unterbaus.
