//! The toolchain's own HTTP and WebSocket client providers (spec 15.55), which
//! one crate holds. The CLI carries its source and the crates.io sources it
//! needs, so a program that uses either client builds offline.
use super::native_cargo::ProviderCrate;
use super::native_provider_vendor::{ProviderVendor, VendoredCrate};
use seseragi_backend_rust::NativeExternalProvider;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

/// The providers of the crate: the service, its capability in a compiled
/// program, the identity and the exported function.
const PROVIDERS: [(&str, &str, &str, &str); 2] = [
    (
        seseragi_backend_rust::HTTP_CLIENT_SERVICE,
        "http-client",
        "seseragi/runtime-native#http-client",
        "http_client_provider",
    ),
    (
        seseragi_backend_rust::WEBSOCKET_CLIENT_SERVICE,
        "websocket-client",
        "seseragi/runtime-native#websocket-client",
        "websocket_client_provider",
    ),
];
pub(super) const PACKAGE: &str = "seseragi-native-clients";
pub(super) const LIBRARY: &str = "seseragi_native_clients";

macro_rules! crate_file {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../seseragi-native-clients/", $path)),
        )
    };
}

const MANIFEST: &str = include_str!("../../../seseragi-native-clients/Cargo.toml");
/// The workspace, patches and profiles of the crate's own build.
const BUNDLE: &str = include_str!("../../../seseragi-native-clients/bundle.toml");
const LOCK: &str = include_str!("../../../seseragi-native-clients/vendor.lock");
const VENDOR: &[u8] = include_bytes!("../../../seseragi-native-clients/vendor.tar.gz");
const FILES: &[(&str, &str)] = &[
    crate_file!("src/lib.rs"),
    crate_file!("src/exchange.rs"),
    // In the repository these two include the runtime's files.
    (
        "src/frame.rs",
        include_str!("../../../seseragi-native-runtime/src/runtime_websocket_frame.rs"),
    ),
    (
        "src/url.rs",
        include_str!("../../../seseragi-native-runtime/src/runtime_http_url.rs"),
    ),
    crate_file!("src/http1.rs"),
    crate_file!("src/pool.rs"),
    crate_file!("src/transport.rs"),
    crate_file!("src/websocket.rs"),
    crate_file!("ring/Cargo.toml"),
    crate_file!("ring/src/lib.rs"),
];

/// The toolchain's provider for a service, when this crate has it.
pub(crate) fn default_identity(service: &str) -> Option<&'static str> {
    PROVIDERS
        .iter()
        .find(|provider| provider.0 == service)
        .map(|provider| provider.2)
}

/// How a program names one of the crate's providers.
pub(crate) fn binding(identity: &str) -> Option<NativeExternalProvider> {
    let (_, _, identity, export) = PROVIDERS.iter().find(|provider| provider.2 == identity)?;
    Some(NativeExternalProvider {
        identity: (*identity).to_owned(),
        crate_name: LIBRARY.to_owned(),
        export: (*export).to_owned(),
    })
}

/// Whether a compiled program links the crate: it uses one of the services
/// and no other provider is selected for it.
pub(crate) fn linked(
    artifact: &seseragi_backend_rust::RustArtifact,
    options: &seseragi_backend_rust::RustTargetOptions,
) -> bool {
    PROVIDERS.iter().any(|(service, capability, identity, _)| {
        artifact
            .metadata
            .capabilities
            .iter()
            .any(|used| used == capability)
            && options
                .external_providers
                .get(*service)
                .is_some_and(|provider| provider.identity == *identity)
    })
}

/// The crate's manifest for a build that the host's Cargo resolves. Exact
/// versions would conflict with another embedding of another toolchain
/// version, and with the host's own use of the same crates.
pub(super) fn host_manifest() -> String {
    MANIFEST.replace("\"=", "\"")
}

/// The crate's own source files.
pub(super) fn sources() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    FILES.iter().filter(|(path, _)| path.starts_with("src/"))
}

/// Covers every file `unpack` writes.
pub(super) fn digest() -> String {
    let mut digest = Sha256::new();
    let text = [MANIFEST, BUNDLE, LOCK]
        .into_iter()
        .chain(FILES.iter().flat_map(|(path, source)| [*path, *source]))
        .chain(
            seseragi_backend_rust::provider_abi_source::FILES
                .iter()
                .flat_map(|(path, source)| [*path, *source]),
        )
        .map(str::as_bytes);
    for part in text.chain([VENDOR]) {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part);
    }
    format!("{:x}", digest.finalize())
}

/// Writes the crate, the ABI crate and the vendored crates to `directory`,
/// which must be empty.
pub(super) fn unpack(directory: &Path) -> Result<(), String> {
    let write = |path: &Path, source: &str| {
        let path = directory.join(path);
        let parent = path.parent().expect("a file in the directory");
        fs::create_dir_all(parent)
            .and_then(|()| fs::write(&path, source))
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    write(Path::new("Cargo.toml"), &format!("{MANIFEST}{BUNDLE}"))?;
    write(Path::new("Cargo.lock"), LOCK)?;
    for (path, source) in FILES {
        write(Path::new(path), source)?;
    }
    let abi = Path::new("provider-abi");
    write(
        &abi.join("Cargo.toml"),
        seseragi_backend_rust::provider_abi_source::MANIFEST,
    )?;
    for (path, source) in seseragi_backend_rust::provider_abi_source::FILES {
        write(&abi.join(path), source)?;
    }
    tar::Archive::new(flate2::read::GzDecoder::new(VENDOR))
        .unpack(directory.join("vendor"))
        .map_err(|error| format!("cannot unpack the native clients' crates: {error}"))
}

/// The unpacked crate as a path dependency, for a build that also links an
/// external provider: both must use the same ABI crate.
pub(super) fn as_dependency(directory: PathBuf) -> Result<ProviderCrate, String> {
    let lock = LOCK
        .parse::<toml::Table>()
        .map_err(|error| error.to_string())?;
    let packages = lock["package"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .filter(|package| package["name"].as_str() != Some("seseragi-provider-abi"))
        .cloned()
        .collect::<Vec<_>>();
    let field = |package: &toml::Table, key: &str| {
        package
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    let crates = packages
        .iter()
        .filter_map(|package| {
            // Path packages have no checksum and are not vendored.
            let checksum = field(package, "checksum")?;
            let (name, version) = (field(package, "name")?, field(package, "version")?);
            let source = directory.join("vendor").join(format!("{name}-{version}"));
            Some(
                super::native_provider_vendor::vendored_digest(&source, &checksum).map(|digest| {
                    VendoredCrate {
                        name,
                        version,
                        directory: source,
                        digest,
                        provider: "seseragi/runtime-native".to_owned(),
                    }
                }),
            )
        })
        .collect::<Result<_, _>>()?;
    Ok(ProviderCrate {
        library: LIBRARY.to_owned(),
        package: PACKAGE.to_owned(),
        directory,
        vendor: ProviderVendor {
            crates,
            lock: packages,
        },
    })
}
