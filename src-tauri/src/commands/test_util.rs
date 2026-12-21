use crate::commands::scope::{EnvironmentSnapshot, EnvironmentState};
use serde::ser::{self, Impossible, Serialize, SerializeMap, SerializeStruct, Serializer};
use std::ops::Deref;
use std::path::{Path, PathBuf};

/// RAII-Tempverzeichnis: räumt beim Drop auf, auch wenn eine Assertion panikt.
pub(super) struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub(super) fn new(prefix: &str, tag: &str) -> Self {
        let mut path = std::env::temp_dir();
        path.push(format!("protium-{prefix}-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let path = std::fs::canonicalize(&path).unwrap();
        Self { path }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Minimaler binärer `shortcuts.vdf`-Fixture für Parser- und Usage-Tests.
pub(super) fn make_test_bin_shortcuts(app_ids: &[u32]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.push(0x00);
    buf.extend_from_slice(b"shortcuts\0");
    for (i, id) in app_ids.iter().enumerate() {
        buf.push(0x00); // map
        buf.extend_from_slice(format!("{i}\0").as_bytes());
        buf.push(0x02); // type u32
        buf.extend_from_slice(b"appid\0");
        buf.extend_from_slice(&id.to_le_bytes());
        buf.push(0x01); // type string
        buf.extend_from_slice(b"appname\0Test\0");
        buf.push(0x08); // map end
    }
    buf.push(0x08); // root map end
    buf
}

/// Gemeinsame compatdata-Library-Fixture für orphan-saves- und prefix-meta-Tests.
pub(super) struct CompatdataFixture {
    pub(super) root: TestDir,
    pub(super) library: PathBuf,
    pub(super) state: EnvironmentState,
}

impl CompatdataFixture {
    pub(super) fn new(prefix: &str, tag: &str) -> Self {
        let root = TestDir::new(prefix, tag);
        let library = root.join("library");
        std::fs::create_dir_all(library.join("steamapps/compatdata")).unwrap();
        let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
            library.clone(),
            vec![library.clone()],
            vec![],
            root.join("cache"),
            root.join("config"),
        ));
        Self {
            root,
            library,
            state,
        }
    }

    pub(super) fn library_str(&self) -> String {
        self.library.to_string_lossy().into_owned()
    }

    pub(super) fn app_dir(&self, app_id: u32) -> PathBuf {
        let dir = self.library.join(format!("steamapps/compatdata/{app_id}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

// gemeinsame fixture-helper der command-tests: tempdir-fixtures für
// state-, trash- und write-gate-tests.
pub(super) fn fixture_dir(prefix: &str, tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("protium-{prefix}-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

pub(super) fn wsg_fixture(tag: &str) -> std::path::PathBuf {
    fixture_dir("wsg", tag)
}

pub(super) fn wsg_env(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    wsg_env_at(tag, ".local/share/Steam")
}

pub(super) fn wsg_env_at(
    tag: &str,
    steam_relative: &str,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let root = wsg_fixture(tag);
    let home = root.join("fakehome");
    let steam = home.join(steam_relative);
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(steam.join("userdata/123/config")).unwrap();
    let config_vdf = r#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"CompatToolMapping"
				{
					"620"
					{
						"name"		"GE-Proton9-27"
					}
				}
			}
		}
	}
}
"#;
    let local_vdf = r#""UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"Apps"
				{
					"620"
					{
						"LaunchOptions"		"gamemoderun %command%"
					}
				}
			}
		}
	}
}
"#;
    std::fs::write(steam.join("config/config.vdf"), config_vdf).unwrap();
    std::fs::write(steam.join("userdata/123/config/localconfig.vdf"), local_vdf).unwrap();
    for tool_name in ["GE-Proton9-27", "GE-Proton9-28"] {
        let tool_dir = steam.join("compatibilitytools.d").join(tool_name);
        std::fs::create_dir_all(&tool_dir).unwrap();
        let tool_vdf =
            format!("\"compatibilitytools\" {{ \"compat_tools\" {{ \"{tool_name}\" {{ }} }} }}");
        std::fs::write(tool_dir.join("compatibilitytool.vdf"), tool_vdf).unwrap();
    }
    let cache = root.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    (home, cache, steam)
}

/// Legt ein minimales App-Manifest an; compat_auth- und Write-Gate-Tests
/// brauchen denselben Nachweis einer installierten Steam-App.
pub(super) fn write_appmanifest(steamapps: &std::path::Path, app_id: u32) {
    std::fs::create_dir_all(steamapps).unwrap();
    std::fs::write(
        steamapps.join(format!("appmanifest_{app_id}.acf")),
        format!("\"AppState\" {{ \"appid\" \"{app_id}\" }}"),
    )
    .unwrap();
}

/// Schneidet den Produktionsteil einer Quelldatei ab, die sich per
/// `include_str!` selbst einliest.
///
/// Grenze ist ausschließlich die Moduldeklaration `#[cfg(test)]` direkt vor
/// `mod tests {`. Ein nacktes `split("#[cfg(test)]")` wäre still falsch:
/// `download.rs` trägt einen `#[cfg(test)]`-Import und einen
/// `#[cfg(test)]`-Testseam VOR dem Produktionscode, `write_gate.rs` mehrere
/// `#[cfg(test)]`-Blöcke. Ein zu früher Schnitt macht den geprüften Text
/// kürzer und den Test damit grün, ohne dass er noch etwas prüft. Deshalb
/// gilt: kein Treffer = Panik.
pub(super) fn production_source(source: &str) -> &str {
    // Seit die Testmodule ausgelagert sind, endet der Produktionsteil an
    // `#[cfg(test)]` vor `mod tests;` (Verweis auf die Testdatei) ODER vor
    // einem eingebetteten `mod tests {`. Beide Formen sind gültig; ein
    // fehlender Marker bleibt ein harter Fehler, damit ein still zu kurz
    // geschnittener Text nicht als grüner Test durchgeht.
    //
    // Auch ausgelagerte Testmodule tragen `#[cfg(test)]` direkt vor
    // `#[path = "…"]` (z. B. `prefix.rs`). Der Marker verlangt `#[path =`
    // direkt danach: ein cfg-gated Import weiter oben im Text ist keine
    // Modulgrenze und würde den Schnitt sonst zu früh setzen.
    let module = source.find("\n#[cfg(test)]\n#[path =");
    let inline = source.find("\n#[cfg(test)]\nmod tests {");
    let end = [module, inline]
        .into_iter()
        .flatten()
        // kein Testmodul im Text: der ganze text ist produktionscode. Die
        // aufrufer prüfen ausschließlich verbote, ein zu kurzer text wäre
        // still grün, deshalb bleibt der leere fall ein harter fehler.
        .min()
        .unwrap_or_else(|| panic!("source has no `#[cfg(test)]` test module"));
    &source[..end]
}

/// Rumpf einer Funktion aus dem Produktionsschnitt: der Text ab der
/// Signatur bis zur schließenden Klammer in Spalte 0. Die Pin-Tests haben
/// diesen Schnitt vorher vierfach kopiert. Ein fehlender Treffer panikt:
/// ein zu kurzer Text wäre in einem Verbots-Pin still grün.
pub(super) fn funktion_body<'a>(source: &'a str, signatur: &str) -> &'a str {
    let rest = source
        .split(signatur)
        .nth(1)
        .unwrap_or_else(|| panic!("signatur fehlt: {signatur}"));
    let ende = rest
        .find("\n}\n")
        .unwrap_or_else(|| panic!("rumpf-ende fehlt: {signatur}"));
    &rest[..ende]
}

mod funktion_body_tests {
    use super::funktion_body;

    #[test]
    fn schneidet_bis_zur_schliessenden_klammer() {
        let source = "fn a() {\n    eins();\n}\nfn b() {\n    zwei();\n}\n";
        assert_eq!(funktion_body(source, "fn a() {"), "\n    eins();");
    }

    /// Ohne Signatur ist der Schnitt ein harter Fehler, kein leerer Rumpf.
    #[test]
    #[should_panic(expected = "signatur fehlt")]
    fn panikt_ohne_signatur() {
        let _ = funktion_body("fn a() {\n}\n", "fn fehlt(");
    }
}

// ---- Wire-Vertrag ohne serde_json ----
//
// Der Serializer bildet `bool` als `Number(1/0)` ab. Gepinnt werden
// Präsenz und Wert der Felder, nicht der JSON-Typ; ein eigenes Crate für
// den Test wäre unverhältnismäßig. Er stand vorher in `measure_tests.rs`
// und wird seit FR-8 von den delete-inspect-Tests mitgenutzt.
// Seit F2 unterstützt er auch Maps (BTreeMap-Mappings und intern getaggte
// Enum-Varianten); Integer-Schlüssel werden wie in JSON zu Dezimal-Strings.
#[derive(Debug, PartialEq)]
pub(super) enum WireValue {
    Object(Vec<(String, WireValue)>),
    String(String),
    Number(u64),
    Null,
}

#[derive(Debug)]
pub(super) struct WireError(String);

impl std::fmt::Display for WireError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for WireError {}

impl ser::Error for WireError {
    fn custom<T: std::fmt::Display>(message: T) -> Self {
        Self(message.to_string())
    }
}

pub(super) struct WireSerializer;

pub(super) struct WireStruct {
    fields: Vec<(String, WireValue)>,
}

/// Map-Sammler des Wire-Vertrags: sammelt (Schlüssel, Wert)-Paare in der
/// Einfügereihenfolge. Vergleiche, die auf Reihenfolge bestehen, sortieren
/// die Felder im Test.
pub(super) struct WireMap {
    entries: Vec<(String, WireValue)>,
    pending_key: Option<String>,
}

impl SerializeMap for WireMap {
    type Ok = WireValue;
    type Error = WireError;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        let key = match key.serialize(WireSerializer)? {
            WireValue::String(text) => text,
            WireValue::Number(value) => value.to_string(),
            other => {
                return Err(WireError(format!(
                    "map key weder string noch zahl: {other:?}"
                )))
            }
        };
        self.pending_key = Some(key);
        Ok(())
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        let key = self
            .pending_key
            .take()
            .ok_or_else(|| WireError("map value ohne key".to_string()))?;
        self.entries.push((key, value.serialize(WireSerializer)?));
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        if self.pending_key.is_some() {
            return Err(WireError("map key ohne value".to_string()));
        }
        Ok(WireValue::Object(self.entries))
    }
}

impl SerializeStruct for WireStruct {
    type Ok = WireValue;
    type Error = WireError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.fields
            .push((key.to_string(), value.serialize(WireSerializer)?));
        Ok(())
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Object(self.fields))
    }
}

impl Serializer for WireSerializer {
    type Ok = WireValue;
    type Error = WireError;
    type SerializeSeq = Impossible<Self::Ok, Self::Error>;
    type SerializeTuple = Impossible<Self::Ok, Self::Error>;
    type SerializeTupleStruct = Impossible<Self::Ok, Self::Error>;
    type SerializeTupleVariant = Impossible<Self::Ok, Self::Error>;
    type SerializeMap = WireMap;
    type SerializeStruct = WireStruct;
    type SerializeStructVariant = Impossible<Self::Ok, Self::Error>;

    fn serialize_bool(self, value: bool) -> Result<Self::Ok, Self::Error> {
        if value {
            Ok(WireValue::Number(1))
        } else {
            Ok(WireValue::Number(0))
        }
    }

    fn serialize_i8(self, value: i8) -> Result<Self::Ok, Self::Error> {
        self.serialize_i64(value.into())
    }

    fn serialize_i16(self, value: i16) -> Result<Self::Ok, Self::Error> {
        self.serialize_i64(value.into())
    }

    fn serialize_i32(self, value: i32) -> Result<Self::Ok, Self::Error> {
        self.serialize_i64(value.into())
    }

    fn serialize_i64(self, value: i64) -> Result<Self::Ok, Self::Error> {
        u64::try_from(value)
            .map(WireValue::Number)
            .map_err(|_| WireError("negative number unsupported".to_string()))
    }

    fn serialize_u8(self, value: u8) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Number(value.into()))
    }

    fn serialize_u16(self, value: u16) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Number(value.into()))
    }

    fn serialize_u32(self, value: u32) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Number(value.into()))
    }

    fn serialize_u64(self, value: u64) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Number(value))
    }

    fn serialize_u128(self, value: u128) -> Result<Self::Ok, Self::Error> {
        u64::try_from(value)
            .map(WireValue::Number)
            .map_err(|_| WireError("u128 unsupported".to_string()))
    }

    fn serialize_i128(self, value: i128) -> Result<Self::Ok, Self::Error> {
        u64::try_from(value)
            .map(WireValue::Number)
            .map_err(|_| WireError("i128 unsupported".to_string()))
    }

    fn serialize_f32(self, _value: f32) -> Result<Self::Ok, Self::Error> {
        Err(WireError("float unsupported".to_string()))
    }

    fn serialize_f64(self, _value: f64) -> Result<Self::Ok, Self::Error> {
        Err(WireError("float unsupported".to_string()))
    }

    fn serialize_char(self, value: char) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::String(value.to_string()))
    }

    fn serialize_str(self, value: &str) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::String(value.to_string()))
    }

    fn serialize_bytes(self, _value: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(WireError("bytes unsupported".to_string()))
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Null)
    }

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Null)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Null)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Ok(WireValue::Object(vec![(
            "status".to_string(),
            WireValue::String(variant.to_string()),
        )]))
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        Err(WireError("newtype variant unsupported".to_string()))
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(WireError("sequence unsupported".to_string()))
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(WireError("tuple unsupported".to_string()))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(WireError("tuple struct unsupported".to_string()))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(WireError("tuple variant unsupported".to_string()))
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(WireMap {
            entries: Vec::new(),
            pending_key: None,
        })
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(WireStruct { fields: Vec::new() })
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(WireError("struct variant unsupported".to_string()))
    }
}

/// Der serializer bildet Unit-Varianten als `{"status": "<name>"}` ab (so
/// pinnt er `DirectorySize`); der serde-generierte Variantenname steht im
/// Wert. Für Enums ohne `status`-Tag ist das nur die form des tests —
/// gepinnt wird der name aus dem serde-Rename, nicht der JSON-typ.
pub(super) fn wire_unit_variant(value: WireValue) -> Option<String> {
    match value {
        WireValue::Object(fields) => match fields.into_iter().find(|(key, _)| key == "status") {
            Some((_, WireValue::String(name))) => Some(name),
            _ => None,
        },
        _ => None,
    }
}
