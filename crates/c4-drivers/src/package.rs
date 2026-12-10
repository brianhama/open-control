use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Copy, Debug)]
pub struct PackageLimits {
    pub max_archive_bytes: u64,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_entries: usize,
    pub max_xml_depth: usize,
}

impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 128 << 20,
            max_entry_bytes: 32 << 20,
            max_total_bytes: 128 << 20,
            max_entries: 4096,
            max_xml_depth: 128,
        }
    }
}

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("driver manifest or script is not UTF-8")]
    Utf8,
    #[error("invalid driver XML: {0}")]
    Xml(String),
    #[error("package limit exceeded: {0}")]
    Limit(&'static str),
    #[error("unsafe package entry: {0}")]
    UnsafePath(String),
    #[error("duplicate package entry: {0}")]
    Duplicate(String),
    #[error("driver.xml is missing")]
    MissingManifest,
    #[error("script is missing: {0}")]
    MissingScript(String),
    #[error("encrypted ZIP entries are not supported")]
    EncryptedZip,
    #[error("invalid ZIP archive: {0}")]
    InvalidArchive(&'static str),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Proxy {
    pub name: String,
    pub binding_id: Option<u32>,
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub kind: Option<String>,
    pub default: String,
    pub readonly: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriverMetadata {
    pub name: Option<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub version: Option<String>,
    pub control: Option<String>,
    pub driver: Option<String>,
    pub legacy_proxy: Option<String>,
    pub script_jit: bool,
    pub proxies: Vec<Proxy>,
    pub properties: Vec<Property>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Script {
    None,
    Embedded(String),
    File {
        path: String,
        source: String,
    },
    Encrypted {
        path: Option<String>,
        scheme: String,
    },
}

#[derive(Clone, Debug)]
pub struct DriverPackage {
    pub metadata: DriverMetadata,

    pub manifest_xml: String,
    /// ZIP resources stay in memory; the loader never extracts to disk.
    pub resources: BTreeMap<String, Vec<u8>>,
    pub script: Script,
}

fn checked_path(path: &str) -> Result<(), PackageError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':'))
    {
        return Err(PackageError::UnsafePath(path.to_owned()));
    }
    Ok(())
}

fn text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|n| n.has_tag_name(name))
        .map(|n| n.text().unwrap_or_default().trim().to_owned())
}

impl DriverPackage {
    pub fn load(path: impl AsRef<Path>, limits: PackageLimits) -> Result<Self, PackageError> {
        let path = path.as_ref();
        let file = File::open(path)?;
        if file.metadata()?.len() > limits.max_archive_bytes {
            return Err(PackageError::Limit("archive size"));
        }
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("c4z") | Some("zip") => Self::from_zip(file, limits),
            _ => {
                let mut bytes = Vec::new();
                file.take(limits.max_entry_bytes.saturating_add(1))
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > limits.max_entry_bytes {
                    return Err(PackageError::Limit("manifest size"));
                }
                let xml = String::from_utf8(bytes).map_err(|_| PackageError::Utf8)?;
                Self::from_xml(&xml, limits)
            }
        }
    }

    pub fn from_xml(xml: &str, limits: PackageLimits) -> Result<Self, PackageError> {
        Self::parse(xml.to_owned(), BTreeMap::new(), limits)
    }

    pub fn from_zip<R: Read + Seek>(
        mut reader: R,
        limits: PackageLimits,
    ) -> Result<Self, PackageError> {
        if reader.seek(SeekFrom::End(0))? > limits.max_archive_bytes {
            return Err(PackageError::Limit("archive size"));
        }
        reader.seek(SeekFrom::Start(0))?;
        let mut archive = zip::ZipArchive::new(reader)?;
        if archive.len() > limits.max_entries {
            return Err(PackageError::Limit("entry count"));
        }
        let mut resources = BTreeMap::new();
        let mut total = 0u64;
        for index in 0..archive.len() {
            let file = archive.by_index(index)?;
            let name = file.name().to_owned();
            checked_path(name.strip_suffix('/').unwrap_or(&name))?;
            if file.is_symlink() {
                return Err(PackageError::UnsafePath(name));
            }
            if file.encrypted() {
                return Err(PackageError::EncryptedZip);
            }
            if file.is_dir() {
                continue;
            }
            let declared_size = file.size();
            if declared_size > limits.max_entry_bytes {
                return Err(PackageError::Limit("entry size"));
            }
            total = total
                .checked_add(declared_size)
                .ok_or(PackageError::Limit("total size"))?;
            if total > limits.max_total_bytes {
                return Err(PackageError::Limit("total size"));
            }
            let mut data = Vec::new();
            file.take(limits.max_entry_bytes.saturating_add(1))
                .read_to_end(&mut data)?;
            if data.len() as u64 > limits.max_entry_bytes {
                return Err(PackageError::Limit("entry size"));
            }
            // ZIP's declared uncompressed size must agree with the decoder.
            if data.len() as u64 != declared_size {
                return Err(PackageError::InvalidArchive("entry size mismatch"));
            }
            if resources.insert(name.clone(), data).is_some() {
                return Err(PackageError::Duplicate(name));
            }
        }
        let xml = resources
            .get("driver.xml")
            .ok_or(PackageError::MissingManifest)?;
        let xml = std::str::from_utf8(xml)
            .map_err(|_| PackageError::Utf8)?
            .to_owned();
        Self::parse(xml, resources, limits)
    }

    fn parse(
        manifest_xml: String,
        resources: BTreeMap<String, Vec<u8>>,
        limits: PackageLimits,
    ) -> Result<Self, PackageError> {
        if manifest_xml.len() as u64 > limits.max_entry_bytes {
            return Err(PackageError::Limit("manifest size"));
        }
        let doc = roxmltree::Document::parse(&manifest_xml)
            .map_err(|e| PackageError::Xml(e.to_string()))?;
        let root = doc.root_element();
        if !root.has_tag_name("devicedata") {
            return Err(PackageError::Xml("root must be devicedata".into()));
        }
        if doc.descendants().any(|n| {
            n.ancestors()
                .take(limits.max_xml_depth.saturating_add(2))
                .count()
                > limits.max_xml_depth.saturating_add(1)
        }) {
            return Err(PackageError::Limit("XML depth"));
        }
        let config = root.children().find(|n| n.has_tag_name("config"));
        let proxies = root
            .children()
            .find(|n| n.has_tag_name("proxies"))
            .into_iter()
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("proxy"))
            .map(|n| Proxy {
                name: n.text().unwrap_or_default().trim().to_owned(),
                binding_id: n.attribute("proxybindingid").and_then(|s| s.parse().ok()),
                display_name: n.attribute("name").map(str::to_owned),
            })
            .collect();
        let properties = config
            .into_iter()
            .flat_map(|c| c.children())
            .filter(|n| n.has_tag_name("properties"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("property"))
            .map(|n| Property {
                name: text(n, "name").unwrap_or_default(),
                kind: text(n, "type"),
                default: text(n, "default").unwrap_or_default(),
                readonly: text(n, "readonly").is_some_and(|s| s.eq_ignore_ascii_case("true")),
            })
            .collect();
        let script_node = config.and_then(|c| c.children().find(|n| n.has_tag_name("script")));
        let metadata = DriverMetadata {
            name: text(root, "name"),
            manufacturer: text(root, "manufacturer"),
            model: text(root, "model"),
            version: text(root, "version"),
            control: text(root, "control"),
            driver: text(root, "driver"),
            legacy_proxy: text(root, "proxy"),

            script_jit: script_node.is_some_and(|n| {
                n.attribute("jit")
                    .and_then(|s| s.as_bytes().first())
                    .is_some_and(|c| matches!(c, b'1' | b't' | b'T' | b'y' | b'Y'))
            }),
            proxies,
            properties,
        };
        let script = if let Some(n) = script_node {
            let path = n.attribute("file").map(str::to_owned);
            if let Some(p) = &path {
                checked_path(p)?;
            }
            if let Some(scheme) = n
                .attribute("encryption")
                .filter(|v| *v != "0" && !v.is_empty())
            {
                Script::Encrypted {
                    path,
                    scheme: scheme.to_owned(),
                }
            } else if let Some(path) = path {
                if let Some(bytes) = resources.get(&path) {
                    Script::File {
                        path,
                        source: std::str::from_utf8(bytes)
                            .map_err(|_| PackageError::Utf8)?
                            .to_owned(),
                    }
                } else if resources.contains_key(&format!("{path}.encrypted")) {
                    Script::Encrypted {
                        path: Some(path),
                        scheme: "unspecified".into(),
                    }
                } else {
                    return Err(PackageError::MissingScript(path));
                }
            } else {
                // Concatenate XML text/CDATA segments without stripping Lua whitespace.
                Script::Embedded(
                    n.children()
                        .filter(|c| c.is_text())
                        .filter_map(|c| c.text())
                        .collect(),
                )
            }
        } else {
            Script::None
        };
        Ok(Self {
            metadata,
            manifest_xml,
            resources,
            script,
        })
    }

    pub fn script_source(&self) -> Option<&str> {
        match &self.script {
            Script::Embedded(s) | Script::File { source: s, .. } => Some(s),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_legacy_cdata_and_preserves_unknown_fields() {
        let xml = "<devicedata><name>A &amp; B</name><future x='1'/><config><script><![CDATA[function OnDriverInit() end]]></script></config></devicedata>";
        let p = DriverPackage::from_xml(xml, PackageLimits::default()).unwrap();
        assert_eq!(p.metadata.name.as_deref(), Some("A & B"));
        assert_eq!(p.script_source(), Some("function OnDriverInit() end"));
        assert_eq!(p.manifest_xml, xml);
    }

    #[test]
    fn jit_attribute_matches_original_pugixml_first_byte_boolean() {
        for value in ["1", "true", "True", "t", "yes", "Y", "1anything"] {
            let xml = format!(
                "<devicedata><config><script jit='{value}'>return</script></config></devicedata>"
            );
            assert!(
                DriverPackage::from_xml(&xml, PackageLimits::default())
                    .unwrap()
                    .metadata
                    .script_jit
            );
        }
        for value in ["", "0", "false", "False", "no", " true", "2"] {
            let xml = format!(
                "<devicedata><config><script jit='{value}'>return</script></config></devicedata>"
            );
            assert!(
                !DriverPackage::from_xml(&xml, PackageLimits::default())
                    .unwrap()
                    .metadata
                    .script_jit
            );
        }
    }

    #[test]
    fn loads_deflated_c4z_and_marks_encrypted_code() {
        let xml =
            b"<devicedata><config><script file='driver.lua' encryption='2'/></config></devicedata>";
        let bytes = archive(&[("driver.xml", xml), ("driver.lua.encrypted", b"opaque")]);
        let p = DriverPackage::from_zip(Cursor::new(bytes), PackageLimits::default()).unwrap();
        assert!(matches!(p.script, Script::Encrypted { scheme, .. } if scheme == "2"));
    }

    #[test]
    fn rejects_traversal_and_bombs() {
        let bad = archive(&[("../driver.xml", b"x")]);
        assert!(matches!(
            DriverPackage::from_zip(Cursor::new(bad), PackageLimits::default()),
            Err(PackageError::UnsafePath(_))
        ));
        let large = archive(&[("driver.xml", &[b'x'; 50])]);
        let limits = PackageLimits {
            max_entry_bytes: 25,
            ..PackageLimits::default()
        };
        assert!(matches!(
            DriverPackage::from_zip(Cursor::new(large), limits),
            Err(PackageError::Limit(_))
        ));
        assert!(checked_path("C:/driver.lua").is_err());
        assert!(checked_path("a\\..\\driver.lua").is_err());
    }

    #[test]
    fn rejects_external_entities_and_deep_xml() {
        assert!(DriverPackage::from_xml("<!DOCTYPE x [<!ENTITY e SYSTEM 'file:///etc/passwd'>]><devicedata>&e;</devicedata>", PackageLimits::default()).is_err());
        let limits = PackageLimits {
            max_xml_depth: 2,
            ..PackageLimits::default()
        };
        assert!(
            DriverPackage::from_xml("<devicedata><a><b><c/></b></a></devicedata>", limits).is_err()
        );
    }
}
