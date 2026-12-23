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
const WORKERS_TARGET: &str = "workers";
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
    /// `bun-process`, `node-process` or `workers`.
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
pub fn host_embedding_service(service: HostService, target: &str) -> Result<(), &'static str> {
    match service {
        HostService::Stdin | HostService::Process if target == WORKERS_TARGET => {
            Err("Workers have no process")
        }
        HostService::Stdin => {
            Err("the standard input belongs to the whole process, which the host owns")
        }
        HostService::Dom | HostService::Navigation | HostService::Storage => {
            Err("it needs a browser")
        }
        _ => Ok(()),
    }
}

/// How the generated entry gets a service from the runtime.
#[derive(Clone, Copy)]
enum ServiceSource {
    /// A value, followed by what makes the service of it.
    Shared(&'static str),
    /// A function that returns the service and its `close`.
    Made,
    /// A function of the loaded entry of the provider.
    Provided,
}

/// The module of the runtime and its export that make a service.
fn service_source(
    service: HostService,
    target: &str,
) -> Option<(&'static str, &'static str, ServiceSource)> {
    use ServiceSource::{Made, Provided, Shared};
    if target == WORKERS_TARGET {
        match service {
            HostService::Console => return Some(("workers/console", "createWorkersConsole", Made)),
            HostService::Logger => {
                return Some(("workers/console", "createWorkersLogger", Shared("()")))
            }
            HostService::Process => return None,
            _ => {}
        }
    }
    Some(match service {
        HostService::Console => ("console", "liveConsole", Shared("")),
        HostService::Logger => ("logger", "liveLogger", Shared("")),
        HostService::Process => ("process", "liveProcess", Shared("")),
        HostService::ChildProcesses => (
            "provider-child-process",
            "createProviderChildProcesses",
            Provided,
        ),
        HostService::Clock => ("provider-clock", "createProviderClock", Provided),
        HostService::TimeZones => ("provider-timezones", "createProviderTimeZones", Provided),
        HostService::Random => ("provider-random", "createProviderRandom", Provided),
        HostService::Entropy => ("provider-entropy", "createProviderEntropy", Provided),
        HostService::FileSystem => ("provider-filesystem", "createProviderFileSystem", Provided),
        HostService::HttpClient => ("provider-http-client", "createProviderHttpClient", Provided),
        HostService::HttpServer => ("provider-http-server", "createProviderHttpServer", Provided),
        HostService::WebSocketClient => (
            "provider-websocket",
            "createProviderWebSocketClient",
            Provided,
        ),
        HostService::WebSocketServer => (
            "provider-websocket-server",
            "createProviderWebSocketServer",
            Provided,
        ),
        HostService::Postgres => ("provider-postgres", "createProviderPostgres", Provided),
        HostService::Sqlite => ("provider-sqlite", "createProviderSqlite", Provided),
        HostService::D1 => ("provider-d1", "createProviderD1", Provided),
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
        let (module, name, source) =
            service_source(field.service, &embedding.target).ok_or_else(|| {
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
        match source {
            ServiceSource::Provided => {
                let provider = field.provider.as_ref().ok_or_else(|| {
                    format!("the environment field `{}` has no provider", field.field)
                })?;
                if field.service == HostService::D1 {
                    // What `HostD1Database` of the declarations has.
                    services.push_str("        binding: { methods: [\"prepare\", \"batch\"] },\n");
                }
                // A bundler turns the module into an object of getters; the
                // runtime reads the export only as a value.
                services.push_str(&format!(
                "        provider: {{\n          provider: {:?},\n          service: {:?},\n          target: {:?},\n          module: {:?},\n          exportName: {:?},\n          factoryExportName: {PROVIDER_FACTORY:?},\n          loadMode: \"eager\",\n          importModule: () => import({:?}).then(({{ {PROVIDER_FACTORY} }}) => ({{ {PROVIDER_FACTORY} }})),\n        }},\n        open: (loaded) => ({{ service: {name}(loaded) }}),\n",
                provider.provider,
                provider.service,
                embedding.target,
                provider.entry_module,
                provider.entry_export,
                provider.entry_module,
            ));
            }
            ServiceSource::Shared(suffix) => services.push_str(&format!(
                "        open: () => ({{ service: {name}{suffix} }}),\n"
            )),
            ServiceSource::Made => {
                services.push_str(&format!("        open: () => {name}(),\n"));
            }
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
