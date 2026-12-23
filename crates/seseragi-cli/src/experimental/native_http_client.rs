//! The toolchain's own HTTP client provider (spec 15.55). The CLI carries its
//! source and the crates.io sources it needs, so a program that uses
//! `HttpClient` builds offline.
use super::native_cargo::ProviderCrate;
use super::native_provider_vendor::{ProviderVendor, VendoredCrate};
use seseragi_backend_rust::NativeExternalProvider;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const IDENTITY: &str = "seseragi/runtime-native#http-client";
pub(super) const PACKAGE: &str = "seseragi-native-http-client";
pub(super) const LIBRARY: &str = "seseragi_native_http_client";

macro_rules! crate_file {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../seseragi-native-http-client/", $path)),
        )
    };
}

const MANIFEST: &str = include_str!("../../../seseragi-native-http-client/Cargo.toml");
/// The workspace, patches and profiles of the crate's own build.
const BUNDLE: &str = include_str!("../../../seseragi-native-http-client/bundle.toml");
const LOCK: &str = include_str!("../../../seseragi-native-http-client/vendor.lock");
const VENDOR: &[u8] = include_bytes!("../../../seseragi-native-http-client/vendor.tar.gz");
const FILES: &[(&str, &str)] = &[
    crate_file!("src/lib.rs"),
    crate_file!("src/exchange.rs"),
    crate_file!("src/http1.rs"),
    crate_file!("src/transport.rs"),
    crate_file!("ring/Cargo.toml"),
    crate_file!("ring/src/lib.rs"),
];

/// How a program names the provider.
pub(crate) fn binding() -> NativeExternalProvider {
    NativeExternalProvider {
        identity: IDENTITY.to_owned(),
        crate_name: LIBRARY.to_owned(),
        export: "http_client_provider".to_owned(),
    }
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
        .map_err(|error| format!("cannot unpack the HTTP client's crates: {error}"))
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
                        provider: IDENTITY.to_owned(),
                    }
                }),
            )
        })
        .collect::<Result<_, _>>()?;
    Ok(ProviderCrate {
        package: PACKAGE.to_owned(),
        directory,
        vendor: ProviderVendor {
            crates,
            lock: packages,
        },
    })
}
