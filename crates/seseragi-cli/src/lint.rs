use std::path::Path;

use seseragi_driver::{
    analyze_module, analyze_project, test_aware_module_id, CompileInput, ProjectCompileError,
    ProjectModuleInput,
};
use seseragi_project::{
    logical_package_scope, LoadedLocalDocuments, LoadedModule, LocalProjectLoadError, ModuleGraph,
    ModuleIdentity,
};
use seseragi_runtime::DiagnosticFormat;
use seseragi_syntax::{DiagnosticArtifact, DiagnosticSeverity};

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};

struct LintDocument {
    path: String,
    source: String,
    artifact: DiagnosticArtifact,
}

pub(crate) fn lint(arguments: &[String]) -> Result<i32, String> {
    let mut path = None;
    let mut explain = None;
    let mut format = DiagnosticFormat::Text;
    let mut format_seen = false;
    let mut deny_warnings = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--explain" => {
                if explain.is_some() {
                    return Err("--explain may only be specified once".to_owned());
                }
                index += 1;
                let id = arguments
                    .get(index)
                    .filter(|id| !id.starts_with('-') && !id.is_empty())
                    .ok_or("--explain requires a diagnostic ID")?;
                explain = Some(id.as_str());
            }
            "--diagnostic-format" => {
                if format_seen {
                    return Err("--diagnostic-format may only be specified once".to_owned());
                }
                format_seen = true;
                index += 1;
                format = match arguments.get(index).map(String::as_str) {
                    Some("text") => DiagnosticFormat::Text,
                    Some("json") => DiagnosticFormat::Json,
                    _ => return Err("--diagnostic-format requires text or json".to_owned()),
                };
            }
            "--deny-warnings" => {
                if deny_warnings {
                    return Err("--deny-warnings may only be specified once".to_owned());
                }
                deny_warnings = true;
            }
            argument if argument.starts_with('-') => {
                return Err(format!("unknown lint option `{argument}`"));
            }
            argument if path.is_none() => path = Some(argument.to_owned()),
            argument => return Err(format!("unexpected lint argument `{argument}`")),
        }
        index += 1;
    }
    let path = path.ok_or_else(|| "lint requires a source file or package path".to_owned())?;
    let path = Path::new(&path);
    if !path.exists() {
        return Err(format!("lint path does not exist: {}", path.display()));
    }
    if path.is_file() && path.extension().and_then(|extension| extension.to_str()) != Some("ssrg") {
        return Err("lint expects a .ssrg source file or package".to_owned());
    }
    if explain.is_some() && matches!(format, DiagnosticFormat::Json) {
        return Err("--explain requires text diagnostics".to_owned());
    }
    let documents = if let Some(package) = crate::local_project::containing_package(path) {
        lint_package(&package, path)?
    } else if path.is_dir() {
        lint_package(path, path)?
    } else {
        lint_file(path)?
    };
    let has_error = documents.iter().any(|document| {
        document
            .artifact
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    });
    let has_warning = documents.iter().any(|document| {
        document
            .artifact
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning)
    });
    let references = documents
        .iter()
        .map(|document| DiagnosticDocument {
            path: &document.path,
            source: &document.source,
            artifact: &document.artifact,
        })
        .collect::<Vec<_>>();
    eprint!("{}", render_diagnostics(format, &references)?);
    if let Some(id) = explain {
        eprint!("{}", explain_conflict(&documents, id)?);
    }
    Ok(if has_error {
        2
    } else if has_warning && deny_warnings {
        1
    } else {
        0
    })
}

fn explain_conflict(documents: &[LintDocument], id: &str) -> Result<String, String> {
    let mut matches = documents
        .iter()
        .flat_map(|doc| doc.artifact.diagnostics.iter().map(move |d| (doc, d)))
        .filter(|(_, d)| d.id == id);
    let (doc, diagnostic) = matches
        .next()
        .ok_or_else(|| format!("unknown diagnostic ID `{id}`"))?;
    if matches.next().is_some() {
        return Err(format!("ambiguous diagnostic ID `{id}` across files"));
    }
    let conflict = diagnostic
        .inference_conflict
        .as_ref()
        .ok_or_else(|| format!("no saved inference explanation for `{id}`"))?;
    let mut text = format!("explain {id} ({}, UTF-8 bytes)\n", doc.path);
    for node in conflict.trace(id) {
        text.push_str(&node.render(&format!("[{}..{})", node.span.start, node.span.end)));
    }
    Ok(text)
}

fn lint_file(path: &Path) -> Result<Vec<LintDocument>, String> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("ssrg") {
        return Err("lint expects a .ssrg source file or package".to_owned());
    }
    let source = seseragi_source::read_source(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let name = path.to_string_lossy().into_owned();
    let analysis = analyze_module(CompileInput::new(&name, "single-file/main", &source));
    Ok(vec![LintDocument {
        path: name,
        source,
        artifact: analysis.authoring_diagnostics(),
    }])
}

/// Lints the source modules of a package. A path in its test or benchmark
/// directory selects the tests or benchmarks there instead. A file that is no
/// module of the package is linted alone.
fn lint_package(package: &Path, path: &Path) -> Result<Vec<LintDocument>, String> {
    match seseragi_project::load_local_tools_at(package, path) {
        Ok(Some(tools)) => {
            return lint_modules(
                tools.graph(),
                &tools.modules().collect::<Vec<_>>(),
                |module| tools.roots().any(|root| root == module),
            )
        }
        Ok(None) => {}
        Err(error) => return load_failure(&error),
    }
    let project = seseragi_project::load_local_documents(package);
    if path.is_file() && !is_package_module(package, path, project.as_ref().ok()) {
        return lint_file(path);
    }
    let project = match project {
        Ok(project) => project,
        Err(error) => return load_failure(&error),
    };
    let root = project.packages().root();
    lint_modules(
        project.graph(),
        &project.modules().collect::<Vec<_>>(),
        |module| module.package() == root,
    )
}

/// Whether the file is a module that linting the package covers. When the
/// package does not load, its source directory decides.
fn is_package_module(package: &Path, file: &Path, project: Option<&LoadedLocalDocuments>) -> bool {
    let Ok(file) = file.canonicalize() else {
        return true;
    };
    if let Some(project) = project {
        return project
            .modules()
            .any(|(_, module)| module.source_path() == file);
    }
    let Ok(packages) = seseragi_project::discover_local_package_graph(package) else {
        return true;
    };
    packages.package(packages.root()).is_none_or(|package| {
        let source = package.manifest().layout.source.as_str();
        let source = package.root().join(source).canonicalize();
        source.is_ok_and(|source| file.starts_with(source))
    })
}

fn load_failure(error: &LocalProjectLoadError) -> Result<Vec<LintDocument>, String> {
    let Some(diagnostics) = error.diagnostics() else {
        return Err(format!("{}: {error}", error.code()));
    };
    Ok(vec![LintDocument {
        path: diagnostics.artifact.source.clone(),
        source: diagnostics.source.clone(),
        artifact: diagnostics.artifact.clone(),
    }])
}

/// Only the modules that `is_target` selects get lint warnings.
fn lint_modules(
    loaded_graph: &ModuleGraph<ModuleIdentity>,
    modules: &[(&ModuleIdentity, &LoadedModule)],
    is_target: impl Fn(&ModuleIdentity) -> bool,
) -> Result<Vec<LintDocument>, String> {
    let mut graph = ModuleGraph::new();
    for (identity, _) in modules {
        let dependencies = loaded_graph
            .dependencies_for(identity)
            .expect("loaded local document graph contains every source module")
            .into_iter()
            .map(|(specifier, dependency)| (specifier, test_aware_module_id(&dependency)));
        graph
            .add_module(test_aware_module_id(identity), dependencies)
            .expect("loaded local document graph was already validated");
    }
    let inputs = modules.iter().map(|(identity, module)| {
        let module_id = test_aware_module_id(identity);
        ProjectModuleInput::new(
            module.source_path().to_string_lossy(),
            &module_id,
            module.source(),
            format!("lint/{module_id}.js"),
        )
        .with_package_scope(logical_package_scope(identity.package()))
    });
    let mut analyzed = match analyze_project(graph, inputs) {
        Ok(analyzed) => analyzed,
        Err(error) => match error {
            ProjectCompileError::Diagnostics { modules: failed } => {
                let mut documents = Vec::new();
                for entry in failed {
                    let (_, module) = modules
                        .iter()
                        .find(|(identity, _)| test_aware_module_id(identity) == entry.module)
                        .ok_or_else(|| {
                            format!("compiler diagnostic module is missing: {}", entry.module)
                        })?;
                    documents.push(LintDocument {
                        path: entry.diagnostics.source.clone(),
                        source: module.source().to_owned(),
                        artifact: entry.diagnostics.clone(),
                    });
                }
                documents.sort_by(|left, right| left.path.cmp(&right.path));
                return Ok(documents);
            }
            other => return Err(format!("project analyzer rejected package: {other}")),
        },
    };
    let mut documents = Vec::new();
    for (identity, module) in modules {
        let module_id = test_aware_module_id(identity);
        let analysis = analyzed
            .documents
            .remove(&module_id)
            .ok_or_else(|| format!("project analysis is missing: {module_id}"))?;
        let target = is_target(identity);
        let artifact = if target {
            analysis.authoring_diagnostics()
        } else {
            analysis.diagnostics.clone()
        };
        if !target && artifact.diagnostics.is_empty() {
            continue;
        }
        documents.push(LintDocument {
            path: module.source_path().to_string_lossy().into_owned(),
            source: module.source().to_owned(),
            artifact,
        });
    }
    documents.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(documents)
}
