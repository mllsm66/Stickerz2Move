# Stickerz2Move

Bringt deine WhatsApp-Sticker nach Signal. Du gibst der App einen WhatsApp-Chat-Export, sie wandelt alle Sticker in das Format um, das Signal verlangt, und legt einen fertigen Ordner an. Den ziehst du in Signal Desktop.

Läuft als portable App unter Windows und macOS. Kein Konto, kein Internet, keine Installation.

<p align="center">
  <a href="https://github.com/mllsm66/Stickerz2Move/releases/latest/download/Stickerz2Move-Windows.zip"><img src="docs/download-windows.svg" alt="Download für Windows" width="300"></a>
  &nbsp;
  <a href="https://github.com/mllsm66/Stickerz2Move/releases/latest/download/Stickerz2Move-macOS.zip"><img src="docs/download-macos.svg" alt="Download für macOS" width="300"></a>
</p>

<p align="center"><a href="https://github.com/mllsm66/Stickerz2Move/releases/latest">Alle Versionen und Prüfsummen</a></p>

![Start](docs/start.png)

![Übersicht](docs/uebersicht.png)

![Fertig](docs/fertig.png)

## So geht's

1. **Sticker sammeln:** Schick in WhatsApp alle Sticker, die du mitnehmen willst, in einen Chat. Am einfachsten ist ein Chat mit dir selbst.
2. **Chat exportieren:** Chat-Info → „Chat exportieren“ → „Medien anhängen“. Die ZIP-Datei per AirDrop, E-Mail oder Dateien-App auf den Computer holen.
3. **Umwandeln:** Stickerz2Move öffnen und die ZIP-Datei ins Fenster ziehen oder über „ZIP-Datei auswählen …“ öffnen.
4. **Prüfen:** Die Übersicht zeigt, welche Sticker direkt passen. Animierte Sticker, die für Signal zu groß oder zu lang sind, zeigt sie mit Vorschau. Du entscheidest pro Sticker: **Animiert** (reduziert), **Standbild** oder **Weglassen**.
5. **Exportieren:** Pack-Namen eingeben, „Exportieren …“, Ordner wählen.
6. **In Signal hochladen:** Signal Desktop → Menü „Datei“ → Sticker-Pack erstellen/hochladen → alle Dateien aus dem Ordner ins Fenster ziehen → Emojis wählen → Titel und Autor → hochladen.

## Was die App umwandelt

Signal verlangt für Sticker:

| | Signal | Stickerz2Move |
|---|---|---|
| Format | Standbild PNG oder WebP, animiert APNG | Standbilder bleiben WebP, animierte werden APNG |
| Größe | höchstens 300 KB pro Sticker | wird eingehalten |
| Länge | animiert höchstens 3 Sekunden | längere Animationen laufen schneller ab, nichts wird abgeschnitten |
| Maße | 512 × 512 px | kleinere Sticker werden mittig auf 512 × 512 px gesetzt |
| Pack | höchstens 200 Sticker | mehr werden auf mehrere Ordner verteilt |

- Standbilder bleiben unverändert, wenn sie schon passen. Nur die Pack-Angaben aus WhatsApp (Metadaten) werden entfernt.
- Animierte Sticker werden zuerst verlustfrei umgewandelt. Passen sie so nicht unter 300 KB, reduziert die App Farben und Einzelbilder Schritt für Schritt, bis es passt. Solche Sticker landen in der Übersicht unter „Passen nicht ohne Weiteres“. Dort siehst du Original und Ergebnis nebeneinander.
- Doppelt geschickte Sticker werden nur einmal übernommen.
- Emojis kann die App nicht übernehmen, WhatsApp speichert sie nicht in den Stickern. Die wählst du in Signal.

## Download und erster Start

Die fertigen Versionen liegen unter [Releases](../../releases):

- **Windows:** `Stickerz2Move-Windows.zip` entpacken, `Stickerz2Move.exe` starten. Braucht WebView2, das ist in Windows 10 und 11 enthalten. Windows SmartScreen warnt beim ersten Start, weil die App nicht signiert ist: „Weitere Informationen“ → „Trotzdem ausführen“.
- **macOS (Apple Silicon und Intel, ab macOS 11):** `Stickerz2Move-macOS.zip` entpacken, `Stickerz2Move.app` starten. Die App ist nicht von Apple beglaubigt. Beim ersten Start blockt macOS sie: Systemeinstellungen → Datenschutz & Sicherheit → „Dennoch öffnen“.

Prüfsummen stehen in `SHA256SUMS.txt` im Release.

Portabel heißt hier: keine Installation, die App läuft direkt aus dem Ordner. Die Webansicht des Systems legt trotzdem einen kleinen Cache im Benutzerordner an.

## Datenschutz

Die App arbeitet komplett offline. Sie liest nur die ZIP-Datei, die du auswählst, und schreibt nur in den Ordner, den du beim Export wählst. Es wird nichts hochgeladen und nichts gespeichert.

## Selbst bauen

Voraussetzungen: [Rust](https://rustup.rs), Node.js 22, unter Linux zusätzlich `libwebkit2gtk-4.1-dev`.

```sh
npm ci
npx tauri dev                         # zum Ausprobieren
npx tauri build --no-bundle           # Windows: src-tauri/target/release/stickerz2move.exe
npx tauri build --bundles app         # macOS: .app unter src-tauri/target/release/bundle/macos
cd src-tauri && cargo test --release  # Tests
```

Jeder Push auf `main` baut über GitHub Actions beide portablen Versionen. Steht in `src-tauri/tauri.conf.json` eine neue Versionsnummer, legt die CI dazu ein Release `v<Version>` an.

## Lizenz

MIT, siehe [LICENSE](LICENSE). Hinweise zu verwendeten Bibliotheken und Marken: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

WhatsApp und Signal sind Marken ihrer jeweiligen Inhaber. Stickerz2Move ist mit keinem dieser Unternehmen verbunden. Übertrage nur Sticker, die du verwenden darfst.
