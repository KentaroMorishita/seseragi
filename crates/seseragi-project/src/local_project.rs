pub(crate) mod cycle;
mod error;
mod import;
mod model;

#[cfg(test)]
mod tests;

pub use error::{LocalProjectLoadError, SourceDiagnostics};
pub use model::{LoadedLocalAnalysis, LoadedLocalDocuments, LoadedLocalProject, LoadedLocalTests};

use crate::loader::audit;
use crate::loader::filesystem;
use crate::{
    discover_local_package_graph, LoadedModule, LocalPackageGraph, LocalPackageManifest,
    ModuleGraph, ModuleGraphError, ModuleIdentity, ModuleRoot, PackageIdentity, PackageLoadError,
    SourceOverlay,
};
use import::{resolve_import, ResolvedImport};
use seseragi_syntax::{
    parse_unlinked_module_interface, parse_unlinked_module_interface_recovering, ByteRange,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn load_local_project(
    root: impl AsRef<Path>,
) -> Result<LoadedLocalProject, LocalProjectLoadError> {
    load_local_project_with_overlays(root, std::iter::empty())
}

/// Discovers every canonical test module under the root package's configured
/// test directory and links its normal source dependencies through the same
/// package graph as production compilation.
pub fn load_local_tests(root: impl AsRef<Path>) -> Result<LoadedLocalTests, LocalProjectLoadError> {
    load_tool_roots(root.as_ref(), ModuleRoot::Test, None)
}

pub fn load_local_benchmarks(
    root: impl AsRef<Path>,
) -> Result<LoadedLocalTests, LocalProjectLoadError> {
    load_tool_roots(root.as_ref(), ModuleRoot::Benchmark, None)
}

/// The tests or benchmarks at `path`, a file or a directory, with the modules
/// they import. `None` when `path` is outside both directories.
pub fn load_local_tools_at(
    root: impl AsRef<Path>,
    path: impl AsRef<Path>,
) -> Result<Option<LoadedLocalTests>, LocalProjectLoadError> {
    let root = root.as_ref();
    let packages = discover_local_package_graph(root).map_err(LocalProjectLoadError::Packages)?;
    let package = packages
        .package(packages.root())
        .expect("discovered package graph contains its root");
    let Ok(path) = path.as_ref().canonicalize() else {
        return Ok(None);
    };
    let layout = &package.manifest().layout;
    for (tool_root, directory) in [
        (ModuleRoot::Test, &layout.tests),
        (ModuleRoot::Benchmark, &layout.benchmarks),
    ] {
        let directory = package.root().join(directory.as_str()).canonicalize();
        if directory.is_ok_and(|directory| path.starts_with(directory)) {
            return load_tool_roots(root, tool_root, Some(&path)).map(Some);
        }
    }
    Ok(None)
}

fn load_tool_roots(
    root: &Path,
    tool_root: ModuleRoot,
    within: Option<&Path>,
) -> Result<LoadedLocalTests, LocalProjectLoadError> {
    let packages = discover_local_package_graph(root).map_err(LocalProjectLoadError::Packages)?;
    let root = packages.root().clone();
    let package = packages
        .package(&root)
        .expect("discovered package graph contains its root");
    let layout = if tool_root == ModuleRoot::Benchmark {
        &package.manifest().layout.benchmarks
    } else {
        &package.manifest().layout.tests
    };
    let candidate = package.root().join(layout.as_str());
    let roots = if candidate.exists() {
        let test_root =
            filesystem::resolve_source_root(package.root(), layout).map_err(|error| {
                LocalProjectLoadError::Filesystem {
                    package: Box::new(root.clone()),
                    error: Box::new(error),
                }
            })?;
        let mut roots = discover_modules(&root, tool_root, &test_root)?;
        roots.retain(|module| {
            let file = test_root.join(format!("{}.ssrg", module.path().as_str()));
            within.is_none_or(|within| file.starts_with(within))
        });
        roots
    } else {
        Vec::new()
    };
    let (graph, modules) = {
        let mut state = SourceDiscovery::new_inner(&packages, BTreeMap::new(), &[tool_root])?;
        state.discover_all(roots.iter().cloned())?;
        let graph = state.finish()?;
        (graph, state.modules)
    };
    Ok(LoadedLocalTests::new(packages, roots, graph, modules))
}

/// Discovers every source module in the root package for API documentation,
/// plus only the dependency modules reachable from those roots.
pub fn load_local_documents(
    root: impl AsRef<Path>,
) -> Result<LoadedLocalDocuments, LocalProjectLoadError> {
    let packages = discover_local_package_graph(root).map_err(LocalProjectLoadError::Packages)?;
    let root = packages.root().clone();
    let package = packages
        .package(&root)
        .expect("discovered package graph contains its root");
    let source_root =
        filesystem::resolve_source_root(package.root(), &package.manifest().layout.source)
            .map_err(|error| LocalProjectLoadError::Filesystem {
                package: Box::new(root.clone()),
                error: Box::new(error),
            })?;
    let roots = discover_modules(&root, ModuleRoot::Source, &source_root)?;
    let (graph, modules) = {
        let mut state = SourceDiscovery::new(&packages, BTreeMap::new())?;
        state.discover_all(roots.iter().cloned())?;
        let graph = state.finish()?;
        (graph, state.modules)
    };
    Ok(LoadedLocalDocuments::new(packages, roots, graph, modules))
}

/// Every `[exports]` target must be a module of the source root, spelled as
/// the file is.
fn validate_exports(
    package: &LocalPackageManifest,
    source_root: &Path,
) -> Result<(), LocalProjectLoadError> {
    let directories = filesystem::DirectoryNames::default();
    for (key, target) in &package.manifest().exports {
        let Err(error) = filesystem::resolve_module_file(&directories, source_root, target) else {
            continue;
        };
        let label = match &error {
            PackageLoadError::CaseMismatch { actual, .. } => {
                format!("the file name is spelled `{actual}`")
            }
            _ => format!("the source root has no module `{}`", target.as_str()),
        };
        let path = package.root().join("seseragi.toml");
        let diagnostics = fs::read_to_string(&path).ok().and_then(|source| {
            let range = crate::manifest::export_target_range(&source, key)?;
            Some(Box::new(SourceDiagnostics::error(
                &path,
                &source,
                ByteRange {
                    start: range.start,
                    end: range.end,
                },
                "SES-K0101",
                "package.manifest-invalid",
                label,
            )))
        });
        return Err(LocalProjectLoadError::Export {
            package: Box::new(package.identity().clone()),
            key: key.clone(),
            error: Box::new(error),
            diagnostics,
        });
    }
    Ok(())
}

fn discover_modules(
    package: &PackageIdentity,
    module_root: ModuleRoot,
    source_root: &Path,
) -> Result<Vec<ModuleIdentity>, LocalProjectLoadError> {
    fn visit(
        package: &PackageIdentity,
        module_root: ModuleRoot,
        root: &Path,
        directory: &Path,
        modules: &mut Vec<ModuleIdentity>,
    ) -> Result<(), LocalProjectLoadError> {
        let mut entries = fs::read_dir(directory)
            .map_err(|error| LocalProjectLoadError::Filesystem {
                package: Box::new(package.clone()),
                error: Box::new(PackageLoadError::io(
                    "read test directory",
                    directory.to_owned(),
                    error,
                )),
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| LocalProjectLoadError::Filesystem {
                package: Box::new(package.clone()),
                error: Box::new(PackageLoadError::io(
                    "read test entry",
                    directory.to_owned(),
                    error,
                )),
            })?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let file_type =
                entry
                    .file_type()
                    .map_err(|error| LocalProjectLoadError::Filesystem {
                        package: Box::new(package.clone()),
                        error: Box::new(PackageLoadError::io(
                            "inspect test entry",
                            path.clone(),
                            error,
                        )),
                    })?;
            if file_type.is_dir() {
                visit(package, module_root, root, &path, modules)?;
            } else if file_type.is_file()
                && path.extension().and_then(|value| value.to_str()) == Some("ssrg")
            {
                let relative = path.strip_prefix(root).expect("walk stays under test root");
                let mut module = relative.to_string_lossy().replace('\\', "/");
                module.truncate(module.len() - ".ssrg".len());
                let module = crate::ModulePath::parse(&module).map_err(|error| {
                    LocalProjectLoadError::Import {
                        module: Box::new(ModuleIdentity::new(
                            package.clone(),
                            module_root,
                            crate::ModulePath::parse("invalid").expect("literal module path"),
                        )),
                        specifier: module,
                        origin: seseragi_syntax::ByteSpan { start: 0, end: 0 },
                        code: "SES-N0104",
                        reason: error.to_string(),
                        diagnostics: None,
                    }
                })?;
                modules.push(ModuleIdentity::new(package.clone(), module_root, module));
            }
        }
        Ok(())
    }

    let mut modules = Vec::new();
    visit(package, module_root, source_root, source_root, &mut modules)?;
    modules.sort();
    Ok(modules)
}

/// Loads a local package project while allowing editor buffers to shadow the
/// corresponding files on disk.
pub fn load_local_project_with_overlays(
    root: impl AsRef<Path>,
    overlays: impl IntoIterator<Item = SourceOverlay>,
) -> Result<LoadedLocalProject, LocalProjectLoadError> {
    load_project_entry(root.as_ref(), overlays, None)
}

/// Select a root-package source module while keeping ordinary import discovery,
/// package identity, visibility, cycle checks and initialization ordering.
pub fn load_local_project_module(
    root: impl AsRef<Path>,
    module: &crate::ModulePath,
) -> Result<LoadedLocalProject, LocalProjectLoadError> {
    load_project_entry(root.as_ref(), std::iter::empty(), Some(module))
}

/// Like [`load_local_project_module`], with sources that shadow files on
/// disk, such as a program entry extended with checked export bindings.
pub fn load_local_project_module_with_overlays(
    root: impl AsRef<Path>,
    module: &crate::ModulePath,
    overlays: impl IntoIterator<Item = SourceOverlay>,
) -> Result<LoadedLocalProject, LocalProjectLoadError> {
    load_project_entry(root.as_ref(), overlays, Some(module))
}

/// Load what an editor needs of a package: the run entry, the exported modules,
/// the Web programs and every overlay, which stands for an open file. A test or
/// a benchmark is loaded only when it is open. This does not widen what a build
/// reads. A root that fails keeps its error and leaves the other roots alone.
pub fn load_local_project_for_analysis(
    root: impl AsRef<Path>,
    overlays: impl IntoIterator<Item = SourceOverlay>,
) -> Result<LoadedLocalAnalysis, LocalProjectLoadError> {
    let packages =
        discover_local_package_graph(root.as_ref()).map_err(LocalProjectLoadError::Packages)?;
    let overlays = normalize_overlays(overlays, true)?;
    let tools = [ModuleRoot::Test, ModuleRoot::Benchmark];
    // A fault in a test directory does not take the sources away.
    let mut state = SourceDiscovery::new_inner(&packages, overlays.clone(), &tools)
        .or_else(|_| SourceDiscovery::new(&packages, overlays))?;
    state.skips_unresolved_imports = true;

    let root = packages.root().clone();
    let manifest = packages
        .package(&root)
        .expect("discovered package graph contains its root")
        .manifest();
    let configured = manifest
        .run
        .iter()
        .map(|run| &run.entry)
        .chain(manifest.exports.values())
        .chain(
            manifest
                .web
                .iter()
                .flat_map(|web| web.programs.values().map(|program| &program.module)),
        )
        .map(|module| ModuleIdentity::new(root.clone(), ModuleRoot::Source, module.clone()));
    let mut roots = Vec::new();
    for identity in configured.chain(state.overlay_modules()) {
        if !roots.contains(&identity) {
            roots.push(identity);
        }
    }
    let entry = roots
        .first()
        .cloned()
        .ok_or_else(|| LocalProjectLoadError::MissingRunEntry {
            package: Box::new(root),
        })?;

    let mut root_errors = BTreeMap::new();
    let mut failed_root_sources = BTreeMap::new();
    for identity in roots {
        // Discovery can fail after adding dependencies. Commit an entire
        // root or retain its error; never publish a partial graph.
        let mut candidate = state.clone();
        let discovered = candidate
            .discover(identity.clone())
            .and_then(|()| candidate.finish().map(|_| ()));
        match discovered {
            Ok(()) => state = candidate,
            Err(error) => {
                // Retain only a source read through the same canonical
                // filesystem checks and overlays as normal discovery.
                // This is diagnostic input, never a linked graph node.
                let source = candidate.modules.get(&identity).cloned().or_else(|| {
                    let path = candidate.resolve_module_path(&identity).ok()?;
                    let source = candidate.read_source(&identity, &path).ok()?;
                    Some(LoadedModule::new(identity.clone(), path, source))
                });
                if let Some(source) = source {
                    failed_root_sources.insert(identity.clone(), source);
                }
                root_errors.insert(identity, error);
            }
        }
    }
    let graph = state.finish()?;
    let modules = state.modules;
    Ok(LoadedLocalAnalysis::new(
        LoadedLocalProject::new(packages, entry, graph, modules),
        root_errors,
        failed_root_sources,
    ))
}

fn load_project_entry(
    root: &Path,
    overlays: impl IntoIterator<Item = SourceOverlay>,
    module: Option<&crate::ModulePath>,
) -> Result<LoadedLocalProject, LocalProjectLoadError> {
    let packages = discover_local_package_graph(root).map_err(LocalProjectLoadError::Packages)?;
    let overlays = normalize_overlays(overlays, false)?;
    let root = packages.root().clone();
    let entry_path = match module {
        Some(module) => module.clone(),
        None => packages
            .package(&root)
            .expect("discovered package graph contains its root")
            .manifest()
            .run
            .as_ref()
            .ok_or_else(|| LocalProjectLoadError::MissingRunEntry {
                package: Box::new(root.clone()),
            })?
            .entry
            .clone(),
    };
    let entry = ModuleIdentity::new(root, ModuleRoot::Source, entry_path);
    let (graph, modules) = {
        let mut state = SourceDiscovery::new(&packages, overlays)?;
        state.discover(entry.clone())?;
        let graph = state.finish()?;
        (graph, state.modules)
    };
    Ok(LoadedLocalProject::new(packages, entry, graph, modules))
}

fn normalize_overlays(
    overlays: impl IntoIterator<Item = SourceOverlay>,
    allow_missing: bool,
) -> Result<BTreeMap<PathBuf, String>, LocalProjectLoadError> {
    let mut normalized = BTreeMap::new();
    for overlay in overlays {
        let path = match fs::canonicalize(overlay.path()) {
            Ok(path) => path,
            Err(source) if allow_missing && source.kind() == std::io::ErrorKind::NotFound => {
                canonicalize_missing_path(overlay.path(), source).map_err(|source| {
                    LocalProjectLoadError::Overlay {
                        path: overlay.path().to_owned(),
                        source,
                    }
                })?
            }
            Err(source) => {
                return Err(LocalProjectLoadError::Overlay {
                    path: overlay.path().to_owned(),
                    source,
                });
            }
        };
        normalized.insert(path, overlay.source().to_owned());
    }
    Ok(normalized)
}

fn canonicalize_missing_path(
    path: &Path,
    original_error: std::io::Error,
) -> Result<PathBuf, std::io::Error> {
    let mut tail = Vec::new();
    let mut current = path;
    while !current.exists() {
        let Some(file_name) = current.file_name() else {
            return Err(original_error);
        };
        tail.push(file_name.to_owned());
        let Some(parent) = current.parent() else {
            return Err(original_error);
        };
        current = parent;
    }
    let mut resolved = fs::canonicalize(current)?;
    for component in tail.into_iter().rev() {
        resolved.push(component);
    }
    Ok(resolved)
}

#[derive(Clone)]
struct SourceDiscovery<'a> {
    packages: &'a LocalPackageGraph,
    source_roots: BTreeMap<(PackageIdentity, ModuleRoot), PathBuf>,
    pending: BTreeSet<ModuleIdentity>,
    modules: BTreeMap<ModuleIdentity, LoadedModule>,
    edges: BTreeMap<ModuleIdentity, BTreeMap<String, ModuleIdentity>>,
    physical_owners: BTreeMap<PathBuf, ModuleIdentity>,
    logical_owners: BTreeMap<String, ModuleIdentity>,
    overlays: BTreeMap<PathBuf, String>,
    /// An editor leaves out the import being typed and keeps the other modules.
    /// Linking reports it, since the graph has no edge for it.
    skips_unresolved_imports: bool,
    directories: Rc<filesystem::DirectoryNames>,
}

impl<'a> SourceDiscovery<'a> {
    fn new(
        packages: &'a LocalPackageGraph,
        overlays: BTreeMap<PathBuf, String>,
    ) -> Result<Self, LocalProjectLoadError> {
        Self::new_inner(packages, overlays, &[])
    }

    fn new_inner(
        packages: &'a LocalPackageGraph,
        overlays: BTreeMap<PathBuf, String>,
        tool_roots: &[ModuleRoot],
    ) -> Result<Self, LocalProjectLoadError> {
        let mut source_roots = BTreeMap::new();
        for (identity, package) in packages.packages() {
            // A dependency that only distributes providers has no modules.
            if identity != packages.root()
                && !package.manifest().provider_artifacts.is_empty()
                && package.manifest().exports.is_empty()
                && !package
                    .root()
                    .join(package.manifest().layout.source.as_str())
                    .exists()
            {
                continue;
            }
            let source_root =
                filesystem::resolve_source_root(package.root(), &package.manifest().layout.source)
                    .map_err(|error| LocalProjectLoadError::Filesystem {
                        package: Box::new(identity.clone()),
                        error: Box::new(error),
                    })?;
            audit::audit_source_root(&source_root).map_err(|error| {
                LocalProjectLoadError::Filesystem {
                    package: Box::new(identity.clone()),
                    error: Box::new(error),
                }
            })?;
            validate_exports(package, &source_root)?;
            source_roots.insert((identity.clone(), ModuleRoot::Source), source_root);
            let generated_candidate = package
                .root()
                .join(package.manifest().layout.generated.as_str());
            if generated_candidate.exists() {
                let generated_root = filesystem::resolve_source_root(
                    package.root(),
                    &package.manifest().layout.generated,
                )
                .map_err(|error| LocalProjectLoadError::Filesystem {
                    package: Box::new(identity.clone()),
                    error: Box::new(error),
                })?;
                audit::audit_source_root(&generated_root).map_err(|error| {
                    LocalProjectLoadError::Filesystem {
                        package: Box::new(identity.clone()),
                        error: Box::new(error),
                    }
                })?;
                source_roots.insert((identity.clone(), ModuleRoot::Generated), generated_root);
            }
            let is_root = identity == packages.root();
            for &tool_root in tool_roots.iter().filter(|_| is_root) {
                let layout = if tool_root == ModuleRoot::Benchmark {
                    &package.manifest().layout.benchmarks
                } else {
                    &package.manifest().layout.tests
                };
                let candidate = package.root().join(layout.as_str());
                if candidate.exists() {
                    let test_root = filesystem::resolve_source_root(package.root(), layout)
                        .map_err(|error| LocalProjectLoadError::Filesystem {
                            package: Box::new(identity.clone()),
                            error: Box::new(error),
                        })?;
                    audit::audit_source_root(&test_root).map_err(|error| {
                        LocalProjectLoadError::Filesystem {
                            package: Box::new(identity.clone()),
                            error: Box::new(error),
                        }
                    })?;
                    source_roots.insert((identity.clone(), tool_root), test_root);
                }
            }
        }
        Ok(Self {
            packages,
            source_roots,
            pending: BTreeSet::new(),
            modules: BTreeMap::new(),
            edges: BTreeMap::new(),
            physical_owners: BTreeMap::new(),
            logical_owners: BTreeMap::new(),
            overlays,
            skips_unresolved_imports: false,
            directories: Rc::default(),
        })
    }

    /// The modules of the root package that an overlay replaces.
    fn overlay_modules(&self) -> Vec<ModuleIdentity> {
        let root = self.packages.root();
        self.overlays
            .keys()
            .filter_map(|path| {
                self.source_roots
                    .iter()
                    .filter(|((package, _), _)| package == root)
                    .find_map(|((package, kind), directory)| {
                        let relative = path.strip_prefix(directory).ok()?.to_str()?;
                        let module = relative.replace('\\', "/");
                        let module =
                            crate::ModulePath::parse(module.strip_suffix(".ssrg")?).ok()?;
                        Some(ModuleIdentity::new(package.clone(), *kind, module))
                    })
            })
            .collect()
    }

    fn discover(&mut self, entry: ModuleIdentity) -> Result<(), LocalProjectLoadError> {
        self.discover_all([entry])
    }

    fn discover_all(
        &mut self,
        entries: impl IntoIterator<Item = ModuleIdentity>,
    ) -> Result<(), LocalProjectLoadError> {
        self.pending.extend(entries);
        while let Some(module) = self.pending.pop_first() {
            if self.modules.contains_key(&module) {
                continue;
            }
            self.discover_module(module)?;
        }
        Ok(())
    }

    fn resolve_module_path(
        &self,
        module: &ModuleIdentity,
    ) -> Result<PathBuf, LocalProjectLoadError> {
        let source_root = self
            .source_roots
            .get(&(module.package().clone(), module.root()))
            .expect("package graph has a filesystem root for every discovered module");
        let source_path =
            match filesystem::resolve_module_file(&self.directories, source_root, module.path()) {
                Ok(path) => path,
                Err(error) => {
                    if matches!(
                        &error,
                        PackageLoadError::Io { source, .. }
                            if source.kind() == std::io::ErrorKind::NotFound
                    ) {
                        let candidate =
                            source_root.join(format!("{}.ssrg", module.path().as_str()));
                        if candidate.starts_with(source_root)
                            && self.overlays.contains_key(&candidate)
                        {
                            return Ok(candidate);
                        }
                    }
                    return Err(LocalProjectLoadError::Filesystem {
                        package: Box::new(module.package().clone()),
                        error: Box::new(error),
                    });
                }
            };
        let canonical_path = match fs::canonicalize(&source_path) {
            Ok(path) => path,
            Err(source)
                if source.kind() == std::io::ErrorKind::NotFound
                    && source_path.starts_with(source_root)
                    && self.overlays.contains_key(&source_path) =>
            {
                source_path.clone()
            }
            Err(source) => {
                return Err(LocalProjectLoadError::Filesystem {
                    package: Box::new(module.package().clone()),
                    error: Box::new(PackageLoadError::io(
                        "canonicalize module",
                        source_path.clone(),
                        source,
                    )),
                });
            }
        };
        if !canonical_path.starts_with(source_root) {
            return Err(LocalProjectLoadError::Filesystem {
                package: Box::new(module.package().clone()),
                error: Box::new(PackageLoadError::RootEscape {
                    path: source_path,
                    canonical_path,
                }),
            });
        }
        Ok(canonical_path)
    }

    fn has_source(&self, import: &Result<ResolvedImport, import::ImportFailure>) -> bool {
        match import {
            Ok(ResolvedImport::Standard) => true,
            Ok(ResolvedImport::Module(module)) => {
                self.source_roots
                    .contains_key(&(module.package().clone(), module.root()))
                    && self.require_module_file(module).is_ok()
            }
            Err(_) => false,
        }
    }

    /// Rejects an import of a module that has no source file. Any other
    /// problem with the file is reported when the module is loaded.
    fn require_module_file(&self, module: &ModuleIdentity) -> Result<(), String> {
        let Err(LocalProjectLoadError::Filesystem { error, .. }) = self.resolve_module_path(module)
        else {
            return Ok(());
        };
        let PackageLoadError::Io { path, source, .. } = *error else {
            return Ok(());
        };
        if source.kind() != std::io::ErrorKind::NotFound {
            return Ok(());
        }
        let root = self
            .packages
            .package(module.package())
            .expect("resolved import belongs to a discovered package")
            .root();
        Err(format!(
            "there is no file `{}`",
            path.strip_prefix(root).unwrap_or(&path).display()
        ))
    }

    fn read_source(
        &self,
        module: &ModuleIdentity,
        canonical_path: &Path,
    ) -> Result<String, LocalProjectLoadError> {
        match self.overlays.get(canonical_path) {
            Some(source) => Ok(source.clone()),
            None => seseragi_syntax::read_source(canonical_path).map_err(|error| {
                LocalProjectLoadError::Filesystem {
                    package: Box::new(module.package().clone()),
                    error: Box::new(PackageLoadError::io(
                        "read module",
                        canonical_path.to_owned(),
                        error,
                    )),
                }
            }),
        }
    }

    fn discover_module(&mut self, module: ModuleIdentity) -> Result<(), LocalProjectLoadError> {
        let canonical_path = self.resolve_module_path(&module)?;
        // Source and generated roots share the compiler/output module namespace.
        // Reject a collision before the driver erases the filesystem root.
        if matches!(module.root(), ModuleRoot::Source | ModuleRoot::Generated) {
            let logical = crate::logical_module_id(&module);
            if let Some(first) = self.logical_owners.get(&logical) {
                let loaded = &self.modules[first];
                return Err(LocalProjectLoadError::DuplicateLogicalModule {
                    first: Box::new(first.clone()),
                    second: Box::new(module),
                    first_path: loaded.source_path().to_owned(),
                    second_path: canonical_path,
                });
            }
            self.logical_owners.insert(logical, module.clone());
        }
        if let Some(first) = self
            .physical_owners
            .insert(canonical_path.clone(), module.clone())
        {
            if first != module {
                return Err(LocalProjectLoadError::DuplicatePhysicalModule {
                    first: Box::new(first),
                    second: Box::new(module),
                    canonical_path,
                });
            }
        }
        let source = self.read_source(&module, &canonical_path)?;
        let parse = if self.skips_unresolved_imports {
            parse_unlinked_module_interface_recovering
        } else {
            parse_unlinked_module_interface
        };
        let unlinked = parse(
            canonical_path.to_string_lossy(),
            module_label(&module),
            &source,
        );
        let mut edges = BTreeMap::new();
        for import in unlinked.imports {
            let resolved = resolve_import(self.packages, &module, &import.specifier);
            if self.skips_unresolved_imports && !self.has_source(&resolved) {
                continue;
            }
            let dependency = match resolved.map_err(|failure| {
                import_error(
                    &module,
                    &canonical_path,
                    &source,
                    &import.specifier,
                    import.span,
                    failure.code,
                    failure.reason,
                )
            })? {
                ResolvedImport::Standard => continue,
                ResolvedImport::Module(dependency) => dependency,
            };
            if !self
                .source_roots
                .contains_key(&(dependency.package().clone(), dependency.root()))
            {
                return Err(import_error(
                    &module,
                    &canonical_path,
                    &source,
                    &import.specifier,
                    import.span,
                    "SES-N0104",
                    format!(
                        "{:?} module root has not been created for package `{}`",
                        dependency.root(),
                        dependency.package().name().as_str()
                    ),
                ));
            }
            if dependency.root() == ModuleRoot::Generated {
                let package = self
                    .packages
                    .package(dependency.package())
                    .expect("resolved import belongs to a discovered package");
                let generated_root = self
                    .source_roots
                    .get(&(dependency.package().clone(), ModuleRoot::Generated))
                    .expect("generated root was checked above");
                crate::generated_binding_ownership::validate_generated_import_owner(
                    package.root(),
                    generated_root,
                    package.manifest().foreign_typescript.as_ref(),
                    dependency.path(),
                )
                .map_err(|reason| LocalProjectLoadError::Import {
                    module: Box::new(module.clone()),
                    specifier: import.specifier.clone(),
                    origin: import.span,
                    code: "SES-F0103",
                    reason,
                    diagnostics: None,
                })?;
            }
            if !self.modules.contains_key(&dependency) {
                self.require_module_file(&dependency).map_err(|reason| {
                    import_error(
                        &module,
                        &canonical_path,
                        &source,
                        &import.specifier,
                        import.span,
                        "SES-N0104",
                        reason,
                    )
                })?;
            }
            edges.insert(import.specifier, dependency.clone());
            if !self.modules.contains_key(&dependency) {
                self.pending.insert(dependency);
            }
        }
        self.edges.insert(module.clone(), edges);
        self.modules.insert(
            module.clone(),
            LoadedModule::new(module, canonical_path, source),
        );
        Ok(())
    }

    fn finish(&self) -> Result<ModuleGraph<ModuleIdentity>, LocalProjectLoadError> {
        let mut graph = ModuleGraph::new();
        for (module, dependencies) in &self.edges {
            graph
                .add_module(module.clone(), dependencies.clone())
                .map_err(|error| LocalProjectLoadError::Graph(Box::new(error)))?;
        }
        graph.topological_order().map_err(|error| match error {
            ModuleGraphError::Cycle { modules } => cycle::import_cycle(modules, |module| {
                (&self.modules[module], &self.edges[module])
            }),
            error => LocalProjectLoadError::Graph(Box::new(error)),
        })?;
        Ok(graph)
    }
}

fn module_label(module: &ModuleIdentity) -> String {
    format!(
        "{}::{}",
        module.package().name().as_str(),
        module.path().as_str()
    )
}

/// An import that cannot be resolved, reported at its specifier.
fn import_error(
    module: &ModuleIdentity,
    path: &Path,
    source: &str,
    specifier: &str,
    origin: seseragi_syntax::ByteSpan,
    code: &'static str,
    reason: String,
) -> LocalProjectLoadError {
    let message_key = if code == "SES-K0103" {
        "package.dependency-undeclared"
    } else {
        "module.specifier-unresolved"
    };
    LocalProjectLoadError::Import {
        module: Box::new(module.clone()),
        specifier: specifier.to_owned(),
        origin,
        code,
        diagnostics: Some(Box::new(SourceDiagnostics::error(
            path,
            source,
            crate::import_specifier_range(source, origin),
            code,
            message_key,
            reason.clone(),
        ))),
        reason,
    }
}
