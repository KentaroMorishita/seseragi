//! Rust providers of the root package's direct dependencies (spec 15.56,
//! 15.60): their candidates for native provider resolution and the crates a
//! native build links.
use super::native_cargo::ProviderCrate;
use seseragi_driver::{
    CandidateVisibility, ProviderCandidate, ProviderContract, ProviderManifest,
    ProviderPackageMetadata,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The services an external Rust provider can implement so far: the program
/// calls them through generated glue (spec 15.58).
const SUPPORTED_SERVICES: &[&str] = &[
    "std/clock::Clock",
    "std/entropy::Entropy",
    "std/random::Random",
    "std/child-process::ChildProcesses",
    "std/fs::FileSystem",
    "std/time::TimeZones",
    "std/http::HttpClient",
    "std/websocket::WebSocketClient",
    "std/http/server::HttpServer",
    "std/websocket/server::WebSocketServer",
    "seseragi/sqlite::Sqlite",
    "seseragi/postgres::Postgres",
];

/// A direct dependency's Rust provider.
#[derive(Clone, Debug)]
pub(crate) struct ExternalProvider {
    pub(crate) candidate: ProviderCandidate,
    /// The Contract version the toolchain requires for the service.
    pub(crate) required: seseragi_driver::ContractVersion,
    pub(crate) linked: ProviderCrate,
    /// The library name the program refers to the crate by.
    pub(crate) library: String,
}

/// Reads the Rust provider artifacts of the root package's direct
/// dependencies. TypeScript providers there are not native candidates
/// (spec 15.54); a transitive dependency's providers are not candidates at
/// all (spec 15.11).
pub(crate) fn load(
    project: &seseragi_project::LoadedLocalProject,
    lock: &[seseragi_project::LockPackage],
) -> Result<Vec<ExternalProvider>, String> {
    let packages = project.packages();
    // A package that two dependency keys name is one candidate.
    let direct = packages
        .graph()
        .dependencies_for(packages.root())
        .unwrap_or_default()
        .into_iter()
        .map(|(_, identity)| identity)
        .collect::<std::collections::BTreeSet<_>>();
    let mut providers = Vec::new();
    for identity in direct {
        let Some(package) = packages.package(&identity) else {
            continue;
        };
        for artifact in &package.manifest().provider_artifacts {
            let path = package.root().join(artifact.as_str());
            let raw = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let manifest = ProviderManifest::from_json(&raw).map_err(|error| {
                format!("{}: invalid provider manifest: {error}", path.display())
            })?;
            if manifest.backend.family != "rust" {
                continue;
            }
            if !SUPPORTED_SERVICES.contains(&manifest.service.as_str()) {
                return Err(format!(
                    "{}: SES-RUST-0001: native programs call external Rust providers only for {} so far; {} implements {}",
                    path.display(),
                    SUPPORTED_SERVICES.join(", "),
                    manifest.identity,
                    manifest.service
                ));
            }
            let mut contract = seseragi_runtime::native_contract_artifact(&manifest.service)
                .ok_or_else(|| format!("native catalog has no Contract for {}", manifest.service))
                .and_then(|artifact| {
                    ProviderContract::from_json(artifact).map_err(|error| error.to_string())
                })?;
            // The candidate carries the Contract version it declares, so the
            // compatibility filter (spec 15.12) admits a newer minor and
            // rejects another major as a candidate instead of invalidating
            // the whole catalog.
            let required = contract.version;
            contract.version = manifest.contract_version;
            let crate_path = manifest.entry.crate_path.clone().unwrap_or_default();
            let directory = package.root().join(&crate_path);
            let checked = check_crate(&directory, &manifest.identity)?;
            let locked = lock
                .iter()
                .find(|locked| {
                    locked.name.as_str() == identity.name().as_str()
                        && locked.version == *identity.version()
                })
                .ok_or_else(|| {
                    format!(
                        "SES-K0102: seseragi.lock has no entry for {}; run `seseragi lock update` explicitly",
                        identity.name().as_str()
                    )
                })?;
            providers.push(ExternalProvider {
                candidate: ProviderCandidate {
                    manifest,
                    contract,
                    visibility: CandidateVisibility::RootDirectDependency,
                    package: ProviderPackageMetadata {
                        version: identity.version().to_string(),
                        source_identity: locked.id.clone(),
                        content_digest: locked.content_digest.clone(),
                    },
                    artifact_digest: format!("sha256:{:x}", Sha256::digest(raw.as_bytes())),
                    host_packages: Vec::new(),
                },
                required,
                linked: ProviderCrate {
                    library: checked.library.clone(),
                    package: checked.package,
                    directory,
                    vendor: checked.vendor,
                },
                library: checked.library,
            });
        }
    }
    Ok(providers)
}

/// A provider crate that passed the checks before Cargo runs.
struct CheckedCrate {
    package: String,
    library: String,
    vendor: super::native_provider_vendor::ProviderVendor,
}

/// The bridge of each `foreign` block, by declaring Core module and specifier.
pub(crate) type ForeignBridges =
    std::collections::BTreeMap<(String, String), seseragi_backend_rust::NativeForeignBridge>;

/// The native bridges of the project's `foreign` blocks (spec 7.16): each
/// package's `[foreign.native]` crate, checked like a provider crate, and the
/// crate function of each specifier, for every module of that package.
pub(crate) fn foreign_bridges(
    project: &seseragi_project::LoadedLocalProject,
) -> Result<(ForeignBridges, Vec<ProviderCrate>), String> {
    let packages = project.packages();
    let mut bridges = std::collections::BTreeMap::new();
    let mut crates = Vec::new();
    let mut libraries = std::collections::BTreeMap::new();
    for (identity, _) in project.modules() {
        let Some(package) = packages.package(identity.package()) else {
            continue;
        };
        let Some(native) = &package.manifest().foreign_native else {
            continue;
        };
        let name = identity.package().name().as_str().to_owned();
        if !libraries.contains_key(&name) {
            let directory = package.root().join(native.crate_path.as_str());
            let checked = check_crate(&directory, &format!("{name} foreign.native"))?;
            libraries.insert(name.clone(), checked.library);
            crates.push(ProviderCrate {
                package: checked.package,
                library: libraries[&name].clone(),
                directory,
                vendor: checked.vendor,
            });
        }
        let module = seseragi_project::logical_module_id(identity);
        for (specifier, export) in &native.modules {
            bridges.insert(
                (module.clone(), specifier.clone()),
                seseragi_backend_rust::NativeForeignBridge {
                    package: name.clone(),
                    crate_name: libraries[&name].clone(),
                    export: export.clone(),
                },
            );
        }
    }
    Ok((bridges, crates))
}

/// Checks a provider crate before Cargo runs (spec 15.60, 15.61): it
/// depends on `seseragi-provider-abi` with the ABI major, on no other
/// Seseragi crate, and otherwise only on crates.io crates it vendors.
fn check_crate(directory: &Path, identity: &str) -> Result<CheckedCrate, String> {
    let manifest_path: PathBuf = directory.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?
        .parse::<toml::Table>()
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    let abi_mismatch = |reason: &str| {
        format!(
            "{}: SES-K0205 provider.abi-mismatch: {identity} {reason}\n  target: native-process",
            manifest_path.display()
        )
    };
    let package = manifest
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| abi_mismatch("has no package name"))?
        .to_owned();
    let library = manifest
        .get("lib")
        .and_then(|lib| lib.get("name"))
        .and_then(toml::Value::as_str)
        .map_or_else(|| package.replace('-', "_"), str::to_owned);
    let dependencies = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_default();
    let abi = dependencies
        .get("seseragi-provider-abi")
        .ok_or_else(|| abi_mismatch("does not depend on seseragi-provider-abi"))?;
    // Only a version requirement, which resolves to the toolchain's copy; a
    // path, git, or other registry would build a second, different crate.
    if abi.as_table().is_some_and(|table| {
        table
            .keys()
            .any(|key| !["version", "default-features", "features"].contains(&key.as_str()))
    }) {
        return Err(abi_mismatch(
            "must depend on seseragi-provider-abi by version only",
        ));
    }
    let requirement = abi
        .as_str()
        .or_else(|| abi.get("version").and_then(toml::Value::as_str))
        .ok_or_else(|| abi_mismatch("needs a version requirement on seseragi-provider-abi"))?;
    let bundled = semver::Version::parse(seseragi_backend_rust::provider_abi_source::VERSION)
        .expect("the bundled provider ABI version is valid");
    let admitted = semver::VersionReq::parse(requirement)
        .is_ok_and(|requirement| requirement.matches(&bundled));
    if !admitted {
        return Err(abi_mismatch(&format!(
            "requires seseragi-provider-abi {requirement}, but the toolchain provides ABI major 1"
        )));
    }
    // Every other dependency table counts too, including target-specific
    // ones; only the top-level `[dependencies]` names the ABI crate.
    let mut tables = vec![(dependencies.clone(), true)];
    if let Some(table) = manifest
        .get("build-dependencies")
        .and_then(toml::Value::as_table)
    {
        tables.push((table.clone(), false));
    }
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            for name in ["dependencies", "build-dependencies"] {
                if let Some(table) = target.get(name).and_then(toml::Value::as_table) {
                    tables.push((table.clone(), false));
                }
            }
        }
    }
    let mut registry = std::collections::BTreeSet::new();
    for (table, admits_abi) in tables {
        for (name, entry) in &table {
            if admits_abi && name == "seseragi-provider-abi" {
                continue;
            }
            if name.starts_with("seseragi") {
                return Err(abi_mismatch(&format!(
                    "depends on {name} outside its [dependencies] entry on seseragi-provider-abi"
                )));
            }
            // Any other crate comes from crates.io through vendor/ (spec 15.61).
            let crate_name =
                super::native_provider_vendor::registry_dependency(name, entry).map_err(|reason| {
                    format!(
                        "{}: SES-K0206 provider.runtime-feature-mismatch: {identity} {reason}; provider crates use only vendored crates.io dependencies\n  target: native-process",
                        manifest_path.display()
                    )
                })?;
            if crate_name.starts_with("seseragi") {
                return Err(abi_mismatch(&format!(
                    "depends on {crate_name} outside its [dependencies] entry on seseragi-provider-abi"
                )));
            }
            registry.insert(crate_name);
        }
    }
    let vendor = super::native_provider_vendor::check(directory, &package, identity, &registry)?;
    Ok(CheckedCrate {
        package,
        library,
        vendor,
    })
}
