//! The provider crates that a native Host Embedding carries (spec 11.14).
//!
//! Cargo reads neither patches nor vendored sources from a dependency, so
//! they become path dependencies of the generated crate, and the host's Cargo
//! resolves their crates.io dependencies. Their package names start with the
//! name of the generated crate: a lock file cannot hold two path packages of
//! one name, and a host can depend on several embeddings.
use super::native_cargo::ProviderCrate;
use std::path::Path;

const ABI: &str = "seseragi-provider-abi";

/// The directories in a provider's crate that belong to its own build.
const OWN_BUILD: [&str; 4] = [".cargo", ".git", "target", "vendor"];

/// The files under `crates/`, and the dependencies of the generated crate
/// `name` on them. Both are empty when the program links no provider crate.
#[derive(Default)]
pub(crate) struct EmbeddedCrates {
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) dependencies: String,
    pub(crate) warnings: Vec<String>,
}

impl EmbeddedCrates {
    /// `clients` adds the toolchain's HTTP and WebSocket clients.
    pub(crate) fn new(
        name: &str,
        clients: bool,
        external: &[(ProviderCrate, String)],
    ) -> Result<Self, String> {
        let mut crates = Self::default();
        if !clients && external.is_empty() {
            return Ok(crates);
        }
        let mut dependencies = toml::Table::new();
        crates.add(
            &mut dependencies,
            name,
            ABI,
            "seseragi_provider_abi",
            seseragi_backend_rust::provider_abi_source::MANIFEST,
        )?;
        for (path, source) in seseragi_backend_rust::provider_abi_source::FILES {
            crates.file(ABI, path, source.as_bytes());
        }
        if clients {
            let package = super::native_clients::PACKAGE;
            crates.add(
                &mut dependencies,
                name,
                package,
                super::native_clients::LIBRARY,
                &super::native_clients::host_manifest(),
            )?;
            for (path, source) in super::native_clients::sources() {
                crates.file(package, path, source.as_bytes());
            }
        }
        for (provider, library) in external {
            let manifest = provider.directory.join("Cargo.toml");
            let source = std::fs::read_to_string(&manifest)
                .map_err(|error| format!("{}: {error}", manifest.display()))?;
            crates.add(&mut dependencies, name, &provider.package, library, &source)?;
            crates.copy(&provider.package, &provider.directory)?;
        }
        crates.dependencies =
            toml::Table::from_iter([("dependencies".to_owned(), toml::Value::Table(dependencies))])
                .to_string();
        Ok(crates)
    }

    fn file(&mut self, package: &str, path: &str, content: &[u8]) {
        self.files
            .push((format!("crates/{package}/{path}"), content.to_vec()));
    }

    /// Writes the crate's manifest under its new name and adds it to
    /// `dependencies`. Its library keeps its name, so no source changes.
    fn add(
        &mut self,
        dependencies: &mut toml::Table,
        name: &str,
        package: &str,
        library: &str,
        manifest: &str,
    ) -> Result<(), String> {
        let mut manifest = manifest
            .parse::<toml::Table>()
            .map_err(|error| format!("{package}: {error}"))?;
        let renamed = format!("{name}-{package}");
        let own = table(&mut manifest, "package");
        own.insert("name".into(), renamed.clone().into());
        // Cargo admits one package for each `links` value.
        if let Some(links) = own.get("links").and_then(toml::Value::as_str) {
            self.warnings.push(format!(
                "the provider crate {package} has `links = \"{links}\"`, so a host cannot depend on another embedding or crate with the same value"
            ));
        }
        table(&mut manifest, "lib").insert("name".into(), library.into());
        // The crate is a part of the host's workspace, not the root of one.
        for own in ["workspace", "patch", "profile", "dev-dependencies"] {
            manifest.remove(own);
        }
        if package != ABI {
            let abi = table(&mut manifest, "dependencies")
                .entry(ABI)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            let mut entry = abi.as_table().cloned().unwrap_or_default();
            entry.remove("version");
            entry.insert("path".into(), format!("../{ABI}").into());
            entry.insert("package".into(), format!("{name}-{ABI}").into());
            *abi = toml::Value::Table(entry);
        }
        self.file(package, "Cargo.toml", manifest.to_string().as_bytes());
        let dependency = toml::Table::from_iter([
            ("path".to_owned(), format!("crates/{package}").into()),
            ("package".to_owned(), renamed.into()),
        ]);
        dependencies.insert(library.to_owned(), toml::Value::Table(dependency));
        Ok(())
    }

    fn copy(&mut self, package: &str, directory: &Path) -> Result<(), String> {
        let mut pending = vec![(directory.to_owned(), String::new())];
        while let Some((path, prefix)) = pending.pop() {
            let failed = |error: std::io::Error| format!("{}: {error}", path.display());
            let mut entries = std::fs::read_dir(&path)
                .and_then(Iterator::collect::<Result<Vec<_>, _>>)
                .map_err(failed)?;
            entries.sort_by_key(std::fs::DirEntry::file_name);
            for entry in entries {
                let file = entry.file_name();
                let file = file
                    .to_str()
                    .ok_or_else(|| format!("{}: a name is not UTF-8", path.display()))?;
                let relative = format!("{prefix}{file}");
                let kind = entry.file_type().map_err(failed)?;
                if kind.is_symlink() {
                    return Err(format!(
                        "{}: a provider crate in a native Host Embedding cannot have a symlink",
                        entry.path().display()
                    ));
                }
                if kind.is_dir() {
                    if !prefix.is_empty() || !OWN_BUILD.contains(&file) {
                        pending.push((entry.path(), format!("{relative}/")));
                    }
                } else if !["Cargo.toml", "Cargo.lock"].contains(&relative.as_str()) {
                    let content = std::fs::read(entry.path()).map_err(failed)?;
                    self.file(package, &relative, &content);
                }
            }
        }
        Ok(())
    }
}

fn table<'a>(manifest: &'a mut toml::Table, key: &str) -> &'a mut toml::Table {
    manifest
        .entry(key)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .expect("a checked manifest has a table here")
}
