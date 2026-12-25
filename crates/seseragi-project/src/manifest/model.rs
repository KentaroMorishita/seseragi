use crate::{ModulePath, PackageName};
use semver::Version;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub package: ManifestPackage,
    pub layout: ManifestLayout,
    pub exports: BTreeMap<String, ModulePath>,
    pub dependencies: BTreeMap<DependencyKey, ManifestDependency>,
    pub provider_artifacts: Vec<ProviderArtifactPath>,
    pub providers: BTreeMap<String, String>,
    pub run: Option<ManifestRun>,
    pub test: Option<ManifestTest>,
    pub benchmark: Option<ManifestBenchmark>,
    pub foreign_typescript: Option<ManifestForeignTypescript>,
    pub foreign_native: Option<ManifestForeignNative>,
    pub web: Option<ManifestWeb>,
    pub build_profile: Option<crate::BuildProfile>,
    pub(crate) deferred: DeferredTables,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestWeb {
    pub index: Option<ManifestFilePath>,
    pub public: Option<ManifestFilePath>,
    pub programs: BTreeMap<String, ManifestProgramWasm>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestProgramWasm {
    pub module: ModulePath,
    pub exports: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestForeignTypescript {
    pub resolver: TargetId,
    pub manifest: ManifestFilePath,
    pub lockfile: ManifestFilePath,
    pub bindings: Option<ManifestFilePath>,
}

/// `[foreign.native]`: the Rust crate in the package that bridges `foreign`
/// blocks on the native target (spec 7.16), and the crate function that
/// returns the bridge of each specifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestForeignNative {
    pub crate_path: ManifestFilePath,
    /// A `foreign` specifier as written, to the crate's public function.
    pub modules: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestFilePath(String);

impl ManifestFilePath {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderArtifactPath(String);

impl ProviderArtifactPath {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DependencyKey(String);

impl DependencyKey {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for DependencyKey {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManifestDependency {
    Registry {
        package: PackageName,
        version: DependencyVersionRequirement,
    },
    Path {
        package: PackageName,
        path: DependencyPath,
    },
}

impl ManifestDependency {
    pub const fn package(&self) -> &PackageName {
        match self {
            Self::Registry { package, .. } | Self::Path { package, .. } => package,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyVersionRequirement(String);

impl DependencyVersionRequirement {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn matches(&self, version: &Version) -> bool {
        super::requirement::matches(&self.0, version)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyPath(String);

impl DependencyPath {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestPackage {
    pub name: PackageName,
    pub version: Version,
    pub language: LanguageRequirement,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LanguageRequirement(String);

impl LanguageRequirement {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn matches(&self, version: &Version) -> bool {
        super::requirement::matches(&self.0, version)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestLayout {
    pub source: LayoutPath,
    pub tests: LayoutPath,
    pub benchmarks: LayoutPath,
    pub generated: LayoutPath,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayoutPath(String);

impl LayoutPath {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestRun {
    pub entry: ModulePath,
    pub target: Option<TargetId>,
    pub signal_mode: SignalMode,
    pub shutdown_grace_ms: Option<u64>,
    pub hash_seed: RunSeed,
    pub random_seed: RunSeed,
    /// The functions of `entry` the wasm target builds into a program WASM,
    /// written as in `web.programs.<name>.exports`.
    pub exports: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestTest {
    pub target: Option<TargetId>,
    pub jobs: usize,
    pub timeout_ms: u64,
    pub cleanup_grace_ms: u64,
    pub seed: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetId(String);

impl TargetId {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignalMode {
    Cancel,
    Forward,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunSeed {
    Entropy,
    Fixed(i64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DeferredTables {
    pub foreign: Option<toml::Table>,
    pub tool: Option<toml::Table>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ManifestBenchmark {
    pub target: Option<TargetId>,
    pub warmup: u64,
    pub samples: u64,
    pub minimum_sample_ms: u64,
    pub regression_threshold_percent: f64,
}

impl Manifest {
    /// The value of `[tool.<name>]`, which only that tool gives a meaning.
    pub fn tool(&self, name: &str) -> Option<&toml::Value> {
        self.deferred.tool.as_ref()?.get(name)
    }
}
