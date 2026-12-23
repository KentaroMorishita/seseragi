use super::native_toolchain::{self, Toolchain};
use seseragi_project::BuildProfile;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[cfg(test)]
use std::process::Command;

// The runtime and every program use the same profiles, which keep rustc
// -O's overflow and assertion settings in development builds.
macro_rules! profiles {
    () => {
        r#"
[profile.dev]
opt-level = 0
debug-assertions = false
overflow-checks = false

[profile.release]
opt-level = 3
"#
    };
}

const RUNTIME_MANIFEST: &str = concat!(
    r#"[package]
name = "seseragi-native-runtime"
version = "0.0.0"
edition = "2021"

[workspace]
resolver = "2"

[lib]
path = "lib.rs"
"#,
    profiles!()
);

const PROGRAM_MANIFEST: &str = concat!(
    r#"[package]
name = "seseragi-program"
version = "0.0.0"
edition = "2021"

[workspace]
resolver = "2"

[[bin]]
name = "program"
path = "program.rs"
"#,
    profiles!()
);

const WINDOWS_MAIN_STACK: &str = r#"    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/STACK:8388608");
        } else {
            println!("cargo:rustc-link-arg-bins=-Wl,--stack,8388608");
        }
    }
"#;

/// A provider crate a native program links (spec 15.60): its Cargo package
/// name and its directory.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProviderCrate {
    pub(crate) package: String,
    pub(crate) directory: PathBuf,
    /// The crates.io crates it ships in `vendor/` and its `Cargo.lock`
    /// (spec 15.61).
    pub(crate) vendor: super::native_provider_vendor::ProviderVendor,
}

/// The provider crates one native program links.
#[derive(Clone, Debug, Default)]
pub(crate) struct LinkedProviders {
    /// The toolchain's own HTTP client.
    pub(crate) http_client: bool,
    /// Provider crates and `foreign` bridges of the project's packages.
    pub(crate) external: Vec<ProviderCrate>,
}

/// The toolchain's HTTP client built once for every program under a target
/// root, as rustc finds it.
struct HttpClientLibrary {
    client: PathBuf,
    abi: PathBuf,
    dependencies: PathBuf,
}

pub(crate) fn build(
    input: &Path,
    entry: &str,
    profile: BuildProfile,
    source: &str,
    executable: &Path,
    providers: &LinkedProviders,
) -> Result<(), String> {
    let mut project = Project::open(input, entry)?;
    project.link(providers)?;
    project.build(
        profile,
        source,
        seseragi_backend_rust::native_runtime::SOURCE,
        executable,
        &Toolchain::obtain()?,
    )
}

/// The providers' vendored crates merged for one build (spec 15.61).
struct BuildVendor {
    directory: PathBuf,
    /// The `Cargo.lock` the build starts from.
    seed: String,
    /// The merged content, which selects the Cargo target: Cargo treats
    /// vendored sources as read-only and would keep an older build of them.
    identity: String,
    providers: Vec<super::native_provider_vendor::ProviderVendor>,
}

struct Project {
    directory: PathBuf,
    target: PathBuf,
    config: Config,
    /// The merged vendor that replaces crates.io, when a linked provider
    /// vendors crates.
    vendor: Option<BuildVendor>,
    /// Whether the program links the shared build of the toolchain's HTTP
    /// client.
    http_client: bool,
    _lock: File,
}

impl Project {
    /// Links the providers. The toolchain's HTTP client comes from its shared
    /// build, unless a package's provider crate is linked too: then Cargo
    /// builds both against one ABI crate.
    fn link(&mut self, providers: &LinkedProviders) -> Result<(), String> {
        if !providers.http_client || providers.external.is_empty() {
            self.http_client = providers.http_client;
            return self.link_providers(&providers.external);
        }
        let directory = self.unpacked_http_client()?;
        let mut linked = providers.external.clone();
        linked.push(super::native_http_client::as_dependency(directory.clone())?);
        self.link_providers(&linked)?;
        let ring = toml::Table::from_iter([(
            "path".into(),
            toml::Value::String(directory.join("ring").to_string_lossy().into_owned()),
        )]);
        if let Some(patches) = self
            .config
            .patch
            .as_mut()
            .and_then(|patch| patch.get_mut("crates-io"))
            .and_then(toml::Value::as_table_mut)
        {
            patches.insert("ring".into(), toml::Value::Table(ring));
        }
        Ok(())
    }

    /// The toolchain's HTTP client sources under the target root. They are
    /// written beside their final place and renamed, so a build never sees
    /// a part of them.
    fn unpacked_http_client(&self) -> Result<PathBuf, String> {
        let sources = self.target.join("http-client");
        let directory = sources.join(&super::native_http_client::digest()[..32]);
        if directory.is_dir() {
            return Ok(directory);
        }
        fs::create_dir_all(&sources).map_err(|error| error.to_string())?;
        ensure_directory(&sources)?;
        let staged = tempfile::tempdir_in(&sources).map_err(|error| error.to_string())?;
        super::native_http_client::unpack(staged.path())?;
        match fs::rename(staged.path(), &directory) {
            Ok(()) => {
                let _ = staged.keep();
                Ok(directory)
            }
            // Another build finished the same sources first.
            Err(_) if directory.is_dir() => Ok(directory),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Builds the toolchain's HTTP client, or reuses an earlier build. The
    /// target directory covers the same settings as the runtime's.
    fn http_client_library(
        &self,
        profile: BuildProfile,
        toolchain: &Toolchain,
        rustflags: &[String],
    ) -> Result<HttpClientLibrary, String> {
        let sources = self.unpacked_http_client()?;
        let directory = self.runtime_directory(
            profile,
            &super::native_http_client::digest(),
            toolchain,
            rustflags,
        )?;
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        ensure_directory(&directory)?;
        let path_flags = [
            "--remap-path-prefix".to_owned(),
            format!(
                "{}={}",
                sources.display(),
                Path::new(".").join("http-client").display()
            ),
        ];
        let vendor = toml::Value::String(sources.join("vendor").to_string_lossy().into_owned());
        let mut command = toolchain.cargo()?;
        command
            .env(
                "CARGO_ENCODED_RUSTFLAGS",
                rustflags_with_paths(
                    std::env::var_os("CARGO_ENCODED_RUSTFLAGS"),
                    std::env::var_os("RUSTFLAGS"),
                    rustflags,
                    &path_flags,
                )?,
            )
            .current_dir(&self.directory)
            .args([
                "build",
                "--offline",
                "--locked",
                "--lib",
                "--message-format=json-render-diagnostics",
                "--target",
                &toolchain.host,
                "--profile",
                cargo_profile(profile),
                "--config",
                "source.crates-io.replace-with=\"seseragi-http-client-vendor\"",
                "--config",
                &format!("source.seseragi-http-client-vendor.directory={vendor}"),
                "--manifest-path",
            ])
            .arg(sources.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(directory.join("target"));
        let messages = run_cargo(&mut command, &toolchain.host)?;
        // Cargo names the libraries it links by their path in `deps`.
        let library = |name: &str| {
            messages
                .iter()
                .filter(|message| {
                    message["reason"] == "compiler-artifact" && message["target"]["name"] == name
                })
                .flat_map(|message| message["filenames"].as_array().into_iter().flatten())
                .filter_map(|file| file.as_str().map(PathBuf::from))
                .find(|file| {
                    file.extension()
                        .is_some_and(|extension| extension == "rlib")
                })
                .ok_or_else(|| format!("Cargo did not report the library {name}"))
        };
        let abi = library("seseragi_provider_abi")?;
        let dependencies = abi
            .parent()
            .ok_or("a library must have a parent directory")?
            .to_owned();
        // Cargo replaces the copy it reports for the crate itself on every
        // build, even a fresh one; the original beside the dependencies stays.
        library(super::native_http_client::LIBRARY)?;
        let prefix = format!("lib{}-", super::native_http_client::LIBRARY);
        let client = fs::read_dir(&dependencies)
            .map_err(|error| error.to_string())?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "rlib")
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(&prefix))
            })
            .ok_or("Cargo did not keep the HTTP client library")?;
        Ok(HttpClientLibrary {
            client,
            abi,
            dependencies,
        })
    }

    /// Links the provider crates as path dependencies, with the toolchain's
    /// ABI crate for them and the program. A provider's dependency on
    /// `seseragi-provider-abi` resolves to that copy, offline.
    fn link_providers(&mut self, providers: &[ProviderCrate]) -> Result<(), String> {
        if providers.is_empty() {
            return Ok(());
        }
        let abi = self.directory.join("provider-abi");
        ensure_directory(&abi)?;
        ensure_directory(&abi.join("src"))?;
        write_if_changed(
            &abi.join("Cargo.toml"),
            seseragi_backend_rust::provider_abi_source::MANIFEST.as_bytes(),
        )?;
        for (path, source) in seseragi_backend_rust::provider_abi_source::FILES {
            write_if_changed(&abi.join(path), source.as_bytes())?;
        }
        let path_dependency = |directory: &Path| {
            toml::Value::Table(toml::Table::from_iter([(
                "path".into(),
                toml::Value::String(directory.to_string_lossy().into_owned()),
            )]))
        };
        for provider in providers {
            if self.config.dependencies.contains_key(&provider.package) {
                return Err(format!(
                    "tool.native.dependencies already names the provider crate {}",
                    provider.package
                ));
            }
            self.config.dependencies.insert(
                provider.package.clone(),
                path_dependency(&provider.directory),
            );
        }
        self.config
            .dependencies
            .insert("seseragi-provider-abi".into(), path_dependency(&abi));
        self.config.patch = Some(toml::Table::from_iter([(
            "crates-io".into(),
            toml::Value::Table(toml::Table::from_iter([(
                "seseragi-provider-abi".into(),
                path_dependency(&abi),
            )])),
        )]));
        self.merge_vendor(providers)
    }

    /// Copies the providers' vendored crates into one directory source that
    /// replaces crates.io for the build (spec 15.61). The copy is rebuilt on
    /// every build, under the project lock.
    fn merge_vendor(&mut self, providers: &[ProviderCrate]) -> Result<(), String> {
        let merged = super::native_provider_vendor::merge(
            providers
                .iter()
                .flat_map(|provider| &provider.vendor.crates),
        )?;
        let vendor = self.directory.join("provider-vendor");
        match fs::symlink_metadata(&vendor) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                fs::remove_dir_all(&vendor).map_err(|error| error.to_string())?;
            }
            Ok(_) => {
                return Err(format!(
                    "native build directory must not be a file or symlink: {}",
                    vendor.display()
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        if merged.is_empty() {
            self.vendor = None;
            return Ok(());
        }
        ensure_directory(&vendor)?;
        let mut identity = Sha256::new();
        for vendored in &merged {
            copy_tree(
                &vendored.directory,
                &vendor.join(format!("{}-{}", vendored.name, vendored.version)),
            )?;
            identity.update(format!(
                "{} {} {}\n",
                vendored.name, vendored.version, vendored.digest
            ));
        }
        let abi_version = seseragi_backend_rust::provider_abi_source::MANIFEST
            .parse::<toml::Table>()
            .ok()
            .and_then(|manifest| {
                manifest["package"]
                    .get("version")
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned)
            })
            .ok_or("the bundled provider ABI manifest has no version")?;
        let seed = super::native_provider_vendor::seed_lock(
            providers.iter().map(|provider| &provider.vendor),
            &abi_version,
        );
        identity.update(seed.as_bytes());
        self.vendor = Some(BuildVendor {
            directory: vendor,
            seed,
            identity: format!("{:x}", identity.finalize()),
            providers: providers
                .iter()
                .map(|provider| provider.vendor.clone())
                .collect(),
        });
        Ok(())
    }

    fn open(input: &Path, entry: &str) -> Result<Self, String> {
        let input = fs::canonicalize(input).map_err(|error| error.to_string())?;
        let root = crate::local_project::containing_package(&input).unwrap_or_else(|| {
            if input.is_dir() {
                input.clone()
            } else {
                input.parent().unwrap().to_owned()
            }
        });
        let config = Config::read(&root)?;
        let identity = format!(
            "{:x}",
            Sha256::digest(format!("{}\0{entry}", input.display()))
        );
        let mut directory = root;
        for part in [".seseragi", "native", &identity] {
            directory.push(part);
            ensure_directory(&directory)?;
        }
        regular_file(&directory.join("build.lock"))?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("build.lock"))
            .map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        let target = target_root(&directory, std::env::var_os("CARGO_TARGET_DIR"))?;
        Ok(Self {
            directory,
            target,
            config,
            vendor: None,
            http_client: false,
            _lock: lock,
        })
    }

    fn build(
        &self,
        profile: BuildProfile,
        source: &str,
        runtime: &str,
        executable: &Path,
        toolchain: &Toolchain,
    ) -> Result<(), String> {
        let linker =
            cargo_config::settle_with_cfg(&|rustflags| host_cfg(toolchain, rustflags), &|cfg| {
                cargo_config::linker_settings(
                    &self.directory,
                    toolchain.cargo_home(),
                    &toolchain.host,
                    cfg,
                    &|key| std::env::var_os(key),
                )
            });
        let library = self.runtime_library(profile, runtime, toolchain, &linker.rustflags)?;
        let http_client = self
            .http_client
            .then(|| self.http_client_library(profile, toolchain, &linker.rustflags))
            .transpose()?;
        write_if_changed(&self.directory.join("program.rs"), source.as_bytes())?;
        write_if_changed(
            &self.directory.join("Cargo.toml"),
            self.config.manifest()?.as_bytes(),
        )?;
        write_if_changed(
            &self.directory.join("build.rs"),
            self.config.build_script().as_bytes(),
        )?;
        regular_file(&self.directory.join("Cargo.lock"))?;
        if let Some(vendor) = &self.vendor {
            // The build starts from the providers' locks, never from an
            // earlier build's, so Cargo keeps their resolutions.
            write_if_changed(&self.directory.join("Cargo.lock"), vendor.seed.as_bytes())?;
        }
        let target = self.target_for(profile, runtime)?;
        let invocation = linker_invocation(&linker.rustflags, linker.linker.as_deref());
        // The program also links the shared runtime, so object paths are made
        // relative to the target root that holds both.
        let path_flags = path_flags(&self.directory, &self.target, &toolchain.host, invocation);
        let mut command = toolchain.cargo()?;
        // Cargo uses only one rustflags source, so pass the selected flags
        // with the path flags appended instead of adding to build.rustflags.
        command.env(
            "CARGO_ENCODED_RUSTFLAGS",
            rustflags_with_paths(
                std::env::var_os("CARGO_ENCODED_RUSTFLAGS"),
                std::env::var_os("RUSTFLAGS"),
                &linker.rustflags,
                &path_flags,
            )?,
        );
        let mut runtime_crate = OsString::from("seseragi_native_runtime=");
        runtime_crate.push(&library);
        command
            .current_dir(&self.directory)
            .args([
                "rustc",
                "--offline",
                "--bin",
                "program",
                "--message-format=json-render-diagnostics",
                "--target",
                &toolchain.host,
                "--profile",
                cargo_profile(profile),
                "--target-dir",
            ])
            .arg(&target);
        if let Some(vendor) = &self.vendor {
            let directory = toml::Value::String(vendor.directory.to_string_lossy().into_owned());
            command.args([
                "--config".to_owned(),
                "source.crates-io.replace-with=\"seseragi-provider-vendor\"".to_owned(),
                "--config".to_owned(),
                format!("source.seseragi-provider-vendor.directory={directory}"),
            ]);
        }
        command
            // Arguments after `--` reach only the program crate.
            .arg("--")
            .arg("--extern")
            .arg(runtime_crate);
        if let Some(library) = &http_client {
            for (prefix, path) in [
                (
                    format!("{}=", super::native_http_client::LIBRARY),
                    &library.client,
                ),
                ("seseragi_provider_abi=".to_owned(), &library.abi),
            ] {
                let mut external = OsString::from(prefix);
                external.push(path);
                command.arg("--extern").arg(external);
            }
            let mut search = OsString::from("dependency=");
            search.push(&library.dependencies);
            command.arg("-L").arg(search);
        }
        let built = run_cargo(&mut command, &toolchain.host)?
            .into_iter()
            .find(|message| {
                message["reason"] == "compiler-artifact"
                    && message["target"]["name"] == "program"
                    && message["executable"].is_string()
            })
            .and_then(|message| message["executable"].as_str().map(PathBuf::from))
            .ok_or("Cargo did not report a native executable")?;
        if let Some(vendor) = &self.vendor {
            let resolved = fs::read_to_string(self.directory.join("Cargo.lock"))
                .map_err(|error| error.to_string())?;
            super::native_provider_vendor::verify(&resolved, &vendor.providers)?;
        }
        let staged = tempfile::NamedTempFile::new_in(
            executable
                .parent()
                .ok_or("native executable must have a parent directory")?,
        )
        .map_err(|error| error.to_string())?;
        fs::copy(built, staged.path()).map_err(|error| error.to_string())?;
        staged
            .persist(executable)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Builds the runtime crate, or reuses an earlier build, and returns its
    /// library. Every program under the same target root shares one runtime
    /// build for each runtime source, toolchain, profile and set of Cargo
    /// settings, so a new program compiles only its own code.
    ///
    /// Cargo runs from the program's directory so the runtime sees the same
    /// Cargo configuration as the program. Each program keeps its own target,
    /// so builds of different programs do not wait for each other.
    fn runtime_library(
        &self,
        profile: BuildProfile,
        runtime: &str,
        toolchain: &Toolchain,
        rustflags: &[String],
    ) -> Result<PathBuf, String> {
        let directory = self.runtime_directory(profile, runtime, toolchain, rustflags)?;
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        ensure_directory(&directory)?;
        regular_file(&directory.join("build.lock"))?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("build.lock"))
            .map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        write_if_changed(&directory.join("Cargo.toml"), RUNTIME_MANIFEST.as_bytes())?;
        write_if_changed(
            &directory.join("lib.rs"),
            format!("#![allow(dead_code)]\n{runtime}").as_bytes(),
        )?;
        regular_file(&directory.join("Cargo.lock"))?;
        // Source paths read `./runtime/lib.rs`, as when the runtime was a
        // directory of each program.
        let path_flags = [
            "--remap-path-prefix".to_owned(),
            format!(
                "{}={}",
                directory.display(),
                Path::new(".").join("runtime").display()
            ),
        ];
        let mut command = toolchain.cargo()?;
        command.env(
            "CARGO_ENCODED_RUSTFLAGS",
            rustflags_with_paths(
                std::env::var_os("CARGO_ENCODED_RUSTFLAGS"),
                std::env::var_os("RUSTFLAGS"),
                rustflags,
                &path_flags,
            )?,
        );
        command
            .current_dir(&self.directory)
            .args([
                "build",
                "--offline",
                "--lib",
                "--message-format=json-render-diagnostics",
                "--target",
                &toolchain.host,
                "--profile",
                cargo_profile(profile),
                "--manifest-path",
            ])
            .arg(directory.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(directory.join("target"));
        let built = run_cargo(&mut command, &toolchain.host)?
            .into_iter()
            .filter(|message| {
                message["reason"] == "compiler-artifact"
                    && message["target"]["name"] == "seseragi_native_runtime"
            })
            .flat_map(|message| {
                message["filenames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|file| file.as_str().map(PathBuf::from))
                    .collect::<Vec<_>>()
            })
            .find(|file| {
                file.extension()
                    .is_some_and(|extension| extension == "rlib")
            })
            .ok_or_else(|| "Cargo did not report the native runtime library".to_owned())?;
        // Cargo replaces its copy of the library on every build, even a fresh
        // one, so a program linking it while another build of the same
        // runtime runs could find no file. Programs link a copy that changes
        // only with its content and is replaced atomically, under the lock.
        let library = directory.join("libseseragi_native_runtime.rlib");
        write_if_changed(
            &library,
            &fs::read(&built).map_err(|error| error.to_string())?,
        )?;
        drop(lock);
        Ok(library)
    }

    /// The shared runtime build for these settings. The key also covers the
    /// Cargo configuration files, whose profile settings must match the
    /// program's.
    fn runtime_directory(
        &self,
        profile: BuildProfile,
        runtime: &str,
        toolchain: &Toolchain,
        rustflags: &[String],
    ) -> Result<PathBuf, String> {
        let identity = format!(
            "{:?}",
            (
                env!("CARGO_PKG_VERSION"),
                Sha256::digest(runtime.as_bytes()),
                native_toolchain::version(),
                native_toolchain::host()?,
                profile,
                native_toolchain::build_settings(),
                rustflags,
                cargo_config::config_sources(&self.directory, toolchain.cargo_home()),
            )
        );
        // Half of the digest keeps Windows paths under the target short.
        let key = format!("{:x}", Sha256::digest(identity.as_bytes()));
        Ok(self.target.join("runtime").join(&key[..32]))
    }

    fn target_for(&self, profile: BuildProfile, runtime: &str) -> Result<PathBuf, String> {
        let identity = format!(
            "{:?}",
            (
                &self.directory,
                env!("CARGO_PKG_VERSION"),
                Sha256::digest(runtime.as_bytes()),
                native_toolchain::version(),
                native_toolchain::host()?,
                profile,
                self.config.manifest()?,
                self.config.build_script(),
                native_toolchain::build_settings(),
                self.vendor.as_ref().map(|vendor| &vendor.identity),
                self.http_client.then(super::native_http_client::digest),
            )
        );
        Ok(self
            .target
            .join(format!("{:x}", Sha256::digest(identity.as_bytes()))))
    }
}

fn target_root(directory: &Path, requested: Option<OsString>) -> Result<PathBuf, String> {
    match requested.filter(|value| !value.is_empty()) {
        Some(base) => Ok(std::path::absolute(base)
            .map_err(|error| error.to_string())?
            .join("seseragi-native")),
        // MSVC build-script outputs must fit even when the source project is
        // deep in a checkout. Keep targets outside that tree on Windows.
        None if cfg!(windows) => Ok(native_toolchain::cache_root()?.join("build")),
        // Projects share one target beside, not inside, `.seseragi/native/`,
        // which holds only per-input project directories.
        None => Ok(directory
            .parent()
            .and_then(Path::parent)
            .ok_or("native project must be under .seseragi/native")?
            .join("native-target")),
    }
}

/// How rustc starts the linker on this build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LinkerInvocation {
    /// Through a C compiler driver such as `cc` or `clang` (the Apple default).
    CompilerDriver,
    /// The linker itself, such as `ld`, `ld64.lld` or `rust-lld`.
    Direct,
}

/// Classifies the linker the same way rustc 1.97 does. An explicit
/// `-C linker-flavor` wins. Otherwise the last `-C linker` in rustflags, or
/// the linker Cargo configures, gives a hint from its file stem; a stem
/// without a hint keeps the Apple default, which uses a compiler driver.
fn linker_invocation(flags: &[String], configured_linker: Option<&str>) -> LinkerInvocation {
    let mut flavor = None;
    let mut linker = None;
    let mut arguments = flags.iter().map(String::as_str);
    while let Some(argument) = arguments.next() {
        let option = match argument {
            "-C" | "--codegen" => arguments.next(),
            _ => argument
                .strip_prefix("--codegen=")
                .or_else(|| argument.strip_prefix("-C")),
        };
        if let Some(value) = option.and_then(|option| option.strip_prefix("linker-flavor=")) {
            flavor = Some(value);
        } else if let Some(value) = option.and_then(|option| option.strip_prefix("linker=")) {
            linker = Some(value);
        }
    }
    if let Some(flavor) = flavor {
        // rustc's `-C linker-flavor` names: the `-cc` forms and the legacy
        // `gcc` and `em` use a compiler driver; MSVC names give no hint.
        let driver = flavor.ends_with("-cc") || ["gcc", "em", "msvc", "msvc-lld"].contains(&flavor);
        return if driver {
            LinkerInvocation::CompilerDriver
        } else {
            LinkerInvocation::Direct
        };
    }
    let Some(stem) = linker
        .or(configured_linker)
        .and_then(|linker| Path::new(linker).file_stem())
        .and_then(|stem| stem.to_str())
    else {
        return LinkerInvocation::CompilerDriver;
    };
    // rustc removes a version suffix such as `-21` before matching.
    let stem = stem
        .rsplit_once('-')
        .and_then(|(name, version)| version.chars().all(char::is_numeric).then_some(name))
        .unwrap_or(stem);
    let direct = [
        "wasm-ld",
        "ld.lld",
        "lld",
        "rust-lld",
        "lld-link",
        "ld",
        "link",
        "llvm-bitcode-linker",
    ]
    .contains(&stem)
        || stem.ends_with("-wasm-ld")
        || stem.ends_with("-ld");
    if direct {
        LinkerInvocation::Direct
    } else {
        LinkerInvocation::CompilerDriver
    }
}

/// The host's `rustc --print cfg` with `rustflags`, as Cargo queries it, used
/// to match `target.'cfg(..)'` tables. Without it no cfg table matches, and
/// Cargo reports the rustc failure.
fn host_cfg(toolchain: &Toolchain, rustflags: &[String]) -> Vec<cargo_config::CfgEntry> {
    toolchain
        .rustc()
        .ok()
        .and_then(|mut rustc| {
            rustc
                .args(rustflags)
                .args(["--print", "cfg", "--target", &toolchain.host])
                .output()
                .ok()
        })
        .filter(|output| output.status.success())
        .map(|output| cargo_config::parse_cfg(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

/// Compiler flags that keep the package's absolute location out of the
/// executable. `--remap-path-prefix` covers paths that rustc writes. On Apple
/// hosts the linker also records each object file's absolute path (the debug
/// map read by `dsymutil`); the program's objects and the shared runtime live
/// under the target root, which can be inside the package, so `-oso_prefix`
/// makes them relative to it. Both ld64 and ld64.lld accept `-oso_prefix`. A compiler
/// driver needs `-Xlinker` before each linker argument, which also keeps a
/// path containing commas as one argument; a direct linker takes them as is.
fn path_flags(
    directory: &Path,
    target: &Path,
    host: &str,
    invocation: LinkerInvocation,
) -> Vec<String> {
    let mut flags = vec![
        "--remap-path-prefix".to_owned(),
        format!("{}=.", directory.display()),
    ];
    if host.ends_with("-apple-darwin") {
        let mut prefix = target.as_os_str().to_owned();
        prefix.push("/");
        let prefix = prefix.to_string_lossy().into_owned();
        let arguments = match invocation {
            LinkerInvocation::CompilerDriver => {
                vec!["-Xlinker", "-oso_prefix", "-Xlinker", &prefix]
            }
            LinkerInvocation::Direct => vec!["-oso_prefix", &prefix],
        };
        flags.extend(
            arguments
                .into_iter()
                .map(|argument| format!("-Clink-arg={argument}")),
        );
    }
    flags
}

/// The rustflags value for `CARGO_ENCODED_RUSTFLAGS`: the flags Cargo would
/// select, then `path_flags`. Environment flags keep their exact bytes.
fn rustflags_with_paths(
    encoded: Option<OsString>,
    plain: Option<OsString>,
    configured: &[String],
    path_flags: &[String],
) -> Result<OsString, String> {
    let mut flags = match (encoded, plain) {
        (Some(flags), _) => flags,
        (None, Some(flags)) => flags
            .to_str()
            .ok_or("RUSTFLAGS must contain valid Unicode")?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("\x1f")
            .into(),
        (None, None) => configured.join("\x1f").into(),
    };
    if !flags.is_empty() {
        flags.push("\x1f");
    }
    flags.push(path_flags.join("\x1f"));
    Ok(flags)
}

fn cargo_profile(profile: BuildProfile) -> &'static str {
    match profile {
        BuildProfile::Development => "dev",
        BuildProfile::Release => "release",
    }
}

/// Runs a managed Cargo build and returns its JSON messages, or the
/// compiler diagnostics when it fails.
fn run_cargo(
    command: &mut std::process::Command,
    host: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let output = command
        .output()
        .map_err(|error| format!("could not start managed cargo: {error}"))?;
    let messages = output
        .stdout
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
        .collect::<Vec<_>>();
    if !output.status.success() {
        let mut diagnostics = String::from_utf8_lossy(&output.stderr).into_owned();
        for message in &messages {
            if let Some(rendered) = message["message"]["rendered"].as_str() {
                diagnostics.push_str(rendered);
            }
        }
        return Err(native_toolchain::compilation_error(host, &diagnostics));
    }
    Ok(messages)
}

mod cargo_config;

#[cfg(test)]
mod tests;

#[derive(Default)]
struct Config {
    dependencies: toml::Table,
    libraries: Vec<String>,
    search_paths: Vec<String>,
    /// `[patch]` for the provider ABI crate; see `link_providers`.
    patch: Option<toml::Table>,
}

impl Config {
    fn read(root: &Path) -> Result<Self, String> {
        let manifest = root.join("seseragi.toml");
        let source = match fs::read_to_string(&manifest) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.to_string()),
        };
        let manifest = source
            .parse::<toml::Table>()
            .map_err(|error| error.to_string())?;
        let Some(native) = manifest.get("tool").and_then(|tool| tool.get("native")) else {
            return Ok(Self::default());
        };
        let native = native.as_table().ok_or("tool.native must be a table")?;
        for key in native.keys() {
            if !["dependencies", "libraries", "search-paths"].contains(&key.as_str()) {
                return Err(format!("unknown tool.native option `{key}`"));
            }
        }
        let mut dependencies = match native.get("dependencies") {
            Some(value) => value
                .as_table()
                .ok_or("tool.native.dependencies must be a table")?
                .clone(),
            None => toml::Table::new(),
        };
        for (name, dependency) in &mut dependencies {
            if name.replace('-', "_") == "seseragi_native_runtime" {
                return Err(
                    "tool.native.dependencies cannot replace seseragi-native-runtime".into(),
                );
            }
            if !dependency.is_str() && !dependency.is_table() {
                return Err(format!(
                    "tool.native.dependencies.{name} requires a version or Cargo dependency table"
                ));
            }
            if let Some(path) = dependency
                .as_table_mut()
                .and_then(|table| table.get_mut("path"))
            {
                let value = path
                    .as_str()
                    .ok_or("native dependency path must be a string")?;
                *path = root.join(value).to_string_lossy().into_owned().into();
            }
        }
        let strings = |key: &str| -> Result<Vec<String>, String> {
            let Some(value) = native.get(key) else {
                return Ok(Vec::new());
            };
            value.as_array().ok_or_else(|| format!("tool.native.{key} must be an array"))?
                .iter().map(|value| {
                    value.as_str().filter(|value| !value.is_empty() && !value.chars().any(char::is_control))
                        .map(str::to_owned).ok_or_else(|| format!("tool.native.{key} requires nonempty strings without control characters"))
                }).collect()
        };
        Ok(Self {
            dependencies,
            libraries: strings("libraries")?,
            search_paths: strings("search-paths")?
                .into_iter()
                .map(|path| root.join(path).to_string_lossy().into_owned())
                .collect(),
            patch: None,
        })
    }

    fn manifest(&self) -> Result<String, String> {
        // The runtime is passed to rustc directly; see `runtime_library`.
        let mut source = PROGRAM_MANIFEST.to_owned();
        let mut tables = toml::Table::from_iter([(
            "dependencies".into(),
            toml::Value::Table(self.dependencies.clone()),
        )]);
        if let Some(patch) = &self.patch {
            tables.insert("patch".into(), toml::Value::Table(patch.clone()));
        }
        source.push_str(&toml::to_string(&tables).map_err(|error| error.to_string())?);
        Ok(source)
    }

    fn build_script(&self) -> String {
        let mut source =
            "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n".to_owned();
        // Windows reserves only 1 MiB for the main thread. Unoptimized
        // development builds need the 8 MiB Linux and macOS give by default
        // to reach managed limits such as the JSON codec nesting bound.
        source.push_str(WINDOWS_MAIN_STACK);
        for library in &self.libraries {
            source.push_str(&format!(
                "    println!(\"cargo:rustc-link-lib={{}}\", {library:?});\n"
            ));
        }
        for path in &self.search_paths {
            source.push_str(&format!(
                "    println!(\"cargo:rustc-link-search=native={{}}\", {path:?});\n"
            ));
        }
        source.push_str("}\n");
        source
    }
}

fn ensure_directory(path: &Path) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                Ok(())
            } else {
                Err(format!(
                    "native build directory must not be a file or symlink: {}",
                    path.display()
                ))
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Copies a vendored crate, refusing symlinks, which Cargo's directory
/// source would follow out of the vendor.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        let target = to.join(entry.file_name());
        if kind.is_symlink() {
            return Err(format!(
                "vendored crate file must not be a symlink: {}",
                entry.path().display()
            ));
        } else if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn regular_file(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => Err(format!(
            "native build file must be a regular file: {}",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn write_if_changed(path: &Path, source: &[u8]) -> Result<(), String> {
    regular_file(path)?;
    match fs::read(path) {
        Ok(previous) if previous == source => return Ok(()),
        Ok(_) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.to_string()),
    }
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap())
        .map_err(|error| error.to_string())?;
    staged
        .write_all(source)
        .map_err(|error| error.to_string())?;
    staged.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}
