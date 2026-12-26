use std::fs;
use std::path::Path;

/// The code of a missing or stale lockfile.
const STALE: &str = "SES-K0102";

pub(crate) fn lock(arguments: &[String]) -> Result<i32, String> {
    let path = match arguments {
        [command] if command == "update" => Path::new("."),
        [command, path] if command == "update" => Path::new(path),
        _ => return Err("lock requires `update` and an optional package path".to_owned()),
    };
    let lockfile = match seseragi_project::generate_lockfile(path) {
        Ok(lockfile) => {
            // The targets below skip what they cannot compile. A broken
            // provider artifact breaks all of them (spec 15.11).
            if let Ok(project) = seseragi_project::load_local_project(path) {
                crate::provider_artifacts::read(&project)?;
            }
            with_providers(path, lockfile)
        }
        Err(error) => {
            crate::local_project::report_lock_error(
                &error,
                seseragi_runtime::DiagnosticFormat::Text,
            )?;
            return Ok(2);
        }
    };
    write(path, &lockfile)?;
    println!("Updated {}", path.join("seseragi.lock").display());
    Ok(0)
}

/// `--locked` (12.19): whether the lockfile of the package around `path` is
/// current. A missing or stale one is reported and never updated, and the
/// command exits with status 1. A build always checks the lockfile; this
/// check runs before it, so that the outcome has a status of its own.
pub(crate) fn is_current(path: &Path) -> Result<bool, String> {
    let package = crate::local_project::containing_package(path)
        .or_else(|| path.is_dir().then(|| path.to_owned()))
        .ok_or("--locked requires a package")?;
    match seseragi_project::read_and_validate_lockfile(&package) {
        Ok(_) => Ok(true),
        Err(error) if error.code() == STALE => {
            eprintln!("seseragi: {STALE}: {error}");
            Ok(false)
        }
        // The build reports this one at its position in the manifest.
        Err(error) if error.diagnostics().is_some() => Ok(true),
        Err(error) => Err(format!("{}: {error}", error.code())),
    }
}

/// With `--locked`, turns a stale provider selection, which only compiling
/// finds, into exit status 1. Nothing is written before that check.
pub(crate) fn stale_status(locked: bool, outcome: Result<i32, String>) -> Result<i32, String> {
    match outcome {
        Err(error) if locked && error.starts_with(STALE) => {
            eprintln!("seseragi: {error}");
            Ok(1)
        }
        outcome => outcome,
    }
}

pub(crate) fn resolved_lockfile(path: &Path) -> Result<seseragi_project::Lockfile, String> {
    seseragi_project::generate_lockfile(path)
        .map(|lockfile| with_providers(path, lockfile))
        .map_err(|error| format!("{}: {error}", error.code()))
}

/// Adds the providers that each target selects.
fn with_providers(
    path: &Path,
    mut lockfile: seseragi_project::Lockfile,
) -> seseragi_project::Lockfile {
    let mut baseline = None;
    for target in seseragi_project::ProjectTarget::ALL {
        match crate::local_project::compile_path_unlocked(
            path,
            seseragi_project::ProjectCommand::Build,
            Some(target),
            seseragi_runtime::DiagnosticFormat::Text,
            &lockfile.packages,
            &mut baseline,
        ) {
            Ok(crate::local_project::LocalProjectCompilation::Compiled(compiled)) => {
                lockfile.providers.extend(
                    compiled
                        .compiled
                        .compiled
                        .provider_resolution
                        .as_ref()
                        .map(|resolution| resolution.lock.project_lock_selections())
                        .unwrap_or_default(),
                );
            }
            Ok(crate::local_project::LocalProjectCompilation::Diagnostics) => break,
            Err(_) => {}
        }
    }
    // The native target is not a project target of `run.target`, but a
    // package built for it locks its selection too (spec 15.62).
    lockfile.providers.extend(
        crate::experimental::native_providers::package_lock_selections(
            path,
            &lockfile.packages,
            baseline.as_ref(),
        )
        .unwrap_or_default(),
    );
    lockfile
}

pub(crate) fn write(path: &Path, lockfile: &seseragi_project::Lockfile) -> Result<(), String> {
    let output = seseragi_project::write_lockfile(&lockfile);
    let destination = path.join("seseragi.lock");
    fs::write(&destination, output)
        .map_err(|error| format!("failed to write {}: {error}", destination.display()))?;
    Ok(())
}
