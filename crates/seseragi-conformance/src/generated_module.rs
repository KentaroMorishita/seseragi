use crate::pipeline::compile_artifact_module;
use crate::runtime_abi::runtime_feature_ids;
use std::fs;
use std::path::Path;

mod imports;
mod instances;
mod typecheck;

pub(crate) fn check_generated_module(root: &Path, case: &Path) -> Result<(), String> {
    let source_path = case.join("main.ssrg");
    let expected_metadata_path = case.join("generated-module.json");
    let expected_typescript_path = case.join("main.ts");
    let expected_source_map_path = case.join("main.ts.map");
    let source = fs::read_to_string(&source_path)
        .map_err(|error| format!("failed to read source: {error}"))?;
    let expected_metadata = fs::read_to_string(&expected_metadata_path)
        .map_err(|error| format!("failed to read expected GeneratedModule: {error}"))?;
    let expected_typescript = fs::read_to_string(&expected_typescript_path)
        .map_err(|error| format!("failed to read expected main.ts: {error}"))?;
    let expected_source_map = fs::read_to_string(&expected_source_map_path)
        .map_err(|error| format!("failed to read expected main.ts.map: {error}"))?;
    let compiled = compile_artifact_module(case, &source)?;
    let typescript_ir = serde_json::to_value(&compiled.typescript_ir)
        .map_err(|error| format!("failed to encode TypeScriptIr: {error}"))?;
    let bundle = compiled.generated;

    let actual_metadata_value = serde_json::to_value(&bundle.metadata)
        .map_err(|error| format!("failed to encode GeneratedModule: {error}"))?;
    let expected_metadata_value: serde_json::Value = serde_json::from_str(&expected_metadata)
        .map_err(|error| format!("failed to parse expected GeneratedModule: {error}"))?;
    if actual_metadata_value != expected_metadata_value {
        return Err("GeneratedModule artifact mismatch".to_owned());
    }
    check_generated_runtime_requirements(root, &actual_metadata_value)?;
    if bundle.typescript != expected_typescript {
        return Err("main.ts artifact mismatch".to_owned());
    }
    check_generated_exports(&actual_metadata_value, &bundle.typescript)?;
    instances::check_generated_instances(&actual_metadata_value, &bundle.typescript)?;
    imports::check_generated_runtime_imports(root, &typescript_ir, &bundle.typescript)?;
    typecheck::check_generated_typescript(root, case, &typescript_ir, &bundle.typescript)?;

    let actual_source_map_value = serde_json::to_value(&bundle.source_map)
        .map_err(|error| format!("failed to encode SourceMap: {error}"))?;
    let expected_source_map_value: serde_json::Value =
        serde_json::from_str(&expected_source_map)
            .map_err(|error| format!("failed to parse expected main.ts.map: {error}"))?;
    if actual_source_map_value != expected_source_map_value {
        return Err("main.ts.map artifact mismatch".to_owned());
    }
    check_generated_source_map(&actual_metadata_value, &actual_source_map_value, &source)?;
    Ok(())
}

fn check_generated_source_map(
    generated_module: &serde_json::Value,
    source_map: &serde_json::Value,
    source: &str,
) -> Result<(), String> {
    if source_map
        .pointer("/version")
        .and_then(|value| value.as_u64())
        != Some(3)
    {
        return Err("generated source map version must be 3".to_owned());
    }
    if source_map.pointer("/file").and_then(|value| value.as_str()) != Some("main.ts") {
        return Err("generated source map file must be main.ts".to_owned());
    }
    let module = generated_module
        .pointer("/module")
        .and_then(|value| value.as_str())
        .ok_or_else(|| "generated module name must be a string".to_owned())?;
    let expected_source_uri = seseragi_lowering::source_uri(module);
    let sources = source_map
        .pointer("/sources")
        .and_then(|value| value.as_array())
        .ok_or_else(|| "generated source map sources must be an array".to_owned())?;
    if sources.len() != 1 || sources[0].as_str() != Some(expected_source_uri.as_str()) {
        return Err("generated source map sources must contain the Seseragi module URI".to_owned());
    }
    let sources_content = source_map
        .pointer("/sourcesContent")
        .and_then(|value| value.as_array())
        .ok_or_else(|| "generated source map sourcesContent must be an array".to_owned())?;
    if sources_content.len() != 1 || sources_content[0].as_str() != Some(source) {
        return Err("generated source map sourcesContent must preserve source text".to_owned());
    }
    let mappings = source_map
        .pointer("/mappings")
        .and_then(|value| value.as_str())
        .ok_or_else(|| "generated source map mappings must be a string".to_owned())?;
    let has_exports = generated_module
        .pointer("/exports")
        .and_then(|value| value.as_array())
        .is_some_and(|exports| !exports.is_empty());
    if has_exports && mappings.is_empty() {
        return Err("generated source map must map exported declarations".to_owned());
    }
    if matches!(mappings, "AAAA,aAAQA,iBAAc" | ";;aAAcA,6BAGZC,sBAAQ") {
        return Err("generated source map must not use a fixed placeholder mapping".to_owned());
    }
    Ok(())
}

fn check_generated_exports(
    generated_module: &serde_json::Value,
    typescript: &str,
) -> Result<(), String> {
    let exports = generated_module
        .pointer("/exports")
        .and_then(|value| value.as_array())
        .ok_or_else(|| "generated module exports must be an array".to_owned())?;

    for export in exports {
        let export = export
            .as_str()
            .ok_or_else(|| "generated module export name must be a string".to_owned())?;
        if !typescript_exports_name(typescript, export) {
            return Err(format!(
                "generated module export {export} is missing from TypeScript output"
            ));
        }
    }
    Ok(())
}

fn typescript_exports_name(typescript: &str, name: &str) -> bool {
    typescript.contains(&format!("export const {name}"))
        || typescript.contains(&format!("export function {name}"))
        || typescript.contains(&format!("export {{ {name}"))
        || typescript.contains(&format!(", {name}"))
}

fn check_generated_runtime_requirements(
    root: &Path,
    generated_module: &serde_json::Value,
) -> Result<(), String> {
    if generated_module
        .pointer("/runtime/unicodeVersion")
        .and_then(|value| value.as_str())
        != Some(seseragi_syntax::unicode::UNICODE_VERSION)
    {
        return Err("generated module Unicode version must match the toolchain".to_owned());
    }
    let available = runtime_feature_ids(root)?;
    let requirements = generated_module
        .pointer("/runtime/requirements")
        .and_then(|value| value.as_array())
        .ok_or_else(|| "generated module runtime.requirements must be an array".to_owned())?;

    for requirement in requirements {
        let requirement = requirement
            .as_str()
            .ok_or_else(|| "generated module runtime requirement must be a string".to_owned())?;
        if !available.contains(requirement) {
            return Err(format!(
                "generated module requires unknown runtime feature {requirement}"
            ));
        }
    }
    Ok(())
}
