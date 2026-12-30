use super::dependency::{parse_dependencies, RawDependency};
use super::model::{
    DeferredTables, LanguageRequirement, LayoutPath, Manifest, ManifestFilePath,
    ManifestForeignNative, ManifestForeignTypescript, ManifestLayout, ManifestPackage, ManifestRun,
    ManifestTest, ManifestWeb, RunSeed, SignalMode, TargetId,
};
use super::ManifestError;
use crate::{ModulePath, PackageName};
use semver::Version;
use serde::Deserialize;
use std::collections::BTreeMap;

pub fn parse_manifest(source: &str) -> Result<Manifest, ManifestError> {
    let raw = toml::from_str::<RawManifest>(source)
        .map_err(|error| ManifestError::toml(error, source))?;
    let package = parse_package(raw.package)?;
    let layout = parse_layout(raw.layout.unwrap_or_default())?;
    let exports = parse_exports(raw.exports)?;
    let dependencies = parse_dependencies(&package.name, raw.dependencies)?;
    let provider_artifacts = parse_provider_artifacts(raw.provider)?;
    let providers = parse_provider_selections(raw.providers)?;
    let run = raw.run.map(parse_run).transpose()?;
    let test = raw.test.map(parse_test).transpose()?;
    let (foreign_typescript, foreign_native) = match raw.foreign {
        Some(foreign) => (
            foreign
                .typescript
                .map(parse_foreign_typescript)
                .transpose()?,
            foreign.native.map(parse_foreign_native).transpose()?,
        ),
        None => (None, None),
    };

    Ok(Manifest {
        package,
        layout,
        exports,
        dependencies,
        provider_artifacts,
        providers,
        run,
        test,
        benchmark: raw.benchmark.map(parse_benchmark).transpose()?,
        foreign_typescript,
        foreign_native,
        web: raw.web.map(parse_web).transpose()?,
        build_profile: raw.build.and_then(|build| build.profile),
        deferred: DeferredTables {
            foreign: None,
            tool: raw.tool.map(|tools| {
                tools
                    .into_iter()
                    .map(|(name, table)| (name, toml::Value::Table(table)))
                    .collect()
            }),
        },
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawBuild {
    profile: Option<crate::BuildProfile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawWeb {
    index: Option<String>,
    public: Option<String>,
    #[serde(default)]
    programs: BTreeMap<String, RawProgramWasm>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawProgramWasm {
    module: String,
    exports: Vec<String>,
}

fn parse_web(raw: RawWeb) -> Result<ManifestWeb, ManifestError> {
    fn path(field: &'static str, value: String) -> Result<ManifestFilePath, ManifestError> {
        let path = parse_manifest_file_path(field, value)?;
        if matches!(
            path.as_str().split('/').next(),
            Some(".git" | ".seseragi" | "node_modules" | "dist")
        ) {
            return Err(ManifestError::InvalidManifestFilePath {
                field,
                value: path.as_str().to_owned(),
            });
        }
        Ok(path)
    }
    Ok(ManifestWeb {
        programs: raw
            .programs
            .into_iter()
            .map(|(name, program)| {
                let error = |reason| {
                    ManifestError::InvalidProgramWasm(format!("web.programs.{name}: {reason}"))
                };
                if !valid_program_name(&name) {
                    return Err(error("expected a portable lowercase program name"));
                }
                let module = ModulePath::parse(&program.module)
                    .map_err(|_| error("expected a canonical source module path"))?;
                if program.exports.is_empty() {
                    return Err(error("select nonempty, distinct public function names"));
                }
                validate_program_exports(&format!("web.programs.{name}"), &program.exports)?;
                Ok((
                    name,
                    super::model::ManifestProgramWasm {
                        module,
                        exports: program.exports,
                    },
                ))
            })
            .collect::<Result<_, _>>()?,
        index: raw
            .index
            .map(|value| path("web.index", value))
            .transpose()?,
        public: raw
            .public
            .map(|value| path("web.public", value))
            .transpose()?,
    })
}

/// Each export is a function, `function<Type>` or `name=function<Type>`;
/// the host names must be distinct.
fn validate_program_exports(owner: &str, exports: &[String]) -> Result<(), ManifestError> {
    let mut seen = std::collections::BTreeSet::new();
    for value in exports {
        let export = crate::ProgramExport::parse(value).map_err(|reason| {
            ManifestError::InvalidProgramWasm(format!("{owner}: exports: {reason}"))
        })?;
        if !seen.insert(export.name) {
            return Err(ManifestError::InvalidProgramWasm(format!(
                "{owner}: select nonempty, distinct public function names"
            )));
        }
    }
    Ok(())
}

pub fn valid_program_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(name, "con" | "prn" | "aux" | "nul")
        && !(name.len() == 4
            && (name.starts_with("com") || name.starts_with("lpt"))
            && matches!(name.as_bytes()[3], b'1'..=b'9'))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawForeignTypescript {
    resolver: String,
    manifest: String,
    lockfile: String,
    #[serde(default)]
    bindings: Option<String>,
}

fn parse_foreign_typescript(
    raw: RawForeignTypescript,
) -> Result<ManifestForeignTypescript, ManifestError> {
    Ok(ManifestForeignTypescript {
        resolver: parse_foreign_resolver(raw.resolver)?,
        manifest: parse_manifest_file_path("foreign.typescript.manifest", raw.manifest)?,
        lockfile: parse_manifest_file_path("foreign.typescript.lockfile", raw.lockfile)?,
        bindings: raw
            .bindings
            .map(|value| parse_manifest_file_path("foreign.typescript.bindings", value))
            .transpose()?,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawForeignNative {
    #[serde(rename = "crate")]
    crate_path: String,
    #[serde(default)]
    modules: BTreeMap<String, String>,
}

fn parse_foreign_native(raw: RawForeignNative) -> Result<ManifestForeignNative, ManifestError> {
    let crate_path = parse_manifest_file_path("foreign.native.crate", raw.crate_path)?;
    for (specifier, function) in &raw.modules {
        if specifier.is_empty() {
            return Err(ManifestError::InvalidForeignNative(
                "a module specifier is empty".into(),
            ));
        }
        if !rust_identifier(function) {
            return Err(ManifestError::InvalidForeignNative(format!(
                "`{function}` for {specifier:?} is not a Rust function name"
            )));
        }
    }
    Ok(ManifestForeignNative {
        crate_path,
        modules: raw.modules,
    })
}

/// A name the generated program can call as `crate::name`: an ASCII
/// identifier that is not a Rust keyword.
fn rust_identifier(value: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "_", "abstract", "as", "async", "await", "become", "box", "break", "const", "continue",
        "crate", "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if",
        "impl", "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv",
        "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true",
        "try", "type", "typeof", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
    ];
    let mut characters = value.chars();
    characters
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
        && !KEYWORDS.contains(&value)
}

fn parse_foreign_resolver(value: String) -> Result<TargetId, ManifestError> {
    if !valid_target_id(&value) {
        return Err(ManifestError::InvalidForeignResolver(value));
    }
    if value != "node" {
        return Err(ManifestError::UnsupportedForeignResolver(value));
    }
    Ok(TargetId::new(value))
}

fn parse_manifest_file_path(
    field: &'static str,
    value: String,
) -> Result<ManifestFilePath, ManifestError> {
    if value.is_empty()
        || value.starts_with('/')
        || value.contains('\\')
        || value
            .split('/')
            .next()
            .is_some_and(|segment| segment.contains(':'))
        || value
            .split('/')
            .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
    {
        return Err(ManifestError::InvalidManifestFilePath { field, value });
    }
    Ok(ManifestFilePath::new(value))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawManifest {
    build: Option<RawBuild>,
    package: RawPackage,
    #[serde(default)]
    layout: Option<RawLayout>,
    #[serde(default)]
    exports: BTreeMap<toml::Spanned<String>, String>,
    #[serde(default)]
    dependencies: BTreeMap<String, RawDependency>,
    #[serde(default)]
    provider: Option<RawProvider>,
    #[serde(default)]
    providers: BTreeMap<String, String>,
    #[serde(default)]
    foreign: Option<RawForeign>,
    #[serde(default)]
    web: Option<RawWeb>,
    #[serde(default)]
    run: Option<RawRun>,
    #[serde(default)]
    test: Option<RawTest>,
    #[serde(default)]
    benchmark: Option<RawBenchmark>,
    #[serde(default)]
    tool: Option<BTreeMap<String, toml::Table>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawForeign {
    #[serde(default)]
    typescript: Option<RawForeignTypescript>,
    #[serde(default)]
    native: Option<RawForeignNative>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawProvider {
    artifacts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawPackage {
    name: String,
    version: String,
    language: String,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
struct RawLayout {
    source: String,
    tests: String,
    benchmarks: String,
    generated: String,
}

impl Default for RawLayout {
    fn default() -> Self {
        Self {
            source: "src".to_owned(),
            tests: "tests".to_owned(),
            benchmarks: "benchmarks".to_owned(),
            generated: ".seseragi/generated".to_owned(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawRun {
    entry: String,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    signal_mode: Option<RawSignalMode>,
    #[serde(default)]
    shutdown_grace_ms: Option<u64>,
    #[serde(default)]
    hash_seed: Option<RawSeed>,
    #[serde(default)]
    random_seed: Option<RawSeed>,
    #[serde(default)]
    exports: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, expecting = "a table")]
struct RawTest {
    target: Option<String>,
    jobs: usize,
    timeout_ms: u64,
    cleanup_grace_ms: u64,
    seed: i64,
}

impl Default for RawTest {
    fn default() -> Self {
        Self {
            target: None,
            jobs: 1,
            timeout_ms: 30_000,
            cleanup_grace_ms: 5_000,
            seed: 0,
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawSignalMode {
    #[default]
    Cancel,
    Forward,
}

#[derive(Clone, Deserialize)]
#[serde(untagged, expecting = "expected `\"entropy\"` or an integer")]
enum RawSeed {
    Name(String),
    Fixed(i64),
}

impl Default for RawSeed {
    fn default() -> Self {
        Self::Name("entropy".to_owned())
    }
}

fn parse_package(raw: RawPackage) -> Result<ManifestPackage, ManifestError> {
    let name = PackageName::parse(&raw.name).map_err(ManifestError::PackageName)?;
    let version = Version::parse(&raw.version)
        .map_err(|_| ManifestError::InvalidVersion(raw.version.clone()))?;
    validate_language_requirement(&raw.language)?;
    Ok(ManifestPackage {
        name,
        version,
        language: LanguageRequirement::new(raw.language),
    })
}

fn validate_language_requirement(value: &str) -> Result<(), ManifestError> {
    super::requirement::validate(value)
        .then_some(())
        .ok_or_else(|| ManifestError::InvalidLanguageRequirement(value.to_owned()))
}

fn parse_layout(raw: RawLayout) -> Result<ManifestLayout, ManifestError> {
    let layout = ManifestLayout {
        source: parse_layout_path("layout.source", raw.source)?,
        tests: parse_layout_path("layout.tests", raw.tests)?,
        benchmarks: parse_layout_path("layout.benchmarks", raw.benchmarks)?,
        generated: parse_layout_path("layout.generated", raw.generated)?,
    };
    let roots = [
        ("layout.source", &layout.source),
        ("layout.tests", &layout.tests),
        ("layout.benchmarks", &layout.benchmarks),
        ("layout.generated", &layout.generated),
    ];
    for (index, (left_name, left)) in roots.iter().enumerate() {
        for (right_name, right) in &roots[index + 1..] {
            if paths_overlap(left, right) {
                return Err(ManifestError::OverlappingLayoutRoots {
                    left: left_name,
                    right: right_name,
                });
            }
        }
    }
    Ok(layout)
}

fn parse_layout_path(field: &'static str, value: String) -> Result<LayoutPath, ManifestError> {
    if value.is_empty()
        || crate::module_path::has_drive_prefix(&value)
        || value.starts_with('/')
        || value.contains('\\')
        || value
            .split('/')
            .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
    {
        return Err(ManifestError::InvalidLayoutPath { field, value });
    }
    Ok(LayoutPath::new(value))
}

fn paths_overlap(left: &LayoutPath, right: &LayoutPath) -> bool {
    let left = left.segments().collect::<Vec<_>>();
    let right = right.segments().collect::<Vec<_>>();
    left.starts_with(&right) || right.starts_with(&left)
}

/// Checks layout root overlap after resolving symlinks within `package_root`.
/// Links that escape `package_root` are skipped here so filesystem root loading
/// continues to report them as root escapes.
pub(crate) fn validate_resolved_layout(
    package_root: &std::path::Path,
    layout: &ManifestLayout,
) -> Result<(), ManifestError> {
    let package_root =
        std::fs::canonicalize(package_root).unwrap_or_else(|_| package_root.to_owned());
    let roots = [
        ("layout.source", &layout.source),
        ("layout.tests", &layout.tests),
        ("layout.benchmarks", &layout.benchmarks),
        ("layout.generated", &layout.generated),
    ];
    let resolved = roots
        .iter()
        .map(|(name, path)| (*name, canonicalize_layout_root(&package_root, path)))
        .collect::<Vec<_>>();
    for (index, (left_name, left)) in resolved.iter().enumerate() {
        let Some(left) = left else {
            continue;
        };
        for (right_name, right) in &resolved[index + 1..] {
            let Some(right) = right else {
                continue;
            };
            if left.starts_with(right) || right.starts_with(left) {
                return Err(ManifestError::OverlappingLayoutRoots {
                    left: left_name,
                    right: right_name,
                });
            }
        }
    }
    Ok(())
}

fn canonicalize_layout_root(
    package_root: &std::path::Path,
    layout: &LayoutPath,
) -> Option<std::path::PathBuf> {
    let mut current = package_root.join(layout.as_str());
    let mut missing = Vec::new();
    loop {
        match std::fs::canonicalize(&current) {
            Ok(mut canonical) => {
                for segment in missing.into_iter().rev() {
                    canonical.push(segment);
                }
                return canonical.starts_with(package_root).then_some(canonical);
            }
            Err(_) => {
                let name = current.file_name()?.to_owned();
                missing.push(name);
                if !current.pop() || !current.starts_with(package_root) {
                    return None;
                }
            }
        }
    }
}

fn parse_exports(
    raw: BTreeMap<toml::Spanned<String>, String>,
) -> Result<BTreeMap<String, ModulePath>, ManifestError> {
    let mut declarations: Vec<_> = raw.into_iter().collect();
    declarations.sort_by_key(|(key, _)| key.span().start);
    let mut exports = BTreeMap::new();
    for (key, target) in declarations {
        let range = key.span();
        let key = key.into_inner();
        let name = if key == "." {
            key
        } else {
            ModulePath::parse(&key)
                .map_err(|error| ManifestError::InvalidExportKey(key, error))?
                .as_str()
                .to_owned()
        };
        let std::collections::btree_map::Entry::Vacant(entry) = exports.entry(name.clone()) else {
            return Err(ManifestError::Toml {
                message: format!(
                    "duplicate export key `{name}` after NFC normalization; remove one declaration"
                ),
                range: Some(range),
            });
        };
        entry.insert(
            ModulePath::parse(&target)
                .map_err(|error| ManifestError::InvalidExportTarget(target, error))?,
        );
    }
    Ok(exports)
}

fn parse_run(raw: RawRun) -> Result<ManifestRun, ManifestError> {
    let entry = ModulePath::parse(&raw.entry)
        .map_err(|error| ManifestError::InvalidRunEntry(raw.entry, error))?;
    let target = raw.target.map(parse_target).transpose()?;
    let wasm = target
        .as_ref()
        .is_some_and(|target| target.as_str() == "wasm");
    let exports = match raw.exports {
        Some(exports) if exports.is_empty() => {
            return Err(ManifestError::InvalidProgramWasm(
                "run: select nonempty, distinct public function names".to_owned(),
            ))
        }
        Some(exports) => {
            validate_program_exports("run", &exports)?;
            exports
        }
        None => Vec::new(),
    };
    if wasm {
        // A program WASM library has no process to signal or shut down, and
        // each instance seeds its own Map and Set hashing from the host.
        if exports.is_empty() {
            return Err(ManifestError::InvalidProgramWasm(
                "run: the wasm target needs nonempty run.exports".to_owned(),
            ));
        }
        if raw.signal_mode.is_some()
            || raw.shutdown_grace_ms.is_some()
            || raw.hash_seed.is_some()
            || raw.random_seed.is_some()
        {
            return Err(ManifestError::InvalidProgramWasm(
                "run: the wasm target has no signal_mode, shutdown_grace_ms, hash_seed or random_seed"
                    .to_owned(),
            ));
        }
    }
    if target
        .as_ref()
        .is_some_and(|target| target.as_str() == "web")
    {
        if raw.signal_mode.is_some() {
            return Err(ManifestError::WebSignalSetting("signal_mode"));
        }
        if raw.shutdown_grace_ms.is_some() {
            return Err(ManifestError::WebSignalSetting("shutdown_grace_ms"));
        }
    }
    let signal_mode = match raw.signal_mode.unwrap_or_default() {
        RawSignalMode::Cancel => SignalMode::Cancel,
        RawSignalMode::Forward => SignalMode::Forward,
    };
    if signal_mode == SignalMode::Forward && raw.shutdown_grace_ms.is_some() {
        return Err(ManifestError::ShutdownGraceWithForwardSignal);
    }
    Ok(ManifestRun {
        entry,
        target,
        signal_mode,
        shutdown_grace_ms: match (signal_mode, raw.shutdown_grace_ms) {
            (SignalMode::Cancel, value) => Some(value.unwrap_or(10_000)),
            (SignalMode::Forward, _) => None,
        },
        hash_seed: parse_seed("run.hash_seed", raw.hash_seed.unwrap_or_default())?,
        random_seed: parse_seed("run.random_seed", raw.random_seed.unwrap_or_default())?,
        exports,
    })
}

fn parse_test(raw: RawTest) -> Result<ManifestTest, ManifestError> {
    if raw.jobs == 0 {
        return Err(ManifestError::InvalidTestSetting(
            "test.jobs must be positive".to_owned(),
        ));
    }
    if raw.timeout_ms == 0 {
        return Err(ManifestError::InvalidTestSetting(
            "test.timeout_ms must be positive".to_owned(),
        ));
    }
    Ok(ManifestTest {
        target: raw.target.map(parse_target).transpose()?,
        jobs: raw.jobs,
        timeout_ms: raw.timeout_ms,
        cleanup_grace_ms: raw.cleanup_grace_ms,
        seed: raw.seed,
    })
}

fn parse_target(value: String) -> Result<TargetId, ManifestError> {
    if valid_target_id(&value) {
        Ok(TargetId::new(value))
    } else {
        Err(ManifestError::InvalidTarget(value))
    }
}

fn valid_target_id(value: &str) -> bool {
    valid_kebab_identifier(value)
}

fn parse_provider_artifacts(
    raw: Option<RawProvider>,
) -> Result<Vec<super::model::ProviderArtifactPath>, ManifestError> {
    let mut seen = std::collections::BTreeSet::new();
    raw.map(|provider| provider.artifacts)
        .unwrap_or_default()
        .into_iter()
        .map(|value| {
            if value.is_empty()
                || value.starts_with('/')
                || value.contains('\\')
                || value
                    .split('/')
                    .next()
                    .is_some_and(|segment| segment.contains(':'))
                || value
                    .split('/')
                    .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
                || !value.ends_with(".json")
            {
                return Err(ManifestError::InvalidProviderArtifact(value));
            }
            if !seen.insert(value.clone()) {
                return Err(ManifestError::DuplicateProviderArtifact(value));
            }
            Ok(super::model::ProviderArtifactPath::new(value))
        })
        .collect()
}

fn parse_provider_selections(
    selections: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, ManifestError> {
    for (service, provider) in &selections {
        if !valid_service_identity(service) {
            return Err(ManifestError::InvalidProviderService(service.clone()));
        }
        if !valid_provider_identity(provider) {
            return Err(ManifestError::InvalidProviderSelection(provider.clone()));
        }
    }
    Ok(selections)
}

fn valid_service_identity(value: &str) -> bool {
    value.rsplit_once("::").is_some_and(|(module, symbol)| {
        let segments = module
            .split("::")
            .flat_map(|part| part.split('/'))
            .collect::<Vec<_>>();
        segments.len() >= 2
            && !matches!(
                segments.first().copied(),
                Some(
                    "browser"
                        | "bun"
                        | "deno"
                        | "javascript"
                        | "native"
                        | "node"
                        | "typescript"
                        | "wasi"
                )
            )
            && segments.into_iter().all(valid_kebab_identifier)
            && valid_upper_camel_identifier(symbol)
    })
}

fn valid_provider_identity(value: &str) -> bool {
    value.split_once('#').is_some_and(|(package, name)| {
        !package.is_empty()
            && !matches!(package.split('/').next(), Some("std" | "self" | "gen"))
            && package.split('/').all(valid_kebab_identifier)
            && valid_kebab_identifier(name)
            && !name.contains('#')
    })
}

fn valid_kebab_identifier(value: &str) -> bool {
    value
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase())
        && !value.ends_with('-')
        && !value.contains("--")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn valid_upper_camel_identifier(value: &str) -> bool {
    value.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn parse_seed(field: &'static str, seed: RawSeed) -> Result<RunSeed, ManifestError> {
    match seed {
        RawSeed::Name(name) if name == "entropy" => Ok(RunSeed::Entropy),
        RawSeed::Name(value) => Err(ManifestError::InvalidSeed { field, value }),
        RawSeed::Fixed(value) => Ok(RunSeed::Fixed(value)),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table")]
struct RawBenchmark {
    target: Option<String>,
    warmup: Option<u64>,
    samples: Option<u64>,
    minimum_sample_ms: Option<u64>,
    regression_threshold_percent: Option<f64>,
}

fn parse_benchmark(raw: RawBenchmark) -> Result<super::ManifestBenchmark, ManifestError> {
    let value = super::ManifestBenchmark {
        target: raw.target.map(parse_target).transpose()?,
        warmup: raw.warmup.unwrap_or(10),
        samples: raw.samples.unwrap_or(50),
        minimum_sample_ms: raw.minimum_sample_ms.unwrap_or(100),
        regression_threshold_percent: raw.regression_threshold_percent.unwrap_or(5.0),
    };
    if value.samples < 3
        || value.warmup > 9_007_199_254_740_991
        || value.samples > 9_007_199_254_740_991
        || value.minimum_sample_ms > 9_007_199_254_740_991
        || value.minimum_sample_ms == 0
        || !value.regression_threshold_percent.is_finite()
        || value.regression_threshold_percent < 0.0
    {
        return Err(ManifestError::InvalidBenchmarkSetting("benchmark requires samples >= 3, minimum_sample_ms > 0 and finite nonnegative regression_threshold_percent".to_owned()));
    }
    Ok(value)
}
