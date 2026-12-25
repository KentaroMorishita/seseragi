//! Provider selection for native builds through the native toolchain catalog
//! (spec 15.54–15.55): explicit selections, toolchain defaults and the
//! diagnostics follow the same rules as the TypeScript targets.
use seseragi_backend_rust::{
    NativeClockProvider, NativeProviderSelectionOrigin, RustTargetOptions,
};
use seseragi_driver::{ProjectProviderDiagnostic, ProviderResolution};
use std::collections::BTreeMap;
use std::path::Path;

const CLOCK: &str = "std/clock::Clock";

/// How a native build picks providers.
#[derive(Clone, Copy)]
pub(crate) enum NativeSelection<'a> {
    /// `experimental` commands: `--provider service=identity` flags. A Clock
    /// still needs an explicit selection there.
    CommandLine(&'a [(String, String)]),
    /// `run` / `build --target native`: the toolchain defaults apply.
    ToolchainDefault,
}

/// The explicit selections of one build and where each came from.
pub(crate) struct ExplicitSelections {
    providers: BTreeMap<String, String>,
    origins: BTreeMap<String, NativeProviderSelectionOrigin>,
    toolchain_default: bool,
    manifest: Option<std::path::PathBuf>,
    /// Rust providers of the root's direct dependencies, which are candidates
    /// beside the toolchain catalog (spec 15.11).
    externals: Vec<super::native_provider_crates::ExternalProvider>,
    /// Why a selected provider of a direct dependency is not a candidate.
    other_backends: BTreeMap<String, String>,
}

impl ExplicitSelections {
    pub(crate) fn with_artifacts(
        mut self,
        artifacts: &[crate::provider_artifacts::ProviderArtifact<'_>],
        lock: &[seseragi_project::LockPackage],
    ) -> Result<Self, String> {
        self.externals = super::native_provider_crates::load(artifacts, lock)?;
        self.other_backends = self
            .providers
            .values()
            .filter_map(|provider| {
                let reason =
                    crate::provider_artifacts::unavailable_reason(artifacts, provider, "rust")?;
                Some((provider.clone(), reason))
            })
            .collect();
        Ok(self)
    }

    fn external(&self, identity: &str) -> Option<&super::native_provider_crates::ExternalProvider> {
        self.externals
            .iter()
            .find(|external| external.candidate.manifest.identity == identity)
    }

    /// Selects the provider that resolution chose for a Host Embedding's
    /// environment. The emitter compiles every function, so it applies to the
    /// functions that the host cannot call too.
    pub(crate) fn select(&mut self, service: &str, provider: &str) {
        self.providers
            .entry(service.to_owned())
            .or_insert_with(|| provider.to_owned());
    }

    /// The library name the program refers to a provider's crate by.
    pub(crate) fn library(&self, crate_: &super::native_cargo::ProviderCrate) -> String {
        self.externals
            .iter()
            .find(|external| external.linked.directory == crate_.directory)
            .expect("a linked crate comes from an external provider")
            .library
            .clone()
    }

    /// The provider crates a program with these target options links, each
    /// once even when it implements several services.
    pub(crate) fn linked(
        &self,
        options: &RustTargetOptions,
    ) -> Vec<super::native_cargo::ProviderCrate> {
        let clock = match &options.clock_provider {
            Some(NativeClockProvider::External(external)) => Some(&external.identity),
            _ => None,
        };
        let mut linked: Vec<super::native_cargo::ProviderCrate> = Vec::new();
        for identity in clock.into_iter().chain(
            options
                .external_providers
                .values()
                .map(|external| &external.identity),
        ) {
            if let Some(provider) = self.external(identity) {
                if !linked
                    .iter()
                    .any(|crate_| crate_.directory == provider.linked.directory)
                {
                    linked.push(provider.linked.clone());
                }
            }
        }
        linked
    }

    /// The program's binding of an external provider; it passes the same
    /// compatibility filter as resolution, which an experimental `--entry`
    /// skips (spec 15.12).
    fn external_binding(
        &self,
        identity: &str,
    ) -> Result<Option<seseragi_backend_rust::NativeExternalProvider>, String> {
        let Some(external) = self.external(identity) else {
            return Ok(None);
        };
        compatible(&external.candidate, external.required)?;
        Ok(Some(seseragi_backend_rust::NativeExternalProvider {
            identity: identity.to_owned(),
            crate_name: external.library.clone(),
            export: external.candidate.manifest.entry.export_name.clone(),
        }))
    }

    /// The Clock provider for an identity: a built-in host or an external
    /// provider crate.
    fn clock_provider(&self, identity: &str) -> Result<NativeClockProvider, String> {
        if let Some(external) = self.external_binding(identity)? {
            return Ok(NativeClockProvider::External(external));
        }
        NativeClockProvider::from_identity(identity).map_err(|error| error.to_string())
    }
}

/// Parses one `--provider service=identity` flag.
pub(crate) fn parse_flag(value: &str) -> Result<(String, String), String> {
    match value.split_once('=') {
        Some((service, provider)) if !service.is_empty() && !provider.is_empty() => {
            Ok((service.to_owned(), provider.to_owned()))
        }
        _ => Err("SES-RUST-0001: --provider requires service=provider-identity".to_owned()),
    }
}

/// Merges the command line with the root manifest's `[providers]`. Neither
/// wins when both name the same service differently (spec 15.55).
pub(crate) fn explicit_selections(
    selection: NativeSelection<'_>,
    manifest: Option<(&BTreeMap<String, String>, &Path)>,
) -> Result<ExplicitSelections, String> {
    let mut providers = BTreeMap::new();
    let mut origins = BTreeMap::new();
    let toolchain_default = match selection {
        NativeSelection::CommandLine(flags) => {
            for (service, provider) in flags {
                if providers
                    .insert(service.clone(), provider.clone())
                    .is_some()
                {
                    return Err(format!(
                        "SES-RUST-0001: --provider selects {service} more than once"
                    ));
                }
                origins.insert(service.clone(), NativeProviderSelectionOrigin::CommandLine);
            }
            false
        }
        NativeSelection::ToolchainDefault => true,
    };
    if let Some((selections, path)) = manifest {
        for (service, provider) in selections {
            match providers.get(service) {
                Some(selected) if selected != provider => {
                    return Err(format!(
                        "{}: SES-RUST-0001: --provider {service}={selected} conflicts with the manifest provider selection {provider}; remove one of them",
                        path.display()
                    ));
                }
                Some(_) => {}
                None => {
                    providers.insert(service.clone(), provider.clone());
                    origins.insert(service.clone(), NativeProviderSelectionOrigin::Explicit);
                }
            }
        }
    }
    Ok(ExplicitSelections {
        providers,
        origins,
        toolchain_default,
        manifest: manifest.map(|(_, path)| path.to_path_buf()),
        externals: Vec::new(),
        other_backends: BTreeMap::new(),
    })
}

/// The native catalog with these explicit selections. Each `--provider`
/// must name a provider of the catalog for its service, whatever the program
/// uses, as the emitter compiles every function of the program.
pub(crate) fn configuration(
    explicit: &ExplicitSelections,
) -> Result<seseragi_driver::ProjectProviderConfiguration, String> {
    let mut configuration = seseragi_runtime::native_process_provider_configuration()?;
    configuration.context.explicit = explicit.providers.clone();
    configuration.candidates.extend(
        explicit
            .externals
            .iter()
            .map(|external| external.candidate.clone()),
    );
    for (service, origin) in &explicit.origins {
        if *origin == NativeProviderSelectionOrigin::CommandLine {
            let provider = &explicit.providers[service];
            if !in_catalog(&configuration, service, provider) {
                return Err(unavailable("--provider", service, provider, explicit));
            }
        }
    }
    Ok(configuration)
}

/// The compatibility filter of spec 15.12 for an external candidate on the
/// native target, in its diagnostic order.
fn compatible(
    candidate: &seseragi_driver::ProviderCandidate,
    required: seseragi_driver::ContractVersion,
) -> Result<(), String> {
    let manifest = &candidate.manifest;
    let reject = |code: &str, label: &str, reason: String| {
        Err(format!(
            "SES-{code} {label}: {} for {}: {reason}\n  target: native-process",
            manifest.identity, manifest.service
        ))
    };
    if !manifest
        .targets
        .iter()
        .any(|target| target == seseragi_runtime::NATIVE_PROCESS_TARGET)
    {
        return reject(
            "K0203",
            "provider.target-mismatch",
            "it does not target native-process".into(),
        );
    }
    if manifest.contract_version.major != required.major
        || manifest.contract_version.minor < required.minor
    {
        return reject(
            "K0204",
            "provider.contract-mismatch",
            format!(
                "it implements Contract {}.{}, but {}.{} is required",
                manifest.contract_version.major,
                manifest.contract_version.minor,
                required.major,
                required.minor
            ),
        );
    }
    if manifest.backend.family != "rust" || manifest.backend.abi_major != 1 {
        return reject(
            "K0205",
            "provider.abi-mismatch",
            format!(
                "it uses backend {} ABI {}, but native uses rust ABI 1",
                manifest.backend.family, manifest.backend.abi_major
            ),
        );
    }
    if let Some(feature) = manifest.requires.runtime_features.first() {
        return reject(
            "K0206",
            "provider.runtime-feature-mismatch",
            format!("the native runtime has no feature {feature}"),
        );
    }
    Ok(())
}

fn in_catalog(
    configuration: &seseragi_driver::ProjectProviderConfiguration,
    service: &str,
    provider: &str,
) -> bool {
    configuration.candidates.iter().any(|candidate| {
        candidate.manifest.identity == provider && candidate.manifest.service == service
    })
}

fn unavailable(
    origin: &str,
    service: &str,
    provider: &str,
    explicit: &ExplicitSelections,
) -> String {
    let reason = explicit
        .other_backends
        .get(provider)
        .map_or_else(String::new, |reason| format!("; {reason}"));
    format!("{origin}: SES-K0208 provider.selection-unavailable: {service} selects {provider}, which is not a provider of the native toolchain catalog{reason}\n  target: native-process")
}

/// Chooses the Clock host the generated program uses. When resolution failed,
/// the emitter still runs first so that its source diagnostics take
/// precedence; the resolution diagnostic is reported after it.
/// Whether a native Host Embedding can serve `service`.
/// The process, its signals and its standard input belong to the host
/// program.
pub(crate) fn embedded_service(service: &str) -> bool {
    [
        CLOCK,
        "std/prelude::Console",
        "std/log::Logger",
        seseragi_backend_rust::ENTROPY_SERVICE,
        seseragi_backend_rust::RANDOM_SERVICE,
        seseragi_backend_rust::CHILD_PROCESSES_SERVICE,
        seseragi_backend_rust::FILESYSTEM_SERVICE,
        seseragi_backend_rust::TIMEZONES_SERVICE,
        seseragi_backend_rust::HTTP_SERVER_SERVICE,
        seseragi_backend_rust::WEBSOCKET_SERVER_SERVICE,
        seseragi_backend_rust::HTTP_CLIENT_SERVICE,
        seseragi_backend_rust::WEBSOCKET_CLIENT_SERVICE,
        seseragi_backend_rust::SQLITE_SERVICE,
        seseragi_backend_rust::POSTGRES_SERVICE,
    ]
    .contains(&service)
}

pub(crate) fn target_options(
    explicit: &ExplicitSelections,
    resolution: Option<Result<&ProviderResolution, &ProjectProviderDiagnostic>>,
) -> Result<RustTargetOptions, String> {
    let resolved = match resolution {
        Some(Ok(resolution)) => resolution
            .selected
            .iter()
            .find(|selection| selection.service == CLOCK)
            .map(|selection| selection.provider.as_str()),
        Some(Err(_)) | None => None,
    };
    // A function other than `main` can use Clock too, since the emitter
    // compiles all of them, so an explicit native Clock applies even when
    // `main` does not require it.
    let explicit_clock = explicit
        .providers
        .get(CLOCK)
        .map(String::as_str)
        .filter(|identity| {
            explicit.external(identity).is_some()
                || NativeClockProvider::from_identity(identity).is_ok()
        });
    let origin = explicit.origins.get(CLOCK).copied();
    let (provider, origin) = match (resolved.or(explicit_clock), origin) {
        (Some(provider), Some(origin)) if explicit_clock == Some(provider) => {
            (Some(provider), origin)
        }
        (Some(provider), _) if explicit.toolchain_default => (
            Some(provider),
            NativeProviderSelectionOrigin::ToolchainDefault,
        ),
        // An experimental build without a Clock selection: the emitter
        // rejects a program that uses Clock, as before the catalog.
        (Some(_), _) => (None, NativeProviderSelectionOrigin::default()),
        (None, _) if explicit.toolchain_default => (
            Some(seseragi_backend_rust::NATIVE_CLOCK_PROVIDER),
            NativeProviderSelectionOrigin::ToolchainDefault,
        ),
        (None, _) => (None, NativeProviderSelectionOrigin::default()),
    };
    let clock_provider = provider
        .map(|identity| explicit.clock_provider(identity))
        .transpose()?;
    // HttpClient and WebSocketClient use the toolchain's client crate, and the
    // other services their built-in hosts, unless resolution or an explicit
    // selection names a dependency's Rust provider.
    let mut external_providers = BTreeMap::new();
    for service in [
        seseragi_backend_rust::ENTROPY_SERVICE,
        seseragi_backend_rust::RANDOM_SERVICE,
        seseragi_backend_rust::CHILD_PROCESSES_SERVICE,
        seseragi_backend_rust::FILESYSTEM_SERVICE,
        seseragi_backend_rust::TIMEZONES_SERVICE,
        seseragi_backend_rust::HTTP_CLIENT_SERVICE,
        seseragi_backend_rust::WEBSOCKET_CLIENT_SERVICE,
        seseragi_backend_rust::HTTP_SERVER_SERVICE,
        seseragi_backend_rust::WEBSOCKET_SERVER_SERVICE,
        seseragi_backend_rust::SQLITE_SERVICE,
        seseragi_backend_rust::POSTGRES_SERVICE,
    ] {
        let resolved = match resolution {
            Some(Ok(resolution)) => resolution
                .selected
                .iter()
                .find(|selection| selection.service == service)
                .map(|selection| selection.provider.as_str()),
            Some(Err(_)) | None => None,
        };
        let Some(identity) = resolved
            .or_else(|| explicit.providers.get(service).map(String::as_str))
            // The toolchain's clients are providers of a crate too.
            .or_else(|| super::native_clients::default_identity(service))
        else {
            continue;
        };
        if let Some(client) = super::native_clients::binding(identity) {
            external_providers.insert(service.to_owned(), client);
        } else if let Some(external) = explicit.external_binding(identity)? {
            external_providers.insert(service.to_owned(), external);
        }
    }
    Ok(RustTargetOptions {
        clock_provider,
        clock_selection_origin: origin,
        external_providers,
        ..RustTargetOptions::default()
    })
}

/// Resolves the providers of `main` when the build's entry is an effectful
/// `main`. Another experimental `--entry` function is not resolved: its
/// `--provider` flags go to the emitter as they are.
pub(crate) fn resolve(
    has_requirements: bool,
    resolve: impl FnOnce() -> Result<ProviderResolution, ProjectProviderDiagnostic>,
) -> Option<Result<ProviderResolution, ProjectProviderDiagnostic>> {
    has_requirements.then(resolve)
}

/// Renders a provider resolution diagnostic like the TypeScript targets do.
pub(crate) fn render(
    diagnostic: &ProjectProviderDiagnostic,
    explicit: &ExplicitSelections,
) -> String {
    let mut diagnostic = diagnostic.clone();
    let provider = diagnostic.details.provider.as_ref();
    if let (Some(reason), "SES-K0208") = (
        provider.and_then(|provider| explicit.other_backends.get(provider)),
        diagnostic.code.as_str(),
    ) {
        diagnostic.message = format!("{}; {reason}", diagnostic.message);
    }
    crate::local_project::render_provider_diagnostic(&diagnostic)
}

/// The provider services the emitted program uses: those `main` resolved
/// and those of every function the emitter compiled.
pub(crate) fn used_services(
    resolution: Option<&ProviderResolution>,
    capabilities: &[String],
) -> std::collections::BTreeSet<String> {
    let mut services = resolution
        .into_iter()
        .flat_map(|resolution| &resolution.selected)
        .map(|selection| selection.service.clone())
        .collect::<std::collections::BTreeSet<_>>();
    for capability in capabilities {
        let service = match capability.as_str() {
            "clock-sleep" | "clock-now" => CLOCK,
            "filesystem-async" => "std/fs::FileSystem",
            "child-process" => "std/child-process::ChildProcesses",
            "random" => "std/random::Random",
            "entropy" => "std/entropy::Entropy",
            "http-client" => "std/http::HttpClient",
            "http-server" => "std/http/server::HttpServer",
            "websocket-client" => "std/websocket::WebSocketClient",
            "websocket-server" => "std/websocket/server::WebSocketServer",
            "sqlite" => "seseragi/sqlite::Sqlite",
            "postgres" => "seseragi/postgres::Postgres",
            _ => continue,
        };
        services.insert(service.to_owned());
    }
    services
}

/// Rejects, for the services the program uses, what the native backend
/// cannot run: a manifest selection that is neither in the native catalog
/// nor a direct dependency's Rust provider, and a dependency's
/// `[providers]` (spec 15.13).
pub(crate) fn admit(
    used: &std::collections::BTreeSet<String>,
    explicit: &ExplicitSelections,
    project: Option<&seseragi_project::LoadedLocalProject>,
) -> Result<(), String> {
    if used.is_empty() {
        return Ok(());
    }
    let configuration = configuration(explicit)?;
    for service in used {
        if let (Some(provider), Some(NativeProviderSelectionOrigin::Explicit)) = (
            explicit.providers.get(service),
            explicit.origins.get(service),
        ) {
            if !in_catalog(&configuration, service, provider) {
                let origin = explicit.manifest.as_ref().map_or_else(
                    || "seseragi.toml".to_owned(),
                    |path| path.display().to_string(),
                );
                return Err(unavailable(&origin, service, provider, explicit));
            }
        }
    }
    let Some(project) = project else {
        return Ok(());
    };
    for (identity, package) in project.packages().packages() {
        let manifest_path = package.root().join("seseragi.toml");
        if identity == project.packages().root() {
            continue;
        }
        if let Some(service) = used
            .iter()
            .find(|service| package.manifest().providers.contains_key(*service))
        {
            return Err(format!("{}: SES-RUST-0001: a dependency package cannot select the {service} provider; select it in the root package", manifest_path.display()));
        }
    }
    Ok(())
}

/// The native selections `seseragi.lock` records (spec 15.62): those of the
/// root manifest and the toolchain defaults. A `--provider` override of one
/// build is not part of the package's locked selection.
pub(crate) fn lock_selections(
    resolution: &ProviderResolution,
    explicit: &ExplicitSelections,
) -> Vec<seseragi_project::LockProviderSelection> {
    let mut selections = resolution
        .lock
        .project_lock_selections()
        .into_iter()
        .filter(|selection| !overridden(explicit, &selection.service))
        .collect::<Vec<_>>();
    sort(&mut selections);
    selections
}

/// Rejects a build whose native selection differs from the lock, as the
/// TypeScript targets do (spec 11.11).
pub(crate) fn check_lock(
    lockfile: &seseragi_project::Lockfile,
    resolution: Option<&ProviderResolution>,
    explicit: &ExplicitSelections,
) -> Result<(), String> {
    let Some(resolution) = resolution else {
        return Ok(());
    };
    let mut expected = lockfile
        .providers
        .iter()
        .filter(|selection| {
            selection.target == seseragi_runtime::NATIVE_PROCESS_TARGET
                && !overridden(explicit, &selection.service)
        })
        .cloned()
        .collect::<Vec<_>>();
    sort(&mut expected);
    if expected != lock_selections(resolution, explicit) {
        return Err("SES-K0102: seseragi.lock is stale: native provider selection metadata changed; run `seseragi lock update` explicitly".to_owned());
    }
    Ok(())
}

/// The native lock selections of the package at `path`, for
/// `seseragi lock update`. A package whose `main` cannot resolve on native
/// records none.
pub(crate) fn package_lock_selections(
    path: &Path,
    lock: &[seseragi_project::LockPackage],
) -> Option<Vec<seseragi_project::LockProviderSelection>> {
    let project = seseragi_project::load_local_project(path).ok()?;
    let checked = seseragi_driver::compile_core_local_project(&project).ok()?;
    let entry = &checked
        .compiled
        .modules
        .get(&checked.entry_module)?
        .typed_hir;
    seseragi_driver::main_provider_requirements(entry).ok()?;
    let root = project.packages().package(project.packages().root())?;
    let manifest_path = root.root().join("seseragi.toml");
    let explicit = explicit_selections(
        NativeSelection::ToolchainDefault,
        Some((&root.manifest().providers, manifest_path.as_path())),
    )
    .ok()?
    .with_artifacts(&crate::provider_artifacts::read(&project).ok()?, lock)
    .ok()?;
    let resolution = seseragi_driver::resolve_core_local_project_providers(
        &project,
        &checked,
        configuration(&explicit).ok()?,
    )
    .ok()?;
    Some(lock_selections(&resolution, &explicit))
}

fn overridden(explicit: &ExplicitSelections, service: &str) -> bool {
    explicit.origins.get(service) == Some(&NativeProviderSelectionOrigin::CommandLine)
}

fn sort(selections: &mut [seseragi_project::LockProviderSelection]) {
    selections.sort_by(|left, right| {
        (&left.service, &left.field, &left.provider).cmp(&(
            &right.service,
            &right.field,
            &right.provider,
        ))
    });
}

/// Adds a receipt for every service `main` resolved (spec 15.62). The
/// emitter records the Clock receipt when the program runs a Clock
/// operation; a Clock that `main` only requires gets one here. Receipts are
/// ordered by service.
///
/// `sources` maps each module's source name to its package-relative runtime
/// path, so no receipt records an absolute path (spec 15.62).
pub(crate) fn add_receipts(
    metadata: &mut seseragi_backend_rust::RustMetadata,
    resolution: Option<&ProviderResolution>,
    explicit: &ExplicitSelections,
    sources: &BTreeMap<String, String>,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let relative = |source: &str| {
        sources
            .get(source)
            .cloned()
            .unwrap_or_else(|| seseragi_project::runtime_source_path(source))
    };
    for receipt in &mut metadata.providers {
        for trace in &mut receipt.traces {
            trace.source = relative(&trace.source);
        }
    }
    let Some(resolution) = resolution else {
        return Ok(());
    };
    let defaults = seseragi_runtime::native_process_provider_configuration()?
        .context
        .defaults;
    for selection in &resolution.selected {
        let traces = selection
            .traces
            .iter()
            .map(|trace| seseragi_backend_rust::SourceSpan {
                source: relative(&trace.source),
                start: trace.start as usize,
                end: trace.end as usize,
            });
        // Fields of one service share its single receipt, and the Clock
        // receipt the emitter wrote gains the requirement traces (spec 15.62).
        if let Some(receipt) = metadata
            .providers
            .iter_mut()
            .find(|receipt| receipt.service == selection.service)
        {
            for trace in traces {
                if !receipt.traces.contains(&trace) {
                    receipt.traces.push(trace);
                }
            }
            continue;
        }
        let traces = traces.collect();
        let artifact = seseragi_runtime::native_contract_artifact(&selection.service)
            .ok_or_else(|| format!("native catalog has no Contract for {}", selection.service))?;
        let contract = seseragi_driver::ProviderContract::from_json(artifact)
            .map_err(|error| format!("invalid native {} Contract: {error}", selection.service))?;
        let origin = explicit.origins.get(&selection.service).copied().unwrap_or(
            if defaults.get(&selection.service) == Some(&selection.provider) {
                NativeProviderSelectionOrigin::ToolchainDefault
            } else {
                NativeProviderSelectionOrigin::Unique
            },
        );
        metadata
            .providers
            .push(seseragi_backend_rust::NativeProviderReceipt {
                target: seseragi_backend_rust::NATIVE_PROCESS_TARGET.into(),
                backend: seseragi_backend_rust::RUST_BACKEND_FAMILY.into(),
                abi_major: seseragi_backend_rust::RUST_ABI_MAJOR,
                provider: selection.provider.clone(),
                selection: origin,
                service: selection.service.clone(),
                contract_version: selection.provider_contract_version,
                contract_digest: format!("{:x}", Sha256::digest(artifact.as_bytes())),
                // The sleep-only Clock provides `sleep` alone.
                supported_operations: if selection.provider
                    == seseragi_backend_rust::NATIVE_CLOCK_SLEEP_PROVIDER
                {
                    vec![format!("{CLOCK}#sleep")]
                } else {
                    contract
                        .operations
                        .iter()
                        .map(|operation| operation.identity.clone())
                        .collect()
                },
                traces,
            });
    }
    metadata
        .providers
        .sort_by(|left, right| left.service.cmp(&right.service));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(field: &str, start: u32) -> seseragi_driver::ProviderSelectionMetadata {
        let version = seseragi_driver::ContractVersion { major: 1, minor: 1 };
        seseragi_driver::ProviderSelectionMetadata {
            field: field.to_owned(),
            service: "std/fs::FileSystem".to_owned(),
            required_contract_version: version,
            provider_contract_version: version,
            provider: "seseragi/runtime-native#filesystem".to_owned(),
            package_version: "0.0.0".to_owned(),
            package_source: "toolchain:seseragi/runtime-native@0.0.0".to_owned(),
            package_digest: "sha256:0".to_owned(),
            artifact_digest: "sha256:0".to_owned(),
            backend_family: "rust".to_owned(),
            backend_abi_major: 1,
            target: "native-process".to_owned(),
            entry_module: "seseragi/runtime-native/native-runtime".to_owned(),
            entry_export: "filesystem_provider".to_owned(),
            runtime_features: Vec::new(),
            host_packages: Vec::new(),
            traces: vec![seseragi_driver::RequirementTrace {
                package: "acme/app".to_owned(),
                module: "acme/app::main".to_owned(),
                source: "/checkout/app/src/main.ssrg".to_owned(),
                start,
                end: start + 1,
            }],
        }
    }

    #[test]
    fn a_required_clock_without_operations_still_has_a_receipt() {
        let mut clock = selection("clock", 5);
        clock.service = CLOCK.to_owned();
        clock.provider = "seseragi/runtime-native#clock".to_owned();
        clock.provider_contract_version = seseragi_driver::ContractVersion { major: 1, minor: 0 };
        let resolution = resolution(vec![clock]);
        let mut metadata = metadata();
        let explicit = explicit_selections(NativeSelection::ToolchainDefault, None).unwrap();
        add_receipts(
            &mut metadata,
            Some(&resolution),
            &explicit,
            &BTreeMap::new(),
        )
        .unwrap();
        let [receipt] = metadata.providers.as_slice() else {
            panic!("{:?}", metadata.providers)
        };
        assert_eq!(receipt.service, CLOCK);
        assert_eq!(
            receipt.supported_operations,
            ["std/clock::Clock#now", "std/clock::Clock#sleep"]
        );
    }

    fn resolution(selected: Vec<seseragi_driver::ProviderSelectionMetadata>) -> ProviderResolution {
        ProviderResolution {
            selected: selected.clone(),
            lock: seseragi_driver::ProviderLockMetadata {
                schema: 1,
                providers: selected.clone(),
            },
            build: seseragi_driver::ProviderBuildMetadata {
                schema: 1,
                target: "native-process".to_owned(),
                backend_family: "rust".to_owned(),
                backend_abi_major: 1,
                runtime_features: Vec::new(),
                providers: selected,
            },
        }
    }

    fn metadata() -> seseragi_backend_rust::RustMetadata {
        serde_json::from_value(serde_json::json!({
            "schema": 1, "backend": "rust", "stability": "experimental", "abi": "",
            "module": "", "entry": "main", "edition": "2021", "directCalls": 0,
            "selfTailCalls": 0, "closedDictionarySites": 0, "entryKind": "effect",
            "capabilities": []
        }))
        .unwrap()
    }

    #[test]
    fn an_emitted_clock_receipt_gains_the_requirement_traces() {
        let mut clock = selection("clock", 5);
        clock.service = CLOCK.to_owned();
        clock.provider = "seseragi/runtime-native#clock".to_owned();
        let resolution = resolution(vec![clock]);
        let mut metadata = metadata();
        metadata
            .providers
            .push(seseragi_backend_rust::NativeProviderReceipt {
                target: "native-process".into(),
                backend: "rust".into(),
                abi_major: 1,
                provider: "seseragi/runtime-native#clock".into(),
                selection: NativeProviderSelectionOrigin::ToolchainDefault,
                service: CLOCK.into(),
                contract_version: seseragi_driver::ContractVersion { major: 1, minor: 0 },
                contract_digest: "0".repeat(64),
                supported_operations: vec!["std/clock::Clock#now".into()],
                traces: vec![seseragi_backend_rust::SourceSpan {
                    source: "src/main.ssrg".into(),
                    start: 40,
                    end: 41,
                }],
            });
        let explicit = explicit_selections(NativeSelection::ToolchainDefault, None).unwrap();
        add_receipts(
            &mut metadata,
            Some(&resolution),
            &explicit,
            &BTreeMap::new(),
        )
        .unwrap();
        add_receipts(
            &mut metadata,
            Some(&resolution),
            &explicit,
            &BTreeMap::new(),
        )
        .unwrap();
        let [receipt] = metadata.providers.as_slice() else {
            panic!("{:?}", metadata.providers)
        };
        assert_eq!(
            receipt
                .traces
                .iter()
                .map(|trace| trace.start)
                .collect::<Vec<_>>(),
            [40, 5]
        );
    }

    #[test]
    fn fields_of_one_service_share_one_receipt() {
        let selected = vec![selection("left", 10), selection("right", 20)];
        let resolution = ProviderResolution {
            selected: selected.clone(),
            lock: seseragi_driver::ProviderLockMetadata {
                schema: 1,
                providers: selected.clone(),
            },
            build: seseragi_driver::ProviderBuildMetadata {
                schema: 1,
                target: "native-process".to_owned(),
                backend_family: "rust".to_owned(),
                backend_abi_major: 1,
                runtime_features: Vec::new(),
                providers: selected,
            },
        };
        let mut metadata: seseragi_backend_rust::RustMetadata =
            serde_json::from_value(serde_json::json!({
                "schema": 1, "backend": "rust", "stability": "experimental", "abi": "",
                "module": "", "entry": "main", "edition": "2021", "directCalls": 0,
                "selfTailCalls": 0, "closedDictionarySites": 0, "entryKind": "effect",
                "capabilities": []
            }))
            .unwrap();
        let explicit = explicit_selections(NativeSelection::ToolchainDefault, None).unwrap();
        add_receipts(
            &mut metadata,
            Some(&resolution),
            &explicit,
            &BTreeMap::from([(
                "/checkout/app/src/main.ssrg".to_owned(),
                "src/main.ssrg".to_owned(),
            )]),
        )
        .unwrap();
        let [receipt] = metadata.providers.as_slice() else {
            panic!("{:?}", metadata.providers)
        };
        assert_eq!(receipt.service, "std/fs::FileSystem");
        assert!(receipt
            .traces
            .iter()
            .all(|trace| trace.source == "src/main.ssrg"));
        assert_eq!(
            receipt.selection,
            NativeProviderSelectionOrigin::ToolchainDefault
        );
        assert_eq!(
            receipt
                .traces
                .iter()
                .map(|trace| trace.start)
                .collect::<Vec<_>>(),
            [10, 20]
        );
    }
}
