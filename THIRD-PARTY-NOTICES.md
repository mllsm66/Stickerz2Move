# Hinweise zu Drittanbietern

## Bibliotheken

Stickerz2Move ist in Rust mit [Tauri](https://tauri.app) gebaut. Alle Bibliotheken werden beim Bauen von crates.io bzw. npm geladen und liegen nicht im Repository. Die vollständigen Lizenztexte aller mitkompilierten Bibliotheken liegen jedem Release als `LIZENZEN-BIBLIOTHEKEN.html` bei (erzeugt mit `cargo about`).

Direkt verwendet:

| Bibliothek | Zweck | Lizenz |
|---|---|---|
| [tauri](https://github.com/tauri-apps/tauri), tauri-plugin-dialog, tauri-plugin-opener | App-Rahmen, Dateidialoge, Ordner anzeigen | MIT oder Apache-2.0 |
| [image](https://github.com/image-rs/image) | WebP lesen und schreiben, Skalieren | MIT oder Apache-2.0 |
| [png](https://github.com/image-rs/image-png) | APNG schreiben | MIT oder Apache-2.0 |
| [exoquant](https://github.com/exoticorn/exoquant-rs) | Farbreduktion | MIT |
| [zip](https://github.com/zip-rs/zip2) | ZIP lesen | MIT |
| [rayon](https://github.com/rayon-rs/rayon) | Parallele Umwandlung | MIT oder Apache-2.0 |
| [serde](https://github.com/serde-rs/serde) | Datenaustausch mit der Oberfläche | MIT oder Apache-2.0 |
| [@tauri-apps/cli](https://github.com/tauri-apps/tauri) | Build-Werkzeug, nicht in der App enthalten | MIT oder Apache-2.0 |

Über Tauri sind einige Bibliotheken unter der **MPL-2.0** eingebunden (`cssparser`, `cssparser-macros`, `selectors`, `dtoa-short`, `option-ext`). Sie sind unverändert; ihr Quelltext ist auf crates.io verfügbar. Alle übrigen Bibliotheken stehen unter freizügigen Lizenzen (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 u. a.).

## Systemkomponenten

- **Windows:** Die Oberfläche läuft in Microsoft Edge WebView2, das Teil von Windows ist und nicht mitgeliefert wird.
- **macOS:** Die Oberfläche läuft im WKWebView des Systems.

## Symbol und Grafiken

App-Symbol (`assets/icon.svg`) und alle Grafiken der Oberfläche sind eigene Arbeit und stehen unter der MIT-Lizenz dieses Projekts. Die Screenshots zeigen selbst erstellte Demo-Sticker.

## Marken

WhatsApp ist eine Marke von WhatsApp LLC bzw. Meta Platforms, Inc. Signal ist eine Marke der Signal Technology Foundation. Windows ist eine Marke der Microsoft Corporation, macOS eine Marke von Apple Inc. Die Namen werden nur verwendet, um die Produkte zu bezeichnen. Stickerz2Move ist mit keinem dieser Unternehmen verbunden.
