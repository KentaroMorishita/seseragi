use seseragi_driver::{
    compile_project, CompiledProject, LinkedCompileError, ProjectCompileError, ProjectModuleInput,
};
use seseragi_project::{
    logical_module_id, logical_package_scope, LoadedLocalDocuments, ModuleGraph, ModuleIdentity,
};
use seseragi_runtime::DiagnosticFormat;
use seseragi_syntax::{
    extract_document_comments, ByteRange, DiagnosticArtifact, DiagnosticSeverity,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::local_project::{report_compile_diagnostics, report_load_error};

mod blocks;
mod publish;
mod render;

use blocks::{Block, Mode};

const SYNTHETIC_SPECIFIER: &str = "__documented";

fn validate_target(selected: &str) -> Result<(), String> {
    if !crate::target::DOC_TARGETS.contains(&selected) {
        return Err(format!(
            "doc target `{selected}` is unsupported; expected `node`"
        ));
    }
    Ok(())
}

pub(crate) fn doc(arguments: &[String]) -> Result<i32, String> {
    let invocation = Invocation::parse(arguments)?;
    let root = crate::local_project::containing_package(&invocation.path)
        .unwrap_or_else(|| invocation.path.clone());
    if !root.join("seseragi.toml").is_file() {
        return Err(format!(
            "doc expects a package containing seseragi.toml: {}",
            root.display()
        ));
    }
    if let Err(error) = seseragi_project::read_and_validate_lockfile(&root) {
        crate::local_project::report_lock_error(&error, seseragi_runtime::DiagnosticFormat::Text)?;
        return Ok(2);
    }
    let project = match seseragi_project::load_local_documents(&root) {
        Ok(project) => project,
        Err(error) => {
            report_load_error(&error, DiagnosticFormat::Text)?;
            return Ok(2);
        }
    };
    let base = compile_documents(&project, None)
        .map_err(|error| report_documented_package(&project, &error))?;
    if invocation.test {
        let root_manifest = project
            .packages()
            .package(project.packages().root())
            .expect("root manifest")
            .manifest();
        let target = invocation
            .target
            .as_deref()
            .or_else(|| {
                root_manifest
                    .test
                    .as_ref()
                    .and_then(|test| test.target.as_ref())
                    .map(|value| value.as_str())
            })
            .or_else(|| {
                root_manifest
                    .run
                    .as_ref()
                    .and_then(|run| run.target.as_ref())
                    .map(|value| value.as_str())
            });
        let has_run_block = project.roots().any(|identity| {
            let module = project.module(identity).expect("document root is loaded");
            blocks::extract(&module.source_path().to_string_lossy(), module.source())
                .iter()
                .any(|block| matches!(block.mode, Mode::Run))
        });
        if has_run_block {
            let selected = target.ok_or_else(|| {
                "doc run target is required; pass `--target node` or set test.target/run.target"
                    .to_owned()
            })?;
            validate_target(selected)?;
        }

        let mut passed = 0;
        let mut failed = 0;
        for identity in project.roots() {
            let module = project.module(identity).expect("document root is loaded");
            let blocks = blocks::extract(&module.source_path().to_string_lossy(), module.source());
            for block in blocks {
                let id = format!(
                    "{}::{}#{}",
                    identity.path().as_str(),
                    block.declaration,
                    block.ordinal
                );
                match run_block(&project, &base, identity, &block, target, &root) {
                    Ok(()) => {
                        println!("PASS {id} {}", block.mode.label());
                        passed += 1;
                    }
                    Err(message) => {
                        println!("FAIL {id} {}", block.mode.label());
                        eprintln!("{message}");
                        failed += 1;
                    }
                }
            }
        }
        println!("{passed} passed; {failed} failed");
        if failed != 0 {
            // The documents are not generated, and neither are their warnings.
            // What was not tested still belongs to the result of the tests.
            for identity in project.roots() {
                report_untested_blocks(project.module(identity).expect("document root is loaded"));
            }
            return Ok(1);
        }
    }
    let artifacts = render::generate(&project, &base, invocation.include_private)?;
    publish::publish(&root, &invocation.output, artifacts)?;
    Ok(0)
}

fn report_untested_blocks(module: &seseragi_project::LoadedModule) {
    let path = module.source_path().to_string_lossy();
    for comment in extract_document_comments(path.as_ref(), module.source()).comments {
        for offset in blocks::unknown_kinds(&comment) {
            eprintln!(
                "{}: warning: {}",
                source_location(&path, module.source(), offset),
                blocks::UNKNOWN_KIND
            );
        }
    }
}

fn run_block(
    project: &LoadedLocalDocuments,
    base: &CompiledProject,
    documented: &ModuleIdentity,
    block: &Block,
    target: Option<&str>,
    root: &Path,
) -> Result<(), String> {
    let documented_id = logical_module_id(documented);
    let import = public_import(base, &documented_id)?;
    let prefix = if import.is_empty() {
        String::new()
    } else {
        format!("{import}\n")
    };
    let synthetic = format!(
        "{}::doc/{}/{}",
        logical_package_scope(project.packages().root()),
        documented.path().as_str(),
        block.ordinal
    );
    let compiled = compile_documents(
        project,
        Some(SyntheticInput {
            id: synthetic.clone(),
            documented: documented_id,
            source: format!("{prefix}{}", block.source),
            has_import: !import.is_empty(),
        }),
    );
    match &block.mode {
        Mode::CompileFail { code } => match compiled {
            Ok(_) => Err(format!(
                "{}: documentation block compiled successfully; expected error[{code}]",
                location(project, documented, block, 0)
            )),
            Err(error) => {
                let Some(diagnostics) = synthetic_diagnostics(&error, &synthetic) else {
                    return Err(report_documented_package(project, &error));
                };
                if diagnostics.diagnostics.iter().any(|diagnostic| {
                    diagnostic.code == *code && diagnostic.severity == DiagnosticSeverity::Error
                }) {
                    Ok(())
                } else {
                    Err(render_block_diagnostics(
                        project,
                        documented,
                        block,
                        diagnostics,
                        prefix.len(),
                        Some(code),
                    ))
                }
            }
        },
        Mode::Check => match compiled {
            Ok(_) => Ok(()),
            Err(error) => {
                block_compile_failure(project, documented, block, error, &synthetic, prefix.len())
            }
        },
        Mode::Run => {
            let _target = target.expect("run target was validated before execution");
            let compiled = compiled.map_err(|error| {
                block_compile_failure(project, documented, block, error, &synthetic, prefix.len())
                    .unwrap_err()
            })?;
            let outcome =
                seseragi_runtime::run_document_entry_in_directory(&compiled, &synthetic, root)
                    .map_err(|error| {
                        format!("{}: {error}", location(project, documented, block, 0))
                    })?;
            let expected = block.expected_stdout.as_deref().unwrap_or("");
            if outcome.exit_code != 0 {
                return Err(format!(
                    "{}: run exited with {}\n{}",
                    location(project, documented, block, 0),
                    outcome.exit_code,
                    outcome.stderr
                ));
            }
            if outcome.stdout != expected {
                return Err(format!(
                    "{}: stdout mismatch\n  expected: {:?}\n  actual:   {:?}",
                    location(project, documented, block, 0),
                    expected,
                    outcome.stdout
                ));
            }
            Ok(())
        }
    }
}

struct SyntheticInput {
    id: String,
    documented: String,
    source: String,
    has_import: bool,
}

fn compile_documents(
    project: &LoadedLocalDocuments,
    synthetic: Option<SyntheticInput>,
) -> Result<CompiledProject, ProjectCompileError> {
    let (graph, inputs) = document_inputs(project, synthetic);
    compile_project(graph, inputs)
}

fn document_inputs(
    project: &LoadedLocalDocuments,
    synthetic: Option<SyntheticInput>,
) -> (ModuleGraph<String>, Vec<ProjectModuleInput>) {
    let mut graph = ModuleGraph::new();
    for (identity, _) in project.modules() {
        graph
            .add_module(
                logical_module_id(identity),
                project
                    .graph()
                    .dependencies_for(identity)
                    .expect("loaded graph")
                    .into_iter()
                    .map(|(specifier, dependency)| (specifier, logical_module_id(&dependency))),
            )
            .expect("validated graph");
    }
    if let Some(input) = &synthetic {
        graph
            .add_module(
                input.id.clone(),
                input
                    .has_import
                    .then(|| (SYNTHETIC_SPECIFIER.to_owned(), input.documented.clone())),
            )
            .expect("unique synthetic module");
    }
    let mut inputs = project
        .modules()
        .map(|(identity, module)| {
            ProjectModuleInput::new(
                module.source_path().to_string_lossy(),
                logical_module_id(identity),
                module.source(),
                output_path(identity),
            )
            .with_package_scope(logical_package_scope(identity.package()))
        })
        .collect::<Vec<_>>();
    if let Some(input) = synthetic {
        inputs.push(
            ProjectModuleInput::new(
                format!("<{}>", input.id),
                &input.id,
                input.source,
                format!("dist/doc/{}.js", sanitize(&input.id)),
            )
            .with_package_scope(logical_package_scope(project.packages().root())),
        );
    }
    (graph, inputs)
}

fn public_import(project: &CompiledProject, module: &str) -> Result<String, String> {
    let interface = &project
        .modules
        .get(module)
        .ok_or_else(|| format!("compiled documentation omitted {module}"))?
        .typed_interface;
    let mut names = BTreeSet::new();
    let mut operators = interface
        .operators
        .iter()
        .map(|operator| operator.spelling.clone())
        .collect::<BTreeSet<_>>();
    for export in &interface.exports {
        if export.namespace == "operator" {
            operators.insert(export.name.clone());
        } else {
            names.insert(export.name.clone());
        }
    }
    let mut items = names.into_iter().collect::<Vec<_>>();
    items.extend(
        operators
            .into_iter()
            .map(|operator| format!("operator {operator}")),
    );
    if items.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!(
            "import {{ {} }} from \"{SYNTHETIC_SPECIFIER}\"",
            items.join(", ")
        ))
    }
}

fn synthetic_diagnostics<'a>(
    error: &'a ProjectCompileError,
    module: &str,
) -> Option<&'a DiagnosticArtifact> {
    match error {
        ProjectCompileError::Diagnostics { modules } => modules
            .iter()
            .find(|entry| entry.module == module)
            .map(|entry| &entry.diagnostics),
        ProjectCompileError::Compile {
            module: owner,
            error: LinkedCompileError::Diagnostics(diagnostics),
        } if owner == module => Some(diagnostics),
        _ => None,
    }
}

fn block_compile_failure(
    project: &LoadedLocalDocuments,
    documented: &ModuleIdentity,
    block: &Block,
    error: ProjectCompileError,
    synthetic: &str,
    prefix: usize,
) -> Result<(), String> {
    match synthetic_diagnostics(&error, synthetic) {
        Some(diagnostics) => Err(render_block_diagnostics(
            project,
            documented,
            block,
            diagnostics,
            prefix,
            None,
        )),
        None => Err(report_documented_package(project, &error)),
    }
}

fn render_block_diagnostics(
    project: &LoadedLocalDocuments,
    documented: &ModuleIdentity,
    block: &Block,
    diagnostics: &DiagnosticArtifact,
    prefix: usize,
    expected: Option<&str>,
) -> String {
    let mut rendered = String::new();
    if let Some(code) = expected {
        rendered.push_str(&format!(
            "{}: expected error[{code}] was not produced\n",
            location(project, documented, block, 0)
        ));
    }
    let module = project
        .module(documented)
        .expect("documented module exists");
    let path = module.source_path().to_string_lossy();
    // The block is compiled as its own source, after the import of the module.
    let original = |range: ByteRange| {
        let start = range.start.saturating_sub(prefix);
        let end = range.end.saturating_sub(prefix);
        let start_offset = block.original_offset(start);
        ByteRange {
            start: start_offset,
            end: if end > start {
                block.original_offset(end - 1) + 1
            } else {
                start_offset
            },
        }
    };
    let mut diagnostics = diagnostics.clone();
    let compiled_as = std::mem::replace(&mut diagnostics.source, path.into_owned());
    for diagnostic in &mut diagnostics.diagnostics {
        diagnostic.primary = original(diagnostic.primary);
        for related in &mut diagnostic.related {
            if related
                .source
                .as_ref()
                .is_none_or(|source| *source == compiled_as)
            {
                related.source = None;
                related.primary = original(related.primary);
            }
        }
    }
    rendered.push_str(&crate::diagnostics::render_text(
        &diagnostics,
        module.source(),
    ));
    rendered.trim_end().to_owned()
}

fn location(
    project: &LoadedLocalDocuments,
    documented: &ModuleIdentity,
    block: &Block,
    offset: usize,
) -> String {
    let module = project
        .module(documented)
        .expect("documented module exists");
    let byte = block.original_offset(offset).min(module.source().len());
    source_location(
        &module.source_path().to_string_lossy(),
        module.source(),
        byte,
    )
}

fn source_location(path: &str, source: &str, offset: usize) -> String {
    let location = seseragi_source::LineIndex::new(source).locate(offset);
    format!("{path}:{}:{}", location.line, location.column)
}

/// Reports an error in the documented package itself. Its diagnostics are
/// printed as `seseragi run` prints them; any other error is returned as the
/// message of the command.
fn report_documented_package(
    project: &LoadedLocalDocuments,
    error: &ProjectCompileError,
) -> String {
    let source = |module: &str| {
        project
            .modules()
            .find(|(identity, _)| logical_module_id(identity) == module)
            .map(|(_, module)| module.source())
    };
    match report_compile_diagnostics(error, source, DiagnosticFormat::Text) {
        Ok(true) => crate::REPORTED.to_owned(),
        Ok(false) => format!("documentation compiler rejected package: {error}"),
        Err(message) => message,
    }
}

fn output_path(identity: &ModuleIdentity) -> String {
    format!(
        "dist/packages/{}/{}/{}.js",
        identity.package().name().as_str(),
        identity.package().version(),
        identity.path().as_str()
    )
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '_'
            }
        })
        .collect()
}

struct Invocation {
    path: PathBuf,
    test: bool,
    include_private: bool,
    target: Option<String>,
    /// Package-relative output directory (12.19); `dist/doc` by default.
    output: PathBuf,
}

impl Invocation {
    fn parse(arguments: &[String]) -> Result<Self, String> {
        let mut result = Self {
            path: PathBuf::from("."),
            test: false,
            include_private: false,
            target: None,
            output: PathBuf::from("dist/doc"),
        };
        let mut saw_output = false;
        let mut saw_path = false;
        let mut index = 0;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--test" => {
                    if result.test {
                        return Err(format!("{} may only be specified once", arguments[index]));
                    }
                    result.test = true;
                    index += 1;
                }
                "--include-private" => {
                    if result.include_private {
                        return Err(format!("{} may only be specified once", arguments[index]));
                    }
                    result.include_private = true;
                    index += 1;
                }
                "--target" => {
                    if result.target.is_some() {
                        return Err(format!("{} may only be specified once", arguments[index]));
                    }
                    result.target = Some(
                        arguments
                            .get(index + 1)
                            .ok_or_else(|| "--target requires a value".to_owned())?
                            .clone(),
                    );
                    index += 2;
                }
                "--output" => {
                    if saw_output {
                        return Err("--output may only be specified once".to_owned());
                    }
                    saw_output = true;
                    let value = arguments
                        .get(index + 1)
                        .ok_or_else(|| "--output requires a directory".to_owned())?;
                    result.output = package_relative_output(value)?;
                    index += 2;
                }
                value if value.starts_with('-') => {
                    return Err(format!("unknown doc option `{value}`"));
                }
                value if !saw_path => {
                    result.path = PathBuf::from(value);
                    saw_path = true;
                    index += 1;
                }
                value => return Err(format!("unexpected doc argument `{value}`")),
            }
        }
        if let Some(target) = result.target.as_deref() {
            validate_target(target)?;
        }
        Ok(result)
    }
}

/// `--output` is a directory inside the package: an absolute path, a `..`
/// segment and the package root itself are rejected; `.` segments are
/// dropped (12.19).
fn package_relative_output(value: &str) -> Result<PathBuf, String> {
    let mut output = PathBuf::new();
    for part in Path::new(value).components() {
        match part {
            std::path::Component::Normal(name) => output.push(name),
            std::path::Component::CurDir => {}
            _ => {
                return Err(format!(
                    "--output must be a directory inside the package without `..` segments: {value}"
                ))
            }
        }
    }
    if output.as_os_str().is_empty() {
        return Err("--output must name a directory below the package root".to_owned());
    }
    Ok(output)
}
