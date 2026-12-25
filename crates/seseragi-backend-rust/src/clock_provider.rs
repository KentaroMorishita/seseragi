//! Explicit native bindings for the Clock service.
use crate::RustBackendError;
use serde::{Deserialize, Serialize};
use seseragi_lowering::SourceSpan;
use seseragi_provider::{
    ContractVersion, LogicalType, OperationKind, Portability, ProviderContract,
};
use sha2::{Digest, Sha256};

/// The native target adapter and backend of receipts (spec 15.54, 15.62).
pub const NATIVE_PROCESS_TARGET: &str = "native-process";
pub const RUST_BACKEND_FAMILY: &str = "rust";
pub const RUST_ABI_MAJOR: u64 = 1;
pub const NATIVE_CLOCK_SLEEP_PROVIDER: &str = "seseragi/runtime-native#clock-sleep";
pub const NATIVE_CLOCK_PROVIDER: &str = "seseragi/runtime-native#clock";
const CONTRACT: &str =
    include_str!("../../../examples/spec/artifacts/provider-contract-schema-1/clock/contract.json");
pub const ENTROPY_SERVICE: &str = "std/entropy::Entropy";
pub const RANDOM_SERVICE: &str = "std/random::Random";
pub const CHILD_PROCESSES_SERVICE: &str = "std/child-process::ChildProcesses";
pub const FILESYSTEM_SERVICE: &str = "std/fs::FileSystem";
pub const TIMEZONES_SERVICE: &str = "std/time::TimeZones";
pub const HTTP_CLIENT_SERVICE: &str = "std/http::HttpClient";
pub const WEBSOCKET_CLIENT_SERVICE: &str = "std/websocket::WebSocketClient";
pub const HTTP_SERVER_SERVICE: &str = "std/http/server::HttpServer";
pub const WEBSOCKET_SERVER_SERVICE: &str = "std/websocket/server::WebSocketServer";
pub const SQLITE_SERVICE: &str = "seseragi/sqlite::Sqlite";
pub const POSTGRES_SERVICE: &str = "seseragi/postgres::Postgres";
pub(crate) const SLEEP: &str = "std/clock::Clock#sleep";
const NOW: &str = "std/clock::Clock#now";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeClockProvider {
    BuiltinSleep,
    BuiltinClock,
    /// A provider crate of a direct dependency, called through the Rust
    /// Provider Runtime ABI (spec 15.58).
    External(NativeExternalProvider),
}

/// An external Rust provider a native program links and registers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeExternalProvider {
    pub identity: String,
    /// The library name the program uses for the provider crate.
    pub crate_name: String,
    /// The crate's public function that returns its `Provider`.
    pub export: String,
}
impl NativeClockProvider {
    pub fn from_identity(identity: &str) -> Result<Self, RustBackendError> {
        if identity == NATIVE_CLOCK_SLEEP_PROVIDER {
            Ok(Self::BuiltinSleep)
        } else if identity == NATIVE_CLOCK_PROVIDER {
            Ok(Self::BuiltinClock)
        } else {
            Err(format!("Rust backend: unsupported native Clock provider {identity}; explicitly select {NATIVE_CLOCK_PROVIDER} or {NATIVE_CLOCK_SLEEP_PROVIDER}; JavaScript providers are not substituted").into())
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NativeProviderSelectionOrigin {
    #[default]
    ExplicitApi,
    CommandLine,
    /// The root manifest's `[providers]` selected it (spec 15.13, rule 1).
    Explicit,
    /// The only compatible candidate (spec 15.13, rule 3).
    Unique,
    /// `run` / `build --target native` chose the toolchain default because
    /// nothing selected a Clock provider (spec 15.13, rule 2).
    ToolchainDefault,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RustTargetOptions {
    pub process: crate::NativeProcessOptions,
    pub clock_provider: Option<NativeClockProvider>,
    pub clock_selection_origin: NativeProviderSelectionOrigin,
    /// External providers of `std/entropy::Entropy`, `std/random::Random`,
    /// `std/child-process::ChildProcesses`, `std/fs::FileSystem`,
    /// `std/time::TimeZones`, `std/http::HttpClient`,
    /// `std/websocket::WebSocketClient`,
    /// `std/http/server::HttpServer`, and
    /// `std/websocket/server::WebSocketServer`, keyed by service; the others
    /// use the built-in hosts.
    pub external_providers: std::collections::BTreeMap<String, NativeExternalProvider>,
    /// Original files keyed by Core module identity, including dependencies.
    pub sources: std::collections::BTreeMap<String, crate::RustSourceFile>,
    /// Native bridges of `foreign` blocks (spec 7.16), keyed by the Core
    /// module that declares the block and the block's specifier as written.
    pub foreign_bridges: std::collections::BTreeMap<(String, String), NativeForeignBridge>,
}

/// The Rust function that bridges one `foreign` block on the native target
/// (spec 7.16). It returns a `seseragi_provider_abi::Provider` whose one-shot
/// operations are the block's functions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeForeignBridge {
    /// The package that supplies the bridge, for messages.
    pub package: String,
    /// The library name the program uses for the bridge crate.
    pub crate_name: String,
    /// The crate's public function that returns the bridge.
    pub export: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeProviderReceipt {
    /// The target adapter, `native-process` (spec 15.62).
    pub target: String,
    /// The backend family, `rust`, and its Runtime ABI major.
    pub backend: String,
    pub abi_major: u64,
    pub provider: String,
    pub selection: NativeProviderSelectionOrigin,
    pub service: String,
    pub contract_version: ContractVersion,
    pub contract_digest: String,
    pub supported_operations: Vec<String>,
    pub traces: Vec<SourceSpan>,
}

pub(crate) fn contract() -> Result<ProviderContract, RustBackendError> {
    let contract = ProviderContract::from_json(CONTRACT)
        .map_err(|error| format!("Rust backend: invalid Clock contract: {error}"))?;
    let operation = contract
        .operation(SLEEP)
        .ok_or("Rust backend: Clock contract is missing canonical sleep")?;
    let now = contract
        .operation(NOW)
        .ok_or("Rust backend: Clock contract is missing canonical now")?;
    if contract.identity != "std/clock::Clock"
        || contract.requirement.field != "clock"
        || contract.requirement.type_identity != "std/clock::Clock"
        || contract.version != (ContractVersion { major: 1, minor: 0 })
        || operation.kind != OperationKind::OneShot
        || operation.portability != Portability::Portable
        || operation.input
            != (LogicalType::Named {
                identity: "std/time::Duration".into(),
            })
        || operation.success != LogicalType::Unit
        || operation.failure != LogicalType::Never
        || now.kind != OperationKind::OneShot
        || now.portability != Portability::Portable
        || now.input != LogicalType::Unit
        || now.success
            != (LogicalType::Named {
                identity: "std/time::Instant".into(),
            })
        || now.failure != LogicalType::Never
    {
        return Err("Rust backend: native Clock disagrees with canonical Clock contract".into());
    }
    Ok(contract)
}

pub(crate) fn receipt(
    options: &RustTargetOptions,
    traces: Vec<SourceSpan>,
) -> Result<NativeProviderReceipt, RustBackendError> {
    let provider = options.clock_provider.as_ref().ok_or_else(|| RustBackendError::from(
        format!("Rust backend: Clock requires explicit provider selection; use --provider std/clock::Clock={NATIVE_CLOCK_PROVIDER}")
    ))?;
    let contract = contract()?;
    Ok(NativeProviderReceipt {
        target: NATIVE_PROCESS_TARGET.into(),
        backend: RUST_BACKEND_FAMILY.into(),
        abi_major: RUST_ABI_MAJOR,
        provider: match provider {
            NativeClockProvider::BuiltinSleep => NATIVE_CLOCK_SLEEP_PROVIDER.into(),
            NativeClockProvider::BuiltinClock => NATIVE_CLOCK_PROVIDER.into(),
            NativeClockProvider::External(external) => external.identity.clone(),
        },
        selection: options.clock_selection_origin,
        service: contract.identity,
        contract_version: contract.version,
        contract_digest: format!("{:x}", Sha256::digest(CONTRACT.as_bytes())),
        supported_operations: match provider {
            NativeClockProvider::BuiltinSleep => vec![SLEEP.into()],
            NativeClockProvider::BuiltinClock | NativeClockProvider::External(_) => {
                vec![NOW.into(), SLEEP.into()]
            }
        },
        traces,
    })
}

/// The program code that registers an external Clock provider before
/// `main` and calls it through the ABI bridge (spec 15.58). `used` names the
/// operations the program uses. Durations and Instants cross the boundary as
/// their Rust named codec, a record of `seconds` and `nanoseconds` (spec
/// 15.57).
pub(crate) fn external_glue(external: &NativeExternalProvider, used: &[&str]) -> String {
    fill(include_str!("clock_provider_glue.rs.in"), external, used)
}

/// The calls through the ABI bridge that every external provider's glue
/// uses; emitted once.
pub(crate) fn bridge_glue(host: bool) -> String {
    include_str!("provider_bridge_glue.rs.in").replace(
        "__SSRG_START__",
        if host {
            include_str!("provider_start_host_glue.rs.in")
        } else {
            include_str!("provider_start_main_glue.rs.in")
        },
    )
}

/// The glue of an external Entropy, Random, or ChildProcesses provider.
/// `used` names the operations of the service the program uses.
pub(crate) fn external_service_glue(
    service: &str,
    external: &NativeExternalProvider,
    used: &[&str],
) -> String {
    match service {
        ENTROPY_SERVICE => fill(include_str!("entropy_provider_glue.rs.in"), external, &[]),
        CHILD_PROCESSES_SERVICE => fill(
            concat!(
                include_str!("child_process_provider_glue.rs.in"),
                include_str!("attached_stream_glue.rs.in")
            ),
            external,
            used,
        ),
        HTTP_CLIENT_SERVICE => fill(
            concat!(
                include_str!("http_client_provider_glue.rs.in"),
                include_str!("attached_stream_glue.rs.in")
            ),
            external,
            used,
        ),
        FILESYSTEM_SERVICE => fill(
            include_str!("filesystem_provider_glue.rs.in"),
            external,
            used,
        ),
        TIMEZONES_SERVICE => fill(
            include_str!("timezones_provider_glue.rs.in"),
            external,
            used,
        ),
        WEBSOCKET_CLIENT_SERVICE => fill(
            concat!(
                include_str!("websocket_provider_glue.rs.in"),
                include_str!("websocket_connections_glue.rs.in")
            ),
            external,
            used,
        ),
        WEBSOCKET_SERVER_SERVICE => fill(
            concat!(
                include_str!("websocket_server_provider_glue.rs.in"),
                include_str!("websocket_connections_glue.rs.in")
            ),
            external,
            used,
        ),
        HTTP_SERVER_SERVICE => fill(
            include_str!("http_server_provider_glue.rs.in"),
            external,
            used,
        ),
        SQLITE_SERVICE => fill(include_str!("sqlite_provider_glue.rs.in"), external, used),
        POSTGRES_SERVICE => fill(include_str!("postgres_provider_glue.rs.in"), external, used),
        _ => fill(include_str!("random_provider_glue.rs.in"), external, used),
    }
}

fn fill(template: &str, external: &NativeExternalProvider, used: &[&str]) -> String {
    let used = used
        .iter()
        .map(|operation| format!("{operation:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    template
        .replace("__SSRG_IDENTITY__", &format!("{:?}", external.identity))
        .replace("__SSRG_CRATE__", &external.crate_name)
        .replace("__SSRG_EXPORT__", &external.export)
        .replace("__SSRG_USED__", &used)
}
