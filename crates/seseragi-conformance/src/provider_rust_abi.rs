use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

pub(crate) fn check_provider_rust_abi_case(case: &Path) -> Result<(), String> {
    let path = case.join("abi.json");
    let raw = fs::read_to_string(&path)
        .map_err(|error| format!("failed to read provider Rust ABI: {error}"))?;
    check_provider_rust_abi(&raw)
}

fn check_provider_rust_abi(raw: &str) -> Result<(), String> {
    let abi: ProviderRustAbi = serde_json::from_str(raw)
        .map_err(|error| format!("failed to parse provider Rust ABI: {error}"))?;
    if abi.schema != 1
        || abi.kind != "provider-runtime-abi"
        || abi.identity != "seseragi/provider-abi/rust"
        || abi.abi_major != 1
        || abi.backend != "rust"
    {
        return Err("provider Rust ABI envelope must identify ABI v1".to_owned());
    }
    check_crate(&abi.crate_)?;
    check_value_mappings(&abi.values)?;
    check_codec_values(&abi.codec_values)?;
    if abi.value_enum != "closed-variant-addition-is-breaking" {
        return Err("provider Rust ABI Value must stay a closed enum".to_owned());
    }
    check_presence(&abi.presence)?;
    check_call(&abi.call)?;
    check_defect(&abi.defect)?;
    check_cancellation(&abi.cancellation)?;
    check_handle(&abi.handle)?;
    check_subscription(&abi.subscription)?;
    check_callback(&abi.callback)?;
    check_build(&abi.build)?;
    check_examples(&abi.examples)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderRustAbi {
    schema: u32,
    kind: String,
    identity: String,
    #[serde(rename = "abiMajor")]
    abi_major: u32,
    backend: String,
    #[serde(rename = "crate")]
    crate_: AbiCrate,
    values: Vec<ValueMapping>,
    #[serde(rename = "codecValues")]
    codec_values: Vec<CodecValue>,
    #[serde(rename = "valueEnum")]
    value_enum: String,
    presence: Presence,
    call: Call,
    defect: Defect,
    cancellation: Cancellation,
    handle: Handle,
    subscription: Subscription,
    callback: Callback,
    build: Build,
    examples: Vec<ProjectionExample>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AbiCrate {
    name: String,
    version: String,
    #[serde(rename = "providerDependencies")]
    provider_dependencies: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ValueMapping {
    #[serde(rename = "logicalKind")]
    logical_kind: String,
    rust: String,
    ownership: String,
    validation: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodecValue {
    rust: String,
    #[serde(rename = "use")]
    use_: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Presence {
    absent: String,
    missing: String,
    extra: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    entry: String,
    registration: String,
    #[serde(rename = "contractCheck")]
    contract_check: String,
    input: String,
    completion: String,
    #[serde(rename = "duplicateCompletion")]
    duplicate_completion: String,
    #[serde(rename = "droppedCompleter")]
    dropped_completer: String,
    result: Outcome,
    #[serde(rename = "providerError")]
    provider_error: String,
    panic: String,
    thread: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Outcome {
    #[serde(rename = "type")]
    type_: String,
    success: String,
    failure: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defect {
    source: String,
    #[serde(rename = "metadataFields")]
    metadata_fields: Vec<String>,
    stages: Vec<String>,
    cause: String,
    #[serde(rename = "invalidValue")]
    invalid_value: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancellation {
    hook: String,
    #[serde(rename = "lateCompletion")]
    late_completion: String,
    #[serde(rename = "lateResource")]
    late_resource: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handle {
    shape: String,
    token: String,
    owner: String,
    service: String,
    #[serde(rename = "handleType")]
    handle_type: String,
    transfer: String,
    drop: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Subscription {
    attachment: Vec<String>,
    sink: Vec<String>,
    registration: Vec<String>,
    protocol: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Callback {
    lending: String,
    thread: String,
    invocation: Vec<String>,
    reply: Vec<String>,
    pull: Vec<String>,
    acknowledgement: String,
    abandon: String,
    validity: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Build {
    dependency: String,
    mode: String,
    sources: Vec<String>,
    vendor: Vendor,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Vendor {
    layout: String,
    registry: String,
    conflict: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectionExample {
    capability: String,
    operation: String,
    input: String,
    success: String,
    failure: String,
}

fn check_crate(crate_: &AbiCrate) -> Result<(), String> {
    if crate_.name != "seseragi-provider-abi"
        || crate_.version != "major-equals-abi-major"
        || crate_.provider_dependencies != "abi-crate-only"
    {
        return Err("provider Rust ABI crate boundary is not canonical".to_owned());
    }
    Ok(())
}

fn check_value_mappings(mappings: &[ValueMapping]) -> Result<(), String> {
    let expected = [
        ("unit", "Value::Unit", "value", "exact-unit"),
        ("never", "never", "value", "uninhabited"),
        ("bool", "Value::Bool(bool)", "value", "exact-bool"),
        (
            "bytes",
            "Value::Bytes(Vec<u8>)",
            "owned-copy",
            "exact-bytes",
        ),
        ("float", "Value::Float(f64)", "value", "bit-preserving-f64"),
        ("int", "Value::Int(i64)", "value", "safe-integer-range"),
        (
            "string",
            "Value::String(String)",
            "owned-copy",
            "utf8-string",
        ),
        (
            "array",
            "Value::Array(Vec<Value>)",
            "owned-copy",
            "recursive-elements",
        ),
        (
            "record",
            "Value::Record(BTreeMap<String, Value>)",
            "owned-copy",
            "closed-declared-fields",
        ),
        (
            "named",
            "codec-defined",
            "codec-owned",
            "registered-canonical-codec",
        ),
    ];
    if mappings.len() != expected.len() {
        return Err("provider Rust ABI must define every v1 logical value kind".to_owned());
    }
    let mut seen = BTreeSet::new();
    for mapping in mappings {
        if !seen.insert(mapping.logical_kind.as_str()) {
            return Err(format!(
                "provider Rust ABI logical value kind is duplicated: {}",
                mapping.logical_kind
            ));
        }
        let Some(expected_mapping) = expected
            .iter()
            .find(|expected| expected.0 == mapping.logical_kind)
        else {
            return Err(format!(
                "provider Rust ABI logical value kind is unknown: {}",
                mapping.logical_kind
            ));
        };
        if mapping.rust != expected_mapping.1
            || mapping.ownership != expected_mapping.2
            || mapping.validation != expected_mapping.3
        {
            return Err(format!(
                "provider Rust ABI mapping is not canonical: {}",
                mapping.logical_kind
            ));
        }
    }
    Ok(())
}

fn check_codec_values(values: &[CodecValue]) -> Result<(), String> {
    let actual = values
        .iter()
        .map(|value| (value.rust.as_str(), value.use_.as_str()))
        .collect::<Vec<_>>();
    if actual
        != [
            (
                "Value::Variant { tag: String, value: Box<Value> }",
                "public-adt-constructor",
            ),
            ("Value::Handle(HandleToken)", "opaque-handle"),
        ]
    {
        return Err(
            "provider Rust ABI codec-only values must be exactly Variant and Handle".to_owned(),
        );
    }
    Ok(())
}

fn check_presence(presence: &Presence) -> Result<(), String> {
    if presence.absent != "no-absent-value"
        || presence.missing != "invalid-required-record-field"
        || presence.extra != "invalid-undeclared-record-field"
    {
        return Err("provider Rust ABI must not admit absent, missing, or extra values".to_owned());
    }
    Ok(())
}

fn check_call(call: &Call) -> Result<(), String> {
    if call.entry != "pub-fn-returning-provider"
        || call.registration != "once-per-process-before-application"
        || call.contract_check != "startup-error-before-application"
        || call.input != "single-encoded-value"
        || call.completion != "return-or-completer-exactly-once"
        || call.duplicate_completion != "protocol-defect"
        || call.dropped_completer != "bridge-defect"
        || call.result.type_ != "Outcome"
        || call.result.success != "Success"
        || call.result.failure != "Failure"
        || call.provider_error != "bridge-defect"
        || call.panic != "bridge-defect"
        || call.thread != "worker-thread-blocking-allowed"
    {
        return Err("provider Rust ABI call protocol is not canonical".to_owned());
    }
    Ok(())
}

fn check_defect(defect: &Defect) -> Result<(), String> {
    if defect.source != "bridge-only"
        || defect.metadata_fields
            != [
                "provider",
                "service",
                "operation",
                "stage",
                "message",
                "cause",
            ]
        || defect.stages != ["input", "call", "result"]
        || defect.cause != "preserved-error-source-or-panic-payload"
        || defect.invalid_value != "provider-boundary-defect"
    {
        return Err("provider Rust ABI defect bridge is not canonical".to_owned());
    }
    Ok(())
}

fn check_cancellation(cancellation: &Cancellation) -> Result<(), String> {
    if cancellation.hook != "at-most-once-after-request"
        || cancellation.late_completion != "observe-and-discard"
        || cancellation.late_resource != "release-before-discard"
    {
        return Err("provider Rust ABI cancellation is not canonical".to_owned());
    }
    Ok(())
}

fn check_handle(handle: &Handle) -> Result<(), String> {
    if handle.shape != "value-handle"
        || handle.token != "opaque-send-sync-static"
        || handle.owner != "provider-identity"
        || handle.service != "canonical-service-identity"
        || handle.handle_type != "canonical-type-identity"
        || handle.transfer != "forbidden-unless-contract-declares"
        || handle.drop != "after-release-or-process-exit"
    {
        return Err("provider Rust ABI handle metadata is not canonical".to_owned());
    }
    Ok(())
}

fn check_subscription(subscription: &Subscription) -> Result<(), String> {
    if subscription.sink != ["next", "complete", "failure", "defect"]
        || subscription.attachment != ["next", "close"]
        || subscription.registration != ["demand", "unsubscribe"]
        || subscription.protocol != "seseragi/provider-stream"
    {
        return Err("provider Rust ABI subscription is not canonical".to_owned());
    }
    Ok(())
}

fn check_callback(callback: &Callback) -> Result<(), String> {
    if callback.lending != "resource-call"
        || callback.thread != "any-thread-never-runs-application-code"
        || callback.invocation != ["reply", "pull", "cancel"]
        || callback.reply != ["value", "aborted"]
        || callback.pull != ["next", "end", "aborted"]
        || callback.acknowledgement != "pull-acknowledges-previous-delivery"
        || callback.abandon != "drop-or-cancel-before-end-cancels-work"
        || callback.validity != "revoked-at-resource-release"
    {
        return Err("provider Rust ABI callback is not canonical".to_owned());
    }
    Ok(())
}

fn check_build(build: &Build) -> Result<(), String> {
    if build.dependency != "cargo-path"
        || build.mode != "offline-locked"
        || build.sources != ["toolchain", "provider-package", "vendor"]
        || build.vendor.layout != "cargo-vendor"
        || build.vendor.registry != "crates-io-only"
        || build.vendor.conflict != "provider.runtime-feature-mismatch"
    {
        return Err("provider Rust ABI build must stay offline and vendored".to_owned());
    }
    Ok(())
}

fn check_examples(examples: &[ProjectionExample]) -> Result<(), String> {
    let mut capabilities = BTreeSet::new();
    for example in examples {
        if !capabilities.insert(example.capability.as_str()) {
            return Err(format!(
                "provider Rust ABI example is duplicated: {}",
                example.capability
            ));
        }
        if example.operation.is_empty()
            || example.input.is_empty()
            || example.success.is_empty()
            || example.failure.is_empty()
        {
            return Err("provider Rust ABI examples must define every projection".to_owned());
        }
    }
    let expected = BTreeSet::from(["clock", "filesystem", "http", "postgresql", "sqlite"]);
    if capabilities != expected {
        return Err("provider Rust ABI must cover every canonical projection".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{check_provider_rust_abi, check_provider_rust_abi_case};
    use std::path::PathBuf;

    fn fixture() -> &'static str {
        include_str!("../../../examples/spec/artifacts/provider-rust-abi-schema-1/core/abi.json")
    }

    fn rejects(raw: &str, message: &str) {
        let error = check_provider_rust_abi(raw).unwrap_err();
        assert!(error.contains(message), "{error}");
    }

    #[test]
    fn accepts_committed_provider_rust_abi() {
        let case = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/spec/artifacts/provider-rust-abi-schema-1/core");
        check_provider_rust_abi_case(&case).unwrap();
    }

    #[test]
    fn rejects_an_incomplete_attachment_contract() {
        let mut abi: serde_json::Value = serde_json::from_str(fixture()).unwrap();
        abi["subscription"]["attachment"] = serde_json::json!(["next"]);
        rejects(&abi.to_string(), "subscription is not canonical");
    }

    #[test]
    fn rejects_unknown_fields_and_the_typescript_identity() {
        rejects(
            &fixture().replace("\"backend\":", "\"dynamic\": true, \"backend\":"),
            "unknown field `dynamic`",
        );
        rejects(
            &fixture().replace(
                "\"seseragi/provider-abi/rust\"",
                "\"seseragi/provider-abi/typescript\"",
            ),
            "envelope",
        );
    }

    #[test]
    fn rejects_exposing_runtime_internals() {
        rejects(
            &fixture().replace("\"abi-crate-only\"", "\"any-seseragi-crate\""),
            "crate boundary",
        );
        rejects(
            &fixture().replace(
                "\"rust\": \"Value::Unit\"",
                "\"rust\": \"seseragi_native_runtime::V\"",
            ),
            "mapping is not canonical: unit",
        );
    }

    #[test]
    fn rejects_shared_bytes_and_open_records() {
        rejects(
            &fixture().replace(
                "\"ownership\": \"owned-copy\",\n      \"validation\": \"exact-bytes\"",
                "\"ownership\": \"borrowed\",\n      \"validation\": \"exact-bytes\"",
            ),
            "mapping is not canonical: bytes",
        );
        rejects(
            &fixture().replace(
                "\"extra\": \"invalid-undeclared-record-field\"",
                "\"extra\": \"ignored\"",
            ),
            "absent, missing, or extra",
        );
    }

    #[test]
    fn rejects_panics_or_errors_as_typed_failures() {
        rejects(
            &fixture().replace(
                "\"panic\": \"bridge-defect\"",
                "\"panic\": \"typed-failure\"",
            ),
            "call protocol",
        );
        rejects(
            &fixture().replace(
                "\"duplicateCompletion\": \"protocol-defect\"",
                "\"duplicateCompletion\": \"last-wins\"",
            ),
            "call protocol",
        );
    }

    #[test]
    fn rejects_registration_after_the_application_starts() {
        rejects(
            &fixture().replace(
                "\"registration\": \"once-per-process-before-application\"",
                "\"registration\": \"at-most-once-per-process-at-first-use\"",
            ),
            "call protocol",
        );
    }

    #[test]
    fn rejects_a_callback_that_outlives_its_resource_or_runs_application_code() {
        rejects(
            &fixture().replace(
                "\"validity\": \"revoked-at-resource-release\"",
                "\"validity\": \"process-lifetime\"",
            ),
            "callback is not canonical",
        );
        rejects(
            &fixture().replace(
                "\"thread\": \"any-thread-never-runs-application-code\"",
                "\"thread\": \"runs-handler-inline\"",
            ),
            "callback is not canonical",
        );
    }

    #[test]
    fn rejects_drop_as_release_and_online_builds() {
        rejects(
            &fixture().replace(
                "\"drop\": \"after-release-or-process-exit\"",
                "\"drop\": \"releases\"",
            ),
            "handle metadata",
        );
        rejects(
            &fixture().replace("\"registry\": \"crates-io-only\"", "\"registry\": \"any\""),
            "offline and vendored",
        );
    }
}
