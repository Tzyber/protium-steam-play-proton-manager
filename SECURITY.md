# Security Policy

## Supported Versions

Only the latest published Protium release is supported. Older versions do
not receive a blanket support commitment.

| Version | Supported |
|---------|-----------|
| jeweils die letzte veröffentlichte Version | ✅ |
| ältere versionen | ❌ keine pauschale supportzusage |

## Reporting a Vulnerability

Protium ist eine lokale desktop-app ohne Protium-server. die app verarbeitet
lokale Steam-Konfigurationen sowie Bibliotheks- und Manifestdaten. der
Config-Write-Pfad kann `config.vdf` und `localconfig.vdf` nach Steam-Check,
Backup und atomarem Rename ändern. Cleanup kann nach Bestätigung verwaiste Einträge sowie aktive Spiel-Wine-Prefixes (Prefix-Reset über `.protium-trash`, immer reversibel) verschieben; kompatible `compatdata`-Einträge aus `.protium-trash` lassen sich einzeln wiederherstellen (atomar ohne Überschreiben), während Verwaiste/Papierkorb-Einträge nach Bestätigung auch endgültig gelöscht werden können. Sie können lokale Spielstände enthalten.

das zentrale threat-model ist der IPC-übergang zwischen Webview und
Rust-Backend.

### read-only-environment

`discover_steam_environment` ist ein no-arg-Backend-Command. Rust löst die
festen Steam-Root-Kandidaten aus dem Backend-Home auf, liest
`libraryfolders.vdf` selbst und ersetzt atomar den aktuellen kanonischen
Environment-Snapshot. Zeigt ein bestehender Root-Kandidat per Symlink auf ein
Ziel außerhalb der festen Kandidaten unter `$HOME` und wird kein gültiger
Kandidat gefunden, bricht Discovery mit `steam-root-symlink-unsupported` (samt
Zielpfad im Detail) ab. Ist unter einem gefundenen Kandidaten `steamapps` selbst
ein Symlink und existiert kein gültiger Kandidat, bricht Discovery mit
`steamapps-symlink-unsupported` ab (Priorität vor `steam-root-symlink-unsupported`).
Steam-Root, Libraries und System-Compat-Tools sind
danach ausschließlich über snapshotautorisierte Backend-Reads erreichbar.

Die einzigen System-Compat-Wurzeln sind
`/usr/share/steam/compatibilitytools.d` und
`/usr/local/share/steam/compatibilitytools.d`; beliebige Custom-Tool-Wurzeln
oder Webview-Pfadclaims werden nicht akzeptiert. Ist ein System-Compat-Root
unbrauchbar (etwa durch eine Symlink-Komponente wie `/usr/local`, einen
Blatt-Symlink oder ein Nicht-Verzeichnis), überspringt Discovery nur diesen Root
und meldet ihn in `unavailableSystemCompatDirs`, statt den gesamten Start
abzubrechen. Eine neue Discovery
widerruft die Autorität alter externer Libraries. `exists` liefert nur bei
einem tatsächlichen `NotFound` innerhalb eines aktuellen autorisierten Roots
`false`; ein nicht autorisierter Pfad bleibt ein Fehler.

Die Webview erhält weder statische noch dynamische plugin-fs-Grants auf
Steam-, Library- oder System-Compat-Pfade. Das lokale Steam-Cover-
Asset-Protokoll ist deaktiviert. Cover werden über einen begrenzten,
snapshotautorisierten Binary-Read als Blob-URL geladen und bei Spielwechsel,
Unmount oder verspäteter Antwort widerrufen. Die Capability
`src-tauri/capabilities/default.json` verzichtet auf `core:default` und gewährt
ausschließlich `core:app:allow-version`, `core:event:allow-listen`,
`core:event:allow-unlisten` sowie die Webview-Cache-Permissions (S-12). Der
plugin-fs-Scope der Webview endet bei `$APPCACHE/cache`. Die Config-Backups in
`$APPCACHE/backups` tragen
vollständige `config.vdf`-Kopien und bleiben für die Webview als Rohdateien
unlesbar (nur typisierte Werte ohne Tokens über `read_config_backup_values`,
siehe unten).

Dateiinhalte liefert das Backend nur für die Dateien, die das Frontend liest:
Manifeste, `loginusers.vdf`, `localconfig.vdf`, `shortcuts.vdf`, Tool-VDFs und
das Cover im `librarycache`. `config.vdf` kommt nur mit dem
`CompatToolMapping`-Block. Login-Tokens (`ConnectCache`, `local.vdf`,
`ssfn*`), CEF-Cookies und Logs unter dem Steam-Root sind damit auch für eine
kompromittierte Webview nicht lesbar.

### Besitzerrechte lokaler App-Verzeichnisse

App-Cache, App-Config, Log- und Backup-Verzeichnis werden beim Anlegen und bei
jedem Zugriff auf `0700` verengt (nur verengen, nie weiten); die Logdatei
entsteht mit `0600`, ein engerer Bestand bleibt erhalten. Eine einzige Regel
berechnet den privaten Modus:
Gruppen- und Andere-Rechte fallen weg, ebenso Spezialbits (setuid, setgid,
sticky). Besitzerrechte bleiben unverändert, `0500` bleibt `0500`. Ein auf
`04755`, `02755` oder `01755` gesetzter Bestand aus einer älteren Version wird
damit beim nächsten Zugriff auf `0700` gezogen. Das Verengen ist best effort
und läuft über den Pfad; ein Wettlauf zwischen Prüfung und `chmod` bleibt ein
Restrisiko, der Linux-Deskriptorweg deckt nur das Blatt ab. `APPLOCALDATA`
selbst bleibt auf Bestandsinstallationen im Default-Modus; verengt werden die
darunter angelegten Protium-Verzeichnisse.

### Netzabfragen

Die Webview hat keine HTTP-Permission. ProtonDB-Bewertungen und die
GitHub-Release-Listen laufen über den Rust-Command `http_get`. Er akzeptiert
nur drei exakte URL-Formen, setzt die Header selbst, folgt keinem Redirect,
bricht nach 30 Sekunden ab und liest höchstens 4 MiB. `tauri-plugin-http` ist
entfernt, weil dessen Scope nur die Ziel-URL prüfte und Proxy-Einstellungen
aus der Webview übernahm.

bitte unbekannte lücken zuerst als [privaten GitHub Vulnerability
Report](https://github.com/Tzyber/protium-steam-play-proton-manager/security/advisories/new)
melden. private Vulnerability Reports sind für dieses Repository aktiviert.
öffentliche Issues sind für unbekannte lücken kein primärer Meldeweg; sie
kommen erst nach einem Fix oder nach gemeinsamer Abstimmung infrage.

eine Meldung sollte betroffene version, reproduktionsschritte, betroffene
datei oder command, auswirkung und, falls vorhanden, einen fix-vorschlag
enthalten. bitte keine zugangsdaten oder unnötigen nutzerdaten mitsenden.

bestätigte lücken werden gegen `main` bewertet. wenn eine lücke
release-relevant ist, wird sie mit einem neuen sicherheits- oder
wartungsrelease veröffentlicht. backports für ältere versionen sind nicht
zugesagt.

### Prefix-Ordner im Dateimanager öffnen

`open_prefix_folder` nimmt genau `library` und `appId`, keinen Zielpfad. Die
Library muss zum kanonischen Environment-Snapshot gehören, der bis zum
Handlerstart gesperrt bleibt; die Identität des geöffneten Library-Deskriptors
muss zum vorher erfassten Gerät/Inode passen. Manifest und Prefix-Kette laufen
über denselben `steamapps`-Deskriptor; `compatdata`, AppID und `pfx` werden mit
`O_NOFOLLOW` geöffnet. Der Name des Prefix-Deskriptors wird aus `/proc/self/fd`
zurückgelesen und muss absolut, NUL-frei, unterhalb der Library und ohne
` (deleted)`-Suffix sein. Erst dann erhält `xdg-open`, ersatzweise `gio open`,
den Namen als einzelnes `OsStr`-Argument ohne Shell. Keine neue Capability.

Das Backend antwortet nur mit `blocked`, `not-found`, `unreadable` oder
`handler-unavailable`; die UI ergänzt `external-target` und `unchecked` und
zeigt feste de/en-Texte, nie Pfade oder Rohtext. Die UI sperrt bei nicht
eindeutig verfügbaren Startoptionen, laufendem Scan und jedem Vorkommen von
`STEAM_COMPAT_DATA_PATH`; das Gatter ist konservativ, keine Backend-Autorität.
Dieselbe konservative Erkennung lässt auch den Compatdata-Teil der
Speicherbedarfsmessung ungemessen, weil das Standardziel dann nicht belegt ist.

**Verbleibende Grenze:** Der Dateimanager erhält einen Pfad und löst ihn selbst
erneut auf. Ein Prozess mit Schreibrecht auf eine Pfadkomponente kann sie
zwischen Prüfung und Auflösung austauschen; ein Test hält diese Grenze fest,
ohne sie zu schließen. Protium schreibt, verschiebt oder löscht dabei nichts.
Der gestartete Dateimanager läuft mit Nutzerrechten weiter und kann selbst
Daten verändern. „Dateimanager gestartet“ bestätigt nur den Prozessstart.

### Read-only-Prefix-Inspektion (Prefix-Metadaten und Orphan-Spielstände)

`read_prefix_versions` und `inspect_orphan_saves` sind rein lesende
Backend-Commands ohne Schreib- oder Löschautorität und ohne neue
Webview-Capabilities. Beide laufen vollständig in `spawn_blocking_io`,
autorisieren jede angeforderte `library` gegen den aktuellen kanonischen
`EnvironmentState`-Snapshot (inklusive Generationsprüfung gegen
Snapshot-Wechsel) und steigen ab der identitätsgeprüften Library ausschließlich
über deskriptorgebundene `O_NOFOLLOW`-Ketten (`fd.rs`) ab. Nicht autorisierte
Libraries oder `appId == 0` lösen keine Dateisystem-IO aus und liefern
fail-closed `unclear` beziehungsweise `unknown`.

- **`read_prefix_versions`:** Batch-Cap von 4096 Einträgen (`size-limit-exceeded`).
  Öffnet unter `steamapps/compatdata/<appId>` ausschließlich die Dateien
  `version` und `config_info` per `openat(O_RDONLY|O_NOFOLLOW|O_CLOEXEC|O_NONBLOCK)`
  mit einem Leselimit von 4 KiB je Datei. Aus `config_info` wird nach
  optionalem Entfernen eines führenden `/run/host`-Präfixes ausschließlich das
  einzelne Verzeichnissegment `<tool_dir>` nach `/compatibilitytools.d/` oder
  `/steamapps/common/` vor `/files/` oder `/dist/` extrahiert; `version` liefert
  nur die erste nicht-leere Zeile. Beide Werte sind auf maximal 128 Bytes ohne
  `/`, `\`, `.`, `..` oder Steuerzeichen begrenzt. Rohpfade und Benutzernamen
  verlassen Rust niemals. Symlinks, Traversal-Segmente oder widersprüchliche
  `tool_dir`-Zeilen liefern `unclear`; fehlende Dateien `missing`; übergroße,
  nicht-reguläre, nicht-UTF-8- oder unlesbare Dateien `unreadable`.
- **`inspect_orphan_saves`:** Batch-Cap von 512 Einträgen (`size-limit-exceeded`).
  Steigt unter `steamapps/compatdata/<appId>/pfx/drive_c/users/steamuser`
  ausschließlich in die fünf festen Unterbäume `Documents`, `AppData/Roaming`,
  `AppData/Local`, `AppData/LocalLow` und `Saved Games` ab. Der Walk ist pro Orphan auf maximal
  5000 besuchte Einträge und Tiefe 8 gedeckelt; jeder Eintrag wird per
  `fstatat(AT_SYMLINK_NOFOLLOW)` klassifiziert. Die Antwort enthält
  ausschließlich `appId`, `library`, `state` (`found`, `empty`, `unknown`),
  `fileCount` und optional `latestModifiedSecs`, niemals Dateinamen,
  Unterordnernamen oder Dateiinhalte. Jeder Symlink, Identitätswechsel,
  IO-/Rechtefehler sowie jede Cap-Überschreitung liefert strikt fail-closed
  `unknown` (niemals fälschlich `empty`).

### Read-only-Backup-Werte (selektives Zurückspielen, F2)

`read_config_backup_values` ist ein rein lesender Backend-Command ohne
Schreib- oder Löschautorität und ohne neue Webview-Capability; er läuft in
`spawn_blocking_io`. Der Dateiname wird vor jeder IO validiert: keine
Schrägstriche (in beide Richtungen), kein `..`, und `parse_backup_file_name`
muss die Form kennen
(`config-*`/`config-default-*`/`localconfig-<acc>[-bulk]-*`). Die Datei wird
ausschließlich deskriptorgebunden geöffnet (App-Cache-Verzeichnis über
`O_DIRECTORY|O_NOFOLLOW`, darunter `backups`, darunter die Datei über
`O_RDONLY|O_NOFOLLOW|O_NONBLOCK`), ohne zweites Verzeichnis-Listing; ein
Symlink auf den Stufen App-Cache-Verzeichnis, `backups` oder Zieldatei liefert
`symlink-rejected`, eine fehlende Datei `not-found`, und die Lesegrenze bleibt
bei 16 MiB (`fd.rs`).

Vom Inhalt verlassen nur typisierte Werte die Grenze (INV-T): die
Compat-Zuordnungen (`"0"` als globaler Standard, AppIDs über
`parse_app_id`-kanonische Schlüssel) beziehungsweise die Launch-Optionen je
App. `ConnectCache`-Tokens, sonstige Blöcke und Rohdaten werden im Backend
verworfen und serialisieren nie. Bei `localconfig-*-bulk-*`-Namen meldet der
Command die reine Account-ID ohne den Retention-Suffix (C-1). Das
Zurückspielen selbst läuft durch die bestehenden Write-Commands
(`save_compat_tools_bulk`, `save_launch_options_bulk`,
`save_global_default_compat_tool`) mit deren Write-Gate, Autorität und
Backup; die UI blockiert localconfig-Backups fremder Accounts (C-3), bevor
irgendein Write entsteht.

### VDF-Lesepfad (Textdateien)

Von Protium gelesene Text-VDF-Dateien (Manifeste, `config.vdf`,
`localconfig.vdf`, Tool-VDFs) laufen ausschließlich über den internen
Tokenizer (`src/core/vdfTokenizer.ts`) und den direkten Token-Leser
(`src/core/vdfRead.ts`). Ein fremder Parser wird nicht verwendet und es
entsteht kein JavaScript-Objektbaum aus VDF-Schlüsseln; damit ist
Prototype-Pollution auf `Object.prototype`, `Object`, `Function` und
`Function.prototype` durch gefährliche Keys (`__proto__`, `constructor`,
`prototype`, `toString`) strukturell ausgeschlossen.

Doppelte Schlüssel lösen konsistent zum Rust-Writer nach *first-wins*
(case-insensitiv) auf, Zahlen-/Boolean-ähnliche Werte bleiben Rohstrings.
Token- und Tiefen-Caps (`MAX_DEPTH = 256`, `maxTokens = length/2 + 16`)
sowie der lineare Abbruch bei ungeschlossenen Strings/Kommentaren
verhindern quadratische oder endlose Laufzeiten bei defekten Eingaben.

### Löschautorisierung

Destruktive Cleanup-Aktionen verwenden eine einmalige backendgebundene
Pending-Freigabe. `prepare_delete` und `execute_delete` binden Ziel, Folgen,
Token-TTL, frische Live-Prüfungen und den atomaren Claim an das Rust-Backend.
Die Nutzerbestätigung läuft im Vue-Dialog des Hauptfensters. Er zeigt die aus
`PendingDelete` übernommenen Beschreibungen, ist aber selbst eine Webview-
Darstellung und keine manipulationssichere Vertrauensgrenze. Eine
kompromittierte Webview könnte ein gültiges Token selbst an `execute_delete`
übergeben; Backend-Revalidierung, Claim und Replay-Schutz bleiben die
Sicherheitsgrenzen. Zustandsdrift oder defekte Live-Daten vor dem Claim
beenden den Vorgang ohne Mutation. Bei `appmanifest_*.acf`-Dateien überliest
die Installationsprüfung fremde Namen außerhalb reiner ASCII-Ziffern (wie der
Bibliotheksscan); rein numerische ungültige IDs (`0`, Überlauf) schlagen weiter
fail-closed fehl. Tokens verwenden 128 Bit OS-Zufall, haben
300 Sekunden TTL und werden in einer Registry mit maximal 32 aktiven Einträgen
gehalten; bei voller Registry verdrängt ein neues Prepare atomar den ältesten
aktiven Eintrag.

#### Delete-Claim und Restore-Guard

Unmittelbar vor der Mutation benennt `claim_delete_target` das Ziel per
`renameat2(RENAME_NOREPLACE)` auf einen privaten Namen
`.protium-delete-claim-*` um und prüft die Identität des Geclaimten gegen das
autorisierte Ziel. Der Claim ist selbst eine Namespace-Mutation; er macht das
Ziel für Steam unsichtbar und verhindert, dass eine zwischen Prüfung und
Mutation eingeschobene Ersetzung gelöscht wird.

Scheitert nach dem eigenen Claim-Rename etwas **vor** der begonnenen Mutation
(die Identitätsprüfung, das Öffnen des Claim-Handles, die Vorbereitung des
Papierkorb-Moves oder der Papierkorb-Move selbst), versucht ein best-effort
Restore-Guard, den Claim per
`RENAME_NOREPLACE` auf den Originalnamen zurückzubenennen. Ist der
Originalname inzwischen wieder belegt, schlägt NOREPLACE fehl und nichts wird
überschrieben; der Claim-Rest bleibt liegen. Der ursprüngliche Fehler wird
nie vom Restore verdeckt. Scheitert der Restore selbst, meldet das Backend
`write-may-have-applied` mit dem ursprünglichen Fehler im Detail, statt einen
sicheren Zustand zu behaupten.

Nach begonnener Mutation wird nicht mehr zurückbenannt. Jeder Fehler von
`remove_dir_all`, auch `NotFound`, lässt den Claim liegen und meldet
`write-may-have-applied`: das Ziel kann teilweise entfernt sein, oder eine
zweite Instanz hat den Claim bereits zurückbenannt. Ein erfolgreicher Remove
synchronisiert den gebundenen Parent wie der Papierkorb-Move; ein
fsync-Fehler ist ebenfalls eine Unsicherheitsaussage. Ein teilweise
mutiertes Ziel wird damit nie als „unlesbar, nichts passiert" ausgegeben.

Liegengebliebene `.protium-delete-claim-*`-Verzeichnisse werden bei späteren
Cleanup-Scans als incomplete deletions sichtbar gemacht, in allen vier
Parent-Locations der Delete-Pipeline: `compatdata`, `shadercache`,
`.protium-trash` und `compatibilitytools.d`. Sie sind keine normalen Orphans
und werden weder als Compat-Tool noch als Papierkorb-Eintrag angeboten.
Protium bietet für sie aktuell keine automatische Restore- oder Delete-Aktion
an; der Hinweis nennt den manuellen Weg im Dateimanager. Ein
Papierkorb-Scanfehler oder ein unlesbarer Papierkorb sperrt das
Papierkorb-Löschen; ein Löschrest im Papierkorb sperrt denselben Bereich, ein
unlesbarer Claim-Ort (`incompleteDeletionsUnreadable`) sperrt
bereichsübergreifend fail-closed.

Für abgebrochene GE-Extraktionen in `compatibilitytools.d` (`.protium-extract-<pid>-<suffix>`)
existiert `DeleteTargetType::ExtractLeftover` als gezielte manuelle
Entfernung über dieselbe `prepare_delete`/`execute_delete`-Pipeline. Die
Inspektion erzwingt unmittelbare Kindschaft unter `compatibilitytools.d`,
Symlink-Freiheit, das segmentierte PID-/Suffix-Muster aus `EXTRACT_PREFIX` und
`random_suffix()` sowie die Sperre gegen die eigene PID während einer aktiven
GE-Installation (`ACTIVE_GE_INSTALLS`). Vor dem Verschieben von `compatdata` in
`.protium-trash` prüft das Backend zusätzlich `MAX_ENTRIES` und Systemgrenzen;
bei Überschreitung bricht es vor dem Trash-Move mit `too-large-for-trash` ab und
benennt den Claim über `ClaimRestoreGuard` zurück. Für Papierkorb-Ziele (`Orphan`
mit `compatdata` und `GamePrefix`) prüft bereits `prepare_delete` per
gebundenem Stat ohne Anlegen von `.protium-trash` (`steamapps` bzw. bestehendes
`.protium-trash`), ob Prefix und Papierkorb auf demselben Dateisystem
(`st_dev`) liegen, und lehnt Wechsel vor einem Claim mit `cross-device` ab.
Schreib- und Rename-Pfade trennen `ENOSPC`/`EDQUOT` (`no-space`),
`EACCES`/`EPERM` (`permission-denied`), `EROFS` (`read-only-fs`), `EXDEV`
(`cross-device`) und `EINVAL`/`ENOSYS` bei `renameat2(RENAME_NOREPLACE)`
(`rename-unsupported`) von generischen Lesefehlern (`unreadable`).

Es gibt kein separates Confirm-Fenster, keine `confirm_window_*`-Commands und
keine dedizierte Confirm-Capability. `tauri-plugin-dialog` bleibt ausschließlich
für die native Warnbestätigung im GE-Installationspfad ohne Prüfsumme aktiv.

`prepare_delete` bindet den angeforderten `steam_root` exakt an
`snapshot.steam_root`. Ein autorisierter Nachbarpfad (etwa eine externe
Library) wird abgelehnt, bevor die Inspektion läuft: sonst läse sie
`userdata` unter einem fremden Verzeichnis und hielte einen echten Shortcut
für eine Waise. Die Ablehnungen der Live-Inspektion (kein verwaister Eintrag,
Library nicht gelistet, Tool nicht verwaltet) tragen kanonische Fehlercodes;
die Oberfläche zeigt übersetzten Text, das englische Detail bleibt im
Protokoll.

Das Papierkorb-Ziel `<library>/steamapps/.protium-trash` entsteht ebenfalls
entlang gebundener Deskriptoren: Die Library wird identitätsgeprüft geöffnet,
`steamapps` und der Papierkorb folgen relativ dazu mit `O_NOFOLLOW`, und die
Verschiebung nutzt `renameat2(RENAME_NOREPLACE)` mit dem gebundenen
Quell-Handle. Ein ausgetauschter Parent kann den Papierkorb damit nicht
außerhalb der autorisierten Library anlegen. Dasselbe gilt für das
Papierkorb-Listing: Es klassifiziert den Papierkorb per `fstatat` ohne
Symlink-Folge, öffnet ihn gebunden, prüft Identität und `/proc/self/fd`-Pfad
gegen den angezeigten Referenzpfad, liest ausschließlich über den Deskriptor
und prüft den Pfad nach dem Lesen erneut; der Löschpfad validiert weiterhin
eigenständig über `prepare_delete`.

#### Spiel-Prefix-Reset (F6, `DeleteTargetType::GamePrefix`)

Für installierte Spiele existiert zusätzlich `DeleteTargetType::GamePrefix`
(`prepare_delete` / `execute_delete`). Die UI sperrt den Reset-Button bei
gesetztem `STEAM_COMPAT_DATA_PATH` in den Startoptionen (`usePrefixReset.ts` /
`GameDetailDrawer.vue`) und prüft den Scan-Stand; diese Sperre ist ein reines
UX-Gatter und ersetzt keine Backend-Grenze. Im Rust-Backend greifen drei
harte Auflagen (`E-1` bis `E-3`):

- `inspect_game_prefix_target` akzeptiert ausschließlich ein reguläres
  Verzeichnis `<listed_lib>/steamapps/compatdata/<appId>` mit kanonischer
  AppID (`scope::parse_app_id` prüft Ziffern, `> 0`, `<= u32::MAX`;
  `app_id.to_string() != app_id_str` lehnt führende Nullen ab), ohne Unterpfad
  wie `/pfx` und ohne `shadercache`. Dieselbe Kanonisierungsregel gilt über
  `parse_canonical_app_id` für den Orphan-Zweig (`compatdata` und
  `shadercache`): auch dort wird eine nicht-kanonische ID abgewiesen.
- `PROTECTED_STEAM_APP_IDS` in `delete_inspect.rs` spiegelt alle 21
  geschützten Steam-AppIDs aus `src/core/blocklist.ts` (gepinnt in
  `tests/security/mirrored-constants.test.ts`) und lehnt Treffer auch mit
  Manifest als `blocked` ab.
- Die Installation wird live über `read_verified_libraries(&steam_root)` sowie
  fd-gebunden über `open_bound_root_fd` -> `open_steamapps_fd` ->
  `is_app_installed_in_steamapps_fd` in derselben Library belegt; fehlt
  `appmanifest_<appId>.acf` dort, bricht die Inspektion mit `blocked` ab
  (niemals `not-an-orphan`).
- In `delete_ops.rs::apply_delete_mutation_with_precheck` routet
  `DeleteTargetType::GamePrefix` ausschließlich durch
  `move_claimed_compatdata_to_trash` (Claim, Größenprecheck,
  `renameat2(RENAME_NOREPLACE)` nach `.protium-trash`, `ClaimRestoreGuard`,
  duales `sync_dir_fd`); `remove_claimed_dir` ist in diesem Zweig
  statisch ausgeschlossen (gepinnt in `delete_ops_tests.rs`).

#### Papierkorb-Wiederherstellung (F5, `restore_trash_entry`)

`restore_trash_entry` (35. Tauri-Command, läuft in `spawn_blocking_io`)
verschiebt ausschließlich reguläre `compatdata_<appId>_<ts>`-Einträge atomar aus
`<library>/steamapps/.protium-trash` zurück nach
`<library>/steamapps/compatdata/<appId>` (`D-1` bis `D-3`):

- Autorisierung ohne `with_authorized_library` (kein Post-Op-`target-changed`
  bei parallelem Rescan): klont den aktuellen `EnvironmentSnapshot`, prüft
  `sanitize_path`, `is_safe_path`, `snapshot.authorizes`,
  `scope::reject_symlink_components` (inkl. Trailing-Slash-Symlinks),
  `canonicalize_no_symlink`, Snapshot-Zugehörigkeit und live
  `read_verified_libraries(&snapshot.steam_root)` (S-07).
- Strikte Namensvalidierung (`parse_restorable_trash_entry_name`: genau drei
  Segmente, kein `shadercache`, kanonische `appId` ohne `0`/führende Nullen
  und positiver kanonischer Timestamp). `.protium-trash` wird nie angelegt,
  und Quelle sowie Ziel-Parent werden über gebundene FDs
  (`open_bound_root_fd` -> `open_steamapps_fd` -> `entry_snapshot_at`) auf
  reguläre, symlinkfreie Verzeichnisse geprüft, bevor `compatdata` überhaupt
  angelegt werden kann.
- Zwei fail-closed `is_steam_running_sync`-Checks (vor dem Öffnen sowie direkt
  vor einer zweiten Quellprüfung und `renameat2(RENAME_NOREPLACE)`).
- Kollisionen am Ziel (`EEXIST | ENOTEMPTY`) überschreiben nie, sondern liefern
  kanonisch `target-already-exists`. Anschließend werden Ziel- (`compatdata`)
  und Quellverzeichnis (`.protium-trash`) per `sync_dir_fd` gesichert; ein
  fsync-Fehler oder `read_fd_path`-Fehler liefert `write-may-have-applied`.
  `restored_path` stammt direkt aus dem Descriptor via `fd::read_fd_path`.

### Neubewertung der Bestätigungsgrenze

Die Webview-Bestätigung wird neu bewertet, sobald externe oder neue Webview-
Inhalte hinzukommen, Capabilities breiter werden, neue IPC-Commands entstehen
oder HTML direkt gerendert wird, etwa über `v-html`, `innerHTML` oder iframes.
Auch eine Lockerung der Navigation-, CSP- oder Backend-Revalidierungsgrenzen
ist ein Auslöser. Bis dahin ist die Webview-Bestätigung als bewusst
akzeptiertes Restrisiko dokumentiert.

### GE-release-identität

Der Rust-Backendtyp `TargetArch` akzeptiert nur `x86_64` und `aarch64`. Der
no-arg-Command `ge_target_arch` normalisiert ausschließlich
`std::env::consts::ARCH`; unbekannte Compile-Architekturen scheitern
fail-closed. Der Store fragt diese Architektur vor dem GitHub-Fetch ab, der
Parser zeigt nur das passende Asset. Der Installationscommand validiert die
Architektur unabhängig erneut, auch bei direktem IPC.

Aktuelle Upstream-Assets heißen exakt
`GE-Proton<version>-x86_64.tar.gz` oder
`GE-Proton<version>-aarch64.tar.gz`. Unsuffixt ist nur die im Snapshot vom
2026-08-20 belegte x86_64-Legacy-Familie bis `GE-Proton11-3`. Das Zielverzeichnis
ist der autorisierte Assetname ohne `.tar.gz`. Download- und SHA512-URL werden
an Tag und Asset gebunden; Query, Fragment, Percent-Encoding und zusätzliche
Pfadsegmente scheitern. Eine Checksum-Zeile muss den exakten Tarballnamen
enthalten. Quelle: offizielle
[Upstream-README](https://github.com/GloriousEggroll/proton-ge-custom/blob/master/README.md).

Der direkte Installations-IPC autorisiert `steam_root` und
`compatibilitytools.d` ausschließlich gegen den aktuellen atomaren
`EnvironmentState`-Snapshot. Discovery, fremde Roots und alte Snapshots
scheitern fail-closed; `app.fs_scope`/Plugin-FS-Authority ist für diesen Pfad
nicht maßgeblich. Precheck und vollständige Extraktionsmutation laufen unter
demselben Snapshot-Guard; eine laufende Discovery wartet, und ein bereits
ersetzter Snapshot lässt keine Mutation zu.

Das Downloadziel entsteht unter Linux als namenloser `O_TMPFILE`-Descriptor über
einen sicher geöffneten, kanonischen AppCache-Directory-FD mit Modus `0600`.
Directory-Symlink und Device-/Inode-Identität werden geprüft. Es gibt keinen
sichtbaren Pfad und keine Unlink-Naht. Streamwrite, SHA512-Hash, Seek und beide Tar-Pässe verwenden denselben
Owned-Handle; zwischen Hash und Extraktion wird kein Pfad neu geöffnet. Ein
vorgelagerter `BoundedTarStream` (`extract.rs`, S-13) begrenzt PAX-/GNU-Metadaten-Header
vor jeder `tar-rs`-Allokation auf 64 KiB, deckelt den gesamten dekomprimierten
Strom und weist `GNUSparse` sofort ab; `open_bound_root_fd` (`fd.rs`) öffnet
kanonisierte Zielverzeichnisse komponentenweise ab `/` mit
`O_PATH | O_DIRECTORY | O_NOFOLLOW` für Zwischenkomponenten und
`O_RDONLY | O_DIRECTORY | O_NOFOLLOW` für das Ziel. Download- und
Entpack-Fehlerdetails in `download.rs`, `extract.rs` und `fd.rs` enthalten weder
Signed-URLs (`without_url()`) noch absolute Host-Pfade. Ein fremder gleicher Pfad ist weder Quelle noch
Löschziel. Die SHA512-URL leitet Rust aus Tag und autorisiertem Asset ab und ruft sie
noch vor `open_downloads_directory` und dem Download-Stream ab. Nur ein echter
HTTP-404 dieses Ziels erlaubt vorab nach nativer `Warning`-/`OkCancel`-Bestätigung
(mit anschließender Abbruch-Nachprüfung) den Download im Status `Unverified`;
andere HTTP-, Netzwerk-, Parse- oder Hashfehler bleiben fail-closed und brechen
vor jedem Datentransfer ab. Cancel weckt einen blockierten SHA-Abruf aktiv auf
und räumt Descriptor sowie Registry auf.

### VDF-Write-Gate und Compat-Tool-Autorität

`save_launch_options`, `save_compat_tool`, `save_launch_options_bulk`,
`save_compat_tools_bulk` und `save_global_default_compat_tool` lesen den Steam-Prozess über einen synchronen
Backend-Leser frisch vor dem VDF-Read/Patch, ein zweites Mal vor Backup und
Temp-Anlage und ein drittes Mal nach dem Daten-fsync der Temp-Datei,
unmittelbar vor dem `renameat`. Bei `false, true` entstehen weder Backup noch
Tempdatei; ein byteidentischer No-op beendet den Vorgang vor dem zweiten Check.
Zwischen der letzten Prüfung und dem Rename bleibt ein Fenster von wenigen
Mikrosekunden. Es ist nicht ausgeschlossen, aber durch die dritte Prüfung so
klein wie technisch möglich; eine Atomizität über den ganzen Vorgang behauptet
Protium nicht.

Der Prozess-Leser belegt zuerst, dass die Prozessliste des Kernels lesbar und
plausibel ist: `/proc/2/comm` ist `kthreadd`, die ppid in `/proc/2/stat` ist
`0`, `/proc/2/exe` ist nicht auflösbar, und die eigene PID steht in der
Liste. Ist das nicht belegbar, liefert der Check `steam-check-unavailable`
(Klasse `unavailable`); alle Write-Pfade und jedes Löschen außer dem
Papierkorb (Orphan und Compat-Tool) blockieren. Der Papierkorb bleibt
ausgenommen, weil er ohne Steam-Zugriff sicher ist. `hidepid`/`ProtectProc`
führen damit bewusst zu einer Überblockade; Abhilfe ist `hidepid=0` (Root
und Remount nötig). Residuen: Steam in einer fremden PID-Namespace bleibt
unsichtbar; umgekehrt blockiert Protium selbst in einer fremden
PID-Namespace, weil dort PID 2 nicht `kthreadd` ist. Die Crate ist Linux-only
und bricht auf Nicht-Linux zur Compile-Zeit ab (`compile_error!` in `lib.rs`).

`save_compat_tool`, `save_compat_tools_bulk` und
`save_global_default_compat_tool` akzeptieren ausschließlich
`null`/`default`, einen internen Namen aus einer nicht-symlinkenden,
backendgelesenen `compatibilitytool.vdf` unter dem Steam-Root oder den zwei
kanonischen System-Compat-Wurzeln, oder einen Namen aus der festen Valve-Tabelle
mit Nachweis einer aktuell installierten Steam-App aus backendgelesenen
Manifests. TypeScript-Blocklist, Scan-Ergebnis und sonstige Webview-Werte
autorisieren keinen Write. Leere, unbekannte, defekte, fehlende oder
symlinkende Quellen und nicht installierte Valve-Apps werden fail-closed
abgewiesen.
Die Custom-Quelle wird komponentenweise descriptorgebunden geöffnet: Root und
Toolordner über `openat` mit `O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC`, die VDF-Datei
über `openat` mit `O_RDONLY|O_NOFOLLOW|O_CLOEXEC`. `fstat` verlangt eine
reguläre Datei innerhalb des Größenlimits; gelesen und geparst wird aus genau
diesem geöffneten Descriptor. Auf Nicht-Linux baut die Crate zur Compile-Zeit
nicht (`compile_error!` in `lib.rs`). Root-, Toolordner- und VDF-Swap-Races
autorisieren keinen fremden Namen.

Für Bulk-Writes (`save_compat_tools_bulk`, `save_launch_options_bulk`) gelten
zusätzlich strenge Batch- und All-or-Nothing-Grenzen: höchstens
`MAX_BULK_WRITE_ENTRIES = 500` Einträge (`size-limit-exceeded`), keine doppelten AppIDs
(`invalid-value`), striktes `parse_app_id` (`app_id == 0` bleibt überall
abgelehnt), Vorab-Autorisierung aller eindeutigen Toolnamen über ein `BTreeSet`
vor dem ersten Patch und vor der No-op-Prüfung (ein unautorisiertes Tool bricht
den gesamten Batch mit `unknown-tool` ohne Backup oder Write ab), Prüfung der
16-MiB-Grenze (`ensure_size`) in jeder Patch-Iteration sowie genau ein
Write-Gate-Lauf (genau ein Backup `config-bulk-<ts>.vdf` bzw.
`localconfig-<acc>-bulk-<ts>.vdf` und genau ein atomares `renameat`).

Der globale Proton-Standard (`save_global_default_compat_tool`) hat einen
eigenen, parameterlosen Zielpfad für `CompatToolMapping["0"]` und schreibt
dort die Steam-Priority `"75"` (Spiel-Overrides behalten `"250"`).
`scope::parse_app_id("0")` bleibt überall verboten; `"0"` ist kein App-Ziel
und läuft nie durch den Einzel- oder Bulk-App-Schreibpfad. Das Backup heißt
`config-default-<ts>.vdf` und hat einen eigenen Retention-Slot. Der
Bestätigungsdialog im Hauptfenster weist darauf hin, dass der Standard für
alle Spiele ohne eigene explizite Zuordnung gilt (INV-6).

`apply_write_gate` prüft das kanonisierte Ziel über `ExpectedConfigTarget`
(`Config` vs. `Localconfig { account_id }`, `S-13.3`) art- und
account-spezifisch: ein Symlink zwischen `config/config.vdf` und
`userdata/<id>/config/localconfig.vdf` oder auf einen fremden Account wird
fail-closed als `not-a-steam-config` abgewiesen. `parse_backup_file_name`
akzeptiert ausschließlich kanonische Einzel-, Bulk- und Default-Formen
(`config-default-<ts>.vdf`, `parse_app_id` ohne `config-0-*`, Account-IDs und
Zeitstempel strikt `is_ascii_digits` mit `u64 > 0` ohne `+`-Präfix oder
führende Nullen).

Die Config-Reads aller Write-Pfade sind gedeckelt (16 MiB, cap+1-Read,
identisch zur Delete-Pipeline): eine präparierte oder aufgeblähte Config führt
zu einem kontrollierten Fehler vor Backup/Temp/Rename, nie zu einer
Voll-Allokation. Unicode-Control-Characters (NUL, C0, DEL, C1) in
Startoptionen oder Toolnamen lehnt das Backend ab, bevor irgendein Byte
geschrieben wird.

Die Write-Sequenz ist descriptorgebunden und crash-durable: Der
Parent-Deskriptor des Ziels wird identitätsgeprüft geöffnet
(`O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC`, dev/ino-Vergleich vor und nach dem Open).
Die Temp-Datei entsteht relativ zu diesem Deskriptor mit
`O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC`, der Rename läuft per
`renameat` auf denselben Deskriptor, und der Parent-fsync nutzt genau diesen
Deskriptor. Ein vorhandener Symlink oder eine vorbereitete Temp-Datei wird
damit weder gefolgt noch truncatet; ein ausgetauschter Parent lässt den
Vorgang fail-closed enden. Die Daten werden vor dem Rename gefsynct, das
Parent-Verzeichnis danach. Das Backup wird ebenfalls über
no-follow-Deskriptoren geschrieben; sowohl seine Datei als auch der
Verzeichniseintrag und neu angelegte Backup-Verzeichnisse werden synchronisiert.
Die Temp-Datei für das Config-Ziel entsteht mit `0600` und erhält nach dem
Daten-fsync und vor dem Rename die **Besitzerrechte der Originaldatei**
(`original & 0700`); Gruppen- und Andere-Rechte bleiben entfernt. Das ist die
Fortsetzung der Doktrin „nur verengen, nie weiten“: eine `0400`-Config bleibt
`0400` und wird nicht auf `0600` geweitet, eine `0644`-Config verliert ihre
Gruppen- und Andere-Rechte. Ohne diesen Schritt erbte das Ziel durch den
`renameat` immer den Modus der Temp-Datei. Backups behalten `0600`; sie liegen
in einem auf `0700` verengten Verzeichnis.
Nach einem erfolgreichen atomaren Target-Write räumt das Gate im Backup-Ordner
best-effort über gebundene `O_NOFOLLOW`-Deskriptoren ältere Backups ab (`5`
neueste pro `(kind, target_id)` und maximal `200` pro `kind`), schont dabei
immer das gerade geschriebene Backup, unparsbare Dateien und Symlinks und
belässt bei Prune-Fehlern die Rückgabe bei `WriteResult::Written`.
Bei erfolgreichem Abschluss ist nach einem Stromausfall damit entweder der
alte oder der neue vollständige Stand durable; eine leere oder verkürzte
Config durch den Ausfall selbst ist ausgeschlossen. Ein Fehler vor dem Rename meldet,
dass der Write nicht angewendet wurde, und räumt die Temp-Datei auf. Ein
Fehler beim Parent-fsync nach dem Rename meldet ausdrücklich eine mögliche
Mutation; er darf nicht als unveränderter Zielstand behandelt werden.

### Export-Allowlist und Zwischenablage

„Technische infos kopieren" exportiert feste Labels, Status-Enums, validierte
nichtnegative Zahlen, die Paketversion und berichtsbezogene Aliase
(`<steam-library-N>`, `<compat-tool-1>`). Zugeordnete Toolnamen werden im Core
über zwei lokale Regeln freigegeben:

- `BLOCKLIST` in `src/core/blocklist.ts`: Der erste Eintrag der Kategorie
  `proton-builtin` mit exakt passendem internem `toolName` liefert sein festes
  `label`. `proton_11` ergibt „Proton 11.0“, ohne Architekturannahme.
- `MANAGED_GE_NAME_RE` in `src/core/geprotonNames.ts`: Ein vollständiger Treffer
  erlaubt den GE-Namen unverändert. Das Muster begrenzt die Form, belegt aber
  weder Herkunft, veröffentlichtes Release noch Installation. Auch selbst
  benannte Tools und Kennungen innerhalb der Ziffernsegmente können passen;
  der Beleg ist deshalb datensparsam, nicht garantiert anonym.

Übrige gültige Toolnamen erscheinen als `<compat-tool-1>`, unbekannte
Zuordnungen bleiben unbekannt. Gelesene Anzeigenamen sind keine Ausgabequelle.
Spiel- und Manifestnamen, Pfade, Config-Inhalte/Startoptionen, Warning-/Error-
Details, Confidence und Bilder-URLs werden nicht in den Beleg übernommen.
Es gibt keinen Rohdatenexport über IPC und keinen Clipboard-Lesezugriff.
Der Write läuft über das vorhandene Browser-`writeText` ohne neue Capability
oder Plugin. Ungültige Werte erscheinen als „unbekannt", nie als 0, NaN oder
Infinity.

Abbruchgrenze: Ein einmal gestarteter Clipboard-Write ist nicht rückholbar.
Die Zwischenablage kann den beim Klick gebildeten, datensparsamen
Beleg enthalten; es gibt kein Rollback, keine Wiederholung und keine
automatische Löschung der Zwischenablage. Fehlende Clipboard-API und
Write-Fehler zeigen ausschließlich eine generische lokalisierte Meldung, nie
eine rohe Exception.

### Release-Integrität

Ein Release entsteht aus einem Tag-Push. Der Workflow baut AppImage und deb,
patcht die AppImage (Wayland/EGL) und lädt beide Artefakte plus `SHA256SUMS`
in einen Draft; veröffentlicht wird der Draft von Hand. Die folgenden
Prüfwege gelten ab dem ersten Release mit `SHA256SUMS`; die Releases bis
`v0.9.2` haben weder Summendatei, noch Attestation, noch Signatur.

- **Checksummen:** `sha256sum -c SHA256SUMS` prüft die Integrität des
  Downloads. Die Datei gehört zum selben Asset-Satz wie die Artefakte.
- **GPG-Signatur:** `gpg --verify SHA256SUMS.asc SHA256SUMS` prüft die
  Signatur des Projektschlüssels `08C084ECC83DFDB10E5CF60A8B2CA074A44AC4FA`
  (Signing-Subkey `1826455C6A359EDD`, Ablauf 2028-09-15). Der öffentliche
  Schlüssel liegt als `docs/protium-release-key.asc` im Repository und auf
  keys.openpgp.org, dort unter der bestätigten Adresse
  `mail@dominik-webdeveloper.com` auffindbar. Signiert wird lokal; der private
  Schlüssel liegt weder im Repository noch in der CI. Der Ablauf ist bewusst
  zweistufig: der Workflow erzeugt `SHA256SUMS` im Draft, die Signatur
  `SHA256SUMS.asc` entsteht danach auf dem Rechner des Maintainers und wird
  vor dem Veröffentlichen in den Draft gelegt. Fehlt sie, ist der Draft noch
  nicht veröffentlichungsreif.
- **Provenienz:** `gh attestation verify <datei> --repo <owner/repo>` prüft
  die Build-Attestation. Sie bindet den Digest an Repository, Workflow und
  Commit (SLSA Build Level 2), nicht an eine Person.
- **Grenze:** Checksummen und Attestation beweisen weder Gutartigkeit noch
  Vertrauenswürdigkeit des Autors. Der Vertrauensanker der Attestation ist der
  Workflow am Tag: wer Schreibzugriff auf Repository und Tag hat, kann eine
  passende Attestation und eine passende `SHA256SUMS` erzeugen. Auch die
  Repository-URL im Prüfbefehl muss deshalb aus einem zweiten Kanal kommen.
  Die GPG-Signatur ist der einzige von GitHub unabhängige Herkunftsnachweis,
  taugt aber nur so viel wie die Bestätigung des Fingerprints über einen
  zweiten Kanal; ohne sie bleibt es TOFU.
- **Tag-Herkunft und Gate-Umfang:** Der Workflow prüft in einem eigenen Job,
  dass der Tag-Commit auf `origin/main` liegt; jeder `v*`-Tag startete sonst
  einen Release aus einem beliebigen Stand. Derselbe Job wartet bis zu 75
  Minuten, bis die CI-Jobs `check`, `mutation`, `rust` und `audit` zum selben
  Commit erfolgreich abgeschlossen sind, und bricht fail-closed ab, sobald
  einer davon fehlschlägt oder nach 10 Minuten keiner existiert; erst dann
  startet der Build. Der Mutationslauf läuft bewusst nur in der CI, da er ein
  Vielfaches des Builds dauert, und wird vom Guard verbindlich verlangt.
  - *Voraussetzungen für CI-Läufe auf dem Tag-Commit:* Der Release-Commit muss
    der oberste Commit (Tip) des Pushs auf `main` sein (bei einem Push mehrerer
    Commits läuft die CI nur für den neueren Tip) und mindestens eine Datei
    außerhalb von `paths-ignore` in `.github/workflows/ci.yml` (`docs/**`,
    `**/*.md`) ändern; ein reiner Doku-Commit löst keine CI-Läufe für
    `$GITHUB_SHA` aus. Branch Protection und Required Status Checks auf `main`
    bleiben davon unabhängige, externe Repository-Einstellungen außerhalb dieses
    Workflows.
  - *Fail-Closed-Verhalten bei Fehlern und Drift:* Der Guard verlangt bewusst
    alle vier Jobs (`check`, `mutation`, `rust`, `audit`) ohne Ausweichpfad,
    sodass auch Upstream-Toolchain- oder Advisory-Drift ein Release bis zur
    Behebung blockiert. Da der Guard alle Check-Runs zu `$GITHUB_SHA` über den
    Job-Namen abgleicht, hebt ein erfolgreicher GitHub-Actions-Re-Run einen
    früheren fehlgeschlagenen Lauf desselben Job-Namens auf diesem Commit nicht
    auf; die Behebung erfordert einen neuen Commit auf `main` samt neuem oder
    neu gesetztem Tag.

### Bekannte Einschränkungen und akzeptierte Restrisiken

- **Startoptionen sind Shell:**
  - *Trigger:* Eine kompromittierte Webview ruft `save_launch_options` oder `save_launch_options_bulk` mit einem beliebigen Befehl auf.
  - *Wirkung:* Steam führt den Befehl beim nächsten Start des Spiels mit Nutzerrechten aus. Das Write-Gate sichert Ziel, Format und Steuerzeichen, nicht den Inhalt. Die Grenze ist hier die XSS-Freiheit des Frontends: CSP ohne Inline-Skripte, keine HTML-Sinks, keine gerenderten Fremd-URLs.

- **File-Locking & TOCTOU Steam-Start:**
  - *Trigger:* Steam startet exakt im Zeitfenster zwischen der letzten Steam-läuft-Prüfung (unmittelbar vor dem `renameat`) und dem Umbenennen selbst.
  - *Wirkung:* Steam überschreibt beim Beenden die von Protium geschriebene Konfiguration. Kein korruptes Dateisystem, da der Schreibvorgang atomar erfolgt (Temp-Datei + Rename) und ein Backup angelegt wurde.
- **Claim-Rest nach abgebrochener Löschung:**
  - *Trigger:* SIGKILL oder Stromausfall zwischen Claim und Mutation, oder ein In-Process-Fehler, dessen Rückweg scheitert (Originalname belegt, fsync-Fehler).
  - *Wirkung:* Das Ziel bleibt unter `.protium-delete-claim-*` sichtbar, wird nicht automatisch gelöscht und sperrt den betroffenen Cleanup-Bereich. Der Rückweg wird pro Guard genau einmal versucht; ein zweiter Rename auf einen zwischenzeitlich untergeschobenen Namen findet nicht statt. Der UI-Hinweis nennt den manuellen Weg im Dateimanager; der ursprüngliche Fehler steht im Backend-Detail und im lokalen Protokoll.
- **Nicht belegbarer Steam-Status (hidepid/ProtectProc, fremde PID-Namespace):**
  - *Trigger:* `/proc` ist nicht vollständig lesbar, PID 2 ist nicht `kthreadd` mit ppid 0, `/proc/2/exe` ist auflösbar, oder die eigene PID fehlt in der Prozessliste (hidepid, `ProtectProc`, Container/gVisor, eigene PID-Namespace).
  - *Wirkung:* Protium blockiert Schreiben und jedes Löschen außer dem Papierkorb mit `steam-check-unavailable` (Überblockade, kein Fail-open). Abhilfe ist `hidepid=0` (Root/Remount) oder der Host-PID-Namespace. Steam in einer fremden PID-Namespace bleibt unsichtbar; umgekehrt blockiert Protium selbst in einer fremden Namespace, weil dort PID 2 nicht `kthreadd` ist.
- **Prozess-Substring-Matching:**
  - *Trigger:* Ein fremder Prozess enthält `"steam"` im Namen (z. B. `steam-idle` oder Entwicklungswerkzeuge).
  - *Wirkung:* Protium verweigert vorsorglich Schreib- und Löschoperationen (Fail-Closed False Positive), um Race-Conditions mit echten Steam-Helfern (z. B. `steamwebhelper`) sicher auszuschließen.
- **Upstream-Advisories (Stryker / transitive Dev-Dependencies):**
  - *Trigger:* Bekannte Advisories in Entwicklungs-/Mutations-Testwerkzeugen (z. B. transitive Abhängigkeiten von `@stryker-mutator/core`; `qs` ist per `overrides` auf eine gepatchte Version gehoben).
  - *Wirkung:* Betrifft ausschließlich lokale Testläufe und Build-Pipelines zur Entwicklungszeit, hat keinen Einfluss auf das kompilierte Protium-Binary oder die Laufzeitumgebung der Endanwender.
- **Lokales Diagnoseprotokoll:**
  - *Trigger:* Fehlertexte des Backends werden in `$APPLOCALDATA/logs` protokolliert; der Nutzer kann den Ordner über die Oberfläche öffnen und die Datei weitergeben.
  - *Wirkung:* Das Protokoll ist lokal und enthält bewusst die rohe Backend-Meldung samt Fehlercode (die Oberfläche zeigt nur übersetzten Text). Das Backend ersetzt darin alle Steuerzeichen (`char::is_control()`) durch Leerzeichen und maskiert Home-Pfade (auch kanonisch), bekannte externe Library-Wurzeln des aktuellen `EnvironmentState`-Snapshots (verfügbare und unverfügbare, an Segmentgrenzen vor der Medien-Maske) durch `<library>`, Benutzernamen in `/media/$USER` und `/run/media/$USER` (bei fehlendem/unmaskierbarem `USER` inkl. Panic-Hook generisch das erste Segment nach `/run/media/` und `/media/`) durch `~` sowie Steam-Account-IDs in `userdata/<id>` durch `<redacted>`. Der Panic-Hook bleibt bewusst lockfrei (ohne Zugriff auf `EnvironmentState`), und weitere unbekannte absolute Pfade außerhalb von Home und bekannten Libraries können dennoch vorkommen. Wer das Protokoll weitergibt, sollte den Inhalt vorher prüfen.

Fixes und private reproduzierbare Nachweise zu diesen Punkten sind willkommen.
