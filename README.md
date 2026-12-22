# protium

**deutsch** · [english](README.en.md)

[![CI](https://github.com/Tzyber/protium-steam-play-proton-manager/actions/workflows/ci.yml/badge.svg)](https://github.com/Tzyber/protium-steam-play-proton-manager/actions/workflows/ci.yml)

**beim allerersten scan sah ich, dass für ein spiel eine ganz andere
proton-version eingestellt war als die, die ich eingestellt zu haben glaubte.**
genau dafür gibt es protium.

protium zeigt dir, was steam auf deinem rechner wirklich eingestellt hat. und
es sagt dir dazu, wie sicher es sich ist. an den wichtigen stellen sitzt ein
fragezeichen. dahinter steht, woher ein wert kommt, was er bedeutet und was er
eben nicht bedeutet. weiß protium etwas nicht, schreibt es das hin, statt zu
raten.

was du machen kannst: spiele starten, startoptionen setzen, neue
proton-versionen installieren, sehen wie gut ein spiel laut protondb läuft und
alte datenreste von längst gelöschten spielen finden und wegräumen. alles in
einem fenster.

entstanden, weil es genau dieses tool nicht gab. protonup-qt managt nur
versionen. protontricks ist ein winetricks-wrapper. steamtinkerlaunch kann
alles und ist genau deshalb unübersichtlich.

> ein proton. ein elektron. das simpelste atom im universum, und ungefähr so viel overhead soll auch dieses tool haben.

### was du siehst

jeder wert, der etwas behauptet, kann sich erklären. das fragezeichen öffnet
quelle und bedeutung, direkt an der stelle:

die bibliothek zeigt deine spiele mit ihrer protondb-bewertung und dem tool,
das steam ihnen tatsächlich zuordnet. filtern kannst du danach auch:

![library-ansicht: cover-grid mit protondb-tiers, proton-zuordnung und filtern](docs/screenshots/main_page.png)

im proton-bereich siehst du, welche versionen installiert sind und welche
spiele daran hängen. neue GE-versionen lädst du direkt von github:

![proton-manager: installierte versionen mit spielzuordnungen, GE-releases zum installieren](docs/screenshots/proton_page.png)

beim aufräumen findest du shader-caches, wine-prefixes von längst gelöschten
spielen und den papierkorb, jeweils mit größe. gelöscht wird nur nach
rückfrage und nur, wenn protium sich sicher ist:

![cleanup-ansicht: tabs für shader-caches, wine-prefixes und papierkorb](docs/screenshots/cleanup_view.png)

## installieren

AppImage oder Debian-Paket von der [releases-seite](https://github.com/Tzyber/protium-steam-play-proton-manager/releases)
laden. die AppImage ausführbar machen und starten:

aktuelle version: `v0.13.0`.

```sh
chmod +x protium_0.13.0_amd64.AppImage
./protium_0.13.0_amd64.AppImage
```

jedes release bringt AppImage, Debian-Paket, `SHA256SUMS` und `SHA256SUMS.asc`.
die summendatei ist mit dem projektschlüssel signiert, und beide artefakte
sind zusätzlich über eine GitHub-Build-Attestation an Workflow und Commit
gebunden. lade alle vier dateien in denselben ordner und prüfe dort:

```sh
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum -c SHA256SUMS
gh attestation verify protium_<version>_amd64.AppImage --repo Tzyber/protium-steam-play-proton-manager
gh attestation verify protium_<version>_amd64.deb --repo Tzyber/protium-steam-play-proton-manager
```

die AppImage bringt GTK und WebKit mit, setzt aber die üblichen
Desktop-Bibliotheken voraus (X11, GL, Fontconfig, Harfbuzz, FriBidi). auf
Debian und Ubuntu gehört `libegl1` dazu (`sudo apt install libegl1`). ohne
`libEGL.so.1` stoppt der dynamische Linker den Start. sie startet unter X11
beziehungsweise über XWayland; auf einem Wayland-System ohne XWayland startet
sie nicht.

entwickelt und getestet wird protium auf cachyos/arch. der start ist
zusätzlich auf debian 13 (trixie) mit AppImage und Debian-paket geprüft,
zuletzt mit v0.11.4.

fingerprint des schlüssels: `08C084ECC83DFDB10E5CF60A8B2CA074A44AC4FA`
(auch in [SECURITY.md](SECURITY.md) und auf keys.openpgp.org). vergleiche ihn
über einen zweiten kanal, bevor du der signatur vertraust.

die attestation bindet an repository, workflow und commit, nicht an eine
person: wer schreibzugriff auf repository und tag hat, kann eine passende
attestation erzeugen. die GPG-signatur ist der einzige von GitHub unabhängige
nachweis. sie gilt aber nur, solange der fingerprint bestätigt ist.

wer das nicht mag, baut selbst (siehe dev-setup). für Debian-basierte systeme
liegt zusätzlich ein Debian-paket bei:

```sh
sudo apt install ./protium_0.13.0_amd64.deb
```

startet nichts und es kommt keine fehlermeldung, fehlt meist fuse2. dann
entweder `sudo pacman -S fuse2` oder einmalig ohne fuse starten:

```sh
./protium_0.13.0_amd64.AppImage --appimage-extract-and-run
```

## was es kann

**library-übersicht.** alle spiele über alle libraries, auch auf externen
platten, mit cover, größe, der in steams konfiguration zugewiesenen
proton-version und protondb-tier direkt auf der karte. der lokale scan ist
sofort sichtbar; protondb ergänzt danach im hintergrund. der proton-check
filtert nur `bronze`, `borked` und explizite tools, die bei diesem scan nicht
erkannt wurden. Steam- und Library-Dateien liest ein backendkanonisierter,
aktueller Environment-Snapshot; lokale Cover kommen als kurzlebige Blob-URLs
aus einem begrenzten Backend-Binary-Read. Die App funktioniert damit auch
offline, ohne lokale Steam-Pfade an die Webview freizugeben.

**GE-proton-manager.** installierte versionen mit größe und der info, welche
spiele eine bekannte explizite zuordnung besitzen. neue releases direkt von
github installieren
(streaming-download mit sha512-prüfung, abbrechbar, mit aufräumen der
partiellen datei), installierte versionen löschen. distro-protons wie
proton-cachyos werden
erkannt und als read-only markiert. die gehören dem paketmanager, nicht uns.

**GE-zuordnung und prefix-ordner.** der proton-manager fasst anzahl und
gemessene größe der tools mit bekannter expliziter zuordnung zusammen. fehlende
größen bleiben „nicht gemessen“ oder „teilweise gemessen“. der erklärknopf
nennt quelle und grenze: keine bekannte zuordnung beweist keine fehlende nutzung.
beim entfernen eines GE-tools bleiben die prefix-ordner seiner spiele erhalten.

im spiel-drawer startet „Prefix-Ordner öffnen“ den dateimanager für den frisch
geprüften standard-prefix. externe zielhinweise und unklare startoptionen
sperren die aktion mit sichtbarem grund. dieselbe konservative erkennung lässt
auch den compatdata-teil des speicherbedarfs ungemessen, weil das standardziel
dann nicht belegt ist. der klick misst nichts und legt keinen
ordner an. „Dateimanager gestartet“ bestätigt den start, nicht ein sichtbares
fenster. die pfadübergabe und ihre grenzen stehen in [SECURITY.md](SECURITY.md).

**compat-tool und startoptionen.** proton-version und startoptionen pro spiel
direkt setzen. write-gate davor (steam-läuft-check, backup, atomarer rename),
und ein chirurgischer vdf-string-patch statt voll-serialisierung, weil steams
escaping und schlüsselreihenfolge sonst nicht erhalten bleiben.

**cleanup.** verwaiste wine-prefixes und shader-caches finden und bereinigen, in
drei getrennten bereichen: shader-caches, wine-prefixes, papierkorb.
shader-caches werden hart gelöscht. prefixes wandern innerhalb desselben
dateisystems in den papierkorb. erst beim leeren wird der platz frei. die
bestätigung läuft im Vue-Dialog des hauptfensters. das backend bindet ziel,
folgen, token, liveprüfung und claim; die webview-bestätigung selbst ist
bewusst keine manipulationssichere sicherheitsgrenze.

**verlauf und sicherungen.** vor jeder änderung an einer steam-datei legt
protium eine sicherungskopie des vorherigen stands an. der verlaufsbereich
listet diese früheren stände und den schluss des lokalen protokolls, das die
app nie verlässt. protium läuft nur einmal gleichzeitig.

**spiele starten.** über `steam://rungameid/<appId>`. kein eigener launcher,
keine prozess-überwachung.

**fehlerfälle.** was nicht lesbar ist, steht als nicht lesbar da, nicht als
leerer wert. destruktive aktionen fragen vorher und zeigen konkret, was
passieren würde. wo es geht, gibt es einen rückweg.

**erklärungen und diagnosebeleg.** ein Fragezeichen-Button erklärt technische
werte direkt an der stelle (config-zustände, tool-quelle, scan-abdeckung,
footprint, protondb, cleanup-blockaden, abgebrochene löschungen) mit quelle
und bedeutung; die begriffe folgen dem [glossar](docs/glossar.md).
„technische infos kopieren" legt einen datensparsamen beleg in die
zwischenablage: feste labels einschließlich Valve-toolbezeichnungen, statuswerte,
validierte zahlen, formatgeprüfte GE-toolnamen und berichtsbezogene aliase. andere toolnamen bleiben
aliasiert; spielnamen, pfade und config-inhalte werden nicht übernommen.
ein freigegebener toolname belegt weder herkunft noch installation und garantiert
keine vollständige anonymität; details stehen in der [sicherheitsbeschreibung](SECURITY.md#export-allowlist-und-zwischenablage). konservative
hinweise im startoptionen-entwurf warnen vor gamemoderun ohne `%command%`,
einem assignment hinter `%command%` und einem aktivierten
`PROTON_LOG=1`-assignment.

**bedienbarkeit.** vollständig mit der tastatur bedienbar, sichtbare
focus-states, tabs nach WAI-ARIA-pattern (pfeiltasten, roving tabindex),
kontraste auf WCAG-AA geprüft, `prefers-reduced-motion` global respektiert.
schriftgrößen in `rem`, damit die app mit der system-schriftgröße mitwächst.
oberfläche auf deutsch und englisch, key-parität durch einen test abgesichert.

### unterstützte steam-installationen

- **nativ**: `~/.local/share/Steam` und `~/.steam/steam`
- **flatpak**: `~/.var/app/com.valvesoftware.Steam/.local/share/Steam`
- **debian-paket `steam-installer`**: `~/.steam/debian-installation`
- **Discovery**: `discover_steam_environment` löst ausschließlich feste
  Kandidaten aus dem Backend-Home auf und liest Libraries selbst aus
  `libraryfolders.vdf`; externe Library-Pfade werden nicht aus der Webview
  übernommen. Ein Root-Symlink wird nur akzeptiert, wenn er auf einen der
  übrigen festen Kandidaten unter `$HOME` zeigt; zeigt er auf ein fremdes
  Ziel und fehlt ein gültiger fester Kandidat, bricht Discovery mit
  `steam-root-symlink-unsupported` ab.
- **Symlinks:** zusätzlich zur Root-Symlink-Regel bei der Discovery oben:
  - **`steamapps`:** Ein Symlink als `<root>/steamapps` wird übersprungen
    (ohne anderen gültigen Kandidaten: Abbruch mit `steamapps-symlink-unsupported`);
    dasselbe gilt beim Öffnen von Library-`steamapps` und Trash-Pfaden (`O_NOFOLLOW`).
  - **`compatibilitytools.d`:** Weder User-`compatibilitytools.d` noch
    System-Compat-Wurzeln dürfen als Symlink oder hinter einer Symlink-Komponente
    liegen; betroffene System-Wurzeln werden übersprungen und in der Scan-Abdeckung
    gemeldet. Library-Pfade aus `libraryfolders.vdf` werden backendseitig
    kanonisiert und bei jeder Environment-Leseoperation erneut gegen den
    aktuellen Snapshot geprüft.

snap (`~/snap/steam/`) ist ab 0.1.7 enthalten, aber nur gegen fixtures
getestet. auf einem echten snap-system hat das noch niemand verifiziert.

### prefix aus dem papierkorb zurückholen

protium kann gelöschte einträge aus dem papierkorb atomar über `renameat2(RENAME_NOREPLACE)` zurück nach `compatdata/<appId>` schieben, solange das ziel noch nicht existiert (details in [SECURITY.md](SECURITY.md#papierkorb-wiederherstellung-f5-restore_trash_entry)). existiert `compatdata/<appId>` bereits (etwa nach neuinstallation), verweigert protium die wiederherstellung, damit keine zwei stände still kollidieren; ein prefix kann zudem von einer anderen proton-version stammen als aktuell gewählt.

falls nötig bleibt von hand der fallback per `mv` in derselben library (eintrag `compatdata_<appId>_<zeitstempel>`):

```sh
cd /pfad/zur/SteamLibrary/steamapps
ls .protium-trash                       # eintrag finden
mv .protium-trash/compatdata_1477940_1785071505657 compatdata/1477940
```

wichtig: auch von hand darf das ziel `compatdata/<appId>` nicht schon existieren; sonst zuerst den vorhandenen stand wegsichern und danach entscheiden. steam legt einen fehlenden prefix beim nächsten spielstart selbst neu an, dann ohne die alten spielstände.

## stack

tauri v2 als shell, vue 3 und typescript für UI und domänenlogik, rust nur für
das, was die webview nicht darf. kein electron, das binary bleibt klein und
nutzt die system-webview (webkit2gtk).

konkret übernimmt rust nur: rund 9500 produktive zeilen für
Environment-Discovery und snapshotautorisierte Reads, Pfadvalidierung,
streaming-downloads mit hash, tarball-extraktion, die Löschbefehle, das
Write-Gate, den Prozess-Check und die Netzabrufe. geschäftslogik und
UI-entscheidungen liegen nicht in dieser schicht. dazu kommen rund 12100
testzeilen: die pfade, die dateien verändern oder löschen, sind testlastiger
als der rest. gezählt am 2026-10-10, produktive zeilen ohne testmodule,
`*_tests.rs` zählt als test.

die domänenlogik in `src/core/` ist komplett UI-frei und redet mit dem system
nur über ports und adapter. dadurch läuft die gesamte core-testsuite headless
gegen fixtures, ohne tauri, ohne steam, ohne netz.

## dev-setup

voraussetzungen (cachyos/arch):

```sh
sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl librsvg
rustup default stable   # falls rust fehlt: sudo pacman -S rustup
```

dann:

```sh
npm install
npm test              # vitest, core headless gegen fixtures
npm run check         # biome (195 lint-regeln, 0 warnings) + vue-tsc --noEmit
(cd src-tauri && cargo test)   # rust: downloads, pfad-validierung, extraktion, cleanup
npm run tauri dev     # app starten (erster build kompiliert rust, dauert)
```

`npm run check`, `npm test` und die cargo-tests laufen zusätzlich in der CI bei
jedem push und pull request.

cache liegt unter `~/.cache/com.protium.desktop/`.

### abhängigkeiten und advisories

```sh
cargo audit --file src-tauri/Cargo.lock
```

vom repo-root aus: cargo-audit sucht `.cargo/audit.toml` im aktuellen
verzeichnis. `.cargo/audit.toml` listet advisories, die bewusst getragen werden, jeweils
per ID mit begründung, damit ein **neuer** advisory weiterhin anschlägt.
betrifft im wesentlichen tauris GTK3-stack (die gtk-rs-bindings sind
unmaintained, gtk-rs ist auf GTK4 umgezogen) und build-time-only-crates.
wiedervorlage, sobald tauri auf gtk-rs 0.20 geht.

## struktur

```
src/core/                    domänenlogik, UI-frei. redet nur über ports
src/core/adapters/tauri.ts   ports gegen plugin-fs + rust-commands
src/ui/                      vue-app: library, proton-manager, cleanup, i18n
src-tauri/                   rust-commands (extract, download, netz, prozess-check,
                             dir-size, fs-scope, löschpfade)
tests/                       vitest gegen fake-steam-fixtures
docs/                        screenshots, smoke-checkliste
```

regeln für die implementierung: schreibende zugriffe auf steam-dateien laufen
ausnahmslos durch das write-gate. destruktive aktionen fragen immer nach und
zeigen konkret, was passieren würde. pfadwissen kommt aus `paths.ts` und nicht
aus zusammengebauten strings. netzwerkausfall darf features verarmen, aber nie
die app blockieren. was sich nicht zuverlässig bestimmen lässt, heißt in der UI
`unbekannt`.

## roadmap

- [x] phase 1: core data layer (scan, vdf-parsing, protondb, multi-library inkl. externer mounts)
- [x] phase 2: library-UI (cover-grid, tiers, warnings, such/filter/sort)
- [x] phase 3: GE-proton-manager (install/remove, queue, distro-tool-erkennung, downloads abbrechen)
- [x] game-detail-drawer mit protondb-link
- [x] phase 4: compat-tool und startoptionen setzen (write-gate, backups, vdf-string-patch)
- [x] phase 5: cleanup verwaister prefixes und shader-caches, papierkorb
- [x] spiele starten (steam-protokoll, kein eigener launcher)
- [x] i18n (deutsch/englisch)
- [x] CI: lint, typecheck und tests bei jedem push
- [x] phase 6 (teil 1): AppImage-build in der CI
- [x] v0.5.0: library sofort, protondb im nachlauf und proton-check
- [x] v0.6.0: scan-wahrheit mit klarer abdeckung und lokalen detailfakten
- [x] v0.6.1: incomplete deletions (claim-restore, claim-reste im cleanup)
- [x] v0.7.0: game-footprint im drawer
- [x] v0.7.1: rust-schicht refaktoriert, größere bereinigungen in
  überschaubaren schritten, suche und papierkorb verständlicher
- [x] v0.8.0: explainability (erklär-Buttons mit quelle, bedeutung und
  grenze), datensparsamer diagnosebeleg zum kopieren und konservative
  startoptionen-/`PROTON_LOG`-hinweise
- [x] v0.8.1: kleinere Korrekturen nach einem Review
- [x] v0.9.0: lesbarer support-beleg, ehrliche GE-zuordnungszusammenfassung
  und „Prefix-Ordner öffnen"
- [x] v0.10.0: signierte Prüfsummen, Build-Attestation und unveränderliche
  releases; dazu vollständige Paketangaben und AppStream-Metadaten
- [x] v0.10.1: der Wayland-Hook findet die Systembibliothek jetzt auch auf
  Systemen ohne Entwicklerpaket
- [x] v0.11.0: fehlermeldungen in beiden sprachen, „warum ist das blockiert“,
  barrierefreiheit mit automatischem gate, eine lokale messlatte für die geschwindigkeit,
  nur eine instanz, sicherungskopien und lokales protokoll im neuen verlaufsbereich;
  dazu der gehärtete schreibpfad für steam-konfigurationen
- [x] v0.11.1: zweiter audit-durchgang: ein gemeinsamer schreibpfad, ein
  tokenizer für alle leser, stabile fehlerklassen statt rohtexte, lineare
  laufzeit beim lesen großer vdf-dateien und ehrliche zustände in der
  oberfläche
- [x] v0.11.2: fehlermeldungen vollständig klassifiziert, aufgeräumter
  löschpfad, tests ohne abhängigkeit vom projektzustand
- [x] v0.11.3: härterer vdf-leser, netz nur über einen rust-befehl mit fester
  adressliste, engere lesegrenzen für steam-dateien; dazu aktualisierte
  abhängigkeiten und der neubau der tauri-npm-pakete
- [x] v0.11.4: robustheits- und sicherheitskorrekturen aus dem app-review,
  quinn-proto gegen fünf RUSTSEC-advisories aktualisiert; dazu ein interner
  umbau in kleinere dateien ohne sichtbare änderung
- [x] v0.11.5: vorsichtiger bei steam-dateien: ehrliche steam-prüfung mit
  blockade statt stiller freigabe, lösch-rollback ohne falsche
  unlesbar-meldung, deskriptorgebundenes papierkorb-listing und private
  log- und cache-verzeichnisse; dazu aktualisierte abhängigkeiten
- [x] v0.11.6: überarbeitete oberfläche mit besseren kontrasten, einheitlichen
  schriftgrößen und abständen sowie neutralen statusfarben; löschpfad mit
  mount-prüfung über geöffnete ordner, engere pfad- und url-prüfungen und
  aktualisierte abhängigkeiten
- [x] v0.12.0: dauerhafte einstellungen mit sprachumschalter, mehr infos zu
  protondb, valve-protons, prefix-stand, verlauf und möglichen spielständen;
  dazu gemeinsames umstellen mehrerer spiele, globaler proton-standard,
  selektives zurückspielen aus backups, wiederherstellen aus dem papierkorb
  und reversibler prefix-reset samt gehärteten pfad- und symlink-prüfungen
- [x] v0.12.1: kontraststarke svg-auswahlbox auf spielekarten, ruhiger hover
  ohne scrollbar-flashen, einklappbare hauptkategorien im proton-manager sowie
  abhängigkeits- und codeql-bereinigung
- [x] v0.13.0: entschlackte oberfläche mit proton-tabs, dynamischem
  startfenster, zweistufiger filterleiste, on-demand-mehrfachauswahl,
  gruppierten scan-warnungen und getrennter library-/cleanup-abdeckung;
  gehärtetes tar-entpacken, engere tauri-capabilities, präzisere schreib-,
  rename- und discovery-fehlercodes, `AppData/LocalLow`-spielstandprüfung,
  protondb-abbruchschutz, reaktive sprachwechsel-fehlertexte sowie breite
  code- und paketpflege

versionshistorie steht in den [releases](https://github.com/Tzyber/protium-steam-play-proton-manager/releases).

## was noch kommt

protium muss nicht schnell fertig werden. 1.0 ist kein Termin, sondern das
Ende der Reise: erreicht, wenn die Anwendung in sich stimmig ist. Neue
Versionen kommen nur dazu, wenn sie lokale Steam-Daten klarer machen, ohne
Daemon und ohne Autoreparatur. Die Liste wächst, wenn beim Benutzen etwas
auffällt, und ist kein Versprechen.

zuerst:

- die verbliebenen realen Nachweise: ein englischer Sprachdurchgang von Hand
  und die restlichen Störfälle.

danach, wenn es sich lohnt:

- Updates aus der Anwendung heraus
- die AppImage verkleinern oder beim System-WebKit bleiben

ganz zum schluss, und nur wenn überhaupt: ein Paket im AUR, damit Arch-Nutzer
protium über ihren Paketmanager installieren können. Kein Termin, keine Zusage.

## status

in aktiver entwicklung. api und UI ändern sich ohne vorwarnung. die roadmap
beschreibt den aktuellen stand, sie ist keine zusage für kommende versionen.
