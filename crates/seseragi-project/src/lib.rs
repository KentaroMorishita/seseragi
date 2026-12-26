//! Package and module identity owned by the project layer.
//!
//! Compiler stages consume identities produced here; they do not infer them
//! from diagnostic source labels or process working directories.

mod foreign;
mod foreign_virtual;
mod host_lockfile;
pub use foreign_virtual::{
    resolve_browser_runtime_snapshot, resolve_runtime_snapshot_artifact, runtime_import_specifiers,
    VirtualRuntimeBundle, VirtualRuntimeImport, VirtualRuntimeModule,
};
mod binding_linkage;
mod generated_binding_ownership;
mod generated_bindings;
mod generated_projection;
pub use binding_linkage::{
    validate_binding_runtime_linkage, validate_binding_runtime_linkage_inputs,
    validate_generated_binding_source,
};
mod graph;
mod identity;
mod link;
mod loader;
mod local_graph;
mod local_project;
mod lockfile;
mod manifest;
mod module_path;
mod package_name;
mod profile;
pub use profile::BuildProfile;
mod program_export;
pub use program_export::ProgramExport;
mod runtime_source;
mod source_import;
pub use runtime_source::{runtime_source_path, standalone_runtime_source_path};
mod specifier;
mod spelling;
pub use spelling::closest_name;
mod standard;
mod target;
mod virtual_package;
mod web_assets;
mod workspace;
pub use web_assets::{load_web_assets, WebAsset, WebAssetError, WebAssets};

pub use foreign::{
    resolve_foreign_runtime_artifact_for_target, resolve_foreign_typescript_module,
    resolve_foreign_typescript_module_for_target, validate_foreign_runtime_target,
    validate_foreign_runtime_target_with_programs, GeneratedProgramRuntime,
    ResolvedForeignTypescriptModule,
};
pub use graph::{ModuleGraph, ModuleGraphError};
pub use identity::{
    ModuleIdentity, ModuleRoot, PackageIdentity, PackageSourceIdentity, SourceIdentityError,
};
pub use seseragi_interop::{RuntimeLinkageDiagnostic, RuntimeTarget};
pub fn logical_package_scope(package: &PackageIdentity) -> String {
    format!("{}@{}", package.name().as_str(), package.version())
}

pub fn logical_module_id(module: &ModuleIdentity) -> String {
    format!(
        "{}::{}",
        logical_package_scope(module.package()),
        module.path().as_str()
    )
}
pub use link::{
    link_module, link_module_recovering, link_module_with_type_providers, LinkError,
    LinkTargetError, LinkedDependency, LinkedImport, LinkedModule, ModuleLinkTarget,
};
pub use loader::{
    load_package, LoadedModule, LoadedPackage, PackageLoadError, IMPLEMENTED_LANGUAGE_VERSION,
};
pub use local_graph::{
    discover_local_package_graph, LocalPackageGraph, LocalPackageGraphError, LocalPackageManifest,
    PackageImportError, ResolvedPackageImport,
};
pub use local_project::{
    load_local_benchmarks, load_local_documents, load_local_project,
    load_local_project_for_analysis, load_local_project_module,
    load_local_project_module_with_overlays, load_local_project_with_overlays, load_local_tests,
    load_local_tools_at, LoadedLocalAnalysis, LoadedLocalDocuments, LoadedLocalProject,
    LoadedLocalTests, LocalProjectLoadError, SourceDiagnostics,
};
pub use lockfile::{
    generate_lockfile, parse_lockfile, read_and_validate_development_lockfile,
    read_and_validate_lockfile, write_lockfile, LockDependency, LockError, LockForeignModule,
    LockHostPackage, LockPackage, LockProviderSelection, LockSourceKind, Lockfile, UNICODE_VERSION,
};
pub use manifest::{
    parse_manifest, valid_program_name, DependencyKey, DependencyPath,
    DependencyVersionRequirement, LanguageRequirement, LayoutPath, Manifest, ManifestBenchmark,
    ManifestDependency, ManifestError, ManifestFilePath, ManifestForeignNative,
    ManifestForeignTypescript, ManifestLayout, ManifestPackage, ManifestProgramWasm, ManifestRun,
    ManifestTest, ManifestWeb, ProviderArtifactPath, RunSeed, SignalMode, TargetId,
};
pub use module_path::{ModulePath, ModulePathError};
pub use package_name::{PackageName, PackageNameError};
pub use source_import::{
    resolve_module_import, resolve_source_import, ModuleImportResolution, SourceImportError,
    SourceImportResolution,
};
pub use specifier::{
    classify_specifier, import_specifier_range, resolve_relative_specifier, ImportSpecifier,
    RelativeSpecifierError, SpecifierError,
};
pub use standard::{
    closest_standard_module, is_available_standard_module, is_standard_module,
    is_standard_void_html_tag, standard_html_custom_props, standard_html_tag,
    standard_html_tag_props, standard_module_exporting, standard_module_interfaces,
    standard_module_registry_surface, standard_module_status, standard_module_target,
    standard_services, standard_svg_tag_props, StandardHtmlTag, StandardHtmlTagKind,
    StandardModuleRegistrySurface, StandardModuleStatus, StandardModuleSurface,
    StandardPreludeBoundary, STANDARD_HTML_TAGS,
};
pub use target::{
    select_project_target, ProjectCommand, ProjectTarget, TargetSelection, TargetSelectionError,
    TargetSelectionSource,
};
pub use virtual_package::{
    load_virtual_package, load_virtual_package_with_generated, LoadedVirtualPackage,
    VirtualGeneratedFile, VirtualPackageLoadError, VirtualPackageModule, VirtualSourceFile,
};
pub use workspace::{
    load_workspace_project, LoadedWorkspaceProject, SourceOverlay, WorkspaceModule,
    WorkspaceProjectLoadError,
};
