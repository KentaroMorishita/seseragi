//! `build --emit embedding` (spec 11.14): the program's modules, the runtime
//! and `host-embedding.js`, whose `create` makes a Runtime the host owns.

use super::build::{
    prepare_marker, publish_build, remove_compiler_maps, stage_local_modules,
    stage_process_javascript, BuildError, BuildTarget,
};
use super::local_package::{
    canonical_output_path, stage_foreign_host_directories, stage_project_modules,
};
use crate::artifact::{ArtifactOptions, SourceMapPolicy};
use crate::HostService;
use seseragi_driver::{CompiledLocalProject, ProviderSelectionMetadata};
use std::fs;
use std::path::Path;

pub(crate) const HOST_ENTRY: &str = "host-embedding.js";
const HOST_DECLARATIONS: &str = "host-embedding.d.ts";
/// Every official provider exports its factory under this name (15.63).
const PROVIDER_FACTORY: &str = "createProvider";

/// A field of the environment that the exported functions share.
#[derive(Clone, Debug)]
pub struct HostEmbeddingField {
    pub field: String,
    pub service: HostService,
    /// The selected provider of a service that needs one.
    pub provider: Option<ProviderSelectionMetadata>,
}

/// What `build --emit embedding` writes beside the program's modules.
#[derive(Clone, Debug)]
pub struct HostEmbedding {
    /// `node-process` or `bun-process`.
    pub target: String,
    /// Ordered by field name, which is the order `create` makes them in.
    pub fields: Vec<HostEmbeddingField>,
    /// JavaScript statements and an object literal, see
    /// `seseragi_backend_rust::HostExportTable`.
    pub definitions: String,
    pub functions: String,
    pub declarations: String,
    /// Private bindings of the entry module that `functions` refers to.
    pub bindings: Vec<String>,
}

/// Why a Host Embedding cannot give a function this service, if it cannot.
pub fn host_embedding_service(service: HostService) -> Result<(), &'static str> {
    match service {
        HostService::Stdin => {
            Err("the standard input belongs to the whole process, which the host owns")
        }
        HostService::Dom | HostService::Navigation | HostService::Storage => {
            Err("it needs a browser")
        }
        _ => Ok(()),
    }
}

/// The runtime module and the function that make a service: with an argument
/// from the entry of its provider, without one from the runtime alone.
fn service_source(service: HostService) -> Option<(&'static str, &'static str, bool)> {
    Some(match service {
        HostService::Console => ("console", "liveConsole", false),
        HostService::Logger => ("logger", "liveLogger", false),
        HostService::Process => ("process", "liveProcess", false),
        HostService::ChildProcesses => (
            "provider-child-process",
            "createProviderChildProcesses",
            true,
        ),
        HostService::Clock => ("provider-clock", "createProviderClock", true),
        HostService::TimeZones => ("provider-timezones", "createProviderTimeZones", true),
        HostService::Random => ("provider-random", "createProviderRandom", true),
        HostService::Entropy => ("provider-entropy", "createProviderEntropy", true),
        HostService::FileSystem => ("provider-filesystem", "createProviderFileSystem", true),
        HostService::HttpClient => ("provider-http-client", "createProviderHttpClient", true),
        HostService::HttpServer => ("provider-http-server", "createProviderHttpServer", true),
        HostService::WebSocketClient => {
            ("provider-websocket", "createProviderWebSocketClient", true)
        }
        HostService::WebSocketServer => (
            "provider-websocket-server",
            "createProviderWebSocketServer",
            true,
        ),
        HostService::Postgres => ("provider-postgres", "createProviderPostgres", true),
        HostService::Sqlite => ("provider-sqlite", "createProviderSqlite", true),
        HostService::Stdin | HostService::Dom | HostService::Navigation | HostService::Storage => {
            return None
        }
    })
}

/// `import` of this module starts nothing: `create` loads the program, whose
/// modules can run code of their own, and makes the services.
fn host_entry_source(embedding: &HostEmbedding, entry_module: &str) -> Result<String, String> {
    let mut imports = vec![
        "import { succeed } from \"@seseragi/runtime/effect\"".to_owned(),
        "import { createHostRuntime } from \"@seseragi/runtime/host-embedding\"".to_owned(),
    ];
    let mut services = String::new();
    for field in &embedding.fields {
        let (module, name, provided) = service_source(field.service).ok_or_else(|| {
            format!(
                "a Host Embedding cannot provide the environment field `{}`",
                field.field
            )
        })?;
        let import = format!("import {{ {name} }} from \"@seseragi/runtime/{module}\"");
        if !imports.contains(&import) {
            imports.push(import);
        }
        services.push_str(&format!("      {{\n        field: {:?},\n", field.field));
        if provided {
            let provider = field.provider.as_ref().ok_or_else(|| {
                format!("the environment field `{}` has no provider", field.field)
            })?;
            services.push_str(&format!(
                "        provider: {{\n          provider: {:?},\n          service: {:?},\n          target: {:?},\n          module: {:?},\n          exportName: {:?},\n          factoryExportName: {PROVIDER_FACTORY:?},\n          loadMode: \"eager\",\n          importModule: () => import({:?}),\n        }},\n        open: (loaded) => ({{ service: {name}(loaded) }}),\n",
                provider.provider,
                provider.service,
                embedding.target,
                provider.entry_module,
                provider.entry_export,
                provider.entry_module,
            ));
        } else {
            services.push_str(&format!("        open: () => ({{ service: {name} }}),\n"));
        }
        services.push_str("      },\n");
    }
    let services = if services.is_empty() {
        "[]".to_owned()
    } else {
        format!("[\n{services}    ]")
    };
    Ok(format!(
        "// Generated by seseragi build --emit embedding (spec 11.14).\n{}\n\n{}\nconst functions = (application) => ({})\n\nexport async function create(options) {{\n  const application = await import({entry_module:?})\n  return createHostRuntime({{\n    target: {:?},\n    services: {services},\n    exports: functions(application),\n    bindings: options?.bindings,\n  }})\n}}\n",
        imports.join("\n"),
        embedding.definitions,
        embedding.functions,
        embedding.target,
    ))
}

pub fn build_host_embedding(
    project: &CompiledLocalProject,
    output_directory: &Path,
    embedding: &HostEmbedding,
    artifact_options: ArtifactOptions,
) -> Result<(), BuildError> {
    let mut project = project.clone();
    let entry = project
        .compiled
        .modules
        .get_mut(&project.entry_module)
        .ok_or_else(|| BuildError::InvalidEntry("compiled package omitted its entry".to_owned()))?;
    if !embedding.bindings.is_empty() {
        entry.generated.typescript.push_str(&format!(
            "\nexport {{ {} }}\n",
            embedding.bindings.join(", ")
        ));
    }
    let profile = entry.generated.metadata.profile.clone();
    let entry_path = canonical_output_path(&entry.generated.metadata.outputs.typescript)
        .map_err(BuildError::Host)?;
    let entry_import = format!(
        "./{}",
        entry_path
            .with_extension("js")
            .to_string_lossy()
            .replace('\\', "/")
    );
    let source = host_entry_source(embedding, &entry_import).map_err(BuildError::InvalidEntry)?;
    let project = &project;
    publish_build(output_directory, |staging| {
        stage_project_modules(&project.compiled, staging)?;
        stage_foreign_host_directories(&project.foreign_host_directories, staging)?;
        let modules = stage_local_modules(project, staging)?;
        crate::stage_typescript_package(staging)?;
        let mut generated = project
            .compiled
            .modules
            .values()
            .map(|module| module.generated.metadata.outputs.typescript.clone())
            .collect::<Vec<_>>();
        generated.sort();
        stage_process_javascript(
            staging,
            &generated,
            artifact_options.source_map(&profile) == SourceMapPolicy::Emit,
        )?;
        if artifact_options.source_map(&profile) == SourceMapPolicy::Omit {
            remove_compiler_maps(staging)?;
        }
        for (name, content) in [
            (HOST_ENTRY, &source),
            (HOST_DECLARATIONS, &embedding.declarations),
        ] {
            let path = staging.join(name);
            if path.exists() {
                return Err(format!(
                    "a module or host file of the package is also written as {name}; rename it"
                ));
            }
            fs::write(&path, content)
                .map_err(|error| format!("failed to stage {name}: {error}"))?;
        }
        prepare_marker(
            staging,
            &serde_json::json!({
                "schema": 1,
                "kind": "host-embedding",
                "profile": profile,
                "target": "process",
                "hostTarget": embedding.target,
                "entry": HOST_ENTRY,
                "entryModule": project.entry_module,
                "modules": modules,
                "runtime": "node_modules/@seseragi/runtime",
            }),
        )?;
        crate::artifact::write_manifest(
            staging,
            BuildTarget::Process,
            &project.entry_module,
            project.compiled.modules.values(),
            None,
        )
    })
}
