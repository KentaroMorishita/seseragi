//! The external crates a Rust provider vendors (spec 15.61): checked before
//! Cargo runs, then merged into one source replacement for the build.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The only source a provider's `Cargo.lock` may name.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
/// The crate the toolchain provides itself (spec 15.60).
const ABI_CRATE: &str = "seseragi-provider-abi";

/// A crate a provider ships under `vendor/<name>-<version>/`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VendoredCrate {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) directory: PathBuf,
    /// Covers the file checksums and the package checksum.
    pub(crate) digest: String,
    /// The provider identity that ships it, for diagnostics.
    pub(crate) provider: String,
}

/// What a provider vendors: its crates and its `Cargo.lock`, which the
/// build follows (spec 15.61).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ProviderVendor {
    pub(crate) crates: Vec<VendoredCrate>,
    /// The `Cargo.lock` packages other than the ABI crate.
    pub(crate) lock: Vec<toml::Table>,
}

/// Why a provider's crates cannot be built (spec 15.14
/// `provider.runtime-feature-mismatch`).
fn mismatch(path: &Path, identity: &str, reason: &str) -> String {
    format!(
        "{}: SES-K0206 provider.runtime-feature-mismatch: {identity} {reason}\n  target: native-process",
        path.display()
    )
}

/// The crates.io name a dependency entry refers to, or why it is not a
/// vendorable crates.io dependency.
pub(crate) fn registry_dependency(key: &str, entry: &toml::Value) -> Result<String, String> {
    match entry {
        toml::Value::String(_) => Ok(key.to_owned()),
        toml::Value::Table(table) => {
            if table.contains_key("git") {
                return Err(format!("depends on {key} from git"));
            }
            if table.contains_key("path") {
                return Err(format!("depends on {key} by path"));
            }
            if let Some(key) = table.keys().find(|key| {
                ![
                    "version",
                    "features",
                    "default-features",
                    "optional",
                    "package",
                ]
                .contains(&key.as_str())
            }) {
                return Err(format!("uses the dependency key `{key}`"));
            }
            if !table.contains_key("version") {
                return Err(format!("depends on {key} without a version"));
            }
            Ok(table
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key)
                .to_owned())
        }
        _ => Err(format!("has an invalid dependency entry for {key}")),
    }
}

/// Checks the crate's `Cargo.lock` and `vendor/` against the crates.io
/// dependencies it declares, and returns the vendored crates the build uses.
pub(crate) fn check(
    directory: &Path,
    package: &str,
    identity: &str,
    dependencies: &BTreeSet<String>,
) -> Result<ProviderVendor, String> {
    let lock_path = directory.join("Cargo.lock");
    if dependencies.is_empty() {
        return Ok(ProviderVendor::default());
    }
    let raw = std::fs::read_to_string(&lock_path).map_err(|_| {
        mismatch(
            &lock_path,
            identity,
            "has crates.io dependencies but no Cargo.lock that pins them",
        )
    })?;
    let lock = raw.parse::<toml::Table>().map_err(|error| {
        mismatch(
            &lock_path,
            identity,
            &format!("has an invalid Cargo.lock: {error}"),
        )
    })?;
    let packages = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut vendored = Vec::new();
    let mut locked = Vec::new();
    let mut locked_names = BTreeSet::new();
    for entry in &packages {
        let field = |key: &str| entry.get(key).and_then(toml::Value::as_str);
        let (Some(name), Some(version)) = (field("name"), field("version")) else {
            return Err(mismatch(
                &lock_path,
                identity,
                "has a Cargo.lock package without a name or version",
            ));
        };
        if name == ABI_CRATE {
            continue;
        }
        if let Some(table) = entry.as_table() {
            locked.push(table.clone());
        }
        let Some(source) = field("source") else {
            if name == package {
                continue;
            }
            return Err(mismatch(
                &lock_path,
                identity,
                &format!("locks {name} {version} as a path dependency"),
            ));
        };
        if source != CRATES_IO {
            return Err(mismatch(
                &lock_path,
                identity,
                &format!("locks {name} {version} from {source}; only crates.io is supported"),
            ));
        }
        let checksum = field("checksum").ok_or_else(|| {
            mismatch(
                &lock_path,
                identity,
                &format!("locks {name} {version} without a checksum"),
            )
        })?;
        let crate_directory = directory.join("vendor").join(format!("{name}-{version}"));
        let digest = vendored_digest(&crate_directory, checksum).map_err(|reason| {
            mismatch(
                &crate_directory,
                identity,
                &format!("vendors {name} {version}: {reason}"),
            )
        })?;
        locked_names.insert(name.to_owned());
        vendored.push(VendoredCrate {
            name: name.to_owned(),
            version: version.to_owned(),
            directory: crate_directory,
            digest,
            provider: identity.to_owned(),
        });
    }
    if let Some(missing) = dependencies
        .iter()
        .find(|name| !locked_names.contains(*name))
    {
        return Err(mismatch(
            &lock_path,
            identity,
            &format!("depends on {missing}, which its Cargo.lock does not pin"),
        ));
    }
    Ok(ProviderVendor {
        crates: vendored,
        lock: locked,
    })
}

/// The `Cargo.lock` the build starts from: the selected providers' locked
/// packages, so Cargo keeps their resolutions instead of choosing afresh
/// among the vendored versions.
pub(crate) fn seed_lock<'a>(
    vendors: impl IntoIterator<Item = &'a ProviderVendor>,
    abi_version: &str,
) -> String {
    // The ABI crate is a path package in the build. Without its entry the
    // providers' entries name a missing package and Cargo drops them.
    let abi = toml::Table::from_iter([
        ("name".to_owned(), toml::Value::String(ABI_CRATE.to_owned())),
        (
            "version".to_owned(),
            toml::Value::String(abi_version.to_owned()),
        ),
    ]);
    let mut seen = BTreeSet::new();
    let mut packages = vec![toml::Value::Table(abi)];
    for vendor in vendors {
        for package in &vendor.lock {
            let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
            if seen.insert((field("name"), field("version"), field("source"))) {
                packages.push(toml::Value::Table(package.clone()));
            }
        }
    }
    let lock = toml::Table::from_iter([
        ("version".to_owned(), toml::Value::Integer(4)),
        ("package".to_owned(), toml::Value::Array(packages)),
    ]);
    toml::to_string(&lock).expect("a Cargo.lock table serializes")
}

/// Each package's dependencies as (name, version), without the ABI crate.
type Edges = BTreeMap<(String, String), BTreeSet<(String, String)>>;

fn edges(packages: &[toml::Table]) -> Edges {
    let field = |package: &toml::Table, key: &str| {
        package
            .get(key)
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut versions = BTreeMap::<String, Vec<String>>::new();
    for package in packages {
        versions
            .entry(field(package, "name"))
            .or_default()
            .push(field(package, "version"));
    }
    let mut edges = Edges::new();
    for package in packages {
        let name = field(package, "name");
        if name == ABI_CRATE {
            continue;
        }
        let dependencies = package
            .get("dependencies")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .filter_map(|dependency| {
                // `name`, `name version`, or `name version (source)`.
                let mut parts = dependency.split_whitespace();
                let name = parts.next()?.to_owned();
                if name == ABI_CRATE {
                    return None;
                }
                let version = parts.next().map(str::to_owned).or_else(|| {
                    versions
                        .get(&name)
                        .filter(|versions| versions.len() == 1)
                        .map(|versions| versions[0].clone())
                })?;
                Some((name, version))
            })
            .collect::<BTreeSet<_>>();
        edges
            .entry((name, field(package, "version")))
            .or_default()
            .extend(dependencies);
    }
    edges
}

/// Checks that the build resolved every package a provider locked to the
/// dependencies its `Cargo.lock` names. A package may lose dependencies the
/// build does not use, such as the provider's dev-dependencies, but gains
/// none.
pub(crate) fn verify<'a>(
    build_lock: &str,
    vendors: impl IntoIterator<Item = &'a ProviderVendor>,
) -> Result<(), String> {
    let build = build_lock
        .parse::<toml::Table>()
        .map_err(|error| format!("native build Cargo.lock is invalid: {error}"))?;
    let build = build
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .cloned()
        .collect::<Vec<_>>();
    let mut expected = Edges::new();
    for vendor in vendors {
        for (package, dependencies) in edges(&vendor.lock) {
            expected.entry(package).or_default().extend(dependencies);
        }
    }
    for (package, dependencies) in edges(&build) {
        let Some(locked) = expected.get(&package) else {
            continue;
        };
        if let Some((name, version)) = dependencies
            .iter()
            .find(|dependency| !locked.contains(*dependency))
        {
            return Err(format!(
                "SES-K0206 provider.runtime-feature-mismatch: the build resolves {} {} to {name} {version}, which no provider's Cargo.lock names for it\n  target: native-process",
                package.0, package.1
            ));
        }
    }
    Ok(())
}

/// Verifies a vendored crate against its `.cargo-checksum.json` and the
/// locked checksum, and returns its content digest.
pub(super) fn vendored_digest(directory: &Path, locked: &str) -> Result<String, String> {
    let checksum_path = directory.join(".cargo-checksum.json");
    let raw = std::fs::read_to_string(&checksum_path)
        .map_err(|_| "the crate or its .cargo-checksum.json is not in vendor/".to_owned())?;
    let document: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|error| format!("invalid .cargo-checksum.json: {error}"))?;
    if document["package"].as_str() != Some(locked) {
        return Err("its package checksum differs from Cargo.lock".into());
    }
    let files = document["files"]
        .as_object()
        .ok_or(".cargo-checksum.json has no files")?;
    let mut digest = Sha256::new();
    digest.update(locked.as_bytes());
    // Every file the build copies must be covered, or two crates with
    // different content could share a digest.
    for path in crate_files(directory)? {
        if path != ".cargo-checksum.json" && !files.contains_key(&path) {
            return Err(format!("{path} is not listed in .cargo-checksum.json"));
        }
    }
    let sorted = files.iter().collect::<BTreeMap<_, _>>();
    for (path, expected) in sorted {
        let expected = expected.as_str().ok_or("a file checksum is not a string")?;
        if path.starts_with('/') || path.split(['/', '\\']).any(|segment| segment == "..") {
            return Err(format!("{path} is outside the crate"));
        }
        let bytes =
            std::fs::read(directory.join(path)).map_err(|_| format!("{path} is missing"))?;
        if format!("{:x}", Sha256::digest(&bytes)) != expected {
            return Err(format!("{path} does not match its checksum"));
        }
        digest.update((path.len() as u64).to_be_bytes());
        digest.update(path.as_bytes());
        digest.update(expected.as_bytes());
    }
    Ok(format!("sha256:{:x}", digest.finalize()))
}

/// The crate's files as `/`-separated relative paths. A symlink is
/// rejected, since the build would copy what it points to.
fn crate_files(directory: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    let mut pending = vec![(directory.to_owned(), String::new())];
    while let Some((path, prefix)) = pending.pop() {
        let entries = std::fs::read_dir(&path).map_err(|error| format!("{prefix}: {error}"))?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_symlink() {
                return Err(format!("{relative} is a symlink"));
            } else if kind.is_dir() {
                pending.push((entry.path(), relative));
            } else {
                files.push(relative);
            }
        }
    }
    Ok(files)
}

/// Merges the vendored crates of the selected providers. A crate that two
/// providers ship with different content stops the build.
pub(crate) fn merge<'a>(
    crates: impl IntoIterator<Item = &'a VendoredCrate>,
) -> Result<Vec<&'a VendoredCrate>, String> {
    let mut merged = BTreeMap::<(&str, &str), &VendoredCrate>::new();
    for vendored in crates {
        let key = (vendored.name.as_str(), vendored.version.as_str());
        match merged.get(&key) {
            Some(first) if first.digest != vendored.digest => {
                return Err(format!(
                    "SES-K0206 provider.runtime-feature-mismatch: {} and {} vendor {} {} with different content\n  {}: {}\n  {}: {}\n  target: native-process",
                    first.provider,
                    vendored.provider,
                    vendored.name,
                    vendored.version,
                    first.provider,
                    first.digest,
                    vendored.provider,
                    vendored.digest
                ));
            }
            Some(_) => {}
            None => {
                merged.insert(key, vendored);
            }
        }
    }
    Ok(merged.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crate_at(root: &Path, provider: &str, body: &str) -> VendoredCrate {
        let directory = root.join("vendor/step-1.0.0");
        std::fs::create_dir_all(directory.join("src")).unwrap();
        std::fs::write(directory.join("src/lib.rs"), body).unwrap();
        let checksum = format!("{:x}", Sha256::digest(body.as_bytes()));
        std::fs::write(
            directory.join(".cargo-checksum.json"),
            format!(
                "{{\"files\":{{\"src/lib.rs\":\"{checksum}\"}},\"package\":\"{}\"}}",
                "0".repeat(64)
            ),
        )
        .unwrap();
        VendoredCrate {
            name: "step".into(),
            version: "1.0.0".into(),
            digest: vendored_digest(&directory, &"0".repeat(64)).unwrap(),
            directory,
            provider: provider.into(),
        }
    }

    #[test]
    fn merging_keeps_one_copy_and_rejects_different_content() {
        let scratch = tempfile::tempdir().unwrap();
        let first = crate_at(&scratch.path().join("a"), "acme/a#clock", "pub fn f() {}\n");
        let same = crate_at(&scratch.path().join("b"), "acme/b#clock", "pub fn f() {}\n");
        let other = crate_at(&scratch.path().join("c"), "acme/c#clock", "pub fn g() {}\n");
        assert_eq!(merge([&first, &same]).unwrap(), vec![&first]);
        let error = merge([&first, &other]).unwrap_err();
        assert!(error.contains("SES-K0206"), "{error}");
        assert!(
            error.contains(&first.digest) && error.contains(&other.digest),
            "{error}"
        );
    }

    fn lock(text: &str) -> Vec<toml::Table> {
        text.parse::<toml::Table>().unwrap()["package"]
            .as_array()
            .unwrap()
            .iter()
            .map(|package| package.as_table().unwrap().clone())
            .collect()
    }

    #[test]
    fn the_build_must_keep_the_locked_resolution() {
        let provider = ProviderVendor {
            crates: Vec::new(),
            lock: lock(
                r#"
[[package]]
name = "prov"
version = "0.1.0"
dependencies = ["helper", "seseragi-provider-abi", "step 1.0.0", "proptest"]

[[package]]
name = "helper"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["step 2.0.0"]

[[package]]
name = "step"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "step"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
            ),
        };
        let seed = seed_lock([&provider], "1.0.0");
        assert!(seed.starts_with("version = 4"), "{seed}");
        assert_eq!(lock(&seed)[1..], provider.lock[..]);
        let build = |prov: &str| {
            format!(
                "version = 4\n\n[[package]]\nname = \"seseragi-program\"\nversion = \"0.0.0\"\ndependencies = [\"prov\", \"seseragi-provider-abi\"]\n\n[[package]]\nname = \"seseragi-provider-abi\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"prov\"\nversion = \"0.1.0\"\ndependencies = [{prov}]\n\n[[package]]\nname = \"helper\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\"step 2.0.0\"]\n\n[[package]]\nname = \"step\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"step\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            )
        };
        verify(
            &build("\"helper\", \"seseragi-provider-abi\", \"step 1.0.0\""),
            [&provider],
        )
        .unwrap();
        let error = verify(
            &build("\"helper\", \"seseragi-provider-abi\", \"step 2.0.0\""),
            [&provider],
        )
        .unwrap_err();
        assert!(
            error.contains("SES-K0206") && error.contains("prov 0.1.0 to step 2.0.0"),
            "{error}"
        );
    }

    #[test]
    fn a_vendored_file_must_match_its_checksum() {
        let scratch = tempfile::tempdir().unwrap();
        let vendored = crate_at(scratch.path(), "acme/a#clock", "pub fn f() {}\n");
        std::fs::write(
            vendored.directory.join("src/lib.rs"),
            "pub fn changed() {}\n",
        )
        .unwrap();
        let error = vendored_digest(&vendored.directory, &"0".repeat(64)).unwrap_err();
        assert!(error.contains("does not match"), "{error}");
        let error = vendored_digest(&vendored.directory, &"1".repeat(64)).unwrap_err();
        assert!(error.contains("package checksum"), "{error}");
        let vendored = crate_at(&scratch.path().join("b"), "acme/b#clock", "pub fn f() {}\n");
        std::fs::write(vendored.directory.join("src/value.rs"), "123\n").unwrap();
        let error = vendored_digest(&vendored.directory, &"0".repeat(64)).unwrap_err();
        assert!(error.contains("src/value.rs is not listed"), "{error}");
    }
}
