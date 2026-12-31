use crate::{
    DiagnosticFormat, DisplayDictionary, FailureRenderer, HostService, MainContract,
    ProcessRunOptions, ProcessSignalMode, RandomSeed,
};
use seseragi_driver::{ProviderResolution, ProviderSelectionMetadata};

#[cfg(test)]
mod provider_tests;

pub(super) fn entry_source(
    contract: &MainContract,
    entry_module: &str,
    providers: Option<&ProviderResolution>,
    options: ProcessRunOptions,
    calls_foreign: bool,
) -> Result<String, String> {
    let mut imports = vec![
        "import { createEffectExecution, isEffectCancellation, run } from \"@seseragi/runtime/effect\";".to_owned(),
        "import { liveConsole } from \"@seseragi/runtime/console\";".to_owned(),
        "import { installProcessShutdown } from \"@seseragi/runtime/process\";".to_owned(),
        "import { processHashSeed } from \"@seseragi/runtime/hash\";".to_owned(),
    ];
    let mut startup = Vec::new();
    startup.push(match options.hash_seed {
        RandomSeed::Entropy => "delete process.env.SESERAGI_HASH_SEED;".to_owned(),
        RandomSeed::Fixed(seed) => {
            format!("process.env.SESERAGI_HASH_SEED = {:?};", seed.to_string())
        }
    });
    startup.push(match options.random_seed {
        RandomSeed::Entropy => "delete process.env.SESERAGI_RANDOM_SEED;".to_owned(),
        RandomSeed::Fixed(seed) => {
            format!("process.env.SESERAGI_RANDOM_SEED = {:?};", seed.to_string())
        }
    });
    startup.push("processHashSeed();".to_owned());
    let mut application_imports = vec![format!(
        "const {{ main }} = await import(\"{entry_module}\");"
    )];
    let mut setup = Vec::new();
    let mut fields = Vec::new();
    let mut cleanup = Vec::new();
    let mut imports_logger = false;
    let mut imports_stdin = false;
    let mut imports_process = false;
    let mut imports_provider_child_process = false;
    let mut imports_provider_runtime = false;
    let mut imports_provider_clock = false;
    let mut imports_provider_timezones = false;
    let mut imports_provider_random = false;
    let mut imports_provider_entropy = false;
    let mut imports_provider_filesystem = false;
    let mut imports_provider_http_client = false;
    let mut imports_provider_http_server = false;
    let mut imports_provider_websocket_client = false;
    let mut imports_provider_websocket_server = false;
    let mut imports_provider_postgres = false;
    let mut imports_provider_sqlite = false;
    let internals = options.show_internals;
    // Only host code adds frames to what the message says. Reading them takes
    // much code, which the output of other programs does without.
    let shows_frames = internals
        || calls_foreign
        || providers.is_some_and(|providers| {
            providers
                .selected
                .iter()
                .any(|selection| !selection.provider.starts_with("seseragi/"))
        });
    if options.diagnostic_format == DiagnosticFormat::Json {
        imports.push(
            "import { defectWithSuppressed, renderCancellationDiagnostic, renderJsErrorDiagnostic, renderRuntimeDefectDiagnostic, renderTypedFailureDiagnostic } from \"@seseragi/runtime/foreign\";"
                .to_owned(),
        );
    } else if !shows_frames {
        imports.push(
            "import { defectWithSuppressed, renderRuntimeDefectText } from \"@seseragi/runtime/foreign\";".to_owned(),
        );
    } else {
        imports.push(
            "import { defectWithSuppressed, renderDiagnosticFrames, renderRuntimeDefectText } from \"@seseragi/runtime/foreign\";"
                .to_owned(),
        );
        imports
            .push(r#"import { readFileSync, realpathSync, statSync } from "node:fs";"#.to_owned());
        imports.push(r#"import { fileURLToPath } from "node:url";"#.to_owned());
        startup.push(
            r#"const readDiagnosticSource = (url: string) => {
  try {
    const root = fileURLToPath(new URL(".", import.meta.url));
    const path = realpathSync(url.startsWith("file:") ? fileURLToPath(url) : url);
    if (!path.startsWith(root) || !statSync(path).isFile()) return undefined;
    return readFileSync(path, "utf8");
  } catch { return undefined; }
};"#
            .to_owned(),
        );
    }
    if options.diagnostic_format == DiagnosticFormat::Json {
        imports.push("import { readFileSync } from \"node:fs\";".to_owned());
        imports.push("import { fileURLToPath } from \"node:url\";".to_owned());
        startup.push("const readDiagnosticSource = (url: string) => { try { return readFileSync(url.startsWith(\"file:\") ? fileURLToPath(url) : url, \"utf8\"); } catch { return undefined; } };".to_owned());
    }
    // `main` can take one service under several names. A provider is loaded
    // once, so the names share the value that the first one made.
    let mut supplied: Vec<(HostService, Option<&str>, String)> = Vec::new();
    for (index, binding) in contract.environment.iter().enumerate() {
        let field = format!("{:?}", binding.field);
        let provider = selected_provider(providers, &binding.field);
        if let Some((_, _, value)) = supplied
            .iter()
            .find(|(service, selected, _)| *service == binding.service && *selected == provider)
        {
            fields.push(format!("{field}: {value}"));
            continue;
        }
        match binding.service {
            HostService::Console => {
                fields.push(format!("{field}: liveConsole"));
            }
            HostService::Logger => {
                if !imports_logger {
                    imports.push(
                        "import { liveLogger } from \"@seseragi/runtime/logger\";".to_owned(),
                    );
                    imports_logger = true;
                }
                fields.push(format!("{field}: liveLogger"));
            }
            HostService::Stdin => {
                if !imports_stdin {
                    imports.push(
                        "import { createProcessStdin } from \"@seseragi/runtime/stdin\";"
                            .to_owned(),
                    );
                    imports_stdin = true;
                }
                let local = format!("stdinAdapter{index}");
                setup.push(format!("const {local} = createProcessStdin();"));
                fields.push(format!("{field}: {local}"));
                cleanup.push(format!("{local}.close();"));
            }
            HostService::Process => {
                if !imports_process {
                    imports.push(
                        "import { liveProcess } from \"@seseragi/runtime/process\";".to_owned(),
                    );
                    imports_process = true;
                }
                fields.push(format!("{field}: liveProcess"));
            }
            HostService::ChildProcesses => {
                let selection = required_provider(
                    providers,
                    &binding.field,
                    "std/child-process::ChildProcesses",
                )?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_child_process {
                    imports.push(
                        "import { createProviderChildProcesses } from \"@seseragi/runtime/provider-child-process\";"
                            .to_owned(),
                    );
                    imports_provider_child_process = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("childProcessesProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderChildProcesses(await {loader}.load({:?}), process.env.SESERAGI_APPLICATION_ROOT);",
                    selection.provider,
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::Dom | HostService::Navigation | HostService::Storage => {
                return Err(format!(
                    "native entry cannot provide environment field `{}` ({})",
                    binding.field,
                    binding.service.name()
                ))
            }
            HostService::Clock => {
                let selection = required_provider(providers, &binding.field, "std/clock::Clock")?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_clock {
                    imports.push(
                        "import { createProviderClock } from \"@seseragi/runtime/provider-clock\";"
                            .to_owned(),
                    );
                    imports_provider_clock = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("clockProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderClock(await {loader}.load({:?}));",
                    selection.provider
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::TimeZones => {
                let selection = providers.and_then(|resolution| {
                    resolution
                        .selected
                        .iter()
                        .find(|selection| selection.service == "std/time::TimeZones")
                });
                let (provider, service, entry_module, entry_export) = selection.map_or(
                    (
                        "seseragi/runtime#timezones",
                        "std/time::TimeZones",
                        "seseragi/runtime-bun/timezones",
                        "provider",
                    ),
                    |selection| {
                        (
                            selection.provider.as_str(),
                            selection.service.as_str(),
                            selection.entry_module.as_str(),
                            selection.entry_export.as_str(),
                        )
                    },
                );
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_timezones {
                    imports.push(
                        "import { createProviderTimeZones } from \"@seseragi/runtime/provider-timezones\";"
                            .to_owned(),
                    );
                    imports_provider_timezones = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    provider,
                    service,
                    entry_module,
                    entry_export,
                    provider_module_import(&entry_module, &entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("timeZonesProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderTimeZones(await {loader}.load({:?}));",
                    provider
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::Random | HostService::Entropy => {
                let (service, adapter_module, adapter_export, local_prefix) = match binding.service
                {
                    HostService::Random => (
                        "std/random::Random",
                        "@seseragi/runtime/provider-random",
                        "createProviderRandom",
                        "randomProvider",
                    ),
                    HostService::Entropy => (
                        "std/entropy::Entropy",
                        "@seseragi/runtime/provider-entropy",
                        "createProviderEntropy",
                        "entropyProvider",
                    ),
                    _ => unreachable!(),
                };
                let selection = required_provider(providers, &binding.field, service)?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                let needs_import = match binding.service {
                    HostService::Random => &mut imports_provider_random,
                    HostService::Entropy => &mut imports_provider_entropy,
                    _ => unreachable!(),
                };
                if !*needs_import {
                    imports.push(format!(
                        "import {{ {adapter_export} }} from \"{adapter_module}\";"
                    ));
                    *needs_import = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("{local_prefix}{index}");
                setup.push(format!(
                    "const {local} = {adapter_export}(await {loader}.load({:?}));",
                    selection.provider
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::FileSystem => {
                let selection = providers.and_then(|resolution| {
                    resolution
                        .selected
                        .iter()
                        .find(|selection| selection.service == "std/fs::FileSystem")
                });
                let (provider, service, entry_module, entry_export) = selection.map_or(
                    (
                        "seseragi/runtime-bun#filesystem",
                        "std/fs::FileSystem",
                        "seseragi/runtime-bun/filesystem",
                        "provider",
                    ),
                    |selection| {
                        (
                            selection.provider.as_str(),
                            selection.service.as_str(),
                            selection.entry_module.as_str(),
                            selection.entry_export.as_str(),
                        )
                    },
                );
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_filesystem {
                    imports.push(
                        "import { createProviderFileSystem } from \"@seseragi/runtime/provider-filesystem\";"
                            .to_owned(),
                    );
                    imports_provider_filesystem = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    provider,
                    service,
                    entry_module,
                    entry_export,
                    provider_module_import(&entry_module, &entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("fileSystemProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderFileSystem(await {loader}.load({:?}));",
                    provider
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::HttpClient => {
                let selection =
                    required_provider(providers, &binding.field, "std/http::HttpClient")?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_http_client {
                    imports.push(
                        "import { createProviderHttpClient } from \"@seseragi/runtime/provider-http-client\";"
                            .to_owned(),
                    );
                    imports_provider_http_client = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("httpClientProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderHttpClient(await {loader}.load({:?}));",
                    selection.provider
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::HttpServer => {
                let selection =
                    required_provider(providers, &binding.field, "std/http/server::HttpServer")?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_http_server {
                    imports.push(
                        "import { createProviderHttpServer } from \"@seseragi/runtime/provider-http-server\";"
                            .to_owned(),
                    );
                    imports_provider_http_server = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("httpServerProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderHttpServer(await {loader}.load({:?}));",
                    selection.provider,
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::WebSocketClient => {
                let selection =
                    required_provider(providers, &binding.field, "std/websocket::WebSocketClient")?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_websocket_client {
                    imports.push(
                        "import { createProviderWebSocketClient } from \"@seseragi/runtime/provider-websocket\";"
                            .to_owned(),
                    );
                    imports_provider_websocket_client = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("webSocketClientProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderWebSocketClient(await {loader}.load({:?}));",
                    selection.provider,
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::WebSocketServer => {
                let selection = required_provider(
                    providers,
                    &binding.field,
                    "std/websocket/server::WebSocketServer",
                )?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_websocket_server {
                    imports.push(
                        "import { createProviderWebSocketServer } from \"@seseragi/runtime/provider-websocket-server\";"
                            .to_owned(),
                    );
                    imports_provider_websocket_server = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("webSocketServerProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderWebSocketServer(await {loader}.load({:?}));",
                    selection.provider,
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::Postgres => {
                let selection =
                    required_provider(providers, &binding.field, "seseragi/postgres::Postgres")?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_postgres {
                    imports.push(
                        "import { createProviderPostgres } from \"@seseragi/runtime/provider-postgres\";"
                            .to_owned(),
                    );
                    imports_provider_postgres = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("postgresProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderPostgres(await {loader}.load({:?}));",
                    selection.provider,
                ));
                fields.push(format!("{field}: {local}"));
            }
            HostService::D1 => {
                return Err("D1 needs a Host Embedding for Workers".to_owned());
            }
            HostService::Sqlite => {
                let selection =
                    required_provider(providers, &binding.field, "seseragi/sqlite::Sqlite")?;
                if !imports_provider_runtime {
                    imports.push(
                        "import { ProviderPackageLoader } from \"@seseragi/runtime/provider-package\";"
                            .to_owned(),
                    );
                    imports_provider_runtime = true;
                }
                if !imports_provider_sqlite {
                    imports.push(
                        "import { createProviderSqlite } from \"@seseragi/runtime/provider-sqlite\";"
                            .to_owned(),
                    );
                    imports_provider_sqlite = true;
                }
                let loader = format!("providerLoader{index}");
                setup.push(format!(
                    "const {loader} = new ProviderPackageLoader(\"bun-process\", [{{ provider: {:?}, service: {:?}, target: \"bun-process\", module: {:?}, exportName: {:?}, loadMode: \"eager\", importModule: {} }}]);",
                    selection.provider,
                    selection.service,
                    selection.entry_module,
                    selection.entry_export,
                    provider_module_import(&selection.entry_module, &selection.entry_export),
                ));
                setup.push(format!("await {loader}.start();"));
                cleanup.push(format!("await {loader}.shutdown();"));
                let local = format!("sqliteProvider{index}");
                setup.push(format!(
                    "const {local} = createProviderSqlite(await {loader}.load({:?}));",
                    selection.provider,
                ));
                fields.push(format!("{field}: {local}"));
            }
        }
        let value = fields
            .last()
            .and_then(|entry| entry.strip_prefix(&format!("{field}: ")))
            .expect("each service adds its environment field")
            .to_owned();
        supplied.push((binding.service, provider, value));
    }
    let failure = match &contract.failure_renderer {
        FailureRenderer::Never => {
            "await liveConsole.error(\"seseragi: unreachable typed failure\\n\");\n  process.exitCode = 1;".to_owned()
        }
        FailureRenderer::Show {
            module,
            export,
            arguments,
        } => {
            imports.push(
                "import { renderShow as failureRenderShow } from \"@seseragi/runtime/show\";"
                    .to_owned(),
            );
            let mut dictionary_index = 0;
            let expression = display_dictionary_expression(
                &DisplayDictionary {
                    module: module.clone(),
                    export: export.clone(),
                    arguments: arguments.clone(),
                },
                entry_module,
                &mut imports,
                &mut application_imports,
                &mut dictionary_index,
            );
            setup.push(format!("const failureShow = {expression};"));
            let human = "failureRenderShow(failureShow, result.error, { layout: \"compact\" })";
            let message = if options.diagnostic_format == DiagnosticFormat::Json {
                format!("renderJsErrorDiagnostic(result.error, readDiagnosticSource) ?? renderTypedFailureDiagnostic({human})")
            } else {
                human.to_owned()
            };
            let frames = if options.diagnostic_format == DiagnosticFormat::Json || !shows_frames {
                String::new()
            } else {
                format!(" + renderDiagnosticFrames(result.error, \"TypedFailure\", readDiagnosticSource, {internals})")
            };
            format!("const message = {message};\n  if (typeof message !== \"string\") throw new TypeError(\"failure renderer returned a non-string value\");\n  await liveConsole.error((message.endsWith(\"\\n\") ? message : message + \"\\n\"){frames});\n  process.exitCode = 1;")
        }
    };
    let cleanup_source = cleanup
        .iter()
        .map(|line| format!("    {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let signal_mode = match options.signal_mode {
        ProcessSignalMode::Cancel => "cancel",
        ProcessSignalMode::Forward => "forward",
    };
    let defect = if options.diagnostic_format == DiagnosticFormat::Json {
        "await liveConsole.error(renderRuntimeDefectDiagnostic(runtimeDefect, readDiagnosticSource) + \"\\n\");\n  process.exitCode = 70;".to_owned()
    } else if !shows_frames {
        "await liveConsole.error(renderRuntimeDefectText(runtimeDefect));\n  process.exitCode = 70;"
            .to_owned()
    } else {
        format!("await liveConsole.error(renderRuntimeDefectText(runtimeDefect) + renderDiagnosticFrames(runtimeDefect, \"Defect\", readDiagnosticSource, {internals}));\n  process.exitCode = 70;")
    };
    let cancellation = if options.diagnostic_format == DiagnosticFormat::Json {
        "await liveConsole.error(renderCancellationDiagnostic() + \"\\n\");\n  process.exitCode = processShutdown.exitCode() ?? 130;"
    } else {
        "process.exitCode = processShutdown.exitCode() ?? 130;"
    };
    // Application initialization precedes provider/root setup. A rejected
    // dynamic import must still use the language's Defect exit contract, and
    // must not continue into main or acquire any entry resources.
    let initialization_defect = if options.diagnostic_format == DiagnosticFormat::Json {
        "renderRuntimeDefectDiagnostic(runtimeDefect, readDiagnosticSource) + \"\\n\"".to_owned()
    } else if !shows_frames {
        "renderRuntimeDefectText(runtimeDefect).trimEnd() + \" (during module initialization)\\n\""
            .to_owned()
    } else {
        format!("renderRuntimeDefectText(runtimeDefect).trimEnd() + \" (during module initialization)\\n\" + renderDiagnosticFrames(runtimeDefect, \"Defect\", readDiagnosticSource, {internals})")
    };
    startup.push(format!("const reportApplicationImportDefect = async (runtimeDefect: unknown) => {{ await liveConsole.error({initialization_defect}); process.exit(70); }};"));
    let application_imports = application_imports
        .iter()
        .map(|line| {
            format!(
                "{}.catch(reportApplicationImportDefect);",
                line.trim_end_matches(';')
            )
        })
        .collect::<Vec<_>>();
    Ok(format!(
        "{}\n{}\nconst rootExecution = createEffectExecution();\nconst processShutdown = installProcessShutdown(rootExecution, {{ mode: {:?}, graceMs: {} }});\nconst environment = {{ {} }};\nlet result;\nlet hasRuntimeDefect = false;\nlet runtimeDefect;\nlet wasCancelled = false;\ntry {{\n  result = await run(main(undefined), environment, rootExecution.context);\n}} catch (runDefect) {{\n  if (isEffectCancellation(runDefect)) wasCancelled = true;\n  else {{ hasRuntimeDefect = true; runtimeDefect = runDefect; }}\n}}\ntry {{\n  await rootExecution.close();\n  await processShutdown.close();\n{}\n}} catch (cleanupDefect) {{\n  runtimeDefect = hasRuntimeDefect ? defectWithSuppressed([runtimeDefect, cleanupDefect]) : cleanupDefect;\n  hasRuntimeDefect = true;\n}}\nif (hasRuntimeDefect) {{\n  {}\n}} else if (wasCancelled) {{\n  {}\n}} else if (result?.kind === \"failure\") {{\n  {}\n}}\n",
        format!("{}\n{}\n{}", imports.join("\n"), startup.join("\n"), application_imports.join("\n")),
        setup.join("\n"),
        signal_mode,
        options.shutdown_grace_ms,
        fields.join(", "),
        cleanup_source,
        defect,
        cancellation,
        failure,
    ))
}

fn selected_provider<'a>(
    providers: Option<&'a ProviderResolution>,
    field: &str,
) -> Option<&'a str> {
    providers?
        .selected
        .iter()
        .find(|selection| selection.field == field)
        .map(|selection| selection.provider.as_str())
}

fn required_provider<'a>(
    providers: Option<&'a ProviderResolution>,
    field: &str,
    service: &str,
) -> Result<&'a ProviderSelectionMetadata, String> {
    let mut selections = providers
        .into_iter()
        .flat_map(|resolution| &resolution.selected)
        .filter(|selection| selection.field == field && selection.service == service);
    let Some(selection) = selections.next() else {
        return Err(format!(
            "environment field `{field}` requires a resolved provider for `{service}`; no toolchain default applies here, so select one in a package manifest (seseragi.toml) under [providers], for example \"{service}\" = \"<provider identity>\" (see docs/spec/15-runtime-providers.md, 15.13)"
        ));
    };
    if selections.next().is_some() {
        return Err(format!(
            "environment field `{field}` has multiple resolved providers for `{service}`"
        ));
    }
    if selection.target != "bun-process" {
        return Err(format!(
            "environment field `{field}` provider for `{service}` targets `{}` instead of `bun-process`",
            selection.target
        ));
    }
    if selection.provider.is_empty()
        || selection.entry_module.is_empty()
        || selection.entry_export.is_empty()
    {
        return Err(format!(
            "environment field `{field}` provider for `{service}` has an empty provider identity or entry"
        ));
    }
    Ok(selection)
}

// A dictionary from the runtime is imported statically, so the bundler keeps
// only that export. One from the application is imported dynamically, so a
// defect while its module initializes is still reported as a Defect.
fn display_dictionary_expression(
    dictionary: &DisplayDictionary,
    entry_module: &str,
    runtime_imports: &mut Vec<String>,
    application_imports: &mut Vec<String>,
    next_index: &mut usize,
) -> String {
    let index = *next_index;
    *next_index += 1;
    let local = format!("failureDisplay{index}");
    let module = if dictionary.module == "./main.ts" {
        entry_module
    } else {
        &dictionary.module
    };
    if module.starts_with("@seseragi/runtime/") {
        runtime_imports.push(format!(
            "import {{ {} as {local} }} from \"{module}\";",
            dictionary.export
        ));
    } else {
        application_imports.push(format!(
            "const {{ {}: {local} }} = await import(\"{module}\");",
            dictionary.export
        ));
    }
    if dictionary.arguments.is_empty() {
        return local;
    }
    let arguments = dictionary
        .arguments
        .iter()
        .map(|argument| {
            display_dictionary_expression(
                argument,
                entry_module,
                runtime_imports,
                application_imports,
                next_index,
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{local}({arguments})")
}

#[cfg(test)]
mod tests {
    use super::entry_source;
    use crate::{
        DiagnosticFormat, DisplayDictionary, EnvironmentBinding, FailureRenderer, HostService,
        MainContract, ProcessRunOptions, ProcessSignalMode, RandomSeed,
    };
    #[test]
    fn only_programs_with_host_code_read_diagnostic_frames() {
        let contract = MainContract {
            environment: Vec::new(),
            failure_renderer: FailureRenderer::Show {
                module: "./main.ts".to_owned(),
                export: "show".to_owned(),
                arguments: Vec::new(),
            },
        };
        let reads_frames = |options, calls_foreign| {
            entry_source(&contract, "./main.ts", None, options, calls_foreign)
                .unwrap()
                .contains("readDiagnosticSource")
        };
        assert!(!reads_frames(ProcessRunOptions::default(), false));
        assert!(reads_frames(ProcessRunOptions::default(), true));
        let internals = ProcessRunOptions {
            show_internals: true,
            ..ProcessRunOptions::default()
        };
        assert!(reads_frames(internals, false));
    }

    #[test]
    fn prepares_live_process_services_and_typed_failure_rendering() {
        let source = entry_source(
            &MainContract {
                environment: vec![
                    EnvironmentBinding {
                        field: "console".to_owned(),
                        service: HostService::Console,
                    },
                    EnvironmentBinding {
                        field: "stdin".to_owned(),
                        service: HostService::Stdin,
                    },
                ],
                failure_renderer: FailureRenderer::Show {
                    module: "./main.ts".to_owned(),
                    export: "__ssrg$instance$Show$0".to_owned(),
                    arguments: Vec::new(),
                },
            },
            "./main.ts",
            None,
            ProcessRunOptions::default(),
            true,
        )
        .unwrap();

        assert!(source.contains("liveConsole"));
        assert!(source.contains("createProcessStdin"));
        assert!(source.contains("await run(main(undefined), environment, rootExecution.context)"));
        assert!(source
            .contains("failureRenderShow(failureShow, result.error, { layout: \"compact\" })"));
        assert!(source.contains("stdinAdapter1.close()"));
        assert!(source.contains("catch (cleanupDefect)"));
        assert!(source.contains("defectWithSuppressed([runtimeDefect, cleanupDefect])"));
        assert!(source.contains("renderRuntimeDefectText(runtimeDefect)"));
        assert!(source.contains("process.exitCode = 70"));
        assert!(!source.contains("target mismatch"));
        assert!(
            source.find("stdinAdapter1.close()").unwrap()
                < source
                    .find("failureRenderShow(failureShow, result.error")
                    .unwrap()
        );
    }

    #[test]
    fn imports_each_host_adapter_once_for_multiple_service_fields() {
        let source = entry_source(
            &MainContract {
                environment: vec![
                    EnvironmentBinding {
                        field: "first".to_owned(),
                        service: HostService::Console,
                    },
                    EnvironmentBinding {
                        field: "second".to_owned(),
                        service: HostService::Console,
                    },
                ],
                failure_renderer: FailureRenderer::Never,
            },
            "./main.ts",
            None,
            ProcessRunOptions::default(),
            true,
        )
        .unwrap();

        assert_eq!(source.matches("import { liveConsole }").count(), 1);
        assert!(source.contains("\"first\": liveConsole"));
        assert!(source.contains("\"second\": liveConsole"));
    }

    #[test]
    fn installs_the_process_service_and_requested_shutdown_policy() {
        let source = entry_source(
            &MainContract {
                environment: vec![EnvironmentBinding {
                    field: "process".to_owned(),
                    service: HostService::Process,
                }],
                failure_renderer: FailureRenderer::Never,
            },
            "./main.ts",
            None,
            ProcessRunOptions {
                signal_mode: ProcessSignalMode::Forward,
                shutdown_grace_ms: 250,
                hash_seed: RandomSeed::Entropy,
                random_seed: RandomSeed::Entropy,
                diagnostic_format: DiagnosticFormat::Text,
                show_internals: false,
                arguments: Vec::new(),
            },
            true,
        )
        .unwrap();

        assert!(source.contains("import { liveProcess } from \"@seseragi/runtime/process\";"));
        assert!(source.contains("\"process\": liveProcess"));
        assert!(source.contains(
            "installProcessShutdown(rootExecution, { mode: \"forward\", graceMs: 250 })"
        ));
        assert!(source.contains("process.exitCode = processShutdown.exitCode() ?? 130"));
    }

    #[test]
    fn stages_fixed_seeds_and_machine_readable_runtime_diagnostics() {
        let source = entry_source(
            &MainContract {
                environment: Vec::new(),
                failure_renderer: FailureRenderer::Show {
                    module: "./main.ts".to_owned(),
                    export: "__ssrg$instance$Show$0".to_owned(),
                    arguments: Vec::new(),
                },
            },
            "./main.ts",
            None,
            ProcessRunOptions {
                hash_seed: RandomSeed::Fixed(-7),
                random_seed: RandomSeed::Fixed(42),
                diagnostic_format: DiagnosticFormat::Json,
                ..ProcessRunOptions::default()
            },
            true,
        )
        .unwrap();

        assert!(source.contains("process.env.SESERAGI_HASH_SEED = \"-7\""));
        assert!(source.contains("process.env.SESERAGI_RANDOM_SEED = \"42\""));
        assert!(source.contains("renderTypedFailureDiagnostic"));
        assert!(source.contains("renderRuntimeDefectDiagnostic(runtimeDefect"));
        assert!(source.contains("renderCancellationDiagnostic()"));
    }

    #[test]
    fn instantiates_a_generic_failure_dictionary_from_nested_evidence() {
        let source = entry_source(
            &MainContract {
                environment: Vec::new(),
                failure_renderer: FailureRenderer::Show {
                    module: "@seseragi/runtime/show".to_owned(),
                    export: "domRuntimeErrorShow".to_owned(),
                    arguments: vec![DisplayDictionary {
                        module: "@seseragi/runtime/show".to_owned(),
                        export: "stringShow".to_owned(),
                        arguments: Vec::new(),
                    }],
                },
            },
            "./main.ts",
            None,
            ProcessRunOptions::default(),
            true,
        )
        .unwrap();

        assert!(source.contains("const failureShow = failureDisplay0(failureDisplay1);"));
        // A runtime dictionary is imported statically, so the bundler keeps
        // only the exports the program names.
        assert!(source.contains(
            "import { domRuntimeErrorShow as failureDisplay0 } from \"@seseragi/runtime/show\";"
        ));
        assert!(!source.contains("await import(\"@seseragi/runtime/show\")"));
        assert!(source
            .contains("failureRenderShow(failureShow, result.error, { layout: \"compact\" })"));
    }
}

/// Where a build puts the providers of the root package's dependencies, by
/// package name.
pub const EXTERNAL_PROVIDER_DIRECTORY: &str = "dist/providers";

// An ESM binding is a value at this compiler-generated boundary. In a bundled
// program its namespace can use export getters; materialize only the selected
// binding as an own data property. The loader still rejects arbitrary accessor
// namespaces and unbranded/malformed provider entries supplied by callers.
fn provider_module_import(module: &str, export: &str) -> String {
    // A toolchain provider has a package specifier without an extension. A
    // provider of a dependency is a file that the build copied (spec 15.10).
    let external = [".js", ".mjs"]
        .iter()
        .any(|extension| module.ends_with(extension))
        .then(|| format!("./{EXTERNAL_PROVIDER_DIRECTORY}/{module}"));
    let module = external.as_deref().unwrap_or(module);
    format!("async () => ({{ [{export:?}]: (await import({module:?}))[{export:?}] }})")
}
