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
) -> Result<Vec<VendoredCrate>, String> {
    let lock_path = directory.join("Cargo.lock");
    if dependencies.is_empty() {
        return Ok(Vec::new());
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
    Ok(vendored)
}

/// Verifies a vendored crate against its `.cargo-checksum.json` and the
/// locked checksum, and returns its content digest.
fn vendored_digest(directory: &Path, locked: &str) -> Result<String, String> {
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
    }
}
