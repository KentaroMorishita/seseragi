use serde::Serialize;
use seseragi_driver::{
    CandidateVisibility, ProjectProviderConfiguration, ProviderCandidate,
    ProviderCompatibilityContext, ProviderContract, ProviderManifest, ProviderPackageMetadata,
    ProviderResolution, ProviderResolutionContext, ResolvedHostPackage,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const HTTP_SERVER_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/http-server/contract.json"
);
const BUN_HTTP_SERVER_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-http-server/provider.json"
);
const BUN_CLOCK_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-clock/provider.json"
);
const NODE_CHILD_PROCESS_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/node-child-process/provider.json"
);
const NODE_FILESYSTEM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/node-filesystem/provider.json"
);
const NODE_HTTP_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/node-http-client/provider.json"
);
const NODE_HTTP_SERVER_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/node-http-server/provider.json"
);
const NODE_WEBSOCKET_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/node-websocket-client/provider.json"
);
const NODE_WEBSOCKET_SERVER_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/node-websocket-server/provider.json"
);
const WORKERS_CLOCK_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-clock/provider.json"
);
const WORKERS_TIMEZONES_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-timezones/provider.json"
);
const WORKERS_HTTP_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-http-client/provider.json"
);
const WORKERS_WEBSOCKET_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-websocket-client/provider.json"
);
const WORKERS_RANDOM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-random/provider.json"
);
const WORKERS_ENTROPY_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-entropy/provider.json"
);
const CLOCK_CONTRACT: &str =
    include_str!("../../../examples/spec/artifacts/provider-contract-schema-1/clock/contract.json");
const TIMEZONES_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/timezones/contract.json"
);
const BUN_TIMEZONES_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-timezones/provider.json"
);
const BROWSER_TIMEZONES_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-timezones/provider.json"
);
const HTTP_CLIENT_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/http-client/contract.json"
);
const BROWSER_CLOCK_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-clock/provider.json"
);
const BROWSER_HTTP_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-http-client/provider.json"
);
const NAVIGATION_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/navigation/contract.json"
);
const BROWSER_NAVIGATION_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-navigation/provider.json"
);
const STORAGE_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/storage/contract.json"
);
const BROWSER_STORAGE_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-storage/provider.json"
);
const BUN_HTTP_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-http-client-native/provider.json"
);
const WEBSOCKET_CLIENT_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/websocket-client/contract.json"
);
const WEBSOCKET_SERVER_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/websocket-server/contract.json"
);
const BROWSER_WEBSOCKET_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-websocket-client/provider.json"
);
const BUN_WEBSOCKET_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-websocket-client/provider.json"
);
const BUN_WEBSOCKET_SERVER_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-websocket-server/provider.json"
);
const POSTGRES_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/postgres/contract.json"
);
const POSTGRES_PG_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/postgres-pg/provider.json"
);
const SQLITE_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/sqlite/contract.json"
);
const D1_CONTRACT: &str =
    include_str!("../../../examples/spec/artifacts/provider-contract-schema-1/d1/contract.json");
const WORKERS_D1_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-d1/provider.json"
);
const SQLITE_BUN_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/sqlite-bun/provider.json"
);
const FILESYSTEM_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/filesystem/contract.json"
);
const BUN_FILESYSTEM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-filesystem/provider.json"
);
const CHILD_PROCESS_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/child-process/contract.json"
);
const BUN_CHILD_PROCESS_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-child-process/provider.json"
);
const RANDOM_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/random/contract.json"
);
const BUN_RANDOM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-random/provider.json"
);
const BROWSER_RANDOM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-random/provider.json"
);
const ENTROPY_CONTRACT: &str = include_str!(
    "../../../examples/spec/artifacts/provider-contract-schema-1/entropy/contract.json"
);
const BUN_ENTROPY_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-entropy/provider.json"
);
const BROWSER_ENTROPY_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/browser-entropy/provider.json"
);

const NATIVE_CLOCK_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-clock/provider.json"
);
const NATIVE_CLOCK_SLEEP_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-clock-sleep/provider.json"
);
const NATIVE_FILESYSTEM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-filesystem/provider.json"
);
const NATIVE_CHILD_PROCESS_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-child-process/provider.json"
);
const NATIVE_RANDOM_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-random/provider.json"
);
const NATIVE_ENTROPY_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-entropy/provider.json"
);
const NATIVE_TIMEZONES_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-timezones/provider.json"
);
const NATIVE_HTTP_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-http-client/provider.json"
);
const NATIVE_HTTP_SERVER_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-http-server/provider.json"
);
const NATIVE_WEBSOCKET_CLIENT_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-websocket-client/provider.json"
);
const NATIVE_WEBSOCKET_SERVER_MANIFEST: &str = include_str!(
    "../../../examples/spec/artifacts/provider-manifest-schema-1/native-websocket-server/provider.json"
);

/// The native target adapter (spec 15.54).
pub const NATIVE_PROCESS_TARGET: &str = "native-process";

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProviderSelection {
    pub provider: String,
    pub service: String,
    pub target: String,
    pub entry_module: String,
    pub entry_export: String,
}

/// Projects provider resolution metadata onto the browser runtime transport.
/// Diagnostic traces and package metadata intentionally remain toolchain-only.
pub fn browser_provider_selections(
    resolution: Option<&ProviderResolution>,
) -> Vec<BrowserProviderSelection> {
    let mut selections: Vec<BrowserProviderSelection> = Vec::new();
    for selection in resolution
        .into_iter()
        .flat_map(|resolution| &resolution.selected)
    {
        // `main` can take one service under several names.
        if selections
            .iter()
            .any(|known| known.provider == selection.provider)
        {
            continue;
        }
        selections.push(BrowserProviderSelection {
            provider: selection.provider.clone(),
            service: selection.service.clone(),
            target: selection.target.clone(),
            entry_module: selection.entry_module.clone(),
            entry_export: selection.entry_export.clone(),
        });
    }
    selections
}

/// Returns the toolchain-owned provider catalog for Bun process execution.
///
/// The entry module is filled by the local-project compiler, so callers do not
/// need to duplicate logical package identity or provider identity.
pub fn bun_process_provider_configuration() -> Result<ProjectProviderConfiguration, String> {
    provider_configuration(
        "bun-process",
        "bun",
        [
            ("clock", CLOCK_CONTRACT, BUN_CLOCK_MANIFEST),
            ("timezones", TIMEZONES_CONTRACT, BUN_TIMEZONES_MANIFEST),
            (
                "http-client",
                HTTP_CLIENT_CONTRACT,
                BUN_HTTP_CLIENT_MANIFEST,
            ),
            (
                "http-server",
                HTTP_SERVER_CONTRACT,
                BUN_HTTP_SERVER_MANIFEST,
            ),
            (
                "websocket-client",
                WEBSOCKET_CLIENT_CONTRACT,
                BUN_WEBSOCKET_CLIENT_MANIFEST,
            ),
            (
                "websocket-server",
                WEBSOCKET_SERVER_CONTRACT,
                BUN_WEBSOCKET_SERVER_MANIFEST,
            ),
            ("postgres", POSTGRES_CONTRACT, POSTGRES_PG_MANIFEST),
            ("sqlite", SQLITE_CONTRACT, SQLITE_BUN_MANIFEST),
            ("filesystem", FILESYSTEM_CONTRACT, BUN_FILESYSTEM_MANIFEST),
            (
                "child-process",
                CHILD_PROCESS_CONTRACT,
                BUN_CHILD_PROCESS_MANIFEST,
            ),
            ("random", RANDOM_CONTRACT, BUN_RANDOM_MANIFEST),
            ("entropy", ENTROPY_CONTRACT, BUN_ENTROPY_MANIFEST),
        ],
    )
}

/// Returns the toolchain-owned provider catalog for a Host Embedding that
/// Node runs (spec 11.14). It has the services with a Node provider; the
/// Contracts of the others are known, so that a missing provider is reported
/// as such.
pub fn node_process_provider_configuration() -> Result<ProjectProviderConfiguration, String> {
    let mut configuration = provider_configuration(
        "node-process",
        "node",
        [
            (
                "child-process",
                CHILD_PROCESS_CONTRACT,
                NODE_CHILD_PROCESS_MANIFEST,
            ),
            ("filesystem", FILESYSTEM_CONTRACT, NODE_FILESYSTEM_MANIFEST),
            (
                "http-client",
                HTTP_CLIENT_CONTRACT,
                NODE_HTTP_CLIENT_MANIFEST,
            ),
            (
                "http-server",
                HTTP_SERVER_CONTRACT,
                NODE_HTTP_SERVER_MANIFEST,
            ),
            (
                "websocket-client",
                WEBSOCKET_CLIENT_CONTRACT,
                NODE_WEBSOCKET_CLIENT_MANIFEST,
            ),
            (
                "websocket-server",
                WEBSOCKET_SERVER_CONTRACT,
                NODE_WEBSOCKET_SERVER_MANIFEST,
            ),
            ("postgres", POSTGRES_CONTRACT, POSTGRES_PG_MANIFEST),
        ],
    )?;
    know_contracts(
        &mut configuration,
        &[
            CLOCK_CONTRACT,
            TIMEZONES_CONTRACT,
            RANDOM_CONTRACT,
            ENTROPY_CONTRACT,
            SQLITE_CONTRACT,
        ],
    )?;
    Ok(configuration)
}

/// Returns the toolchain-owned provider catalog for a Host Embedding that
/// runs on Workers (spec 11.14).
pub fn workers_provider_configuration() -> Result<ProjectProviderConfiguration, String> {
    let mut configuration = provider_configuration(
        "workers",
        "workers",
        [
            ("clock", CLOCK_CONTRACT, WORKERS_CLOCK_MANIFEST),
            ("timezones", TIMEZONES_CONTRACT, WORKERS_TIMEZONES_MANIFEST),
            (
                "http-client",
                HTTP_CLIENT_CONTRACT,
                WORKERS_HTTP_CLIENT_MANIFEST,
            ),
            (
                "websocket-client",
                WEBSOCKET_CLIENT_CONTRACT,
                WORKERS_WEBSOCKET_CLIENT_MANIFEST,
            ),
            ("random", RANDOM_CONTRACT, WORKERS_RANDOM_MANIFEST),
            ("entropy", ENTROPY_CONTRACT, WORKERS_ENTROPY_MANIFEST),
            ("d1", D1_CONTRACT, WORKERS_D1_MANIFEST),
        ],
    )?;
    know_contracts(
        &mut configuration,
        &[
            CHILD_PROCESS_CONTRACT,
            FILESYSTEM_CONTRACT,
            HTTP_SERVER_CONTRACT,
            WEBSOCKET_SERVER_CONTRACT,
            POSTGRES_CONTRACT,
            SQLITE_CONTRACT,
        ],
    )?;
    Ok(configuration)
}

/// Adds the Contracts of services without a provider on the target, so that a
/// missing provider is reported as such.
fn know_contracts(
    configuration: &mut ProjectProviderConfiguration,
    contracts: &[&str],
) -> Result<(), String> {
    for contract in contracts {
        configuration.contracts.push(
            ProviderContract::from_json(contract)
                .map_err(|error| format!("invalid built-in contract: {error}"))?,
        );
    }
    Ok(())
}

/// The Contract artifact of a service in the native catalog, as published,
/// so a receipt can record its digest (spec 15.62).
pub fn native_contract_artifact(service: &str) -> Option<&'static str> {
    [
        CLOCK_CONTRACT,
        FILESYSTEM_CONTRACT,
        CHILD_PROCESS_CONTRACT,
        RANDOM_CONTRACT,
        ENTROPY_CONTRACT,
        TIMEZONES_CONTRACT,
        HTTP_CLIENT_CONTRACT,
        HTTP_SERVER_CONTRACT,
        WEBSOCKET_CLIENT_CONTRACT,
        WEBSOCKET_SERVER_CONTRACT,
        SQLITE_CONTRACT,
        POSTGRES_CONTRACT,
    ]
    .into_iter()
    .find(|artifact| {
        ProviderContract::from_json(artifact).is_ok_and(|contract| contract.identity == service)
    })
}

/// Returns the toolchain catalog of the native runtime's built-in hosts
/// (spec 15.55). Each is the toolchain default for its service, except the
/// sleep-only Clock, which a build selects explicitly.
pub fn native_process_provider_configuration() -> Result<ProjectProviderConfiguration, String> {
    let mut configuration = provider_configuration_for(
        CatalogBackend {
            target: NATIVE_PROCESS_TARGET,
            runtime_package: "native",
            family: "rust",
            runtime_features: &[],
        },
        [
            ("clock", CLOCK_CONTRACT, NATIVE_CLOCK_MANIFEST),
            ("clock-sleep", CLOCK_CONTRACT, NATIVE_CLOCK_SLEEP_MANIFEST),
            (
                "filesystem",
                FILESYSTEM_CONTRACT,
                NATIVE_FILESYSTEM_MANIFEST,
            ),
            (
                "child-process",
                CHILD_PROCESS_CONTRACT,
                NATIVE_CHILD_PROCESS_MANIFEST,
            ),
            ("random", RANDOM_CONTRACT, NATIVE_RANDOM_MANIFEST),
            ("entropy", ENTROPY_CONTRACT, NATIVE_ENTROPY_MANIFEST),
            ("timezones", TIMEZONES_CONTRACT, NATIVE_TIMEZONES_MANIFEST),
            (
                "http-client",
                HTTP_CLIENT_CONTRACT,
                NATIVE_HTTP_CLIENT_MANIFEST,
            ),
            (
                "http-server",
                HTTP_SERVER_CONTRACT,
                NATIVE_HTTP_SERVER_MANIFEST,
            ),
            (
                "websocket-client",
                WEBSOCKET_CLIENT_CONTRACT,
                NATIVE_WEBSOCKET_CLIENT_MANIFEST,
            ),
            (
                "websocket-server",
                WEBSOCKET_SERVER_CONTRACT,
                NATIVE_WEBSOCKET_SERVER_MANIFEST,
            ),
        ],
    )?;
    configuration.context.defaults.insert(
        "std/clock::Clock".to_owned(),
        "seseragi/runtime-native#clock".to_owned(),
    );
    configuration.contracts.push(
        ProviderContract::from_json(SQLITE_CONTRACT)
            .map_err(|error| format!("invalid built-in sqlite contract: {error}"))?,
    );
    configuration.contracts.push(
        ProviderContract::from_json(POSTGRES_CONTRACT)
            .map_err(|error| format!("invalid built-in postgres contract: {error}"))?,
    );
    Ok(configuration)
}

/// Returns the toolchain-owned provider catalog shared by Web builds and the
/// Playground browser execution boundary.
pub fn browser_provider_configuration() -> Result<ProjectProviderConfiguration, String> {
    provider_configuration(
        "browser",
        "browser",
        [
            ("clock", CLOCK_CONTRACT, BROWSER_CLOCK_MANIFEST),
            ("timezones", TIMEZONES_CONTRACT, BROWSER_TIMEZONES_MANIFEST),
            (
                "http-client",
                HTTP_CLIENT_CONTRACT,
                BROWSER_HTTP_CLIENT_MANIFEST,
            ),
            (
                "websocket-client",
                WEBSOCKET_CLIENT_CONTRACT,
                BROWSER_WEBSOCKET_CLIENT_MANIFEST,
            ),
            (
                "navigation",
                NAVIGATION_CONTRACT,
                BROWSER_NAVIGATION_MANIFEST,
            ),
            ("storage", STORAGE_CONTRACT, BROWSER_STORAGE_MANIFEST),
            ("random", RANDOM_CONTRACT, BROWSER_RANDOM_MANIFEST),
            ("entropy", ENTROPY_CONTRACT, BROWSER_ENTROPY_MANIFEST),
        ],
    )
}

fn provider_configuration<const N: usize>(
    target: &str,
    runtime_package: &str,
    artifacts: [(&str, &str, &str); N],
) -> Result<ProjectProviderConfiguration, String> {
    provider_configuration_for(
        CatalogBackend {
            target,
            runtime_package,
            family: "typescript",
            runtime_features: &["foreign.task-load"],
        },
        artifacts,
    )
}

struct CatalogBackend<'a> {
    target: &'a str,
    runtime_package: &'a str,
    family: &'a str,
    runtime_features: &'a [&'a str],
}

fn provider_configuration_for<const N: usize>(
    backend: CatalogBackend<'_>,
    artifacts: [(&str, &str, &str); N],
) -> Result<ProjectProviderConfiguration, String> {
    let CatalogBackend {
        target,
        runtime_package,
        family,
        runtime_features,
    } = backend;
    let package_digest = provider_package_digest(&artifacts);
    let mut contracts = Vec::with_capacity(N);
    let mut candidates = Vec::with_capacity(N);
    let mut defaults = BTreeMap::new();
    for (name, contract_json, manifest_json) in artifacts {
        let contract = ProviderContract::from_json(contract_json)
            .map_err(|error| format!("invalid built-in {name} contract: {error}"))?;
        let manifest = ProviderManifest::from_json(manifest_json)
            .map_err(|error| format!("invalid built-in {name} manifest: {error}"))?;
        let service = contract.identity.clone();
        let provider = manifest.identity.clone();
        let host_packages = if name == "postgres" {
            vec![
                ResolvedHostPackage {
                    name: "pg".to_owned(),
                    version: "8.23.0".to_owned(),
                    source_identity: "registry:npm/pg@8.23.0".to_owned(),
                    content_digest: sha256(b"pg@8.23.0"),
                },
                ResolvedHostPackage {
                    name: "pg-cursor".to_owned(),
                    version: "2.22.0".to_owned(),
                    source_identity: "registry:npm/pg-cursor@2.22.0".to_owned(),
                    content_digest: sha256(b"pg-cursor@2.22.0"),
                },
            ]
        } else {
            Vec::new()
        };
        candidates.push(ProviderCandidate {
            manifest,
            contract: contract.clone(),
            visibility: CandidateVisibility::ToolchainBuiltin,
            package: ProviderPackageMetadata {
                version: env!("CARGO_PKG_VERSION").to_owned(),
                source_identity: format!(
                    "toolchain:seseragi/runtime-{runtime_package}@{}",
                    env!("CARGO_PKG_VERSION")
                ),
                content_digest: package_digest.clone(),
            },
            artifact_digest: sha256(manifest_json.as_bytes()),
            host_packages,
        });
        defaults.insert(service, provider);
        // Two providers of one service share its Contract artifact.
        if !contracts
            .iter()
            .any(|known: &ProviderContract| known.identity == contract.identity)
        {
            contracts.push(contract);
        }
    }
    Ok(ProjectProviderConfiguration {
        entry_module: String::new(),
        contracts,
        candidates,
        context: ProviderResolutionContext {
            target: target.to_owned(),
            backend_family: family.to_owned(),
            backend_abi_major: 1,
            runtime_features: runtime_features
                .iter()
                .map(|feature| (*feature).to_owned())
                .collect::<BTreeSet<_>>(),
            explicit: BTreeMap::new(),
            defaults,
        },
        transitive_requirements: Vec::new(),
        compatibility: ProviderCompatibilityContext::default(),
    })
}

fn provider_package_digest<const N: usize>(artifacts: &[(&str, &str, &str); N]) -> String {
    let mut digest = Sha256::new();
    for (name, contract, manifest) in artifacts {
        for bytes in [name.as_bytes(), contract.as_bytes(), manifest.as_bytes()] {
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
        }
    }
    format!("sha256:{:x}", digest.finalize())
}

fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_catalog_lists_the_built_in_hosts_as_rust_defaults() {
        let configuration = native_process_provider_configuration().unwrap();
        assert_eq!(configuration.context.target, "native-process");
        assert_eq!(configuration.context.backend_family, "rust");
        assert!(configuration.context.runtime_features.is_empty());
        assert_eq!(configuration.candidates.len(), 11);
        assert_eq!(configuration.context.defaults.len(), 10);
        for (service, provider) in [
            ("std/clock::Clock", "clock"),
            ("std/fs::FileSystem", "filesystem"),
            ("std/child-process::ChildProcesses", "child-process"),
            ("std/random::Random", "random"),
            ("std/entropy::Entropy", "entropy"),
            ("std/time::TimeZones", "timezones"),
            ("std/http::HttpClient", "http-client"),
            ("std/http/server::HttpServer", "http-server"),
            ("std/websocket::WebSocketClient", "websocket-client"),
            ("std/websocket/server::WebSocketServer", "websocket-server"),
        ] {
            assert_eq!(
                configuration
                    .context
                    .defaults
                    .get(service)
                    .map(String::as_str),
                Some(format!("seseragi/runtime-native#{provider}").as_str()),
                "{service}"
            );
        }
        for candidate in &configuration.candidates {
            assert_eq!(candidate.manifest.backend.family, "rust");
            assert_eq!(candidate.manifest.targets, ["native-process"]);
            assert!(candidate
                .package
                .source_identity
                .starts_with("toolchain:seseragi/runtime-native@"));
        }
    }

    #[test]
    fn bun_process_catalog_includes_clock_http_server_and_filesystem_defaults() {
        let configuration = bun_process_provider_configuration().unwrap();
        assert_eq!(configuration.context.target, "bun-process");
        assert_eq!(configuration.contracts.len(), 12);
        assert_eq!(configuration.candidates.len(), 12);
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/time::TimeZones")
                .map(String::as_str),
            Some("seseragi/runtime#timezones")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/http::HttpClient")
                .map(String::as_str),
            Some("seseragi/runtime-bun#http-client")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/clock::Clock")
                .map(String::as_str),
            Some("seseragi/runtime-bun#clock")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/fs::FileSystem")
                .map(String::as_str),
            Some("seseragi/runtime-bun#filesystem")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/child-process::ChildProcesses")
                .map(String::as_str),
            Some("seseragi/runtime-bun#child-process")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/http/server::HttpServer")
                .map(String::as_str),
            Some("seseragi/runtime-bun#http-server")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/websocket::WebSocketClient")
                .map(String::as_str),
            Some("seseragi/runtime-bun#websocket-client")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/websocket/server::WebSocketServer")
                .map(String::as_str),
            Some("seseragi/runtime-bun#websocket-server")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("seseragi/postgres::Postgres")
                .map(String::as_str),
            Some("seseragi/runtime-postgres#pg")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("seseragi/sqlite::Sqlite")
                .map(String::as_str),
            Some("seseragi/runtime-sqlite#bun")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/random::Random")
                .map(String::as_str),
            Some("seseragi/runtime#random")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/entropy::Entropy")
                .map(String::as_str),
            Some("seseragi/runtime-bun#entropy")
        );
    }

    #[test]
    fn browser_catalog_includes_navigation_and_storage_defaults() {
        let configuration = browser_provider_configuration().unwrap();
        assert_eq!(configuration.context.target, "browser");
        assert_eq!(configuration.contracts.len(), 8);
        assert_eq!(configuration.candidates.len(), 8);
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/time::TimeZones")
                .map(String::as_str),
            Some("seseragi/runtime#timezones")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/web/navigation::Navigation")
                .map(String::as_str),
            Some("seseragi/runtime-browser#navigation")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/web/storage::Storage")
                .map(String::as_str),
            Some("seseragi/runtime-browser#storage")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/websocket::WebSocketClient")
                .map(String::as_str),
            Some("seseragi/runtime-browser#websocket-client")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/random::Random")
                .map(String::as_str),
            Some("seseragi/runtime#random")
        );
        assert_eq!(
            configuration
                .context
                .defaults
                .get("std/entropy::Entropy")
                .map(String::as_str),
            Some("seseragi/runtime-browser#entropy")
        );
    }
}
