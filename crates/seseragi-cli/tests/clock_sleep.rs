#[path = "../../test-support/native_cache.rs"]
mod native_cache;

#[allow(dead_code)]
#[path = "support/runtime_diagnostics.rs"]
mod diagnostics;

use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "seseragi-native-clock-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OwnedChild {
    child: Child,
    stdout: PathBuf,
    stderr: PathBuf,
}
impl OwnedChild {
    fn start(command: &mut Command, directory: &Path) -> Self {
        native_cache::configure(command);
        let stdout = directory.join("stdout");
        let stderr = directory.join("stderr");
        command
            .stdout(Stdio::from(File::create(&stdout).unwrap()))
            .stderr(Stdio::from(File::create(&stderr).unwrap()));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        Self {
            child: command.spawn().unwrap(),
            stdout,
            stderr,
        }
    }
    fn wait(&mut self, timeout: Duration) -> Output {
        let deadline = Instant::now() + timeout;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "deadline for owned PID {}\n{}",
                self.child.id(),
                fs::read_to_string(&self.stderr).unwrap()
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        self.child.wait().unwrap();
        Output {
            status,
            stdout: fs::read(&self.stdout).unwrap(),
            stderr: fs::read(&self.stderr).unwrap(),
        }
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            #[cfg(unix)]
            unsafe {
                unsafe extern "C" {
                    fn kill(pid: i32, signal: i32) -> i32;
                }
                // Only this still-live child's dedicated process group.
                kill(-(self.child.id() as i32), 15);
                // Do not reap the group leader during the grace interval. Its
                // reserved PID prevents group-ID reuse before the final kill;
                // compiler descendants may outlive a terminated parent.
                std::thread::sleep(Duration::from_secs(2));
                kill(-(self.child.id() as i32), 9);
            }
            #[cfg(windows)]
            {
                if let Ok(mut terminator) = Command::new("taskkill")
                    .args(["/F", "/T", "/PID", &self.child.id().to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    let until = Instant::now() + Duration::from_secs(5);
                    while Instant::now() < until {
                        if terminator.try_wait().ok().flatten().is_some() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    let _ = terminator.kill();
                    let _ = terminator.wait();
                }
            }
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
fn successful(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
fn bounded(command: &mut Command, directory: &Path) -> Output {
    OwnedChild::start(command, directory).wait(Duration::from_secs(120))
}
fn runtime(name: &str, directory: &Path) -> PathBuf {
    let output = successful(bounded(
        Command::new(if cfg!(windows) { "where" } else { "which" }).arg(name),
        directory,
    ));
    PathBuf::from(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
}

fn root() -> PathBuf {
    // Node24 cannot open script entries through Windows verbatim paths from
    // fs::canonicalize. Cargo's manifest path is absolute; use lexical parents.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repository root above the crate")
        .to_path_buf()
}

fn check_raw_strict(
    text: &str,
    profile: &str,
    value: seseragi_driver::BuildProfile,
    output: &Path,
    scratch: &Path,
) {
    let raw = seseragi_driver::compile_module(
        seseragi_driver::CompileInput::new("native-clock.ssrg", "proof/native-clock", text)
            .with_profile(value),
    )
    .unwrap();
    fs::write(output.join("raw.ts"), raw.generated.typescript).unwrap();
    let mut files = vec![output.join("raw.ts")];
    if profile == "development" {
        files.push(output.join("entry.ts"));
    }
    let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"skipLibCheck":false,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],"baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2023","DOM","DOM.Iterable"],"allowImportingTsExtensions":true},"files":files});
    fs::write(
        output.join("tsconfig.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    successful(bounded(
        Command::new(runtime("node", scratch))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(output.join("tsconfig.json")),
        scratch,
    ));
}

fn standalone_ts_package(source: &Path, scratch: &Path) -> PathBuf {
    // Native accepts the original standalone file with an explicit binding.
    // The ordinary TS process entry requires a resolved package provider.
    // Keep the body bytes, while deliberately using a different module identity.
    let package = scratch.join("ts-process-package");
    fs::create_dir(&package).unwrap();
    fs::create_dir(package.join("src")).unwrap();
    fs::write(package.join("src/main.ssrg"), fs::read(source).unwrap()).unwrap();
    fs::write(
        package.join("seseragi.toml"),
        concat!(
            "[package]\n",
            "name = \"acceptance/standalone-clock-oracle\"\n",
            "version = \"0.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n",
            "[run]\n",
            "entry = \"main\"\n",
            "target = \"process\"\n",
        ),
    )
    .unwrap();
    lock(&package, scratch);
    let parsed = seseragi_project::read_and_validate_lockfile(&package).unwrap();
    assert!(parsed
        .providers
        .iter()
        .any(|provider| provider.service == "std/clock::Clock"
            && provider.target == "bun-process"
            && provider.provider == "seseragi/runtime-bun#clock"));
    assert!(!parsed
        .providers
        .iter()
        .any(|provider| provider.provider == "seseragi/runtime-native#clock-sleep"));
    package
}

fn build_programs(
    source: &Path,
    project: bool,
    scratch: &Path,
) -> Vec<(String, PathBuf, Option<PathBuf>, bool)> {
    build_programs_with_provider(source, project, scratch, PROVIDER)
}

fn build_programs_with_provider(
    source: &Path,
    project: bool,
    scratch: &Path,
    provider: &str,
) -> Vec<(String, PathBuf, Option<PathBuf>, bool)> {
    let native = scratch.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&source)
            .args(["--entry", "main", "--provider", provider, "--out-dir"])
            .arg(&native),
        &scratch,
    ));
    let mut programs = vec![(
        "native".to_owned(),
        native.join(format!("program{}", std::env::consts::EXE_SUFFIX)),
        None,
        true,
    )];
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(native.join("rust-backend.json")).unwrap()).unwrap();
    let uses_clock = clock_receipt(&metadata).is_some();
    let ts_package = (!project && uses_clock).then(|| standalone_ts_package(source, scratch));
    let ts_input = ts_package.as_deref().unwrap_or(source);
    let frozen = ts_package.as_ref().map(|package| {
        ["seseragi.toml", "seseragi.lock", "src/main.ssrg"]
            .map(|name| (package.join(name), fs::read(package.join(name)).unwrap()))
    });
    for (profile, value) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let output = scratch.join(profile);
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("build")
                .arg(ts_input)
                .args(["--target", "process", "--profile", profile, "--out-dir"])
                .arg(&output),
            &scratch,
        ));
        if project {
            let loaded = seseragi_project::load_local_project(&source).unwrap();
            let compiled =
                seseragi_driver::compile_local_project_with_profile(&loaded, Some(value)).unwrap();
            assert_eq!(compiled.compiled.modules.len(), 2);
            let raw = output.join("raw");
            fs::create_dir(&raw).unwrap();
            let mut files = Vec::new();
            for module in compiled.compiled.modules.values() {
                let relative = Path::new(&module.generated.metadata.outputs.typescript);
                assert!(
                    !relative.is_absolute()
                        && !relative
                            .components()
                            .any(|c| c == std::path::Component::ParentDir)
                );
                let file = raw.join(relative);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, &module.generated.typescript).unwrap();
                files.push(file);
            }
            if profile == "development" {
                assert!(output.join("entry.ts").is_file());
                files.push(output.join("entry.ts"));
            }
            let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"skipLibCheck":false,"allowImportingTsExtensions":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],"baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2023","DOM","DOM.Iterable"]},"files":files});
            fs::write(
                output.join("project-raw.json"),
                serde_json::to_vec(&config).unwrap(),
            )
            .unwrap();
            successful(bounded(
                Command::new(runtime("node", &scratch))
                    .arg(root().join("node_modules/typescript/bin/tsc"))
                    .arg("--project")
                    .arg(output.join("project-raw.json")),
                &scratch,
            ));
        } else {
            check_raw_strict(
                &fs::read_to_string(&source).unwrap(),
                profile,
                value,
                &output,
                &scratch,
            );
        }
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(output.join("artifact-manifest.json")).unwrap())
                .unwrap();
        let entry = output.join(manifest["entry"].as_str().unwrap());
        for engine in ["bun", "node"] {
            programs.push((
                format!("{profile}-{engine}"),
                runtime(engine, &scratch),
                Some(entry.clone()),
                false,
            ));
        }
    }
    if let Some(frozen) = frozen {
        for (file, bytes) in frozen {
            assert_eq!(fs::read(&file).unwrap(), bytes, "{}", file.display());
        }
        assert_eq!(
            fs::read(ts_input.join("src/main.ssrg")).unwrap(),
            fs::read(source).unwrap()
        );
    }
    assert_eq!(programs.len(), 5);
    programs
}

const PROVIDER: &str = "std/clock::Clock=seseragi/runtime-native#clock-sleep";
const CLOCK_PROVIDER: &str = "std/clock::Clock=seseragi/runtime-native#clock";
const ORIGINAL: &str =
    include_str!("../../../examples/spec/fixtures/rust-backend/filesystem-delayed-transform.ssrg");
const OLD: &[u8] = b"old output survives a pending/cancelled/failed transform";
const INPUT: &[u8] = "初期値\n42\n".as_bytes();
const CREATED: &str = "created\n";
const ACQUIRED: &str = "acquired\npending\n";
const RELEASED: &str = "release-start\nreleased\n";

#[test]
fn duration_operations_match_original_raw_strict_ts_bun_node_and_native() {
    compare_clock_fixture("clock-duration", PROVIDER, false);
}

#[test]
fn duration_between_matches_ts_and_native_on_every_edge() {
    compare_clock_fixture("clock-duration-between", CLOCK_PROVIDER, false);
}

#[test]
fn duration_projection_matches_ts_at_and_above_the_safe_int_boundary() {
    compare_clock_fixture("clock-duration-projection", PROVIDER, true);
}

#[test]
fn clock_now_keeps_saved_cold_replay_and_finalizers_on_all_targets() {
    compare_clock_fixture("clock-now", CLOCK_PROVIDER, false);
}

#[test]
fn clock_now_evaluates_the_unit_argument_before_constructing_the_cold_effect() {
    compare_clock_fixture("clock-now-unit-defect", CLOCK_PROVIDER, true);
}

fn compare_clock_fixture(name: &str, provider: &str, defect: bool) {
    let scratch = Scratch::new();
    let source = scratch.0.join("main.ssrg");
    let original =
        fs::read(root().join(format!("examples/spec/fixtures/rust-backend/{name}.ssrg"))).unwrap();
    fs::write(&source, &original).unwrap();
    let expected =
        fs::read(root().join(format!("examples/spec/fixtures/rust-backend/{name}.stdout")))
            .unwrap();
    let programs = build_programs_with_provider(&source, false, &scratch.0, provider);
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(scratch.0.join("native/rust-backend.json")).unwrap())
            .unwrap();
    if provider != CLOCK_PROVIDER {
        assert!(clock_receipt(&metadata).is_none());
    } else {
        let clock = clock_receipt(&metadata).unwrap();
        assert_eq!(clock["provider"], "seseragi/runtime-native#clock");
        assert_eq!(clock["selection"], "command-line");
        assert_eq!(
            clock["supportedOperations"],
            serde_json::json!(["std/clock::Clock#now", "std/clock::Clock#sleep"])
        );
    }
    let mut failures = Vec::new();
    let mut expected_defect = None;
    for (label, executable, argument, native) in programs {
        let directory = scratch.0.join(format!("run-{label}"));
        fs::create_dir(&directory).unwrap();
        let mut command = Command::new(executable);
        command.current_dir(&directory).env("PATH", "");
        if let Some(argument) = argument {
            command.arg(argument);
        }
        if native {
            command.env("SESERAGI_NATIVE_METRICS", "1");
        }
        let result = bounded(&mut command, &directory);
        let expected_exit = if defect { 70 } else { 0 };
        if result.status.code() != Some(expected_exit) || result.stdout != expected {
            failures.push(format!("{}: {result:?}", directory.display()));
        }
        if native {
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(stderr.contains("managed-live=0"), "{name}: {stderr}");
            if defect {
                assert!(
                    stderr.contains("Seseragi Defect: Seseragi Int overflow"),
                    "{name}: {stderr}"
                );
                let diagnostic = diagnostics::ts_defect_from_native(&result.stderr);
                expected_defect = Some(if provider == CLOCK_PROVIDER {
                    let positioned = diagnostic.strip_prefix("main.ssrg:").unwrap();
                    format!("src/main.ssrg:{positioned}")
                } else {
                    diagnostic
                });
            }
            if provider == CLOCK_PROVIDER {
                assert!(stderr.contains("timers-live=0"), "{stderr}");
            }
        } else if defect {
            assert_eq!(
                String::from_utf8_lossy(&result.stderr),
                *expected_defect.as_ref().unwrap(),
                "{name}"
            );
        } else {
            assert!(result.stderr.is_empty(), "{name}: {result:?}");
        }
    }
    assert_eq!(fs::read(source).unwrap(), original);
    assert!(failures.is_empty(), "{name}: {}", failures.join("\n"));
}

#[test]
fn effect_control_concurrency_and_websocket_functions_are_values_like_the_ts_target() {
    // timeout, timeoutFail, retry, repeat, fork, withPermit and
    // websocket.connect bound to lets and applied through those aliases.
    compare_clock_fixture("effect-control-values", CLOCK_PROVIDER, false);
}

#[test]
fn stream_debounce_and_throttle_first_match_the_ts_target() {
    // A long timer is stopped when its stream closes, so no timer is left.
    compare_clock_fixture("stream-time-operators", CLOCK_PROVIDER, false);
}

#[test]
fn race_timeout_retry_and_repeat_match_the_ts_target() {
    // Includes the loser's finalizer, a timer tie and Schedule decisions.
    compare_clock_fixture("effect-race-timeout-schedule", CLOCK_PROVIDER, false);
}

#[test]
fn race_and_timeout_boundaries_and_user_schedules_match_the_ts_target() {
    // An expired timeoutFail, a loser whose finalizer sleeps before the result
    // returns, and the count and input a user-made Schedule receives.
    compare_clock_fixture("effect-race-timeout-boundaries", CLOCK_PROVIDER, false);
}

#[test]
fn effect_control_results_fit_wider_parameters_like_the_ts_target() {
    // A parameter that allows more services and a failure takes each result.
    compare_clock_fixture("effect-control-wider-services", CLOCK_PROVIDER, false);
}

#[test]
fn parallel_traversals_match_the_ts_target() {
    // Result order, the concurrency limit, the failure that wins in one turn,
    // finalizers of cancelled Fibers and collections other than Array.
    compare_clock_fixture("effect-parallel", CLOCK_PROVIDER, false);
}

#[test]
fn temporal_controls_without_a_clock_provider_are_refused_at_their_call() {
    let scratch = Scratch::new();
    let source = scratch.0.join("main.ssrg");
    for operation in [
        "effects.timeout (millis 10) (work ())",
        "effects.timeoutFail \"late\" (millis 10) (work ())",
        "effects.retry (effects.whileInput (\\_error: String -> False)) (work ())",
        "effects.repeat (effects.whileInput (\\_value: Int -> False)) (work ())",
    ] {
        fs::write(
            &source,
            format!(
                concat!(
                    "import * as effects from \"std/effect\"\n",
                    "import * as time from \"std/time\"\n",
                    "fn millis value: Int -> time.Duration = match time.milliseconds value {{\n",
                    "  Right duration -> duration\n",
                    "  Left _ -> millis 0\n",
                    "}}\n",
                    "effect fn work -> Int fails String = effects.succeed 1\n",
                    "pub effect fn main -> Unit with Clock fails String = do {{\n",
                    "  _value <- {}\n",
                    "  effects.succeed ()\n",
                    "}}\n"
                ),
                operation
            ),
        )
        .unwrap();
        let output = scratch.0.join("refused").join("program.rs");
        let result = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["experimental", "emit-rust"])
                .arg(&source)
                .args(["--entry", "main", "--output"])
                .arg(&output),
            &scratch.0,
        );
        assert_eq!(result.status.code(), Some(2), "{operation}: {result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        let first = stderr.lines().next().unwrap_or_default();
        assert!(
            first.ends_with(
                "main.ssrg:9:13: error[SES-RUST-0001]: The target cannot compile this code"
            ),
            "{operation}: {stderr}"
        );
        assert!(
            stderr.contains("Clock requires explicit provider selection"),
            "{operation}: {stderr}"
        );
        assert!(!output.parent().unwrap().exists());
    }
}

#[test]
fn retry_ends_with_a_defect_without_running_the_effect_again() {
    compare_clock_fixture("effect-retry-defect", CLOCK_PROVIDER, true);
}

#[test]
fn clock_now_provider_preflight_preserves_outputs_without_an_admitted_selection() {
    let scratch = Scratch::new();
    let source = scratch.0.join("main.ssrg");
    fs::write(&source, "import * as clock from \"std/clock\"\npub effect fn main -> Unit with Clock = do { clock.now (); succeed () }\n").unwrap();
    for provider in [
        None,
        Some(PROVIDER),
        Some("std/clock::Clock=seseragi/runtime-bun#clock"),
    ] {
        let output = scratch.0.join("rejected").join("program.rs");
        let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
        command
            .args(["experimental", "emit-rust"])
            .arg(&source)
            .args(["--entry", "main", "--output"])
            .arg(&output);
        if let Some(provider) = provider {
            command.args(["--provider", provider]);
        }
        let result = bounded(&mut command, &scratch.0);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty());
        // A TypeScript provider is not in the native catalog (SES-K0208);
        // the sleep-only Clock cannot run `now` (SES-RUST-0001).
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains(
                if provider.is_some_and(|value| value.contains("runtime-bun")) {
                    "SES-K0208"
                } else {
                    "SES-RUST-0001"
                }
            ),
            "{stderr}"
        );
        assert!(!output.parent().unwrap().exists());
    }
}

#[test]
fn now_only_package_rejects_manifest_clock_pins_before_publishing_outputs() {
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(package.join("src/main.ssrg"), "import * as clock from \"std/clock\"\npub effect fn main -> Unit with Clock = do { clock.now (); succeed () }\n").unwrap();
    fs::write(package.join("seseragi.toml"), concat!(
        "[package]\nname = \"acceptance/native-now-pin\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n",
        "[run]\nentry = \"main\"\ntarget = \"process\"\n",
        "[providers]\n\"std/clock::Clock\" = \"seseragi/runtime-bun#clock\"\n",
    )).unwrap();
    lock(&package, &scratch.0);
    let frozen = ["seseragi.toml", "seseragi.lock", "src/main.ssrg"]
        .map(|name| (name, fs::read(package.join(name)).unwrap()));
    let output = scratch.0.join("rejected").join("program.rs");
    let result = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "emit-rust"])
            .arg(&package)
            .args(["--entry", "main", "--provider", CLOCK_PROVIDER, "--output"])
            .arg(&output),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty());
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("SES-RUST-0001")
            && error.contains("seseragi.toml:")
            && error.contains("manifest provider"),
        "{error}"
    );
    assert!(!output.parent().unwrap().exists());
    for (name, bytes) in frozen {
        assert_eq!(fs::read(package.join(name)).unwrap(), bytes, "{name}");
    }
}

fn manifest_package(scratch: &Scratch, name: &str, providers: &str) -> PathBuf {
    let package = scratch.0.join(name);
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(package.join("src/main.ssrg"), "import * as clock from \"std/clock\"\npub effect fn main -> Unit with Clock = do { clock.now (); succeed () }\n").unwrap();
    fs::write(
        package.join("seseragi.toml"),
        format!(
            "[package]\nname = \"acceptance/{name}\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n[providers]\n{providers}"
        ),
    )
    .unwrap();
    lock(&package, &scratch.0);
    package
}

#[test]
fn explicit_entry_other_than_main_keeps_its_command_line_clock() {
    let scratch = Scratch::new();
    let source = scratch.0.join("main.ssrg");
    fs::write(&source, "import * as clock from \"std/clock\"\npub effect fn main -> Unit = succeed ()\npub effect fn probe -> Unit with Clock = do { clock.now (); succeed () }\n").unwrap();
    let output = scratch.0.join("probe").join("program.rs");
    fs::create_dir(output.parent().unwrap()).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "emit-rust"])
            .arg(&source)
            .args(["--entry", "probe", "--provider", CLOCK_PROVIDER, "--output"])
            .arg(&output),
        &scratch.0,
    ));
    assert!(output.is_file());
}

#[test]
fn explicit_clock_reaches_a_helper_that_main_does_not_require() {
    let scratch = Scratch::new();
    let source = scratch.0.join("main.ssrg");
    fs::write(&source, "import * as clock from \"std/clock\"\npub effect fn main -> Unit = succeed ()\neffect fn helper -> Unit with Clock = do { clock.now (); succeed () }\n").unwrap();
    let output = scratch.0.join("helper").join("program.rs");
    fs::create_dir(output.parent().unwrap()).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "emit-rust"])
            .arg(&source)
            .args(["--entry", "main", "--provider", CLOCK_PROVIDER, "--output"])
            .arg(&output),
        &scratch.0,
    ));
    assert!(output.is_file());
}

#[test]
fn native_selection_is_locked_and_a_stale_native_lock_is_rejected() {
    let scratch = Scratch::new();
    let package = manifest_package(&scratch, "native-lock", "");
    let lockfile = seseragi_project::read_and_validate_lockfile(&package).unwrap();
    let native = lockfile
        .providers
        .iter()
        .filter(|provider| provider.target == "native-process")
        .collect::<Vec<_>>();
    assert_eq!(native.len(), 1, "{:?}", lockfile.providers);
    assert_eq!(native[0].provider, "seseragi/runtime-native#clock");
    assert_eq!(native[0].backend, "rust");
    assert_eq!(
        native[0].entry_module,
        "seseragi/runtime-native/native-runtime"
    );
    assert!(lockfile
        .providers
        .iter()
        .any(|provider| provider.target == "bun-process"));

    let path = package.join("seseragi.lock");
    let text = fs::read_to_string(&path).unwrap();
    let stale = text
        .split("\n[[providers]]\n")
        .filter(|block| !block.contains("target = \"native-process\""))
        .collect::<Vec<_>>()
        .join("\n[[providers]]\n");
    assert_ne!(stale, text);
    fs::write(&path, stale).unwrap();
    let destination = scratch.0.join("stale-native");
    let result = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["build", "--target", "native"])
            .arg(&package)
            .arg("--out-dir")
            .arg(&destination),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("SES-K0102") && error.contains("native provider selection"),
        "{error}"
    );
    assert!(!destination.exists());
}

#[test]
fn root_manifest_selects_a_native_catalog_provider() {
    let scratch = Scratch::new();
    let package = manifest_package(
        &scratch,
        "native-manifest-clock",
        "\"std/clock::Clock\" = \"seseragi/runtime-native#clock\"\n\"std/fs::FileSystem\" = \"seseragi/runtime-native#filesystem\"\n",
    );
    let output = scratch.0.join("selected").join("program.rs");
    fs::create_dir(output.parent().unwrap()).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "emit-rust"])
            .arg(&package)
            .args(["--entry", "main", "--output"])
            .arg(&output),
        &scratch.0,
    ));
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(output.with_extension("rust-backend.json")).unwrap())
            .unwrap();
    let clock = clock_receipt(&metadata).unwrap();
    assert_eq!(clock["provider"], "seseragi/runtime-native#clock");
    assert_eq!(clock["selection"], "explicit");
}

#[test]
fn root_manifest_typescript_provider_is_not_a_native_candidate() {
    let scratch = Scratch::new();
    let package = manifest_package(
        &scratch,
        "native-manifest-bun-clock",
        "\"std/clock::Clock\" = \"seseragi/runtime-bun#clock\"\n",
    );
    let output = scratch.0.join("rejected").join("program.rs");
    let result = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "emit-rust"])
            .arg(&package)
            .args(["--entry", "main", "--provider", CLOCK_PROVIDER, "--output"])
            .arg(&output),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("conflicts with the manifest provider selection"),
        "{error}"
    );

    let destination = scratch.0.join("native-build");
    let result = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["build", "--target", "native"])
            .arg(&package)
            .arg("--out-dir")
            .arg(&destination),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("SES-K0208") && error.contains("seseragi/runtime-bun#clock"),
        "{error}"
    );
    assert!(!destination.exists());
}

fn run_transform(
    programs: &[(String, PathBuf, Option<PathBuf>, bool)],
    directory: &Path,
    case: &str,
    input: Option<&[u8]>,
) {
    let mut expected_defect = None;
    for (label, executable, argument, native) in programs {
        let cwd = directory.join(format!("{label}-{case}"));
        fs::create_dir(&cwd).unwrap();
        if let Some(input) = input {
            fs::write(cwd.join("input.txt"), input).unwrap();
        }
        fs::write(cwd.join("output.txt"), OLD).unwrap();
        let mut command = Command::new(executable);
        command.current_dir(&cwd).env("PATH", "");
        if let Some(argument) = argument {
            command.arg(argument);
        }
        if *native {
            command.env("SESERAGI_NATIVE_METRICS", "1");
        }
        let started = Instant::now();
        let result = bounded(&mut command, &cwd);
        let (code, wrote, expected_trace, reason, timers) = match case {
            "success" => (
                0,
                true,
                format!("{CREATED}{ACQUIRED}written\n{RELEASED}"),
                "",
                3,
            ),
            "replay" => (
                0,
                true,
                format!("{CREATED}{ACQUIRED}written\n{RELEASED}{ACQUIRED}written\n{RELEASED}"),
                "",
                6,
            ),
            "cancel" => (
                0,
                false,
                format!("{CREATED}{ACQUIRED}sibling\n{RELEASED}cancelled\n"),
                "",
                4,
            ),
            "defect" => (
                70,
                false,
                format!("{CREATED}{ACQUIRED}{RELEASED}"),
                "delayed body defect",
                3,
            ),
            "cleanup-defect" => (
                70,
                true,
                format!("{CREATED}{ACQUIRED}written\n{RELEASED}"),
                "delayed cleanup defect",
                3,
            ),
            "cancel-cleanup-defect" => (
                70,
                false,
                format!("{CREATED}{ACQUIRED}sibling\n{RELEASED}"),
                "delayed cleanup defect",
                4,
            ),
            "negative" => (
                1,
                false,
                format!("{CREATED}{ACQUIRED}{RELEASED}"),
                "negative delay: -1",
                2,
            ),
            "outside" => (
                1,
                false,
                format!("{CREATED}{ACQUIRED}{RELEASED}"),
                "delay outside range",
                2,
            ),
            "invalid-utf8" => (
                1,
                false,
                format!("{CREATED}{ACQUIRED}{RELEASED}"),
                "InvalidUtf8",
                3,
            ),
            "missing" => (
                1,
                false,
                format!("{CREATED}{ACQUIRED}{RELEASED}"),
                "FileNotFound",
                3,
            ),
            _ => unreachable!(),
        };
        assert_eq!(
            result.status.code(),
            Some(code),
            "{label}/{case}: {result:?}"
        );
        assert!(result.stdout.is_empty(), "{label}/{case}: {result:?}");
        assert_eq!(
            fs::read_to_string(cwd.join("trace.txt")).unwrap(),
            expected_trace,
            "{label}/{case}"
        );
        let mut processed = b"processed:\n".to_vec();
        processed.extend_from_slice(INPUT);
        assert_eq!(
            fs::read(cwd.join("output.txt")).unwrap(),
            if wrote { processed.as_slice() } else { OLD },
            "{label}/{case}"
        );
        if let Some(input) = input {
            assert_eq!(
                fs::read(cwd.join("input.txt")).unwrap(),
                input,
                "input unchanged: {label}/{case}"
            );
        } else {
            assert!(!cwd.join("input.txt").exists());
        }
        let stderr = String::from_utf8_lossy(&result.stderr);
        if *native {
            assert!(
                stderr.contains("managed-live=0"),
                "{label}/{case}: {stderr}"
            );
            assert!(stderr.contains("timers-live=0"), "{label}/{case}: {stderr}");
            assert!(
                stderr.contains(&format!("timers-created={timers}")),
                "{label}/{case}: {stderr}"
            );
            if case.starts_with("cancel") {
                let peak = stderr
                    .split("timers-peak=")
                    .nth(1)
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                assert!(
                    peak >= 2,
                    "parent progressed while the child sleep was pending: {stderr}"
                );
            }
            if !reason.is_empty() {
                assert!(stderr.contains(reason), "{label}/{case}: {stderr}");
            }
            if code == 70 {
                let diagnostic = diagnostics::ts_defect_from_native(&result.stderr);
                // TS builds the unchanged standalone body as a package entry.
                // Only its source label differs; keep positions and messages exact.
                let positioned = diagnostic.strip_prefix("original.ssrg:").unwrap();
                expected_defect = Some(format!("src/main.ssrg:{positioned}"));
            }
        } else if code == 70 {
            assert_eq!(stderr, *expected_defect.as_ref().unwrap(), "{label}/{case}");
        } else if code == 0 {
            assert!(stderr.is_empty(), "{label}/{case}: {stderr}");
        } else {
            assert!(stderr.contains(reason), "{label}/{case}: {stderr}");
        }
        if case.starts_with("cancel") {
            // A five-second child deadline must not block its sibling's one-ms
            // action or cancellation. Allow generous host scheduling jitter.
            assert!(
                started.elapsed() < Duration::from_secs(4),
                "{label}/{case}: cancellation waited for the original timer"
            );
        }
    }
}

/// The Clock receipt of a native build's metadata (spec 15.62).
fn clock_receipt(metadata: &serde_json::Value) -> Option<&serde_json::Value> {
    metadata["providers"]
        .as_array()?
        .iter()
        .find(|receipt| receipt["service"] == "std/clock::Clock")
}

fn provider_receipt(directory: &Path) {
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("native/rust-backend.json")).unwrap())
            .unwrap();
    let providers = std::slice::from_ref(clock_receipt(&metadata).unwrap());
    assert_eq!(providers[0]["target"], "native-process");
    assert_eq!(providers[0]["backend"], "rust");
    assert_eq!(providers[0]["abiMajor"], 1);
    assert_eq!(
        providers[0]["provider"],
        "seseragi/runtime-native#clock-sleep"
    );
    assert_eq!(providers[0]["selection"], "command-line");
    assert_eq!(
        providers[0]["contractVersion"],
        serde_json::json!({"major":1,"minor":0})
    );
    assert_eq!(
        providers[0]["contractDigest"],
        format!(
            "{:x}",
            Sha256::digest(include_bytes!(
                "../../../examples/spec/artifacts/provider-contract-schema-1/clock/contract.json"
            ))
        )
    );
    assert_eq!(
        providers[0]["supportedOperations"],
        serde_json::json!(["std/clock::Clock#sleep"])
    );
    assert!(!providers[0]["traces"].as_array().unwrap().is_empty());
    // Every other selected service has a receipt in the same form.
    let filesystem = metadata["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| receipt["service"] == "std/fs::FileSystem")
        .unwrap();
    assert_eq!(filesystem["provider"], "seseragi/runtime-native#filesystem");
    assert_eq!(filesystem["target"], "native-process");
    assert_eq!(filesystem["backend"], "rust");
    assert_eq!(filesystem["abiMajor"], 1);
    assert_eq!(filesystem["selection"], "toolchain-default");
    assert_eq!(
        filesystem["contractVersion"],
        serde_json::json!({"major":1,"minor":1})
    );
    assert_eq!(
        filesystem["contractDigest"],
        format!(
            "{:x}",
            Sha256::digest(include_bytes!(
                "../../../examples/spec/artifacts/provider-contract-schema-1/filesystem/contract.json"
            ))
        )
    );
    assert!(filesystem["supportedOperations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|operation| operation == "std/fs::FileSystem#openRead"));
    assert!(!filesystem["traces"].as_array().unwrap().is_empty());
    // Receipts record package-relative sources, never absolute paths.
    for receipt in metadata["providers"].as_array().unwrap() {
        for trace in receipt["traces"].as_array().unwrap() {
            let source = trace["source"].as_str().unwrap();
            assert!(
                !source.starts_with('/') && !source.contains(':'),
                "{source}"
            );
        }
    }
}

#[test]
fn delayed_file_transform_keeps_cold_replay_failures_cancel_and_masked_cleanup_on_all_targets() {
    let scratch = Scratch::new();
    let selector = "caseMain \"success\" 30";
    assert_eq!(ORIGINAL.matches(selector).count(), 1);
    for (case, call) in [
        ("success", selector),
        ("replay", "caseMain \"replay\" 0"),
        ("cancel", "caseMain \"cancel\" 5000"),
        ("defect", "caseMain \"defect\" 0"),
        ("cleanup-defect", "caseMain \"cleanup-defect\" 0"),
        (
            "cancel-cleanup-defect",
            "caseMain \"cancel-cleanup-defect\" 5000",
        ),
        ("negative", "caseMain \"success\" (-1)"),
        ("outside", "caseMain \"success\" 9223372036855"),
    ] {
        let directory = scratch.0.join(case);
        fs::create_dir(&directory).unwrap();
        let source = directory.join("original.ssrg");
        let bytes = ORIGINAL.replacen(selector, call, 1);
        fs::write(&source, &bytes).unwrap();
        let programs = build_programs(&source, false, &directory);
        provider_receipt(&directory);
        run_transform(&programs, &directory, case, Some(INPUT));
        if case == "success" {
            run_transform(&programs, &directory, "invalid-utf8", Some(b"\xff"));
            run_transform(&programs, &directory, "missing", None);
        }
        assert_eq!(fs::read_to_string(&source).unwrap(), bytes);
    }
}

fn copy_package(source: &Path, destination: &Path) {
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_package(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
fn lock(package: &Path, scratch: &Path) {
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(package),
        scratch,
    ));
}

#[test]
fn normal_path_package_keeps_target_shared_lock_and_explicit_native_binding_separate() {
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    copy_package(
        &root().join("examples/spec/fixtures/rust-backend-projects/delayed-file-transform"),
        &package,
    );
    assert_eq!(
        fs::read(package.join("vendor/operation/src/operation.ssrg")).unwrap(),
        ORIGINAL.as_bytes()
    );
    lock(&package, &scratch.0);
    let frozen = [
        "seseragi.lock",
        "seseragi.toml",
        "src/main.ssrg",
        "vendor/operation/seseragi.toml",
        "vendor/operation/src/operation.ssrg",
    ]
    .map(|name| (name, fs::read(package.join(name)).unwrap()));
    let parsed = seseragi_project::read_and_validate_lockfile(&package).unwrap();
    assert!(parsed
        .providers
        .iter()
        .any(|provider| provider.service == "std/clock::Clock"
            && provider.target == "bun-process"
            && provider.provider == "seseragi/runtime-bun#clock"));
    assert!(!parsed
        .providers
        .iter()
        .any(|provider| provider.provider == "seseragi/runtime-native#clock-sleep"));
    let programs = build_programs(&package, true, &scratch.0);
    provider_receipt(&scratch.0);
    run_transform(&programs, &scratch.0, "success", Some(INPUT));
    for (name, bytes) in frozen {
        assert_eq!(
            fs::read(package.join(name)).unwrap(),
            bytes,
            "target-shared source and lock unchanged: {name}"
        );
    }
}

#[test]
fn provider_preflight_never_publishes_implicit_or_javascript_clock_selection() {
    let scratch = Scratch::new();
    let source = scratch.0.join("original.ssrg");
    fs::write(&source, ORIGINAL).unwrap();
    for (case, flags) in [
        ("missing", vec![]),
        (
            "bun",
            vec!["--provider", "std/clock::Clock=seseragi/runtime-bun#clock"],
        ),
        (
            "service",
            vec![
                "--provider",
                "std/fs::FileSystem=seseragi/runtime-native#clock-sleep",
            ],
        ),
        (
            "duplicate",
            vec!["--provider", PROVIDER, "--provider", PROVIDER],
        ),
    ] {
        let output = scratch.0.join(case).join("program.rs");
        let result = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["experimental", "emit-rust"])
                .arg(&source)
                .args(["--entry", "main", "--output"])
                .arg(&output)
                .args(&flags),
            &scratch.0,
        );
        assert!(!result.status.success(), "{case}: {result:?}");
        assert!(result.stdout.is_empty(), "{case}: {result:?}");
        assert!(
            !output.parent().unwrap().exists(),
            "{case}: admission must precede output staging"
        );
        assert_eq!(fs::read(&source).unwrap(), ORIGINAL.as_bytes());
        if case == "missing" {
            let error = String::from_utf8_lossy(&result.stderr);
            assert!(
                error.contains("SES-RUST-0001") && error.contains("original.ssrg:"),
                "{error}"
            );
        }
    }
}

#[test]
fn manifest_clock_pins_follow_the_native_catalog_and_conflicts_are_rejected() {
    let scratch = Scratch::new();
    for (case, body, accepted, identity) in [
        (
            "unused",
            "pub fn main -> Int = 42\n",
            true,
            "seseragi/runtime-bun#clock",
        ),
        ("used", ORIGINAL, false, "seseragi/runtime-bun#clock"),
        (
            "unused-native-pin",
            "pub fn main -> Int = 42\n",
            true,
            "seseragi/runtime-native#clock-sleep",
        ),
        // The command line and the manifest agree, so the native catalog
        // selection is admitted (spec 15.55).
        (
            "used-native-pin",
            ORIGINAL,
            true,
            "seseragi/runtime-native#clock-sleep",
        ),
    ] {
        let package = scratch.0.join(case);
        fs::create_dir(&package).unwrap();
        fs::create_dir(package.join("src")).unwrap();
        fs::write(package.join("src/main.ssrg"), body).unwrap();
        fs::write(package.join("seseragi.toml"), format!("[package]\nname = \"acceptance/pinned-clock\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n[providers]\n\"std/clock::Clock\" = {identity:?}\n")).unwrap();
        lock(&package, &scratch.0);
        let frozen = ["seseragi.lock", "seseragi.toml", "src/main.ssrg"]
            .map(|name| (name, fs::read(package.join(name)).unwrap()));
        let output = scratch.0.join(format!("{case}-output")).join("program.rs");
        if accepted {
            fs::create_dir(output.parent().unwrap()).unwrap();
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
        command
            .args(["experimental", "emit-rust"])
            .arg(&package)
            .args(["--entry", "main", "--output"])
            .arg(&output);
        let used = body == ORIGINAL;
        if used {
            command.args(["--provider", PROVIDER]);
        }
        let result = bounded(&mut command, &scratch.0);
        assert_eq!(result.status.success(), accepted, "{case}: {result:?}");
        if accepted {
            assert!(output.is_file());
            let metadata: serde_json::Value = serde_json::from_slice(
                &fs::read(output.with_extension("rust-backend.json")).unwrap(),
            )
            .unwrap();
            if used {
                assert_eq!(
                    clock_receipt(&metadata).unwrap()["selection"],
                    "command-line"
                );
            } else {
                assert!(metadata.get("providers").is_none());
            }
        } else {
            assert!(result.stdout.is_empty());
            assert!(!output.parent().unwrap().exists());
            let error = String::from_utf8_lossy(&result.stderr);
            assert!(
                error.contains("SES-RUST-0001")
                    && error.contains("seseragi.toml:")
                    && error.contains("manifest provider"),
                "{error}"
            );
        }
        for (name, bytes) in frozen {
            assert_eq!(
                fs::read(package.join(name)).unwrap(),
                bytes,
                "{case}/{name}"
            );
        }
    }
    for case in ["dependency-pin", "root-artifact", "dependency-artifact"] {
        let package = scratch.0.join(case);
        copy_package(
            &root().join("examples/spec/fixtures/rust-backend-projects/delayed-file-transform"),
            &package,
        );
        let owner = if case == "root-artifact" {
            package.clone()
        } else {
            package.join("vendor/operation")
        };
        let manifest = owner.join("seseragi.toml");
        let mut body = fs::read_to_string(&manifest).unwrap();
        let mut artifact_path = None;
        if case == "dependency-pin" {
            body.push_str("\n[providers]\n\"std/clock::Clock\" = \"seseragi/runtime-bun#clock\"\n");
        } else {
            body.push_str("\n[provider]\nartifacts = [\"clock.json\"]\n");
            let path = owner.join("clock.json");
            let mut provider: serde_json::Value = serde_json::from_slice(include_bytes!("../../../examples/spec/artifacts/provider-manifest-schema-1/bun-clock/provider.json")).unwrap();
            provider["identity"] = serde_json::Value::String(
                if case == "root-artifact" {
                    "acceptance/delayed-file-transform#clock"
                } else {
                    "acceptance/delayed-file-operation#clock"
                }
                .into(),
            );
            // A provider of a package names a module of that package.
            provider["entry"]["module"] = "./provider/clock.js".into();
            fs::create_dir(owner.join("provider")).unwrap();
            fs::write(
                owner.join("provider/clock.js"),
                "export const provider = {}\n",
            )
            .unwrap();
            fs::write(&path, serde_json::to_vec_pretty(&provider).unwrap()).unwrap();
            artifact_path = Some(path);
        }
        fs::write(&manifest, body).unwrap();
        lock(&package, &scratch.0);
        seseragi_project::read_and_validate_lockfile(&package).unwrap();
        let mut frozen = [
            "seseragi.lock",
            "seseragi.toml",
            "src/main.ssrg",
            "vendor/operation/seseragi.toml",
            "vendor/operation/src/operation.ssrg",
        ]
        .map(|name| package.join(name))
        .into_iter()
        .collect::<Vec<_>>();
        frozen.extend(artifact_path);
        let frozen = frozen
            .into_iter()
            .map(|path| {
                let bytes = fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect::<Vec<_>>();
        let output = scratch.0.join(format!("{case}-output")).join("program.rs");
        // A TypeScript provider artifact is not a native candidate (spec
        // 15.54), so the native build ignores it; a dependency's
        // `[providers]` stays rejected (spec 15.13).
        let accepted = case != "dependency-pin";
        if accepted {
            fs::create_dir(output.parent().unwrap()).unwrap();
        }
        let result = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["experimental", "emit-rust"])
                .arg(&package)
                .args(["--entry", "main", "--provider", PROVIDER, "--output"])
                .arg(&output),
            &scratch.0,
        );
        assert_eq!(result.status.success(), accepted, "{case}: {result:?}");
        if accepted {
            assert!(output.is_file(), "{case}");
        } else {
            assert!(result.stdout.is_empty());
            assert!(!output.parent().unwrap().exists());
            let error = String::from_utf8_lossy(&result.stderr);
            assert!(
                error.contains("SES-RUST-0001")
                    && error.contains("seseragi.toml:")
                    && error.contains("dependency package cannot select"),
                "{case}: {error}"
            );
        }
        for (path, bytes) in frozen {
            assert_eq!(
                fs::read(path).unwrap(),
                bytes,
                "{case}: source and provider metadata remain unchanged"
            );
        }
    }
}

#[test]
fn standalone_clock_uses_the_toolchain_default_on_ts_and_native() {
    let scratch = Scratch::new();
    let source = scratch.0.join("standalone.ssrg");
    fs::write(
        &source,
        "import * as clock from \"std/clock\"\n\npub effect fn main -> Unit with Console, Clock fails ConsoleError =\n  do {\n    now <- clock.now ()\n    println \"ok\"\n  }\n",
    )
    .unwrap();
    for target in [None, Some("native")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
        command.arg("run").arg(&source);
        if let Some(target) = target {
            command.args(["--target", target]);
        }
        let output = successful(bounded(&mut command, &scratch.0));
        assert_eq!(output.stdout, b"ok\n", "{target:?}");
    }
    let out = scratch.0.join("native-out");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&source)
            .args(["--target", "native", "--out-dir"])
            .arg(&out),
        &scratch.0,
    ));
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(out.join("rust-backend.json")).unwrap()).unwrap();
    let providers = metadata["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0]["provider"], "seseragi/runtime-native#clock");
    assert_eq!(providers[0]["selection"], "toolchain-default");
}
