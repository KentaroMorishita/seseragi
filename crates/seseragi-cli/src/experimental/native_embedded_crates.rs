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
        external: &[ProviderCrate],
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
        for provider in external {
            let manifest = provider.directory.join("Cargo.toml");
            let source = std::fs::read_to_string(&manifest)
                .map_err(|error| format!("{}: {error}", manifest.display()))?;
            crates.add(
                &mut dependencies,
                name,
                &provider.package,
                &provider.library,
                &source,
            )?;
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
        // Its workspace stays behind, so Cargo could not find the value.
        if let Some((key, _)) = own.iter().find(|(_, value)| inherits(value)) {
            return Err(format!(
                "the provider crate {package} takes `package.{key}` from a workspace; write the value in its Cargo.toml to use it in a native Host Embedding"
            ));
        }
        own.insert("name".into(), renamed.clone().into());
        // The host's workspace takes the crate in, and has no use for its
        // tests and programs, which may need the dev-dependencies.
        for target in ["bins", "tests", "benches", "examples"] {
            own.insert(format!("auto{target}"), false.into());
        }
        own.remove("default-run");
        // Cargo admits one package for each `links` value.
        if let Some(links) = own.get("links").and_then(toml::Value::as_str) {
            self.warnings.push(format!(
                "the provider crate {package} has `links = \"{links}\"`, so a host cannot depend on another embedding or crate with the same value"
            ));
        }
        let lib = table(&mut manifest, "lib");
        lib.insert("name".into(), library.into());
        for check in ["test", "doctest", "bench"] {
            lib.insert(check.into(), false.into());
        }
        for own in [
            "workspace",
            "patch",
            "profile",
            "dev-dependencies",
            "bin",
            "test",
            "bench",
            "example",
        ] {
            manifest.remove(own);
        }
        if manifest.get("lints").is_some_and(inherits) {
            manifest.remove("lints");
        }
        let targets = manifest
            .get_mut("target")
            .and_then(toml::Value::as_table_mut);
        for (_, target) in targets.into_iter().flatten() {
            if let Some(target) = target.as_table_mut() {
                target.remove("dev-dependencies");
            }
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
        let same_package = dependencies
            .values()
            .any(|other| other.get("path") == dependency.get("path"));
        if same_package || dependencies.contains_key(library) {
            return Err(format!(
                "a native Host Embedding cannot use two Rust crates named {}; rename one of them",
                if same_package { package } else { library }
            ));
        }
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

fn inherits(value: &toml::Value) -> bool {
    value.get("workspace").and_then(toml::Value::as_bool) == Some(true)
}

fn table<'a>(manifest: &'a mut toml::Table, key: &str) -> &'a mut toml::Table {
    manifest
        .entry(key)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .expect("a checked manifest has a table here")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(manifest: &str) -> Result<toml::Table, String> {
        let mut crates = EmbeddedCrates::default();
        crates.add(
            &mut toml::Table::new(),
            "seseragi-acme_app",
            "provider",
            "provider",
            manifest,
        )?;
        let written = String::from_utf8(crates.files.remove(0).1).unwrap();
        Ok(written.parse().unwrap())
    }

    #[test]
    fn a_provider_crate_leaves_its_own_workspace_and_tests() {
        let written = add(
            "[package]\nname = \"provider\"\nedition = \"2021\"\n[lints]\nworkspace = true\n[dependencies]\nseseragi-provider-abi = \"1\"\n[dev-dependencies]\nhelper = \"1\"\n[target.'cfg(unix)'.dev-dependencies]\nhelper = \"1\"\n[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n[[test]]\nname = \"a\"\n[workspace]\n",
        )
        .unwrap();
        for gone in ["lints", "dev-dependencies", "test", "workspace"] {
            assert!(!written.contains_key(gone), "{gone}");
        }
        assert_eq!(
            written["package"]["name"].as_str(),
            Some("seseragi-acme_app-provider")
        );
        assert_eq!(written["package"]["autotests"].as_bool(), Some(false));
        assert_eq!(written["lib"]["test"].as_bool(), Some(false));
        let target = written["target"]["cfg(unix)"].as_table().unwrap();
        assert_eq!(target.keys().collect::<Vec<_>>(), ["dependencies"]);
    }

    #[test]
    fn a_provider_crate_cannot_take_values_from_a_workspace() {
        let error = add("[package]\nname = \"provider\"\nedition.workspace = true\n").unwrap_err();
        assert!(
            error.contains("`package.edition` from a workspace"),
            "{error}"
        );
    }
}
