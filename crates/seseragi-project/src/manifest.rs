mod dependency;
mod error;
mod location;
mod model;
mod parse;
mod requirement;
#[cfg(test)]
mod tests;

pub use error::ManifestError;
pub(crate) use location::{export_target_range, hash_seed_range};
pub use model::{
    DependencyKey, DependencyPath, DependencyVersionRequirement, LanguageRequirement, LayoutPath,
    Manifest, ManifestBenchmark, ManifestDependency, ManifestFilePath, ManifestForeignNative,
    ManifestForeignTypescript, ManifestLayout, ManifestPackage, ManifestProgramWasm, ManifestRun,
    ManifestTest, ManifestWeb, ProviderArtifactPath, RunSeed, SignalMode, TargetId,
};
pub use parse::parse_manifest;
pub use parse::valid_program_name;
pub(crate) use parse::validate_resolved_layout;
