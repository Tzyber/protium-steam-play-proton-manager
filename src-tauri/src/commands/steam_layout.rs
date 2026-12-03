// Pfad-Layout der Steam-Dateien und die VDF-Schlüssel der Compat-Zuordnung
// (FR-1): reine Konstruktoren, keine IO, keine Validierung. Die elf
// Produktionsdateien joinen ihre Steam-Pfade nur noch hier (FR-2).
//
// Nicht hier: `compatdata` und `shadercache`. Beide werden ausschließlich als
// `OsStr` an die gebundene fd-Kette gegeben (prefix.rs, compat_auth.rs,
// delete_usage.rs); den Papierkorb-Pfad für Schreibzugriffe baut die gebundene
// fd-Kette in `delete_ops.rs`, während `delete_inspect.rs` (`S-07`) gegen
// `trash_dir` abgleicht. Nur der Name des Papierkorbs steht hier, weil Listing,
// Inspektion und Löschpfad ihn teilen.

use std::path::{Path, PathBuf};

/// Name des Papierkorb-Verzeichnisses unterhalb von `steamapps`. Er lebte
/// zuvor in `delete_ops.rs`; Listing und Löschpfad bauen ihren Referenzpfad
/// daraus, und ein zweiter Name in einem Aufrufer könnte von diesem abweichen.
pub(crate) const TRASH_DIR_NAME: &str = ".protium-trash";

/// Präfix der temporären Extraktionsverzeichnisse unterhalb von
/// `compatibilitytools.d`. `extract.rs` baut den Temp-Namen daraus,
/// `ge_install.rs` erkennt daran liegengebliebene Reste; der TS-Spiegel
/// `src/core/compat.ts::EXTRACT_TEMP_PREFIX` hängt daran.
pub(crate) const EXTRACT_PREFIX: &str = ".protium-extract-";

/// `<root>/steamapps`.
pub(super) fn steamapps(root: &Path) -> PathBuf {
    root.join("steamapps")
}

/// `<root>/compatibilitytools.d`.
pub(super) fn compatibilitytools(root: &Path) -> PathBuf {
    root.join("compatibilitytools.d")
}

/// `<root>/config`.
pub(super) fn config_dir(root: &Path) -> PathBuf {
    root.join("config")
}

/// `<root>/config/config.vdf`.
pub(super) fn config_vdf(root: &Path) -> PathBuf {
    config_dir(root).join("config.vdf")
}

/// `<root>/userdata`.
pub(super) fn userdata(root: &Path) -> PathBuf {
    root.join("userdata")
}

/// `<root>/userdata/<account>/config/localconfig.vdf`.
pub(super) fn localconfig_vdf(root: &Path, account: &str) -> PathBuf {
    userdata(root)
        .join(account)
        .join("config")
        .join("localconfig.vdf")
}

/// `<root>/config/libraryfolders.vdf` (die primäre Ablage).
pub(super) fn libraryfolders_vdf(root: &Path) -> PathBuf {
    config_dir(root).join("libraryfolders.vdf")
}

/// `<root>/steamapps/libraryfolders.vdf` (der ältere Fallback).
pub(super) fn steamapps_libraryfolders_vdf(root: &Path) -> PathBuf {
    steamapps(root).join("libraryfolders.vdf")
}

/// `<root>/steamapps/.protium-trash`.
pub(super) fn trash_dir(root: &Path) -> PathBuf {
    steamapps(root).join(TRASH_DIR_NAME)
}

// ---- VDF-Schlüssel der Compat-Zuordnung ----
//
// Beide Steam-Layouts (das klassische `InstallConfigStore`-Dokument und ein
// flaches `Software`-Dokument) tragen dieselben Schlüssel; sie stehen deshalb
// genau einmal hier (FR-4).

pub(crate) const INSTALL_CONFIG_STORE: &str = "InstallConfigStore";
pub(crate) const SOFTWARE: &str = "Software";
pub(crate) const VALVE: &str = "Valve";
pub(crate) const STEAM: &str = "Steam";
pub(crate) const COMPAT_TOOL_MAPPING: &str = "CompatToolMapping";
pub(crate) const NAME: &str = "name";

/// Beide Layouts, in denen Steam die Compat-Zuordnung ablegt: das klassische
/// `InstallConfigStore`-Dokument und ein flaches `Software`-Dokument. Die
/// Reihenfolge ist fest und Teil des Vertrags: der Lesepfad in
/// `src/core/compatTools.ts` nimmt die erste Zuordnung je AppID, bei doppelten
/// AppIDs gewinnt deshalb das `InstallConfigStore`-Layout. Die AppID ist das
/// sechste Glied; `compat_tool_mapping_path` hängt sie an die klassische Kette.
pub(crate) const COMPAT_TOOL_MAPPING_BASE_PATHS: [&[&str]; 2] = [
    &[
        INSTALL_CONFIG_STORE,
        SOFTWARE,
        VALVE,
        STEAM,
        COMPAT_TOOL_MAPPING,
    ],
    &[SOFTWARE, VALVE, STEAM, COMPAT_TOOL_MAPPING],
];

/// Schlüsselkette der Compat-Zuordnung einer AppID im klassischen Layout
/// (Index 0 der Basis-Ketten).
pub(super) fn compat_tool_mapping_path(app_id: &str) -> Vec<&str> {
    let mut path = COMPAT_TOOL_MAPPING_BASE_PATHS[0].to_vec();
    path.push(app_id);
    path
}

/// Fester Schlüssel des globalen Proton-Standards (Auflage B-1): eigener,
/// parameterloser Konstruktor, damit `"0"` nirgends als AppID durch den
/// App-Schreibpfad läuft. Auch der Backup-Lesepfad (F2) trennt `"0"` über
/// diese Konstante von AppIDs.
pub(crate) const GLOBAL_DEFAULT_COMPAT_TOOL_KEY: &str = "0";

/// Schlüsselkette des globalen Proton-Standards (`CompatToolMapping["0"]`).
pub(super) fn global_default_compat_tool_mapping_path() -> Vec<&'static str> {
    let mut path = COMPAT_TOOL_MAPPING_BASE_PATHS[0].to_vec();
    path.push(GLOBAL_DEFAULT_COMPAT_TOOL_KEY);
    path
}

/// Lese-Seite (F2, Backup-Restore): erkennt den Schlüssel des globalen
/// Standards, ohne dass andere Dateien die Konstante kennen. Der Schreibpfad
/// bleibt beim parameterlosen Konstruktor (Auflage B-1).
pub(crate) fn is_global_default_compat_tool_key(key: &str) -> bool {
    key == GLOBAL_DEFAULT_COMPAT_TOOL_KEY
}

#[cfg(test)]
#[path = "steam_layout_tests.rs"]
mod tests;
