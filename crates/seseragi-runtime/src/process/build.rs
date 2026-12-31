use super::local_package::{
    canonical_output_path, stage_foreign_host_directories, stage_project_modules,
};
use super::{
    entry_source, stage_main_module, stage_main_program, web_entry::web_entry_source,
    ProcessRunOptions,
};
use crate::{
    main_contract, project_main_contract, validate_target, ExecutionTarget, TargetMismatch,
};
use serde::{Deserialize, Serialize};
use seseragi_driver::{CompiledLocalProject, CompiledModule};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const BUILD_MARKER_NAME: &str = ".seseragi-build.json";
/// `seseragi doc` writes the API document to `<package>/dist/doc` and marks it
/// with this file. An output that holds only that directory is replaceable.
pub const API_DOCUMENT_DIRECTORY: &str = "doc";
pub const API_DOCUMENT_MARKER: &str = ".seseragi-api-document";
pub const API_DOCUMENT_OWNER: &str = "seseragi-api-document:1\n";
const BUILD_MARKER: &str = concat!(
    "{\n",
    "  \"schema\": 1,\n",
    "  \"kind\": \"single-file\",\n",
    "  \"target\": \"process\",\n",
    "  \"entry\": \"entry.ts\",\n",
    "  \"module\": \"main.ts\",\n",
    "  \"metadata\": \"generated-module.json\",\n",
    "  \"runtime\": \"node_modules/@seseragi/runtime\"\n",
    "}\n",
);

const WEB_INDEX: &str = concat!(
    "<!doctype html>\n",
    "<html lang=\"en\">\n",
    "  <head>\n",
    "    <meta charset=\"UTF-8\">\n",
    "    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n",
    "    <title>Seseragi app</title>\n",
    "    <link rel=\"stylesheet\" href=\"./assets/app.css\">\n",
    "  </head>\n",
    "  <body>\n",
    "    <div id=\"app\"></div>\n",
    "    <script type=\"module\" src=\"./assets/app.js\"></script>\n",
    "  </body>\n",
    "</html>\n",
);

const WEB_CSS: &str = concat!(
    ":root { color-scheme: light dark; font-family: system-ui, sans-serif; }\n",
    "body { margin: 0; }\n",
    "#app { min-height: 100vh; }\n",
);

static NEXT_BUILD: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum BuildError {
    InvalidEntry(String),
    TargetMismatch(TargetMismatch),
    Host(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildTarget {
    Process,
    Web,
}

impl BuildTarget {
    const fn execution_target(self) -> ExecutionTarget {
        match self {
            Self::Process => ExecutionTarget::Process,
            Self::Web => ExecutionTarget::Browser,
        }
    }

    const fn marker_target(self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::Web => "web",
        }
    }
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidEntry(message) => write!(formatter, "invalid entry point: {message}"),
            Self::TargetMismatch(mismatch) => mismatch.fmt(formatter),
            Self::Host(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for BuildError {}

/// Writes one compiled source module and its executable process adapter to a
/// persistent directory.
///
/// Existing empty directories and directories marked as Seseragi single-file
/// builds are replaced. Other existing targets are left untouched.
pub fn build_main(
    compiled: &CompiledModule,
    output_directory: &Path,
    target: BuildTarget,
) -> Result<(), BuildError> {
    build_main_with_options(
        compiled,
        output_directory,
        target,
        ProcessRunOptions::default(),
    )
}

pub fn build_main_with_options(
    compiled: &CompiledModule,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
) -> Result<(), BuildError> {
    build_main_with_artifact_options(
        compiled,
        output_directory,
        target,
        options,
        crate::artifact::ArtifactOptions::default(),
    )
}

pub fn build_main_with_artifact_options(
    compiled: &CompiledModule,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
    artifact_options: crate::artifact::ArtifactOptions,
) -> Result<(), BuildError> {
    build_main_with_optional_source(
        compiled,
        output_directory,
        target,
        options,
        artifact_options,
        None,
    )
}
pub fn build_main_with_source_context(
    compiled: &CompiledModule,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
    artifact_options: crate::artifact::ArtifactOptions,
    source: &super::SourceFileContext,
) -> Result<(), BuildError> {
    build_main_with_optional_source(
        compiled,
        output_directory,
        target,
        options,
        artifact_options,
        Some(source),
    )
}
fn build_main_with_optional_source(
    compiled: &CompiledModule,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
    artifact_options: crate::artifact::ArtifactOptions,
    source: Option<&super::SourceFileContext>,
) -> Result<(), BuildError> {
    let contract = main_contract(compiled).map_err(BuildError::InvalidEntry)?;
    validate_target(&contract, target.execution_target()).map_err(BuildError::TargetMismatch)?;
    let process_entry = if target == BuildTarget::Process {
        Some(
            entry_source(
                &contract,
                "./main.ts",
                super::standalone_process_providers(compiled).as_ref(),
                options.clone(),
                super::calls_foreign(compiled),
            )
            .map_err(BuildError::InvalidEntry)?,
        )
    } else {
        None
    };
    let browser_providers = (target == BuildTarget::Web)
        .then(|| super::standalone_browser_providers(compiled))
        .transpose()
        .map_err(BuildError::InvalidEntry)?;
    let id = compiled.generated.metadata.module.clone();
    let mut application = std::collections::BTreeMap::from([(id.clone(), compiled.clone())]);
    let reachability =
        optimize_application(&mut application, &id, &contract).map_err(BuildError::Host)?;
    let compiled = application.get(&id).expect("application root retained");
    let prepared = source
        .map(|source| source.prepare(compiled, target == BuildTarget::Web))
        .transpose()
        .map_err(BuildError::Host)?;
    let compiled = prepared
        .as_ref()
        .map_or(compiled, |prepared| &prepared.compiled);
    publish_build(output_directory, |staging| {
        if let Some(prepared) = &prepared {
            prepared.stage(staging, target == BuildTarget::Process)?;
        }
        if let Some(entry) = &process_entry {
            stage_main_program(compiled, &staging, entry)?;
        } else {
            stage_main_module(compiled, &staging)?;
        }
        write_json(
            &staging.join("generated-module.json"),
            "generated module metadata",
            &compiled.generated.metadata,
        )?;
        write_json(
            &staging.join("main.ts.map"),
            "source map",
            &compiled.generated.source_map,
        )?;
        match target {
            BuildTarget::Process => {
                let mut marker: serde_json::Value =
                    serde_json::from_str(BUILD_MARKER).expect("valid marker template");
                marker["profile"] = compiled.generated.metadata.profile.clone().into();
                write_json(
                    &staging.join(BUILD_MARKER_NAME),
                    "build ownership marker",
                    &marker,
                )?;
            }
            BuildTarget::Web => finish_web_build(
                staging,
                &contract,
                "./main.ts",
                "web-single-file",
                vec![("main.ts", compiled)],
                &compiled.generated.metadata.profile,
                None,
                browser_providers.as_ref(),
                options,
                artifact_options,
                false,
            )?,
        }
        if target == BuildTarget::Process
            && compiled.generated.metadata.profile == "release"
            && compiled.typescript_ir.foreign_modules.is_empty()
        {
            finish_process_release(staging, artifact_options)?;
        }
        if target == BuildTarget::Process && staging.join("entry.ts").exists() {
            stage_process_javascript(
                staging,
                &["main.ts".to_owned(), "entry.ts".to_owned()],
                artifact_options.source_map(&compiled.generated.metadata.profile)
                    == crate::artifact::SourceMapPolicy::Emit,
            )?;
        }
        if target == BuildTarget::Process
            && artifact_options.source_map(&compiled.generated.metadata.profile)
                == crate::artifact::SourceMapPolicy::Omit
        {
            remove_compiler_maps(staging)?;
        }
        crate::artifact::write_manifest(
            staging,
            target,
            &compiled.generated.metadata.module,
            std::iter::once(compiled),
            reachability,
        )
    })
}

/// Writes every generated module in a compiled local project, preserving the
/// compiler-planned output graph and process entry contract.
pub fn build_local_project(
    project: &CompiledLocalProject,
    output_directory: &Path,
    target: BuildTarget,
) -> Result<(), BuildError> {
    build_local_project_with_options(
        project,
        output_directory,
        target,
        ProcessRunOptions::default(),
    )
}

pub fn build_local_project_with_options(
    project: &CompiledLocalProject,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
) -> Result<(), BuildError> {
    build_local_project_with_artifact_options(
        project,
        output_directory,
        target,
        options,
        crate::artifact::ArtifactOptions::default(),
    )
}

pub fn build_local_project_with_artifact_options(
    project: &CompiledLocalProject,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
    artifact_options: crate::artifact::ArtifactOptions,
) -> Result<(), BuildError> {
    build_local_project_with_programs(
        project,
        output_directory,
        target,
        options,
        artifact_options,
        &[],
    )
}

pub fn build_local_project_with_programs(
    project: &CompiledLocalProject,
    output_directory: &Path,
    target: BuildTarget,
    options: ProcessRunOptions,
    artifact_options: crate::artifact::ArtifactOptions,
    programs: &[crate::ProgramWasmAssets],
) -> Result<(), BuildError> {
    let declared = project.web.as_ref().map(|(_, web)| &web.programs);
    if !programs.is_empty() || declared.is_some_and(|items| !items.is_empty()) {
        if target != BuildTarget::Web {
            return Err(BuildError::Host(
                "configured program WASM requires a Web build".into(),
            ));
        }
        let Some(declared) = declared else {
            return Err(BuildError::Host(
                "program WASM assets require explicit root web.programs configuration".into(),
            ));
        };
        if declared.len() != programs.len()
            || programs
                .iter()
                .any(|program| !declared.contains_key(&program.name))
        {
            return Err(BuildError::Host(
                "configured program WASM requires its checked producer before Web publication"
                    .into(),
            ));
        }
    }
    let _entry = project
        .compiled
        .modules
        .get(&project.entry_module)
        .ok_or_else(|| BuildError::InvalidEntry("compiled package omitted its entry".to_owned()))?;
    let contract = project_main_contract(&project.compiled, &project.entry_module)
        .map_err(BuildError::InvalidEntry)?;
    validate_target(&contract, target.execution_target()).map_err(BuildError::TargetMismatch)?;
    let mut application = project.clone();
    let reachability = optimize_application(
        &mut application.compiled.modules,
        &project.entry_module,
        &contract,
    )
    .map_err(BuildError::Host)?;
    application
        .compiled
        .order
        .retain(|id| application.compiled.modules.contains_key(id));
    let project = &application;
    let entry = project
        .compiled
        .modules
        .get(&project.entry_module)
        .expect("application root retained");
    let entry_path = canonical_output_path(&entry.generated.metadata.outputs.typescript)
        .map_err(BuildError::Host)?;
    let process_entry = if target == BuildTarget::Process {
        Some(
            entry_source(
                &contract,
                &format!("./{}", path_string(&entry_path)),
                project.compiled.provider_resolution.as_ref(),
                options.clone(),
                project.compiled.modules.values().any(super::calls_foreign),
            )
            .map_err(BuildError::InvalidEntry)?,
        )
    } else {
        None
    };
    publish_build(output_directory, |staging| {
        stage_project_modules(&project.compiled, staging)?;
        stage_foreign_host_directories(&project.foreign_host_directories, staging)?;
        let modules = stage_local_modules(project, staging)?;
        crate::stage_typescript_package(staging)?;
        let program_manifest = crate::program_assets::stage(staging, programs)?;
        if let Some(entry) = &process_entry {
            fs::write(staging.join("entry.ts"), entry)
                .map_err(|error| format!("failed to stage runtime entry: {error}"))?;
        }
        match target {
            BuildTarget::Process => write_json(
                &staging.join(BUILD_MARKER_NAME),
                "build ownership marker",
                &ProjectBuildMarker {
                    schema: 1,
                    kind: "local-project",
                    profile: &entry.generated.metadata.profile,
                    target: BuildTarget::Process.marker_target(),
                    entry: "entry.ts",
                    entry_module: &project.entry_module,
                    modules,
                    runtime: "node_modules/@seseragi/runtime",
                },
            ),
            BuildTarget::Web => finish_web_build(
                staging,
                &contract,
                &format!("./{}", path_string(&entry_path)),
                "web-local-project",
                project
                    .compiled
                    .modules
                    .values()
                    .map(|m| (m.generated.metadata.outputs.typescript.as_str(), m))
                    .collect(),
                &entry.generated.metadata.profile,
                project.web.as_ref(),
                project.compiled.provider_resolution.as_ref(),
                options,
                artifact_options,
                !programs.is_empty(),
            ),
        }?;
        if target == BuildTarget::Process
            && entry.generated.metadata.profile == "release"
            && project.foreign_host_directories.is_empty()
            && project
                .compiled
                .modules
                .values()
                .all(|module| module.typescript_ir.foreign_modules.is_empty())
        {
            finish_process_release(staging, artifact_options)?;
        }
        if target == BuildTarget::Process && staging.join("entry.ts").exists() {
            let mut generated_paths = project
                .compiled
                .modules
                .values()
                .map(|module| module.generated.metadata.outputs.typescript.clone())
                .collect::<Vec<_>>();
            generated_paths.push("entry.ts".to_owned());
            stage_process_javascript(
                staging,
                &generated_paths,
                artifact_options.source_map(&entry.generated.metadata.profile)
                    == crate::artifact::SourceMapPolicy::Emit,
            )?;
        }
        if target == BuildTarget::Process
            && artifact_options.source_map(&entry.generated.metadata.profile)
                == crate::artifact::SourceMapPolicy::Omit
        {
            remove_compiler_maps(staging)?;
        }
        crate::program_assets::check_inputs(programs)?;
        crate::artifact::write_manifest_with_programs(
            staging,
            target,
            &project.entry_module,
            project.compiled.modules.values(),
            reachability,
            program_manifest,
        )
    })
}

/// Writes the source map and the metadata of each module and lists them.
pub(super) fn stage_local_modules(
    project: &CompiledLocalProject,
    staging: &Path,
) -> Result<Vec<ProjectBuildModule>, String> {
    let mut modules = Vec::with_capacity(project.compiled.order.len());
    for module_id in &project.compiled.order {
        let module = project
            .compiled
            .modules
            .get(module_id)
            .ok_or_else(|| format!("compiled package omitted {module_id}"))?;
        let typescript = canonical_output_path(&module.generated.metadata.outputs.typescript)?;
        let source_map = canonical_source_map_path(&module.generated.metadata.outputs.source_map)?;
        let metadata = module_metadata_path(&typescript)?;
        write_json(
            &staging.join(&source_map),
            "project module source map",
            &module.generated.source_map,
        )?;
        write_json(
            &staging.join(&metadata),
            "project generated module metadata",
            &module.generated.metadata,
        )?;
        modules.push(ProjectBuildModule {
            module: module_id.clone(),
            typescript: path_string(&typescript),
            source_map: path_string(&source_map),
            metadata: path_string(&metadata),
        });
    }
    Ok(modules)
}

/// Writes the marker that lets a later build replace this output.
pub(super) fn prepare_marker(staging: &Path, marker: &serde_json::Value) -> Result<(), String> {
    write_json(
        &staging.join(BUILD_MARKER_NAME),
        "build ownership marker",
        marker,
    )
}

fn finish_web_build(
    staging: &Path,
    contract: &crate::MainContract,
    entry_module: &str,
    kind: &'static str,
    modules: Vec<(&str, &CompiledModule)>,
    profile: &str,
    web: Option<&(PathBuf, seseragi_project::ManifestWeb)>,
    providers: Option<&seseragi_driver::ProviderResolution>,
    options: ProcessRunOptions,
    artifact_options: crate::artifact::ArtifactOptions,
    has_programs: bool,
) -> Result<(), String> {
    fs::write(
        staging.join("entry.ts"),
        web_entry_source(contract, entry_module, providers, options, has_programs),
    )
    .map_err(|error| format!("failed to stage browser entry: {error}"))?;
    fs::create_dir(staging.join("assets"))
        .map_err(|error| format!("failed to create web assets directory: {error}"))?;
    bundle_program(
        staging,
        BuildTarget::Web,
        "assets/app.js",
        &modules,
        profile,
        artifact_options,
    )?;
    fs::write(
        staging.join("runtime-notices.txt"),
        include_str!("../../../../runtime/ts/THIRD_PARTY_NOTICES.txt"),
    )
    .map_err(|error| error.to_string())?;
    let web_assets = web
        .map(|(root, config)| seseragi_project::load_web_assets(root, config))
        .transpose()
        .map_err(|error| format!("{}: {error}", error.code()))?
        .unwrap_or_default();
    let index = match &web_assets.index {
        Some(asset) => render_web_index(&asset.bytes)?,
        None => WEB_INDEX.to_owned(),
    };
    fs::write(staging.join("index.html"), index)
        .map_err(|error| format!("failed to write web index: {error}"))?;
    fs::write(staging.join("assets/app.css"), WEB_CSS)
        .map_err(|error| format!("failed to write web baseline CSS: {error}"))?;
    write_json(
        &staging.join(BUILD_MARKER_NAME),
        "web build ownership marker",
        &WebBuildMarker {
            schema: 1,
            kind,
            profile: profile.to_owned(),
            target: BuildTarget::Web.marker_target(),
            entry: "assets/app.js",
            source_map: (artifact_options.source_map(profile)
                == crate::artifact::SourceMapPolicy::Emit)
                .then_some("assets/app.js.map"),
            runtime: "bundled",
        },
    )?;
    for path in [
        "entry.ts",
        "main.ts",
        "main.ts.map",
        "generated-module.json",
    ] {
        remove_optional_file(&staging.join(path))?;
    }
    for path in ["dist", "node_modules"] {
        remove_optional_directory(&staging.join(path))?;
    }
    for asset in web_assets.public {
        let target = staging.join(&asset.output);
        if target.exists() {
            return Err(format!(
                "public asset `{}` collides with generated Web output",
                asset.output
            ));
        }
        fs::create_dir_all(target.parent().expect("asset output has parent"))
            .map_err(|error| format!("failed to create public asset directory: {error}"))?;
        fs::write(&target, asset.bytes)
            .map_err(|error| format!("failed to write public asset `{}`: {error}", asset.output))?;
    }
    Ok(())
}

fn render_web_index(bytes: &[u8]) -> Result<String, String> {
    let source =
        std::str::from_utf8(bytes).map_err(|_| "web.index must be UTF-8 HTML".to_owned())?;
    const HEAD: &str = "<!-- seseragi:head -->";
    const ENTRY: &str = "<!-- seseragi:entry -->";
    for marker in [HEAD, ENTRY] {
        if source.matches(marker).count() != 1 {
            return Err(format!(
                "web.index requires exactly one `{marker}` placeholder"
            ));
        }
    }
    let (head, entry) = web_index_placement(source, HEAD, ENTRY);
    if !head {
        return Err(format!("web.index must have `{HEAD}` inside `<head>`"));
    }
    if !entry {
        return Err(format!("web.index must have `{ENTRY}` inside `<body>`"));
    }
    Ok(source
        .replace(HEAD, "<link rel=\"stylesheet\" href=\"./assets/app.css\">")
        .replace(
            ENTRY,
            "<script type=\"module\" src=\"./assets/app.js\"></script>",
        ))
}

/// Whether the head marker is in the head and the entry marker in the body.
/// HTML may omit the `head` and `body` tags, so without them the head marker
/// only has to come first. Comments and raw text elements hold no markers.
fn web_index_placement(source: &str, head: &str, entry: &str) -> (bool, bool) {
    let lower = source.to_ascii_lowercase();
    let tag = |rest: &str, name: &str| {
        rest.strip_prefix(name).is_some_and(|after| {
            after.starts_with(['>', '/']) || after.starts_with(char::is_whitespace)
        })
    };
    let (mut in_head, mut in_body) = (true, true);
    let (mut head_placed, mut entry_placed) = (false, false);
    let mut position = 0;
    while let Some(offset) = lower[position..].find('<') {
        position += offset;
        let rest = &lower[position..];
        if rest.starts_with(head) {
            head_placed = in_head;
            position += head.len();
        } else if rest.starts_with(entry) {
            entry_placed = in_body && head_placed;
            position += entry.len();
        } else if rest.starts_with("<!--") {
            position += rest[4..].find("-->").map_or(rest.len(), |end| end + 7);
        } else if !rest[1..].starts_with(|next: char| next == '/' || next.is_ascii_alphabetic()) {
            position += 1;
        } else {
            let end = tag_end(rest);
            if tag(rest, "<head") {
                in_body = false;
            } else if tag(rest, "</head") || tag(rest, "<body") {
                (in_head, in_body) = (false, true);
            } else if tag(rest, "</body") {
                in_body = false;
            }
            position += end;
            // SVG allows an empty `<title/>`, which holds no text.
            let raw_text = ["script", "style", "title", "textarea"]
                .into_iter()
                .find(|name| tag(&rest[1..], name) && !rest[..end].ends_with("/>"));
            if let Some(name) = raw_text {
                let text = &rest[end..];
                position += text.find(&format!("</{name}")).unwrap_or(text.len());
            }
        }
    }
    (head_placed, entry_placed || !head_placed)
}

/// The length of the tag that `source` starts with. A quoted attribute value
/// can hold `<` and `>`.
fn tag_end(source: &str) -> usize {
    let mut quote = None;
    let mut previous = ' ';
    for (index, character) in source.char_indices() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if character == '>' => return index + 1,
            None if matches!(character, '"' | '\'') && previous == '=' => quote = Some(character),
            None => {}
        }
        if !character.is_whitespace() {
            previous = character;
        }
    }
    source.len()
}

fn remove_optional_file(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "failed to remove staged {}: {error}",
            path.display()
        )),
    }
}

fn remove_optional_directory(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "failed to remove staged {}: {error}",
            path.display()
        )),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectBuildMarker<'entry> {
    profile: &'entry str,
    schema: u32,
    kind: &'static str,
    target: &'static str,
    entry: &'static str,
    entry_module: &'entry str,
    modules: Vec<ProjectBuildModule>,
    runtime: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProjectBuildModule {
    module: String,
    typescript: String,
    source_map: String,
    metadata: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WebBuildMarker {
    profile: String,
    schema: u32,
    kind: &'static str,
    target: &'static str,
    entry: &'static str,
    source_map: Option<&'static str>,
    runtime: &'static str,
}

#[derive(Deserialize)]
struct BuildOwnership {
    schema: u32,
    kind: String,
    entry: String,
    runtime: String,
    #[serde(default)]
    target: Option<String>,
}

pub(super) fn publish_build(
    output_directory: &Path,
    stage: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), BuildError> {
    let staging = create_staging_directory(output_directory).map_err(BuildError::Host)?;
    let result =
        stage(&staging).and_then(|()| replace_output_directory(output_directory, &staging));
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result.map_err(BuildError::Host)
}

fn write_json(path: &Path, description: &str, value: &impl Serialize) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|error| format!("failed to encode {description}: {error}"))?;
    fs::write(path, format!("{json}\n"))
        .map_err(|error| format!("failed to write {description}: {error}"))
}

fn canonical_source_map_path(value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value);
    if value.is_empty()
        || path.is_absolute()
        || value.contains('\\')
        || value
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
        || !value.ends_with(".ts.map")
    {
        return Err(format!(
            "generated package source map must be a canonical relative path: {value}"
        ));
    }
    Ok(path.to_owned())
}

fn module_metadata_path(typescript: &Path) -> Result<PathBuf, String> {
    let value = path_string(typescript);
    let stem = value
        .strip_suffix(".ts")
        .ok_or_else(|| format!("generated module is not TypeScript: {value}"))?;
    Ok(PathBuf::from(format!("{stem}.generated-module.json")))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn create_staging_directory(output_directory: &Path) -> Result<PathBuf, String> {
    let name = output_directory
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            format!(
                "build output must name a dedicated directory: {}",
                output_directory.display()
            )
        })?;
    let parent = output_directory
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        format!(
            "failed to create build output parent {}: {error}",
            parent.display()
        )
    })?;
    loop {
        let build = NEXT_BUILD.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!(
            ".{name}.seseragi-staging-{}-{build}",
            std::process::id()
        ));
        match fs::create_dir(&staging) {
            Ok(()) => return Ok(staging),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "failed to create build staging directory {}: {error}",
                    staging.display()
                ));
            }
        }
    }
}

fn replace_output_directory(output_directory: &Path, staging: &Path) -> Result<(), String> {
    match fs::symlink_metadata(output_directory) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(format!(
                "refusing to overwrite symlink build output {}",
                output_directory.display()
            ));
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(format!(
                "refusing to overwrite non-directory build output {}",
                output_directory.display()
            ));
        }
        Ok(_) => {
            let is_empty = fs::read_dir(output_directory)
                .map_err(|error| {
                    format!(
                        "failed to inspect build output {}: {error}",
                        output_directory.display()
                    )
                })?
                .next()
                .is_none();
            let is_managed = is_managed_build(output_directory);
            if !is_empty && !is_managed && !holds_only_api_document(output_directory)? {
                return Err(format!(
                    "refusing to clean unmanaged build output {}; choose an empty directory or a previous Seseragi build",
                    output_directory.display()
                ));
            }
            // The artifact manifest lists every published file, so a build
            // never carries an earlier API document into its own output.
            fs::remove_dir_all(output_directory).map_err(|error| {
                format!(
                    "failed to clean build output {}: {error}",
                    output_directory.display()
                )
            })?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "failed to inspect build output {}: {error}",
                output_directory.display()
            ));
        }
    }
    fs::rename(staging, output_directory).map_err(|error| {
        format!(
            "failed to publish build output {}: {error}",
            output_directory.display()
        )
    })
}

fn is_api_document(directory: &Path) -> bool {
    fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir())
        && fs::symlink_metadata(directory.join(API_DOCUMENT_MARKER))
            .is_ok_and(|metadata| metadata.is_file())
        && fs::read_to_string(directory.join(API_DOCUMENT_MARKER))
            .is_ok_and(|owner| owner == API_DOCUMENT_OWNER)
}

/// Whether the output is what `seseragi doc` alone leaves: one `doc`
/// directory with the API document marker.
fn holds_only_api_document(output_directory: &Path) -> Result<bool, String> {
    if !is_api_document(&output_directory.join(API_DOCUMENT_DIRECTORY)) {
        return Ok(false);
    }
    let inspect = |error: std::io::Error| {
        format!(
            "failed to inspect build output {}: {error}",
            output_directory.display()
        )
    };
    for entry in fs::read_dir(output_directory).map_err(inspect)? {
        if entry.map_err(inspect)?.file_name() != API_DOCUMENT_DIRECTORY {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_managed_build(output_directory: &Path) -> bool {
    fs::read_to_string(output_directory.join(BUILD_MARKER_NAME))
        .ok()
        .and_then(|marker| serde_json::from_str::<BuildOwnership>(&marker).ok())
        .is_some_and(|ownership| {
            ownership.schema == 1
                && ((ownership.entry == "entry.ts"
                    && ownership.runtime == "node_modules/@seseragi/runtime"
                    && matches!(ownership.target.as_deref(), None | Some("process"))
                    && matches!(ownership.kind.as_str(), "single-file" | "local-project"))
                    || (ownership.entry == "entry.js"
                        && ownership.runtime == "bundled"
                        && ownership.target.as_deref() == Some("process")
                        && matches!(ownership.kind.as_str(), "single-file" | "local-project"))
                    || (ownership.entry == super::host_embedding::HOST_ENTRY
                        && ownership.runtime == "node_modules/@seseragi/runtime"
                        && ownership.kind == "host-embedding")
                    || (ownership.entry.ends_with(".js")
                        && ownership.runtime == "node_modules/@seseragi/runtime"
                        && ownership.kind == "library")
                    || (ownership.entry == "assets/app.js"
                        && ownership.runtime == "bundled"
                        && ownership.target.as_deref() == Some("web")
                        && matches!(
                            ownership.kind.as_str(),
                            "web-single-file" | "web-local-project"
                        )))
        })
}

#[cfg(test)]
mod tests {
    use super::{
        is_managed_build, replace_output_directory, API_DOCUMENT_DIRECTORY, API_DOCUMENT_MARKER,
        API_DOCUMENT_OWNER, BUILD_MARKER, BUILD_MARKER_NAME,
    };
    use std::fs;
    use std::path::Path;

    #[test]
    fn custom_document_preserves_metadata_and_requires_both_entry_markers() {
        let source = b"<title>Custom</title><!-- seseragi:head --><div id=\"app\"></div><!-- seseragi:entry -->";
        let rendered = super::render_web_index(source).unwrap();
        assert!(rendered.contains("<title>Custom</title>"));
        assert!(rendered.contains("./assets/app.css"));
        assert!(rendered.contains("./assets/app.js"));
        assert!(!rendered.contains("seseragi:entry"));
        assert!(super::render_web_index(b"<title>Missing</title>").is_err());
        assert!(super::render_web_index(
            b"<!-- seseragi:head --><!-- seseragi:entry --><!-- seseragi:entry -->"
        )
        .is_err());
    }

    #[test]
    fn custom_document_markers_belong_to_their_elements() {
        let page = |head: &str, body: &str| {
            format!(
                "<!doctype html><HTML><head>{head}</head><body class=\"x\">{body}</body></HTML>"
            )
        };
        let (head, entry) = ("<!-- seseragi:head -->", "<!-- seseragi:entry -->");
        let render = |source: String| super::render_web_index(source.as_bytes());
        assert!(render(page(head, entry)).is_ok());
        assert!(render(page(&format!("<!-- </head><body> -->{head}"), entry)).is_ok());
        assert!(render(page(&format!("<script>\"</head>\"</script>{head}"), entry)).is_ok());
        assert!(render(format!("{head}<header>x</header>{entry}")).is_ok());
        let meta = "<meta name=\"description\" content = 'How </head> \"works\"'>";
        let frame = "<p title=it's><iframe srcdoc=\"<head></head><body>x</body>\"></iframe>";
        assert!(render(page(&format!("{meta}{head}"), &format!("{frame}{entry}"))).is_ok());
        assert!(render(page(head, &format!("<svg><title/></svg>1 < 2{entry}"))).is_ok());
        assert!(render(page(head, &format!("<p title=\"{entry}\">x</p>"))).is_err());
        let error = render(page(entry, head)).unwrap_err();
        assert!(error.contains("inside `<head>`"), "{error}");
        let error = render(page(&format!("{head}{entry}"), "")).unwrap_err();
        assert!(error.contains("inside `<body>`"), "{error}");
        assert!(render(page("", &format!("{head}{entry}"))).is_err());
        assert!(render(format!("{entry}{head}")).is_err());
        assert!(render(page(head, &format!("<script>{entry}</script>"))).is_err());
    }

    #[test]
    fn refuses_to_replace_an_unmanaged_directory() {
        let root = test_directory("unmanaged");
        let output = root.join("dist");
        let staging = root.join("staging");
        fs::create_dir_all(&output).unwrap();
        fs::write(output.join("keep.txt"), "keep").unwrap();
        fs::create_dir(&staging).unwrap();

        let error = replace_output_directory(&output, &staging).unwrap_err();

        assert!(error.contains("refusing to clean unmanaged build output"));
        assert_eq!(fs::read_to_string(output.join("keep.txt")).unwrap(), "keep");
        assert!(staging.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replaces_a_managed_directory_and_removes_stale_files() {
        let root = test_directory("managed");
        let output = root.join("dist");
        let staging = root.join("staging");
        fs::create_dir_all(&output).unwrap();
        fs::write(output.join(BUILD_MARKER_NAME), BUILD_MARKER).unwrap();
        fs::write(output.join("stale.txt"), "stale").unwrap();
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("main.ts"), "export {};\n").unwrap();

        replace_output_directory(&output, &staging).unwrap();

        assert_eq!(
            fs::read_to_string(output.join("main.ts")).unwrap(),
            "export {};\n"
        );
        assert!(!output.join("stale.txt").exists());
        fs::remove_dir_all(root).unwrap();
    }

    fn write_api_document(output: &Path, owner: &str) {
        let document = output.join(API_DOCUMENT_DIRECTORY);
        fs::create_dir_all(&document).unwrap();
        fs::write(document.join(API_DOCUMENT_MARKER), owner).unwrap();
        fs::write(document.join("index.html"), "docs").unwrap();
    }

    #[test]
    fn replaces_an_output_that_holds_only_the_api_document() {
        let root = test_directory("api-document-only");
        let output = root.join("dist");
        let staging = root.join("staging");
        write_api_document(&output, API_DOCUMENT_OWNER);
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join(BUILD_MARKER_NAME), BUILD_MARKER).unwrap();

        replace_output_directory(&output, &staging).unwrap();

        assert!(output.join(BUILD_MARKER_NAME).is_file());
        assert!(!output.join(API_DOCUMENT_DIRECTORY).exists());
        assert!(!staging.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_an_unmarked_doc_directory_or_other_files_beside_it() {
        for (name, owner, extra) in [
            ("api-document-wrong-owner", "someone else\n", false),
            ("api-document-with-user-file", API_DOCUMENT_OWNER, true),
        ] {
            let root = test_directory(name);
            let output = root.join("dist");
            let staging = root.join("staging");
            write_api_document(&output, owner);
            if extra {
                fs::write(output.join("keep.txt"), "keep").unwrap();
            }
            fs::create_dir(&staging).unwrap();

            let error = replace_output_directory(&output, &staging).unwrap_err();

            assert!(error.contains("refusing to clean unmanaged build output"));
            assert!(output.join("doc/index.html").is_file());
            fs::remove_dir_all(root).unwrap();
        }
    }

    fn test_directory(name: &str) -> std::path::PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "seseragi-build-runtime-{}-{name}",
            std::process::id()
        ));
        if directory.exists() {
            fs::remove_dir_all(&directory).unwrap();
        }
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn marker_path_is_relative_to_the_build_root() {
        assert_eq!(
            Path::new(BUILD_MARKER_NAME),
            Path::new(".seseragi-build.json")
        );
    }

    #[test]
    fn recognizes_only_supported_build_ownership_markers() {
        let root = test_directory("ownership");
        fs::write(root.join(BUILD_MARKER_NAME), BUILD_MARKER).unwrap();
        assert!(is_managed_build(&root));

        fs::write(
            root.join(BUILD_MARKER_NAME),
            "{\"schema\":1,\"kind\":\"web-local-project\",\"target\":\"web\",\"entry\":\"assets/app.js\",\"runtime\":\"bundled\"}\n",
        )
        .unwrap();
        assert!(is_managed_build(&root));

        fs::write(
            root.join(BUILD_MARKER_NAME),
            "{\"schema\":1,\"kind\":\"web-local-project\",\"target\":\"process\",\"entry\":\"assets/app.js\",\"runtime\":\"bundled\"}\n",
        )
        .unwrap();
        assert!(!is_managed_build(&root));

        fs::write(
            root.join(BUILD_MARKER_NAME),
            "{\"schema\":1,\"kind\":\"local-project\",\"entry\":\"entry.ts\",\"runtime\":\"node_modules/@seseragi/runtime\"}\n",
        )
        .unwrap();
        assert!(is_managed_build(&root));

        fs::write(
            root.join(BUILD_MARKER_NAME),
            "{\"schema\":2,\"kind\":\"local-project\"}\n",
        )
        .unwrap();
        assert!(!is_managed_build(&root));
        fs::remove_dir_all(root).unwrap();
    }
}

fn optimize_application(
    modules: &mut std::collections::BTreeMap<String, CompiledModule>,
    entry: &str,
    contract: &crate::MainContract,
) -> Result<Option<seseragi_driver::ApplicationReachability>, String> {
    if modules
        .get(entry)
        .is_none_or(|module| module.generated.metadata.profile != "release")
    {
        return Ok(None);
    }
    let mut roots = vec![(entry.to_owned(), "main".to_owned())];
    fn dictionary_roots(
        modules: &std::collections::BTreeMap<String, CompiledModule>,
        entry: &str,
        module: &str,
        export: &str,
        arguments: &[crate::DisplayDictionary],
        roots: &mut Vec<(String, String)>,
    ) {
        let id = if module == "./main.ts" {
            Some(entry.to_owned())
        } else {
            modules
                .iter()
                .find(|(_, compiled)| {
                    compiled
                        .generated
                        .metadata
                        .outputs
                        .typescript
                        .trim_start_matches("./")
                        == module.trim_start_matches("./")
                })
                .map(|(id, _)| id.clone())
        };
        if let Some(id) = id {
            roots.push((id, export.to_owned()));
        }
        for argument in arguments {
            dictionary_roots(
                modules,
                entry,
                &argument.module,
                &argument.export,
                &argument.arguments,
                roots,
            );
        }
    }
    if let crate::FailureRenderer::Show {
        module,
        export,
        arguments,
    } = &contract.failure_renderer
    {
        dictionary_roots(modules, entry, module, export, arguments, &mut roots);
    }
    roots.sort();
    roots.dedup();
    seseragi_driver::retain_application_outputs(modules, &roots)
        .map(Some)
        .map_err(|diagnostics| {
            let source = modules
                .values()
                .find(|module| module.diagnostics.source == diagnostics.source)
                .and_then(|module| module.generated.source_map.sources_content.first())
                .map(String::as_str)
                .unwrap_or_default();
            seseragi_driver::render_terminal_diagnostics(&diagnostics, source)
        })
}

// Native Node cannot strip TypeScript under node_modules. Emit one shared
// runtime module graph and retain generated module locations for foreign ABI.
pub(super) fn stage_process_javascript(
    staging: &Path,
    generated_paths: &[String],
    emit_maps: bool,
) -> Result<(), String> {
    let result = Command::new("bun")
        .args(["--eval", include_str!("build_process_packages.ts")])
        .env(
            "SESERAGI_GENERATED_TYPESCRIPT",
            serde_json::to_string(generated_paths).map_err(|error| error.to_string())?,
        )
        .env(
            "SESERAGI_PROCESS_SOURCE_MAP",
            if emit_maps { "emit" } else { "omit" },
        )
        .current_dir(staging)
        .output()
        .map_err(|error| format!("failed to launch process JavaScript emitter: {error}"))?;
    if !result.status.success() {
        return Err(format!(
            "process JavaScript emission failed: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    if emit_maps {
        let maps = crate::source_maps::CompilerMaps::read(staging)?;
        for source in generated_paths {
            let output = PathBuf::from(source).with_extension("js");
            crate::source_maps::compose(staging, &output, &maps)?;
        }
    }
    Ok(())
}

fn finish_process_release(
    staging: &Path,
    artifact_options: crate::artifact::ArtifactOptions,
) -> Result<(), String> {
    bundle_program(
        staging,
        BuildTarget::Process,
        "entry.js",
        &[],
        "release",
        artifact_options,
    )?;
    let marker_path = staging.join(BUILD_MARKER_NAME);
    let mut marker: serde_json::Value =
        serde_json::from_slice(&fs::read(&marker_path).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    marker["entry"] = "entry.js".into();
    marker["runtime"] = "bundled".into();
    // The ownership marker is not the generated-module inventory contract.
    if let Some(marker) = marker.as_object_mut() {
        for field in ["modules", "module", "metadata"] {
            marker.remove(field);
        }
    }
    write_json(&marker_path, "production ownership marker", &marker)?;
    fs::write(
        staging.join("runtime-notices.txt"),
        include_str!("../../../../runtime/ts/THIRD_PARTY_NOTICES.txt"),
    )
    .map_err(|error| error.to_string())?;
    for path in [
        "entry.ts",
        "main.ts",
        "main.ts.map",
        "generated-module.json",
    ] {
        remove_optional_file(&staging.join(path))?;
    }
    for path in ["dist", "node_modules"] {
        remove_optional_directory(&staging.join(path))?;
    }
    Ok(())
}

// Use the browser bundler's own resolution, including conditional exports.
// Only generated modules with Task calls need a second bundling pass.
fn bind_web_task_loaders(
    staging: &Path,
    modules: &[(&str, &CompiledModule)],
) -> Result<bool, String> {
    if !modules.iter().any(|(_, module)| {
        module
            .typescript_ir
            .foreign_modules
            .iter()
            .any(|foreign| foreign.needs_task_loader())
    }) {
        return Ok(false);
    }
    let bytes = fs::read(staging.join(".seseragi-bundle-meta.json")).map_err(|e| e.to_string())?;
    let metadata: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut changed = false;
    for &(path, module) in modules {
        // Unreachable modules are absent from the bundle.
        let Some(input) = metadata["inputs"].get(path) else {
            continue;
        };
        let mut identities = std::collections::BTreeMap::new();
        for foreign in module
            .typescript_ir
            .foreign_modules
            .iter()
            .filter(|f| f.needs_task_loader())
        {
            let resolved = input["imports"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|item| item["original"] == foreign.specifier)
                .and_then(|item| item["path"].as_str())
                .ok_or_else(|| {
                    format!(
                        "missing browser bundle resolution for {} in {path}",
                        foreign.specifier
                    )
                })?;
            identities.insert(foreign.specifier.clone(), format!("bundle:{resolved}"));
        }
        if identities.is_empty() {
            continue;
        }
        let bound = seseragi_driver::bind_bundled_foreign_modules(module, &identities)
            .map_err(|e| format!("failed to emit bundled foreign modules: {e:?}"))?;
        fs::write(
            staging.join(canonical_output_path(path)?),
            bound.generated.typescript,
        )
        .map_err(|e| e.to_string())?;
        changed = true;
    }
    Ok(changed)
}

fn bundle_program(
    staging: &Path,
    target: BuildTarget,
    output_path: &str,
    modules: &[(&str, &CompiledModule)],
    profile: &str,
    options: crate::artifact::ArtifactOptions,
) -> Result<(), String> {
    let output_path = Path::new(output_path);
    let output_directory = output_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let output_name = output_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid bundle output path")?;
    let emit = options.source_map(profile) == crate::artifact::SourceMapPolicy::Emit;
    let invoke = |minify: bool| -> Result<(), String> {
        let mut command = Command::new("bun");
        command.args([
            "build",
            "entry.ts",
            if target == BuildTarget::Web {
                "--target=browser"
            } else {
                "--target=bun"
            },
            &format!("--outdir={}", output_directory.display()),
            &format!("--entry-naming={output_name}"),
            if emit {
                "--sourcemap=linked"
            } else {
                "--sourcemap=none"
            },
            "--metafile=.seseragi-bundle-meta.json",
        ]);
        if minify {
            command.arg("--minify");
        }
        let result = command
            .current_dir(staging)
            .output()
            .map_err(|error| format!("failed to launch production bundler: {error}"))?;
        if !result.status.success() {
            return Err(format!(
                "production bundle failed: {}",
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        Ok(())
    };
    invoke(false)?;
    if bind_web_task_loaders(staging, modules)? {
        invoke(false)?;
    }
    let unminified = fs::metadata(staging.join(output_path))
        .map_err(|error| error.to_string())?
        .len();
    let minified = if options.minify(profile) {
        invoke(true)?;
        Some(
            fs::metadata(staging.join(output_path))
                .map_err(|error| error.to_string())?
                .len(),
        )
    } else {
        None
    };
    if emit {
        let maps = crate::source_maps::CompilerMaps::read(staging)?;
        crate::source_maps::compose(staging, output_path, &maps)?;
    }
    let metadata_path = staging.join(".seseragi-bundle-meta.json");
    let mut metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(&metadata_path).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    metadata["seseragiOutputDirectory"] = path_string(output_directory).into();
    metadata["seseragiUnminifiedBytes"] = unminified.into();
    metadata["seseragiMinifiedBytes"] = minified
        .map(serde_json::Value::from)
        .unwrap_or(serde_json::Value::Null);
    write_json(&metadata_path, "bundle evidence", &metadata)?;
    Ok(())
}
pub(super) fn remove_compiler_maps(staging: &Path) -> Result<(), String> {
    fn remove(directory: &Path) -> Result<(), String> {
        if !directory.exists() {
            return Ok(());
        }
        for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.is_dir() {
                remove(&path)?;
            } else if path.extension().is_some_and(|extension| extension == "map") {
                fs::remove_file(path).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
    remove_optional_file(&staging.join("main.ts.map"))?;
    remove(&staging.join("dist"))
}
