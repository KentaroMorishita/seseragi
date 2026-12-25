use crate::{valid_kebab_identifier, valid_type_identity, ContractVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, expecting = "an object")]
pub struct ProviderManifest {
    pub schema: u32,
    pub kind: ProviderManifestKind,
    pub identity: String,
    pub service: String,
    pub contract_version: ContractVersion,
    pub backend: ProviderBackend,
    pub targets: Vec<String>,
    pub entry: ProviderEntry,
    pub requires: ProviderRequirements,
    /// What the host of a Host Embedding passes to the factory (spec 15.63).
    /// A compiler that does not know the member rejects the manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<ProviderBinding>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderBinding {
    pub kind: ProviderBindingKind,
}

/// The kinds are closed: the adapter of a target knows the shape of each.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderBindingKind {
    CloudflareD1,
}

impl ProviderBindingKind {
    /// The only target whose host has a value of this kind.
    pub fn target(self) -> &'static str {
        match self {
            Self::CloudflareD1 => "workers",
        }
    }
}

impl ProviderManifest {
    pub fn from_json(raw: &str) -> Result<Self, ProviderManifestError> {
        let manifest: Self = serde_json::from_str(raw).map_err(|error| {
            let error = error
                .to_string()
                .replace("expected u32", "expected a non-negative integer")
                .replace("expected u64", "expected a non-negative integer")
                .replace("expected a sequence", "expected an array");
            ProviderManifestError::new(format!("invalid JSON schema: {error}"))
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), ProviderManifestError> {
        if self.schema != 1 {
            return Err(ProviderManifestError::new(
                "provider manifest must use schema 1",
            ));
        }
        validate_provider_identity(&self.identity)?;
        valid_type_identity(&self.service, "provider service identity")
            .map_err(ProviderManifestError::new)?;
        if self.contract_version.major == 0 {
            return Err(ProviderManifestError::new(
                "provider contract version major must be greater than zero",
            ));
        }
        valid_kebab_identifier(&self.backend.family, "provider backend family")
            .map_err(ProviderManifestError::new)?;
        if self.backend.abi_major == 0 {
            return Err(ProviderManifestError::new(
                "provider backend ABI major must be greater than zero",
            ));
        }
        validate_unique_identifiers(&self.targets, "provider target")?;
        if self.targets.is_empty() {
            return Err(ProviderManifestError::new(
                "provider targets must not be empty",
            ));
        }
        if self.backend.family == RUST_BACKEND {
            self.validate_rust_entry()?;
        } else {
            if self.entry.crate_path.is_some() {
                return Err(ProviderManifestError::new(
                    "provider entry.crate is only for the rust backend",
                ));
            }
            if self.targets.iter().any(|target| target == NATIVE_PROCESS) {
                return Err(ProviderManifestError::new(
                    "only a rust backend provider can target native-process",
                ));
            }
            let module =
                self.entry.module.as_deref().ok_or_else(|| {
                    ProviderManifestError::new("provider entry.module is required")
                })?;
            validate_module_specifier(module)?;
            validate_typescript_export(&self.entry.export_name)?;
        }
        if let Some(binding) = &self.binding {
            let target = binding.kind.target();
            if self.targets.iter().any(|name| name != target) {
                return Err(ProviderManifestError::new(format!(
                    "a provider with this binding kind can only target {target}"
                )));
            }
        }
        validate_runtime_features(&self.requires.runtime_features)?;
        validate_host_packages(&self.requires.host_packages)
    }

    /// Spec 15.56: a Rust provider names a crate directory and a function.
    fn validate_rust_entry(&self) -> Result<(), ProviderManifestError> {
        if self.entry.module.is_some() {
            return Err(ProviderManifestError::new(
                "a rust backend provider entry has no module; use entry.crate",
            ));
        }
        if self.targets.iter().any(|target| target != NATIVE_PROCESS) {
            return Err(ProviderManifestError::new(
                "a rust backend provider can only target native-process",
            ));
        }
        let crate_path = self.entry.crate_path.as_deref().ok_or_else(|| {
            ProviderManifestError::new("a rust backend provider requires entry.crate")
        })?;
        if crate_path.is_empty() {
            return Err(ProviderManifestError::new(
                "provider entry.crate must be a package-relative path",
            ));
        }
        for segment in crate_path.split('/') {
            valid_kebab_identifier(segment, "provider entry.crate")
                .map_err(ProviderManifestError::new)?;
        }
        validate_rust_export(&self.entry.export_name)?;
        if !self.requires.host_packages.is_empty() {
            return Err(ProviderManifestError::new(
                "a rust backend provider vendors its crates instead of requires.hostPackages",
            ));
        }
        Ok(())
    }

    /// The entry recorded in locks and build metadata: the module specifier of
    /// a toolchain provider, or the package name and the path in the package
    /// (spec 15.10, 15.62).
    pub fn entry_module(&self) -> String {
        let package = self
            .identity
            .split_once('#')
            .map_or(self.identity.as_str(), |(package, _)| package);
        match (&self.entry.module, &self.entry.crate_path) {
            (Some(module), _) => module
                .strip_prefix("./")
                .map_or_else(|| module.clone(), |path| format!("{package}/{path}")),
            (None, Some(crate_path)) => format!("{package}/{crate_path}"),
            (None, None) => String::new(),
        }
    }
}

pub const RUST_BACKEND: &str = "rust";
pub const NATIVE_PROCESS: &str = "native-process";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderManifestKind {
    RuntimeProvider,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, expecting = "an object")]
pub struct ProviderBackend {
    pub family: String,
    pub abi_major: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, expecting = "an object")]
pub struct ProviderEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(rename = "crate", default, skip_serializing_if = "Option::is_none")]
    pub crate_path: Option<String>,
    #[serde(rename = "export")]
    pub export_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, expecting = "an object")]
pub struct ProviderRequirements {
    pub runtime_features: Vec<String>,
    pub host_packages: Vec<HostPackageRequirement>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, expecting = "an object")]
pub struct HostPackageRequirement {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderManifestError(String);

impl ProviderManifestError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for ProviderManifestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ProviderManifestError {}

fn validate_provider_identity(identity: &str) -> Result<(), ProviderManifestError> {
    let Some((package, provider)) = identity.split_once('#') else {
        return Err(ProviderManifestError::new(
            "provider identity must contain one # separator",
        ));
    };
    if provider.contains('#') || package.is_empty() || provider.is_empty() {
        return Err(ProviderManifestError::new(
            "provider identity must contain one # separator",
        ));
    }
    if matches!(package.split('/').next(), Some("std" | "self" | "gen")) {
        return Err(ProviderManifestError::new(
            "provider identity package uses a reserved first segment",
        ));
    }
    for segment in package.split('/') {
        valid_kebab_identifier(segment, "provider identity package")
            .map_err(ProviderManifestError::new)?;
    }
    valid_kebab_identifier(provider, "provider identity name").map_err(ProviderManifestError::new)
}

/// Spec 15.10: a package specifier for a toolchain provider, or the path of a
/// JavaScript file for a provider of another package.
fn validate_module_specifier(specifier: &str) -> Result<(), ProviderManifestError> {
    if let Some(path) = specifier.strip_prefix("./") {
        return validate_module_path(path);
    }
    if specifier.starts_with('.')
        || specifier.starts_with('/')
        || specifier.ends_with('/')
        || specifier.contains("//")
        || specifier.contains('\0')
    {
        return Err(ProviderManifestError::new(
            "provider entry.module must be a canonical package specifier",
        ));
    }
    let segments = specifier.split('/').collect::<Vec<_>>();
    if segments.len() < 2 {
        return Err(ProviderManifestError::new(
            "provider entry.module must include a package export",
        ));
    }
    for segment in segments {
        valid_kebab_identifier(segment, "provider entry.module")
            .map_err(ProviderManifestError::new)?;
    }
    Ok(())
}

fn validate_module_path(path: &str) -> Result<(), ProviderManifestError> {
    let segments = path.split('/').collect::<Vec<_>>();
    let named = segments.iter().all(|segment| {
        !segment.starts_with('.')
            && !segment.is_empty()
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    });
    if segments.len() < 2 || !named || segments[0] == "node_modules" {
        return Err(ProviderManifestError::new(
            "provider entry.module must be a file in a directory of the package, such as ./provider/clock.js",
        ));
    }
    if ![".js", ".mjs"]
        .iter()
        .any(|extension| path.ends_with(extension))
    {
        return Err(ProviderManifestError::new(
            "provider entry.module must be a .js or .mjs file",
        ));
    }
    Ok(())
}

fn validate_typescript_export(value: &str) -> Result<(), ProviderManifestError> {
    let mut chars = value.chars();
    if !chars
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic() || character == '_')
        || !chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return Err(ProviderManifestError::new(
            "provider entry.export must be a TypeScript identifier",
        ));
    }
    Ok(())
}

fn validate_rust_export(value: &str) -> Result<(), ProviderManifestError> {
    let mut chars = value.chars();
    if !chars
        .next()
        .is_some_and(|character| character.is_ascii_lowercase() || character == '_')
        || !chars.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
        })
    {
        return Err(ProviderManifestError::new(
            "provider entry.export must be a Rust function name",
        ));
    }
    Ok(())
}

fn validate_unique_identifiers(
    values: &[String],
    label: &str,
) -> Result<(), ProviderManifestError> {
    let mut seen = BTreeSet::new();
    for value in values {
        valid_kebab_identifier(value, label).map_err(ProviderManifestError::new)?;
        if !seen.insert(value) {
            return Err(ProviderManifestError::new(format!(
                "{label} is duplicated: {value}"
            )));
        }
    }
    Ok(())
}

fn validate_runtime_features(features: &[String]) -> Result<(), ProviderManifestError> {
    let mut seen = BTreeSet::new();
    for feature in features {
        if feature.is_empty() {
            return Err(ProviderManifestError::new(
                "provider runtime feature must not be empty",
            ));
        }
        for segment in feature.split('.') {
            valid_kebab_identifier(segment, "provider runtime feature")
                .map_err(ProviderManifestError::new)?;
        }
        if !seen.insert(feature) {
            return Err(ProviderManifestError::new(format!(
                "provider runtime feature is duplicated: {feature}"
            )));
        }
    }
    Ok(())
}

fn validate_host_packages(
    packages: &[HostPackageRequirement],
) -> Result<(), ProviderManifestError> {
    let mut seen = BTreeSet::new();
    for package in packages {
        if package.name.is_empty()
            || package
                .name
                .chars()
                .any(seseragi_syntax::unicode::is_whitespace)
            || package.version.trim().is_empty()
            || semver::VersionReq::parse(&package.version).is_err()
        {
            return Err(ProviderManifestError::new(
                "provider host package must have a name and valid version range",
            ));
        }
        if !seen.insert(&package.name) {
            return Err(ProviderManifestError::new(format!(
                "provider host package is duplicated: {}",
                package.name
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ProviderManifest;
    use std::path::PathBuf;

    #[test]
    fn a_value_of_the_wrong_kind_names_the_json_kind() {
        let source = include_str!(
            "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-clock/provider.json"
        );
        let manifest: serde_json::Value = serde_json::from_str(source).unwrap();
        for (field, value, expected) in [
            ("entry", serde_json::json!("x"), "expected an object"),
            ("targets", serde_json::json!("x"), "expected an array"),
            (
                "schema",
                serde_json::json!("1"),
                "expected a non-negative integer",
            ),
        ] {
            let mut manifest = manifest.clone();
            manifest[field] = value;
            let error = ProviderManifest::from_json(&manifest.to_string()).unwrap_err();
            assert!(error.to_string().contains(expected), "{field}: {error}");
        }
    }

    #[test]
    fn reads_committed_provider_manifests_in_the_production_model() {
        let artifacts = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/spec/artifacts/provider-manifest-schema-1");
        for case in [
            "bun-clock",
            "bun-child-process",
            "bun-filesystem",
            "bun-http-client",
            "bun-http-client-native",
            "bun-http-server",
            "node-http-client",
            "node-child-process",
            "node-filesystem",
            "postgres-pg",
            "native-clock",
            "native-clock-sleep",
            "native-filesystem",
        ] {
            let raw = std::fs::read_to_string(artifacts.join(case).join("provider.json")).unwrap();
            ProviderManifest::from_json(&raw).unwrap();
        }
    }

    #[test]
    fn a_binding_has_a_known_kind_and_the_target_that_has_it() {
        let raw = include_str!(
            "../../../examples/spec/artifacts/provider-manifest-schema-1/workers-clock/provider.json"
        );
        assert_eq!(ProviderManifest::from_json(raw).unwrap().binding, None);
        let with = |raw: &str, kind: &str| {
            ProviderManifest::from_json(&raw.replace(
                "\"requires\":",
                &format!("\"binding\": {{ \"kind\": \"{kind}\" }}, \"requires\":"),
            ))
            .map_err(|error| error.to_string())
        };
        assert!(with(raw, "cloudflare-d1").unwrap().binding.is_some());
        assert!(with(raw, "cloudflare-kv")
            .unwrap_err()
            .contains("unknown variant `cloudflare-kv`"));
        assert!(with(
            &raw.replace("\"workers\"]", "\"workers\", \"bun-process\"]"),
            "cloudflare-d1"
        )
        .unwrap_err()
        .contains("can only target workers"));
    }

    #[test]
    fn rejects_unknown_fields_and_invalid_host_ranges() {
        let raw = include_str!(
            "../../../examples/spec/artifacts/provider-manifest-schema-1/bun-http-client/provider.json"
        );
        assert!(ProviderManifest::from_json(
            &raw.replace("\"requires\":", "\"dynamic\": true, \"requires\":")
        )
        .unwrap_err()
        .to_string()
        .contains("unknown field `dynamic`"));
        assert!(
            ProviderManifest::from_json(&raw.replace("\"bun-process\"", "\"native-process\""))
                .unwrap_err()
                .to_string()
                .contains("only a rust backend")
        );
        assert!(
            ProviderManifest::from_json(&raw.replace("^7.0.0", "latest"))
                .unwrap_err()
                .to_string()
                .contains("valid version range")
        );
    }

    #[test]
    fn reads_rust_entries_and_rejects_mixed_entries() {
        let raw = include_str!(
            "../../../examples/spec/artifacts/provider-manifest-schema-1/native-clock/provider.json"
        );
        let manifest = ProviderManifest::from_json(raw).unwrap();
        assert_eq!(manifest.entry.module, None);
        assert_eq!(
            manifest.entry_module(),
            "seseragi/runtime-native/native-runtime"
        );
        for (from, to, message) in [
            (
                "\"crate\": \"native-runtime\"",
                "\"module\": \"seseragi/runtime-native/clock\"",
                "has no module",
            ),
            (
                "\"native-process\"",
                "\"bun-process\"",
                "only target native-process",
            ),
            (
                "\"clock_provider\"",
                "\"ClockProvider\"",
                "Rust function name",
            ),
            ("\"native-runtime\"", "\"../escape\"", "entry.crate"),
            (
                "\"seseragi/runtime-native#clock\"",
                "\"std/runtime-native#clock\"",
                "reserved first segment",
            ),
            (
                "\"seseragi/runtime-native#clock\"",
                "\"self/runtime-native#clock\"",
                "reserved first segment",
            ),
            (
                "\"seseragi/runtime-native#clock\"",
                "\"gen/runtime-native#clock\"",
                "reserved first segment",
            ),
        ] {
            let error = ProviderManifest::from_json(&raw.replace(from, to))
                .unwrap_err()
                .to_string();
            assert!(error.contains(message), "{error}");
        }
    }
}
