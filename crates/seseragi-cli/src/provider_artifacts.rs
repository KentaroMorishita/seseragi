//! Provider artifacts of the root package's direct dependencies (spec 15.11).
//! Both backends read all of them, so a broken artifact stops every build,
//! whether or not the program selects that provider.
use seseragi_driver::{
    CandidateVisibility, CompiledLocalProject, ForeignHostDirectory, ProjectProviderConfiguration,
    ProjectProviderDiagnostic, ProviderCandidate, ProviderManifest, ProviderPackageMetadata,
    ResolvedHostPackage,
};
use seseragi_project::{LoadedLocalProject, LocalPackageManifest, PackageIdentity};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
};

const RUNTIME_PACKAGE: &str = "@seseragi/runtime";

pub(crate) struct ProviderArtifact<'a> {
    pub(crate) identity: PackageIdentity,
    pub(crate) package: &'a LocalPackageManifest,
    pub(crate) path: PathBuf,
    pub(crate) digest: String,
    pub(crate) manifest: ProviderManifest,
}

/// Reads and checks the artifacts. A transitive dependency's providers are
/// not candidates, so they are not read.
pub(crate) fn read(project: &LoadedLocalProject) -> Result<Vec<ProviderArtifact<'_>>, String> {
    let packages = project.packages();
    // A package that two dependency keys name is read once.
    let direct = packages
        .graph()
        .dependencies_for(packages.root())
        .unwrap_or_default()
        .into_iter()
        .map(|(_, identity)| identity)
        .collect::<BTreeSet<_>>();
    let mut artifacts = Vec::new();
    for identity in direct {
        let Some(package) = packages.package(&identity) else {
            continue;
        };
        for artifact in &package.manifest().provider_artifacts {
            let path = package.root().join(artifact.as_str());
            let raw = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let invalid =
                |reason: String| format!("{}: invalid provider manifest: {reason}", path.display());
            let manifest =
                ProviderManifest::from_json(&raw).map_err(|error| invalid(error.to_string()))?;
            let name = identity.name().as_str();
            if manifest.identity.split('#').next() != Some(name) {
                return Err(invalid(format!(
                    "provider identity {} does not start with the package name {name}",
                    manifest.identity
                )));
            }
            if manifest.backend.family == "typescript" {
                check_entry(package, &manifest).map_err(invalid)?;
            }
            artifacts.push(ProviderArtifact {
                identity: identity.clone(),
                package,
                digest: format!("sha256:{:x}", Sha256::digest(raw.as_bytes())),
                path,
                manifest,
            });
        }
    }
    Ok(artifacts)
}

/// The path of `entry.module` without `./`, and its first directory. The
/// build copies that directory, so what the entry imports must be in it.
fn entry_path(manifest: &ProviderManifest) -> Result<(&str, &str), String> {
    manifest
        .entry
        .module
        .as_deref()
        .and_then(|module| module.strip_prefix("./"))
        .and_then(|path| Some((path, path.split_once('/')?.0)))
        .ok_or_else(|| {
            "a provider of a package names its entry.module by a path such as ./provider/clock.js"
                .to_owned()
        })
}

/// Checks the entry and the modules it imports: they are files of the copied
/// directory, and they import only the host packages the manifest declares.
fn check_entry(package: &LocalPackageManifest, manifest: &ProviderManifest) -> Result<(), String> {
    let (path, directory) = entry_path(manifest)?;
    let declared = manifest
        .requires
        .host_packages
        .iter()
        .map(|required| required.name.as_str())
        .collect::<BTreeSet<_>>();
    let root = std::fs::canonicalize(package.root()).map_err(|error| error.to_string())?;
    let boundary = root.join(directory);
    let mut pending = vec![root.join(path)];
    let mut seen = BTreeSet::new();
    while let Some(file) = pending.pop() {
        let shown = file.strip_prefix(&root).unwrap_or(&file).display();
        let real = std::fs::canonicalize(&file)
            .map_err(|error| format!("provider module {shown}: {error}"))?;
        if real != normalized(&file) || !real.starts_with(&boundary) || !real.is_file() {
            return Err(format!(
                "provider module {shown} must be a file in {directory}/, not a symbolic link"
            ));
        }
        if !seen.insert(real.clone()) {
            continue;
        }
        match real.extension().and_then(|extension| extension.to_str()) {
            Some("js" | "mjs") => {}
            // Data has no imports.
            Some("json") => continue,
            // The checks below would not see what another file imports.
            _ => {
                return Err(format!(
                    "provider module {shown} must be a .js, .mjs or .json file"
                ))
            }
        }
        let source = std::fs::read_to_string(&real)
            .map_err(|error| format!("provider module {shown}: {error}"))?;
        let imports = seseragi_project::runtime_import_specifiers(&source)
            .map_err(|error| format!("provider module {shown}: {error}"))?;
        for import in imports {
            if import.starts_with('.') {
                pending.push(real.parent().unwrap_or(&root).join(&import));
            } else if !is_host_builtin(&import) {
                let name = package_name(&import);
                if name != RUNTIME_PACKAGE && !declared.contains(name) {
                    return Err(format!(
                        "provider module {shown} imports {import}, but requires.hostPackages does not list {name}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// `file` without `.` and `..`, whose directory names stay as written, so that
/// a symbolic link shows as a difference from the real path.
fn normalized(file: &Path) -> PathBuf {
    let mut path = PathBuf::new();
    for component in file.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                path.pop();
            }
            component => path.push(component),
        }
    }
    path
}

fn is_host_builtin(import: &str) -> bool {
    import == "bun" || import.starts_with("node:") || import.starts_with("bun:")
}

fn package_name(import: &str) -> &str {
    let separators = if import.starts_with('@') { 2 } else { 1 };
    import
        .match_indices('/')
        .nth(separators - 1)
        .map_or(import, |(end, _)| &import[..end])
}

/// Adds the TypeScript providers to the candidates of the process target.
/// The defaults stay, so a dependency alone never changes the provider.
pub(crate) fn add_candidates(
    configuration: &mut ProjectProviderConfiguration,
    artifacts: &[ProviderArtifact<'_>],
    lock: &[seseragi_project::LockPackage],
) -> Result<(), String> {
    for artifact in artifacts {
        let manifest = &artifact.manifest;
        if manifest.backend.family != "typescript" {
            continue;
        }
        // The program can require only the services of the toolchain catalog.
        let Some(contract) = configuration
            .contracts
            .iter()
            .find(|contract| contract.identity == manifest.service)
        else {
            continue;
        };
        // The candidate carries the version it declares, so the filter of
        // spec 15.12 compares it with the required one.
        let mut contract = contract.clone();
        contract.version = manifest.contract_version;
        configuration.candidates.push(ProviderCandidate {
            manifest: manifest.clone(),
            contract,
            visibility: CandidateVisibility::RootDirectDependency,
            package: package_metadata(&artifact.identity, lock)?,
            artifact_digest: artifact.digest.clone(),
            host_packages: host_packages(artifact),
        });
    }
    Ok(())
}

pub(crate) fn package_metadata(
    identity: &PackageIdentity,
    lock: &[seseragi_project::LockPackage],
) -> Result<ProviderPackageMetadata, String> {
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
    Ok(ProviderPackageMetadata {
        version: identity.version().to_string(),
        source_identity: locked.id.clone(),
        content_digest: locked.content_digest.clone(),
    })
}

/// The installed host packages, from the provider package's own
/// `[foreign.typescript]`. One that does not resolve is left out, and
/// selecting the provider then reports it (SES-K0206).
fn host_packages(artifact: &ProviderArtifact<'_>) -> Vec<ResolvedHostPackage> {
    artifact
        .manifest
        .requires
        .host_packages
        .iter()
        .filter_map(|required| {
            // Resolved like a `foreign` block of a module at the package root,
            // which also compares the package with the host lockfile.
            let resolved = seseragi_project::resolve_foreign_typescript_module(
                artifact.package.root(),
                artifact.package.manifest().foreign_typescript.as_ref(),
                &artifact.package.root().join("provider.ssrg"),
                &required.name,
            )
            .ok()?;
            let version = resolved
                .exact_identity()
                .strip_prefix("npm:")?
                .strip_prefix(required.name.as_str())?
                .strip_prefix('@')?
                .split('/')
                .next()?
                .to_owned();
            Some(ResolvedHostPackage {
                name: required.name.clone(),
                source_identity: format!("registry:npm/{}@{version}", required.name),
                version,
                content_digest: resolved.content_digest().to_owned(),
            })
        })
        .collect()
}

/// Has the build copy the directory of each selected provider, and its host
/// packages, to where the generated entry imports them.
pub(crate) fn stage_selected(
    compiled: &mut CompiledLocalProject,
    artifacts: &[ProviderArtifact<'_>],
) -> Result<(), String> {
    let Some(resolution) = &compiled.compiled.provider_resolution else {
        return Ok(());
    };
    for artifact in artifacts {
        if !resolution
            .selected
            .iter()
            .any(|selected| selected.provider == artifact.manifest.identity)
        {
            continue;
        }
        let root = artifact.package.root();
        let (_, directory) = entry_path(&artifact.manifest)?;
        let target = Path::new(seseragi_runtime::EXTERNAL_PROVIDER_DIRECTORY)
            .join(artifact.identity.name().as_str());
        let mut directories = vec![ForeignHostDirectory {
            package_root: root.to_owned(),
            source: root.join(directory),
            target: target.join(directory),
            required_files: Vec::new(),
        }];
        if let Some(configuration) = (!artifact.manifest.requires.host_packages.is_empty())
            .then_some(artifact.package.manifest().foreign_typescript.as_ref())
            .flatten()
        {
            let manifest = root.join(configuration.manifest.as_str());
            directories.push(ForeignHostDirectory {
                package_root: root.to_owned(),
                source: manifest.parent().unwrap_or(root).join("node_modules"),
                target: target.join("node_modules"),
                required_files: vec![manifest, root.join(configuration.lockfile.as_str())],
            });
        }
        for directory in directories {
            // One directory can hold several selected providers.
            if !compiled
                .foreign_host_directories
                .iter()
                .any(|staged| staged.target == directory.target)
            {
                compiled.foreign_host_directories.push(directory);
            }
        }
    }
    Ok(())
}

/// Why the provider is not a candidate, when a direct dependency has it.
pub(crate) fn unavailable_reason(
    artifacts: &[ProviderArtifact<'_>],
    provider: &str,
    family: &str,
) -> Option<String> {
    let manifest = &artifacts
        .iter()
        .find(|artifact| artifact.manifest.identity == provider)?
        .manifest;
    let actual = &manifest.backend.family;
    Some(if actual == family {
        "only the process target uses the TypeScript providers of a dependency".to_owned()
    } else {
        format!(
            "it is a provider for the {actual} backend ({}), and this target uses the {family} backend",
            manifest.targets.join(", ")
        )
    })
}

/// Adds that reason to a `provider.selection-unavailable` diagnostic.
pub(crate) fn explain(
    diagnostic: &mut ProjectProviderDiagnostic,
    artifacts: &[ProviderArtifact<'_>],
) {
    if diagnostic.code != "SES-K0208" {
        return;
    }
    let provider = diagnostic.details.provider.as_deref();
    if let Some(reason) =
        provider.and_then(|provider| unavailable_reason(artifacts, provider, "typescript"))
    {
        diagnostic.message = format!("{}; {reason}", diagnostic.message);
    }
}
