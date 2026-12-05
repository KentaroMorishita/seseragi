//! The `seseragi-provider-abi` crate a native build links when it calls an
//! external Rust provider (spec 15.57). The toolchain ships its source, so
//! the build stays offline.

/// The crate's version; its major is the ABI major (spec 15.57).
pub const VERSION: &str = "1.3.0";

/// The crate's manifest in a native build.
pub const MANIFEST: &str = r#"[package]
name = "seseragi-provider-abi"
version = "1.3.0"
edition = "2021"

[lib]
path = "src/lib.rs"
"#;

/// The crate's source files, by path within the crate.
pub const FILES: &[(&str, &str)] = &[
    (
        "src/lib.rs",
        include_str!("../../seseragi-provider-abi/src/lib.rs"),
    ),
    (
        "src/bridge.rs",
        include_str!("../../seseragi-provider-abi/src/bridge.rs"),
    ),
    (
        "src/call.rs",
        include_str!("../../seseragi-provider-abi/src/call.rs"),
    ),
    (
        "src/callback.rs",
        include_str!("../../seseragi-provider-abi/src/callback.rs"),
    ),
    (
        "src/handle.rs",
        include_str!("../../seseragi-provider-abi/src/handle.rs"),
    ),
    (
        "src/provider.rs",
        include_str!("../../seseragi-provider-abi/src/provider.rs"),
    ),
    (
        "src/subscription.rs",
        include_str!("../../seseragi-provider-abi/src/subscription.rs"),
    ),
    (
        "src/value.rs",
        include_str!("../../seseragi-provider-abi/src/value.rs"),
    ),
];

#[cfg(test)]
mod tests {
    #[test]
    fn ships_the_crate_at_its_version() {
        let manifest = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../seseragi-provider-abi/Cargo.toml"),
        )
        .unwrap();
        let line = format!("version = \"{}\"", super::VERSION);
        assert!(manifest.contains(&line), "{manifest}");
        assert!(super::MANIFEST.contains(&line), "{}", super::MANIFEST);
    }

    #[test]
    fn ships_every_source_file_of_the_crate() {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../seseragi-provider-abi");
        let mut on_disk = std::fs::read_dir(root.join("src"))
            .unwrap()
            .filter_map(|entry| {
                let path = entry.unwrap().path();
                (path.extension().is_some_and(|extension| extension == "rs"))
                    .then(|| format!("src/{}", path.file_name().unwrap().to_string_lossy()))
            })
            .collect::<Vec<_>>();
        on_disk.sort();
        let mut shipped = super::FILES
            .iter()
            .map(|(path, _)| (*path).to_owned())
            .collect::<Vec<_>>();
        shipped.sort();
        assert_eq!(shipped, on_disk);
    }
}
