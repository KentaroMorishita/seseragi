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
    })
}

/// The native catalog with these explicit selections.
pub(crate) fn configuration(
    explicit: &ExplicitSelections,
) -> Result<seseragi_driver::ProjectProviderConfiguration, String> {
    let mut configuration = seseragi_runtime::native_process_provider_configuration()?;
    configuration.context.explicit = explicit.providers.clone();
    Ok(configuration)
}

/// Chooses the Clock host the generated program uses. When resolution failed,
/// the emitter still runs first so that its source diagnostics take
/// precedence; the resolution diagnostic is reported after it.
pub(crate) fn target_options(
    explicit: &ExplicitSelections,
    resolution: Option<Result<&ProviderResolution, &ProjectProviderDiagnostic>>,
) -> Result<RustTargetOptions, String> {
    let selected = match resolution {
        Some(Ok(resolution)) => resolution
            .selected
            .iter()
            .find(|selection| selection.service == CLOCK)
            .map(|selection| selection.provider.as_str()),
        Some(Err(_)) | None => explicit
            .origins
            .get(CLOCK)
            .filter(|origin| **origin == NativeProviderSelectionOrigin::CommandLine)
            .and_then(|_| explicit.providers.get(CLOCK).map(String::as_str)),
    };
    let origin = explicit.origins.get(CLOCK).copied();
    let (provider, origin) = match (selected, origin) {
        (Some(provider), Some(origin)) => (Some(provider), origin),
        (Some(provider), None) if explicit.toolchain_default => (
            Some(provider),
            NativeProviderSelectionOrigin::ToolchainDefault,
        ),
        // An experimental build without a Clock selection: the emitter
        // rejects a program that uses Clock, as before the catalog.
        (Some(_), None) => (None, NativeProviderSelectionOrigin::default()),
        (None, _) if explicit.toolchain_default => (
            Some(seseragi_backend_rust::NATIVE_CLOCK_PROVIDER),
            NativeProviderSelectionOrigin::ToolchainDefault,
        ),
        (None, _) => (None, NativeProviderSelectionOrigin::default()),
    };
    let clock_provider = provider
        .map(|identity| NativeClockProvider::from_identity(identity).map_err(|e| e.to_string()))
        .transpose()?;
    Ok(RustTargetOptions {
        clock_provider,
        clock_selection_origin: origin,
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
pub(crate) fn render(diagnostic: &ProjectProviderDiagnostic) -> String {
    crate::local_project::render_provider_diagnostic(diagnostic)
}

/// Rejects what the native backend cannot run yet once providers resolved:
/// a dependency's `[providers]` for a selected service (spec 15.13), and
/// provider artifacts, which need the Rust provider ABI (spec 15.58).
pub(crate) fn admit_project_selection(
    resolution: &ProviderResolution,
    project: &seseragi_project::LoadedLocalProject,
) -> Result<(), String> {
    if resolution.selected.is_empty() {
        return Ok(());
    }
    for (identity, package) in project.packages().packages() {
        let manifest_path = package.root().join("seseragi.toml");
        if !package.manifest().provider_artifacts.is_empty() {
            return Err(format!("{}: SES-RUST-0001: the native target does not run provider artifacts yet; it uses the built-in providers of its toolchain catalog", manifest_path.display()));
        }
        if identity == project.packages().root() {
            continue;
        }
        if let Some(selection) = resolution.selected.iter().find(|selection| {
            package
                .manifest()
                .providers
                .contains_key(&selection.service)
        }) {
            return Err(format!("{}: SES-RUST-0001: a dependency package cannot select the {} provider; select it in the root package", manifest_path.display(), selection.service));
        }
    }
    Ok(())
}
