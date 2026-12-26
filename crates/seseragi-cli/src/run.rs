use std::path::{Path, PathBuf};

use seseragi_driver::{compile_module, CompileInput};
use seseragi_project::{select_project_target, ProjectCommand, ProjectTarget};
use seseragi_runtime::{DiagnosticFormat, ProcessRunOptions, ProcessSignalMode, RandomSeed};

use crate::diagnostics::{render_diagnostics, DiagnosticDocument};
use crate::target::Target;

mod package;

pub(crate) fn run(arguments: &[String]) -> Result<i32, String> {
    let invocation = Invocation::parse(arguments)?;
    crate::local_project::reject_other_file(&invocation.path, ProjectCommand::Run)?;
    if invocation.target == Some(Target::Native) {
        return crate::lock::stale_status(invocation.locked, run_native(&invocation));
    }
    // A program WASM library has no `main` to run; say so before compiling.
    if invocation.target == Some(Target::Project(ProjectTarget::Wasm))
        || crate::build::wasm_package(
            &invocation.path,
            invocation.target.and_then(Target::project),
        )?
        .is_some()
    {
        return Err(
            seseragi_project::TargetSelectionError::UnsupportedCommandTarget {
                command: ProjectCommand::Run,
                target: ProjectTarget::Wasm,
            }
            .to_string(),
        );
    }
    if invocation.locked && !crate::lock::is_current(&invocation.path)? {
        return Ok(1);
    }
    crate::lock::stale_status(invocation.locked, run_path(&invocation))
}

fn run_native(invocation: &Invocation) -> Result<i32, String> {
    if invocation.signal_mode.is_some()
        || invocation.shutdown_grace_ms.is_some()
        || invocation.hash_seed.is_some()
        || invocation.diagnostic_format == Some(DiagnosticFormat::Json)
        || invocation.deny_warnings
    {
        return Err(
            "native run does not support process runtime options, JSON diagnostics or --deny-warnings".into(),
        );
    }
    if invocation.locked && !crate::lock::is_current(&invocation.path)? {
        return Ok(1);
    }
    seseragi_runtime::hold_interrupts();
    let output = tempfile::Builder::new()
        .prefix("seseragi-native-run-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let built = crate::experimental::build_native(
        &invocation.path,
        output.path(),
        ProjectCommand::Run,
        invocation.profile,
    );
    if let Some(code) = seseragi_runtime::interrupted() {
        return Ok(code);
    }
    built?;
    let mut command =
        std::process::Command::new(output.path().join(crate::experimental::output::EXECUTABLE));
    // A package runs in its directory, which is also its application root,
    // as on the TypeScript targets.
    if let Some(package) = crate::local_project::containing_package(&invocation.path)
        .or_else(|| invocation.path.is_dir().then(|| invocation.path.clone()))
    {
        let package = std::path::absolute(&package)
            .map_err(|error| format!("failed to resolve application working directory: {error}"))?;
        command
            .current_dir(&package)
            .env("SESERAGI_APPLICATION_ROOT", &package);
    }
    let random_seed = if let Some(seed) = invocation.random_seed {
        seed
    } else if let Some(package) = crate::local_project::containing_package(&invocation.path) {
        let source = std::fs::read_to_string(package.join("seseragi.toml"))
            .map_err(|error| error.to_string())?;
        let manifest =
            seseragi_project::parse_manifest(&source).map_err(|error| error.to_string())?;
        match manifest
            .run
            .map(|run| run.random_seed)
            .unwrap_or(seseragi_project::RunSeed::Entropy)
        {
            seseragi_project::RunSeed::Entropy => RandomSeed::Entropy,
            seseragi_project::RunSeed::Fixed(seed) => RandomSeed::Fixed(seed),
        }
    } else {
        RandomSeed::Entropy
    };
    match random_seed {
        RandomSeed::Fixed(seed) => command.env("SESERAGI_RANDOM_SEED", seed.to_string()),
        RandomSeed::Entropy => command.env_remove("SESERAGI_RANDOM_SEED"),
    };
    command.args(&invocation.program_arguments);
    let status = match seseragi_runtime::run_program(&mut command)
        .map_err(|error| format!("could not run native program: {error}"))?
    {
        Ok(code) => return Ok(code),
        Err(status) => status,
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        Ok(128 + status.signal().unwrap_or(1))
    }
    #[cfg(not(unix))]
    Ok(1)
}

fn run_path(invocation: &Invocation) -> Result<i32, String> {
    if let Some(package) = crate::local_project::containing_package(&invocation.path) {
        package::run_package(&package, invocation)
    } else if invocation.path.is_dir() {
        package::run_package(&invocation.path, invocation)
    } else {
        run_file(invocation)
    }
}

fn run_file(invocation: &Invocation) -> Result<i32, String> {
    let path = &invocation.path;
    if path.extension().and_then(|extension| extension.to_str()) != Some("ssrg") {
        return Err("run expects a .ssrg source file".to_owned());
    }
    select_project_target(ProjectCommand::Run, invocation.target(), None, None)
        .map_err(|error| error.to_string())?;
    let source = seseragi_source::read_source(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let source_name = path.to_string_lossy();
    let format = invocation.diagnostic_format();
    let compiled = match compile_module(
        CompileInput::new(&source_name, "single-file/main", &source)
            .with_profile(invocation.profile.unwrap_or_default()),
    ) {
        Ok(compiled) => compiled,
        Err(diagnostics) => {
            eprint!(
                "{}",
                render_diagnostics(
                    format,
                    &[DiagnosticDocument {
                        path: &source_name,
                        source: &source,
                        artifact: &diagnostics,
                    }],
                )?
            );
            return Ok(2);
        }
    };
    crate::local_project::validate_file_target(&source_name, &source, ProjectTarget::Process)?;
    let preflight = seseragi_runtime::validate_main_process_entry(&compiled);
    if let Err(seseragi_runtime::RunError::InvalidEntry(message)) = &preflight {
        if format == DiagnosticFormat::Json {
            let mut artifact = compiled.diagnostics.clone();
            let primary = seseragi_syntax::ByteRange { start: 0, end: 0 };
            artifact.diagnostics.push(seseragi_syntax::Diagnostic {
                id: "entry.invalid:0".to_owned(),
                code: "SES-K0001".to_owned(),
                severity: seseragi_syntax::DiagnosticSeverity::Error,
                message_key: "entry.invalid".to_owned(),
                primary,
                related: vec![seseragi_syntax::RelatedDiagnostic {
                    source: None,
                    message: message.clone(),
                    primary,
                }],
                fixes: Vec::new(),
                type_difference: None,
                inference_conflict: None,
            });
            eprint!(
                "{}",
                render_diagnostics(
                    format,
                    &[DiagnosticDocument {
                        path: &source_name,
                        source: &source,
                        artifact: &artifact,
                    }],
                )?
            );
            return Ok(2);
        }
    }
    if !compiled.diagnostics.diagnostics.is_empty() {
        eprint!(
            "{}",
            render_diagnostics(
                format,
                &[DiagnosticDocument {
                    path: &source_name,
                    source: &source,
                    artifact: &compiled.diagnostics,
                }],
            )?
        );
    }
    preflight.map_err(|error| error.to_string())?;
    if invocation.deny_warnings
        && crate::local_project::has_warning(std::iter::once(&compiled.diagnostics))
    {
        return Ok(1);
    }
    let options = invocation.apply(ProcessRunOptions::default())?;
    let source_context = seseragi_runtime::SourceFileContext::new(path)?;
    seseragi_runtime::run_main_with_source_context(&compiled, options, &source_context)
        .map(|outcome| outcome.exit_code)
        .map_err(|error| error.to_string())
}

pub(super) struct Invocation {
    path: PathBuf,
    target: Option<Target>,
    profile: Option<seseragi_project::BuildProfile>,
    show_internals: bool,
    diagnostic_format: Option<DiagnosticFormat>,
    /// `--deny-warnings`: a Warning stops the run with exit 1 before the
    /// program starts; the diagnostic keeps its severity and code (12.13).
    pub(super) deny_warnings: bool,
    /// `--locked`: a missing or stale lockfile exits with status 1 (12.19).
    locked: bool,
    signal_mode: Option<ProcessSignalMode>,
    shutdown_grace_ms: Option<u64>,
    hash_seed: Option<RandomSeed>,
    random_seed: Option<RandomSeed>,
    /// Everything after `--`, passed to the program unread.
    program_arguments: Vec<String>,
}

impl Invocation {
    fn parse(arguments: &[String]) -> Result<Self, String> {
        let mut invocation = Self {
            path: PathBuf::new(),
            target: None,
            profile: None,
            diagnostic_format: None,
            deny_warnings: false,
            locked: false,
            show_internals: false,
            signal_mode: None,
            shutdown_grace_ms: None,
            hash_seed: None,
            random_seed: None,
            program_arguments: Vec::new(),
        };
        let mut saw_path = false;
        let mut index = 0;
        while index < arguments.len() {
            let argument = &arguments[index];
            let value = |flag: &str| -> Result<&str, String> {
                arguments
                    .get(index + 1)
                    .map(String::as_str)
                    .ok_or_else(|| format!("{flag} requires a value"))
            };
            let consumed = match argument.as_str() {
                "--" => {
                    invocation.program_arguments = arguments[index + 1..].to_vec();
                    break;
                }
                "--profile" => {
                    set_once(
                        &mut invocation.profile,
                        seseragi_project::BuildProfile::parse(value("--profile")?)?,
                        "--profile",
                    )?;
                    2
                }
                "--target" => {
                    set_once(
                        &mut invocation.target,
                        Target::parse(value("--target")?)?,
                        "--target",
                    )?;
                    2
                }
                "--show-internals" => {
                    if invocation.show_internals {
                        return Err("--show-internals cannot be repeated".to_owned());
                    }
                    invocation.show_internals = true;
                    1
                }
                "--diagnostic-format" => {
                    let format = match value("--diagnostic-format")? {
                        "text" => DiagnosticFormat::Text,
                        "json" => DiagnosticFormat::Json,
                        _ => return Err("--diagnostic-format expects `text` or `json`".to_owned()),
                    };
                    set_once(
                        &mut invocation.diagnostic_format,
                        format,
                        "--diagnostic-format",
                    )?;
                    2
                }
                "--deny-warnings" => {
                    if invocation.deny_warnings {
                        return Err("--deny-warnings may only be specified once".to_owned());
                    }
                    invocation.deny_warnings = true;
                    1
                }
                "--locked" => {
                    if invocation.locked {
                        return Err("--locked may only be specified once".to_owned());
                    }
                    invocation.locked = true;
                    1
                }
                "--signal-mode" => {
                    let mode = match value("--signal-mode")? {
                        "cancel" => ProcessSignalMode::Cancel,
                        "forward" => ProcessSignalMode::Forward,
                        _ => return Err("--signal-mode expects `cancel` or `forward`".to_owned()),
                    };
                    set_once(&mut invocation.signal_mode, mode, "--signal-mode")?;
                    2
                }
                "--shutdown-grace-ms" => {
                    let grace = value("--shutdown-grace-ms")?.parse::<u64>().map_err(|_| {
                        "--shutdown-grace-ms expects a non-negative integer".to_owned()
                    })?;
                    set_once(
                        &mut invocation.shutdown_grace_ms,
                        grace,
                        "--shutdown-grace-ms",
                    )?;
                    2
                }
                "--hash-seed" => {
                    let seed = parse_seed(value("--hash-seed")?, "--hash-seed")?;
                    set_once(&mut invocation.hash_seed, seed, "--hash-seed")?;
                    2
                }
                "--random-seed" => {
                    let seed = parse_seed(value("--random-seed")?, "--random-seed")?;
                    set_once(&mut invocation.random_seed, seed, "--random-seed")?;
                    2
                }
                value if value.starts_with('-') => {
                    return Err(format!("unknown run option `{value}`"));
                }
                value if !saw_path => {
                    invocation.path = Path::new(value).to_owned();
                    saw_path = true;
                    1
                }
                value => return Err(format!("unexpected run argument `{value}`")),
            };
            index += consumed;
        }
        if !saw_path {
            return Err("run requires a source file or package path".to_owned());
        }
        if invocation.signal_mode == Some(ProcessSignalMode::Forward)
            && invocation.shutdown_grace_ms.is_some()
        {
            return Err("--shutdown-grace-ms is only valid with --signal-mode cancel".to_owned());
        }
        Ok(invocation)
    }

    pub(super) fn target(&self) -> Option<ProjectTarget> {
        self.target.and_then(Target::project)
    }

    pub(super) fn diagnostic_format(&self) -> DiagnosticFormat {
        self.diagnostic_format.unwrap_or(DiagnosticFormat::Text)
    }

    pub(super) fn apply(
        &self,
        mut options: ProcessRunOptions,
    ) -> Result<ProcessRunOptions, String> {
        if let Some(mode) = self.signal_mode {
            options.signal_mode = mode;
        }
        if let Some(grace) = self.shutdown_grace_ms {
            if options.signal_mode == ProcessSignalMode::Forward {
                return Err(
                    "--shutdown-grace-ms is only valid when the effective signal mode is cancel"
                        .to_owned(),
                );
            }
            options.shutdown_grace_ms = grace;
        }
        if let Some(seed) = self.hash_seed {
            options.hash_seed = seed;
        }
        if let Some(seed) = self.random_seed {
            options.random_seed = seed;
        }
        options.show_internals = self.show_internals;
        options.diagnostic_format = self.diagnostic_format();
        options.arguments = self.program_arguments.clone();
        Ok(options)
    }
}

fn parse_seed(value: &str, flag: &str) -> Result<RandomSeed, String> {
    if value == "entropy" {
        Ok(RandomSeed::Entropy)
    } else {
        value
            .parse::<i64>()
            .map(RandomSeed::Fixed)
            .map_err(|_| format!("{flag} expects `entropy` or a signed 64-bit integer"))
    }
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{flag} may only be specified once"));
    }
    *slot = Some(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_options_on_both_sides_of_the_path() {
        let invocation = Invocation::parse(&[
            "--target".to_owned(),
            "process".to_owned(),
            "app.ssrg".to_owned(),
            "--diagnostic-format".to_owned(),
            "json".to_owned(),
            "--signal-mode".to_owned(),
            "cancel".to_owned(),
            "--shutdown-grace-ms".to_owned(),
            "0".to_owned(),
            "--hash-seed".to_owned(),
            "-7".to_owned(),
            "--random-seed".to_owned(),
            "entropy".to_owned(),
        ])
        .unwrap();
        let options = invocation.apply(ProcessRunOptions::default()).unwrap();

        assert_eq!(invocation.target(), Some(ProjectTarget::Process));
        assert_eq!(options.diagnostic_format, DiagnosticFormat::Json);
        assert_eq!(options.signal_mode, ProcessSignalMode::Cancel);
        assert_eq!(options.shutdown_grace_ms, 0);
        assert_eq!(options.hash_seed, RandomSeed::Fixed(-7));
        assert_eq!(options.random_seed, RandomSeed::Entropy);
    }

    #[test]
    fn passes_arguments_after_the_separator_to_the_program_unread() {
        let invocation = Invocation::parse(
            &[
                ".",
                "--target",
                "native",
                "--",
                "Alice",
                "--help",
                "--show-internals",
                "--target",
                "--",
            ]
            .map(str::to_owned),
        )
        .unwrap();
        let options = invocation.apply(ProcessRunOptions::default()).unwrap();

        assert_eq!(invocation.target, Some(Target::Native));
        assert!(!options.show_internals);
        assert_eq!(
            options.arguments,
            ["Alice", "--help", "--show-internals", "--target", "--"]
        );
        assert!(Invocation::parse(&["--".to_owned(), "app.ssrg".to_owned()]).is_err());
    }

    #[test]
    fn rejects_unknown_duplicate_and_incompatible_options() {
        for arguments in [
            vec!["app.ssrg", "--unknown"],
            vec!["app.ssrg", "--show-internals", "--show-internals"],
            vec!["app.ssrg", "--target", "process", "--target", "process"],
            vec!["app.ssrg", "--diagnostic-format", "human"],
            vec![
                "app.ssrg",
                "--signal-mode",
                "forward",
                "--shutdown-grace-ms",
                "1",
            ],
        ] {
            let arguments = arguments.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert!(Invocation::parse(&arguments).is_err());
        }
    }
}
