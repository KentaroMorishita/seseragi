#[path = "../../test-support/native_cache.rs"]
mod native_cache;

use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, successful};

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    native_cache::configure(&mut command);
    command
}

const EXECUTABLE: &str = if cfg!(windows) {
    "program.exe"
} else {
    "program"
};

fn executable(directory: &Path) -> std::path::PathBuf {
    directory.join(EXECUTABLE)
}

#[test]
fn native_cargo_reuses_the_project_for_run_build_and_experimental_profiles() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("main.ssrg");
    fs::write(&source, "pub effect fn main = do { println \"\"; println \"雪🦀\"; println (show (-9007199254740991)); println (show 9007199254740991) }\n").unwrap();
    let ts = successful(bounded(isolated(root).arg("run").arg(&source), root));
    assert_eq!(
        ts.stdout,
        "\n雪🦀\n-9007199254740991\n9007199254740991\n".as_bytes()
    );
    for _ in 0..2 {
        let native = successful(bounded(
            isolated(root)
                .args(["run", "--target", "native"])
                .arg(&source),
            root,
        ));
        assert_eq!(native.stdout, ts.stdout);
        assert_eq!(native.stderr, ts.stderr);
    }
    for profile in ["development", "release"] {
        for experimental in [false, true] {
            let out = root.join(format!("{profile}-{experimental}"));
            let mut command = isolated(root);
            if experimental {
                command
                    .args(["experimental", "build-native"])
                    .arg(&source)
                    .args(["--entry", "main"]);
                if profile == "development" {
                    command.env("CARGO_HOME", root.join("empty-cargo-home"));
                }
            } else {
                command.args(["build", "--target", "native"]).arg(&source);
            }
            successful(bounded(
                command.args(["--profile", profile, "--out-dir"]).arg(&out),
                root,
            ));
            let native = successful(bounded(&mut Command::new(executable(&out)), root));
            assert_eq!(native.stdout, ts.stdout);
            assert_eq!(native.stderr, ts.stderr);
        }
    }
    let projects = fs::read_dir(root.join(".seseragi/native"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(projects.len(), 1);
    let project = &projects[0];
    for path in ["Cargo.toml", "Cargo.lock", "program.rs"] {
        assert!(project.join(path).is_file(), "{path}");
    }
    // The runtime is built once per profile and settings, beside the project.
    let runtimes = runtime_builds(root);
    assert!(!runtimes.is_empty());
    for runtime in &runtimes {
        for path in ["Cargo.toml", "Cargo.lock", "lib.rs"] {
            assert!(runtime.join(path).is_file(), "{path}");
        }
    }
    assert!(!root.join("Cargo.toml").exists());
    assert!(!root.join("Cargo.lock").exists());
    assert!(!root.join("target").exists());
    let runtime_times = runtimes
        .iter()
        .map(|runtime| {
            fs::metadata(runtime.join("lib.rs"))
                .unwrap()
                .modified()
                .unwrap()
        })
        .collect::<Vec<_>>();
    fs::write(&source, "pub effect fn main = println \"changed\"\n").unwrap();
    let ts = successful(bounded(isolated(root).arg("run").arg(&source), root));
    let native = successful(bounded(
        isolated(root)
            .args(["run", "--target", "native"])
            .arg(&source),
        root,
    ));
    assert_eq!(native.stdout, b"changed\n");
    assert_eq!(native.stdout, ts.stdout);
    // Editing the program reuses the shared runtime build.
    assert_eq!(runtime_builds(root), runtimes);
    assert_eq!(
        runtimes
            .iter()
            .map(|runtime| fs::metadata(runtime.join("lib.rs"))
                .unwrap()
                .modified()
                .unwrap())
            .collect::<Vec<_>>(),
        runtime_times
    );
}

/// The shared runtime builds under the target root that `isolated` selects.
fn runtime_builds(root: &Path) -> Vec<std::path::PathBuf> {
    let target = if cfg!(windows) {
        root.join("native-cache/build")
    } else {
        root.join(".seseragi/native-target")
    };
    let mut builds = fs::read_dir(target.join("runtime"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    builds.sort();
    builds
}

/// A CLI command whose native builds use the default target root of `root`
/// instead of the target shared by the other tests, so this test alone owns
/// the shared runtime builds it inspects.
fn isolated(root: &Path) -> Command {
    let mut command = cli();
    command
        .env_remove("CARGO_TARGET_DIR")
        .env("SESERAGI_NATIVE_CACHE", root.join("native-cache"));
    command
}

fn package(root: &Path) {
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("seseragi.toml"), "[package]\nname=\"fixture/native-entry\"\nversion=\"0.0.0\"\nlanguage=\"^0.1.0\"\n[run]\nentry=\"main\"\ntarget=\"process\"\n").unwrap();
}

#[test]
fn native_package_dependencies_compile_and_failure_keeps_published_outputs() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    package(root);
    fs::write(
        root.join("src/main.ssrg"),
        "pub effect fn main = println \"adapter build\"\n",
    )
    .unwrap();
    let manifest = root.join("seseragi.toml");
    let mut contents = fs::read_to_string(&manifest).unwrap();
    contents.push_str("\n[tool.native.dependencies]\nadapter = { path = \"adapter\" }\n");
    fs::write(manifest, contents).unwrap();
    fs::create_dir(root.join("adapter")).unwrap();
    fs::write(root.join("adapter/Cargo.toml"), "[package]\nname = \"adapter\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\npath = \"lib.rs\"\n").unwrap();
    fs::write(
        root.join("adapter/lib.rs"),
        "pub fn adapter() -> i32 { 1 }\n",
    )
    .unwrap();
    successful(bounded(cli().args(["lock", "update"]).arg(root), root));
    let ts = successful(bounded(cli().arg("run").arg(root), root));
    assert_eq!(ts.stdout, b"adapter build\n");
    let out = root.join("native");
    let build = || {
        bounded(
            cli()
                .args(["build", "--target", "native"])
                .arg(root)
                .arg("--out-dir")
                .arg(&out),
            root,
        )
    };
    successful(build());
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&out)), root)).stdout,
        ts.stdout
    );
    let names = ["program.rs", "rust-backend.json", EXECUTABLE];
    let previous = names.map(|name| fs::read(out.join(name)).unwrap());
    fs::write(
        root.join("adapter/lib.rs"),
        "pub fn adapter() -> i32 { missing_adapter() }\n",
    )
    .unwrap();
    let failure = build();
    assert_eq!(failure.status.code(), Some(2), "{failure:?}");
    let stderr = String::from_utf8_lossy(&failure.stderr);
    assert!(
        stderr.contains("Rust target compilation failed"),
        "{stderr}"
    );
    assert!(stderr.contains("missing_adapter"), "{stderr}");
    for (name, bytes) in names.into_iter().zip(previous) {
        assert_eq!(fs::read(out.join(name)).unwrap(), bytes);
    }
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&out)), root)).stdout,
        ts.stdout
    );
    fs::write(
        root.join("adapter/lib.rs"),
        "pub fn adapter() -> i32 { 2 }\n",
    )
    .unwrap();
    successful(build());
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&out)), root)).stdout,
        ts.stdout
    );
}

#[test]
fn native_run_passes_stdin_stdout_stderr_and_exit_status() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("main.ssrg");
    fs::write(&source, "import * as effects from \"std/effect\"\npub effect fn main -> Unit with Stdin, Console fails String = do { line <- readLine () |> effects.mapError (\\_: StdinError -> \"input\"); println (show line) |> effects.mapError (\\_: ConsoleError -> \"output\"); effects.fail \"stopped\" }\n").unwrap();
    let input = root.join("input");
    fs::write(&input, "hello\n").unwrap();
    let run = |native| {
        let mut command = cli();
        command.arg("run").arg(&source);
        if native {
            command.args(["--target", "native"]);
        }
        bounded(
            command.stdin(Stdio::from(fs::File::open(&input).unwrap())),
            root,
        )
    };
    let ts = run(false);
    let native = run(true);
    assert_eq!(ts.status.code(), Some(1), "{ts:?}");
    assert_eq!(native.status.code(), ts.status.code(), "{native:?}");
    assert_eq!(native.stdout, b"Just hello\n");
    assert_eq!(native.stdout, ts.stdout);
    assert!(!ts.stderr.is_empty());
    // Native typed failures include a source position before the message.
    let location = "main.ssrg:2:";
    let native_stderr = String::from_utf8(native.stderr).unwrap();
    let message = native_stderr
        .strip_prefix(location)
        .and_then(|rest| rest.split_once(": "))
        .map(|(column, message)| {
            assert!(column.parse::<usize>().is_ok(), "{native_stderr:?}");
            message
        })
        .unwrap_or_else(|| panic!("{native_stderr:?}"));
    assert_eq!(message.as_bytes(), ts.stderr);
    assert!(!root.join("dist").exists());
}

#[test]
fn native_build_uses_dist_or_out_dir_and_preserves_outputs_on_failure() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("main.ssrg");
    fs::write(&source, "pub effect fn main = println \"built\"\n").unwrap();
    successful(bounded(
        cli()
            .current_dir(root)
            .args(["build", "--target", "native", "main.ssrg"]),
        root,
    ));
    let dist = root.join("dist");
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&dist)), root)).stdout,
        b"built\n"
    );
    let output = root.join("custom");
    successful(bounded(
        cli()
            .args(["build", "--target", "native", "--profile", "release"])
            .arg(&source)
            .arg("--out-dir")
            .arg(&output),
        root,
    ));
    let names = [
        "program.rs".to_owned(),
        "rust-backend.json".to_owned(),
        format!("program{}", std::env::consts::EXE_SUFFIX),
    ];
    let previous = names
        .iter()
        .map(|name| fs::read(output.join(name)).unwrap())
        .collect::<Vec<_>>();
    fs::write(&source, "pub effect fn main = missingName\n").unwrap();
    let failed = bounded(
        cli()
            .args(["build", "--target", "native"])
            .arg(&source)
            .arg("--out-dir")
            .arg(&output),
        root,
    );
    assert_eq!(failed.status.code(), Some(2), "{failed:?}");
    for (name, bytes) in names.iter().zip(previous) {
        assert_eq!(fs::read(output.join(name)).unwrap(), bytes);
    }
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&output)), root)).stdout,
        b"built\n"
    );
}

#[test]
fn native_entry_ignores_same_name_method_and_facade_display_names() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    package(root);
    fs::write(root.join("src/model.ssrg"), "pub fn other -> Int = 99\n").unwrap();
    fs::write(
        root.join("src/facade.ssrg"),
        "pub import { other as main } from \"./model\"\n",
    )
    .unwrap();
    fs::write(root.join("src/main.ssrg"), "import { main as facadeMain } from \"./facade\"\nstruct Box { value: Int }\nimpl Box { fn main self: Box -> Int = self.value }\npub effect fn main = do { println (show (Box { value: 7 }).main); println (show (facadeMain ())) }\n").unwrap();
    successful(bounded(cli().args(["lock", "update"]).arg(root), root));
    let ts = successful(bounded(cli().arg("run").arg(root), root));
    let native = successful(bounded(
        cli()
            .args(["run", "--target", "native"])
            .arg(root.join("src/main.ssrg")),
        root,
    ));
    assert_eq!(native.stdout, b"7\n99\n");
    assert_eq!(native.stdout, ts.stdout);
    let standard = root.join("standard");
    successful(bounded(
        cli()
            .args(["build", "--target", "native", "--profile", "release"])
            .arg(root)
            .arg("--out-dir")
            .arg(&standard),
        root,
    ));
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&standard)), root)).stdout,
        ts.stdout
    );
    let native = root.join("experimental");
    successful(bounded(
        cli()
            .args(["experimental", "build-native"])
            .arg(root)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        root,
    ));
    assert_eq!(
        successful(bounded(&mut Command::new(executable(&native)), root)).stdout,
        ts.stdout
    );
}

#[test]
fn missing_native_entry_has_source_location_and_does_not_select_a_method_or_reexport() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("main.ssrg");
    fs::write(
        &source,
        "struct Box { value: Int }\nimpl Box { fn main self: Box -> Int = self.value }\n",
    )
    .unwrap();
    let error = bounded(
        cli()
            .args(["build", "--target", "native"])
            .arg(&source)
            .arg("--out-dir")
            .arg(root.join("out")),
        root,
    );
    assert_missing(&error, &source);
    package(root);
    fs::write(
        root.join("src/model.ssrg"),
        "pub effect fn other = println \"wrong entry\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.ssrg"),
        "pub import { other as main } from \"./model\"\n",
    )
    .unwrap();
    successful(bounded(cli().args(["lock", "update"]).arg(root), root));
    let error = bounded(cli().args(["run", "--target", "native"]).arg(root), root);
    assert_missing(&error, &root.join("src/main.ssrg"));
}

#[test]
fn native_reports_type_and_backend_errors_like_the_ts_target() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let run = |name: &str, native: bool| {
        let mut command = cli();
        command.arg("run").arg(name);
        if native {
            command.args(["--target", "native"]);
        }
        bounded(command.current_dir(root), root)
    };

    // The same type error prints the same text on both targets.
    fs::write(
        root.join("typed.ssrg"),
        "struct Box { value: Int }\npub fn main -> Unit = println (show (Box { value: 1 }))\n",
    )
    .unwrap();
    let ts = run("typed.ssrg", false);
    let native = run("typed.ssrg", true);
    assert_eq!(ts.status.code(), Some(2), "{ts:?}");
    assert_eq!(native.status.code(), Some(2), "{native:?}");
    assert_eq!(
        String::from_utf8_lossy(&native.stderr),
        String::from_utf8_lossy(&ts.stderr)
    );
    assert!(
        String::from_utf8_lossy(&native.stderr).starts_with("typed.ssrg:2:32: error[SES-T0201]: ")
    );

    // A browser-only standard module is rejected with SES-K0203 on run --target native.
    fs::write(
        root.join("backend.ssrg"),
        concat!(
            "import * as nav from \"std/web/navigation\"\n",
            "pub let saved: nav.Url -> String = nav.renderUrl\n",
            "pub fn main -> Int = 1\n",
        ),
    )
    .unwrap();
    let native = run("backend.ssrg", true);
    assert_eq!(native.status.code(), Some(2), "{native:?}");
    let text = String::from_utf8_lossy(&native.stderr);
    for expected in [
        "SES-K0203 provider.target-mismatch",
        "standard module `std/web/navigation`",
        "target: native-process",
        "compatible targets: browser",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in {text}");
    }

    // A backend error on experimental build-native still has a line, a column and the source line.
    let out_dir = root.join("backend-out");
    let exp = bounded(
        cli()
            .args([
                "experimental",
                "build-native",
                "backend.ssrg",
                "--entry",
                "main",
                "--out-dir",
            ])
            .arg(&out_dir)
            .current_dir(root),
        root,
    );
    assert_eq!(exp.status.code(), Some(2), "{exp:?}");
    let text = String::from_utf8_lossy(&exp.stderr);
    assert!(
        text.starts_with(
            "backend.ssrg:2:36: error[SES-RUST-0001]: The target cannot compile this code\n  | pub let saved"
        ),
        "{text}"
    );
    assert!(
        text.contains(&format!("\n  |{}^", " ".repeat(36))),
        "{text}"
    );
    assert!(!text.contains("seseragi:"), "{text}");
}

#[test]
fn native_rejects_browser_only_modules_with_target_mismatch() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let run_native = |path: &Path| {
        let mut command = cli();
        command.arg("run").args(["--target", "native"]).arg(path);
        bounded(command.current_dir(root), root)
    };
    let assert_browser_only = |output: &Output, module: &str| {
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        for expected in [
            "SES-K0203 provider.target-mismatch",
            &format!("standard module `{module}`"),
            "target: native-process",
            "compatible targets: browser",
        ] {
            assert!(
                stderr.contains(expected),
                "missing {expected:?} in {stderr}"
            );
        }
    };

    // Single files: unused import only, plus storage/file/dom.
    for (name, module, source) in [
        (
            "unused-nav.ssrg",
            "std/web/navigation",
            "import * as nav from \"std/web/navigation\"\npub effect fn main -> Unit with Console fails ConsoleError = println \"ok\"\n",
        ),
        (
            "storage.ssrg",
            "std/web/storage",
            "import * as st from \"std/web/storage\"\npub effect fn main -> Unit with Console, storage: st.Storage fails ConsoleError = do {\n  let _ = st.keys st.Local\n  println \"ok\"\n}\n",
        ),
        (
            "file.ssrg",
            "std/web/file",
            "import * as wf from \"std/web/file\"\nimport * as bytes from \"std/bytes\"\npub effect fn main -> Unit with Console fails ConsoleError = do {\n  let _ = wf.fromBytes Nothing (bytes.empty ())\n  println \"ok\"\n}\n",
        ),
        (
            "dom.ssrg",
            "std/web/dom",
            "import * as dom from \"std/web/dom\"\npub effect fn main -> Unit with Console, dom: dom.Dom fails ConsoleError = println \"ok\"\n",
        ),
    ] {
        let path = root.join(name);
        fs::write(&path, source).unwrap();
        assert_browser_only(&run_native(&path), module);
    }

    // Package with an unused browser-only import and no service requirements.
    let pkg = root.join("unused-pkg");
    package(&pkg);
    fs::write(
        pkg.join("src/main.ssrg"),
        "import * as nav from \"std/web/navigation\"\npub fn main -> Int = 1\n",
    )
    .unwrap();
    successful(bounded(cli().args(["lock", "update"]).arg(&pkg), &pkg));
    assert_browser_only(&run_native(&pkg), "std/web/navigation");

    // Package where only a dependency imports a browser-only module.
    let dep_pkg = root.join("dep-root");
    let dep = dep_pkg.join("vendor/browser-dep");
    fs::create_dir_all(dep_pkg.join("src")).unwrap();
    fs::create_dir_all(dep.join("src")).unwrap();
    fs::write(
        dep_pkg.join("seseragi.toml"),
        concat!(
            "[package]\n",
            "name = \"fixture/dep-root\"\n",
            "version = \"0.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n",
            "[run]\n",
            "entry = \"main\"\n",
            "target = \"process\"\n\n",
            "[dependencies]\n",
            "browserdep = { package = \"fixture/browser-dep\", path = \"vendor/browser-dep\" }\n",
        ),
    )
    .unwrap();
    fs::write(
        dep_pkg.join("src/main.ssrg"),
        "import { value } from \"browserdep\"\npub fn main -> Int = value ()\n",
    )
    .unwrap();
    fs::write(
        dep.join("seseragi.toml"),
        concat!(
            "[package]\n",
            "name = \"fixture/browser-dep\"\n",
            "version = \"1.0.0\"\n",
            "language = \">=0.1.0 <0.2.0\"\n\n",
            "[exports]\n",
            "\".\" = \"lib\"\n",
        ),
    )
    .unwrap();
    fs::write(
        dep.join("src/lib.ssrg"),
        "import * as st from \"std/web/storage\"\npub fn value -> Int = 42\n",
    )
    .unwrap();
    successful(bounded(
        cli().args(["lock", "update"]).arg(&dep_pkg),
        &dep_pkg,
    ));
    assert_browser_only(&run_native(&dep_pkg), "std/web/storage");

    // Portable web modules (std/web/html and std/web/svg) still run on native.
    let portable = root.join("portable-web.ssrg");
    fs::write(
        &portable,
        concat!(
            "import * as html from \"std/web/html\"\n",
            "import * as svg from \"std/web/svg\"\n",
            "pub effect fn main = do {\n",
            "  let empty: Array<svg.Svg<Unit>> = []\n",
            "  println (html.renderToString<Unit> (html.p { children: \"ok\" }))\n",
            "  println (html.renderToString (svg.toHtml (svg.g { children: empty })))\n",
            "}\n",
        ),
    )
    .unwrap();
    let output = run_native(&portable);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<p>ok</p>"), "{stdout}");
    assert!(stdout.contains("<g"), "{stdout}");
}

fn assert_missing(error: &Output, source: &Path) {
    assert_eq!(error.status.code(), Some(2), "{error:?}");
    assert!(error.stdout.is_empty(), "{error:?}");
    let text = String::from_utf8_lossy(&error.stderr);
    assert!(
        text.contains(&format!("{}:1:1: error[SES-RUST-0001]", source.display())),
        "{text}"
    );
    assert!(
        text.contains("entry function") && text.contains("not found"),
        "{text}"
    );
}

#[cfg(unix)]
mod watch {
    use super::*;
    use std::{
        process::Child,
        thread,
        time::{Duration, Instant},
    };

    struct Watcher(Child, std::path::PathBuf);
    impl Watcher {
        fn start(source: &Path, root: &Path) -> Self {
            use std::os::unix::process::CommandExt;
            let log = fs::File::create(root.join("watch.log")).unwrap();
            Self(
                cli()
                    .args(["dev", "--target", "native"])
                    .arg(source)
                    .process_group(0)
                    .stdout(log.try_clone().unwrap())
                    .stderr(log)
                    .spawn()
                    .unwrap(),
                root.join("watch.log"),
            )
        }
        fn stop(&mut self) {
            successful(
                Command::new("kill")
                    .args(["-INT", &self.0.id().to_string()])
                    .output()
                    .unwrap(),
            );
            wait(|| {
                self.0
                    .try_wait()
                    .unwrap()
                    .is_some_and(|status| status.success())
            });
            assert!(self.0.wait().unwrap().success());
        }
    }
    impl Drop for Watcher {
        fn drop(&mut self) {
            if thread::panicking() {
                eprintln!("{}", fs::read_to_string(&self.1).unwrap_or_default());
            }
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{}", self.0.id())])
                    .status();
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }
    fn wait(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !condition() {
            assert!(Instant::now() < deadline, "native watch deadline exceeded");
            thread::sleep(Duration::from_millis(100));
        }
    }
    fn log(root: &Path) -> String {
        fs::read_to_string(root.join("watch.log")).unwrap_or_default()
    }
    fn built(root: &Path) -> usize {
        log(root).matches("Built native app").count()
    }

    #[test]
    fn native_watch_rebuilds_entry_and_external_dependency_and_recovers_preserving_output() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let app = root.join("app");
        let dependency = root.join("dependency");
        package(&app);
        package(&dependency);
        fs::write(
            dependency.join("seseragi.toml"),
            "[package]\nname=\"fixture/dependency\"\nversion=\"0.0.0\"\nlanguage=\"^0.1.0\"\n[exports]\n\".\"=\"value\"\n",
        )
        .unwrap();
        fs::write(
            dependency.join("src/value.ssrg"),
            "pub fn message -> String = \"first\"\n",
        )
        .unwrap();
        let manifest = app.join("seseragi.toml");
        fs::write(&manifest, fs::read_to_string(&manifest).unwrap() + "\n[dependencies]\nvalue={ package=\"fixture/dependency\", path=\"../dependency\" }\n").unwrap();
        let entry = app.join("src/main.ssrg");
        fs::write(
            &entry,
            "import { message } from \"value\"\npub effect fn main = println (message ())\n",
        )
        .unwrap();
        successful(bounded(cli().args(["lock", "update"]).arg(&app), root));
        let mut watcher = Watcher::start(&app, root);
        wait(|| built(root) == 1);
        let output = app.join(".seseragi/dev");
        assert_eq!(
            successful(bounded(&mut Command::new(executable(&output)), root)).stdout,
            b"first\n"
        );
        let names = [
            "program.rs".to_owned(),
            "rust-backend.json".to_owned(),
            format!("program{}", std::env::consts::EXE_SUFFIX),
        ];
        let saved = names
            .iter()
            .map(|name| fs::read(output.join(name)).unwrap())
            .collect::<Vec<_>>();
        fs::write(
            dependency.join("src/value.ssrg"),
            "pub fn message -> String = missingName\n",
        )
        .unwrap();
        wait(|| log(root).contains("Build failed"));
        assert!(watcher.0.try_wait().unwrap().is_none());
        for (name, bytes) in names.iter().zip(saved) {
            assert_eq!(fs::read(output.join(name)).unwrap(), bytes);
        }
        fs::write(
            dependency.join("src/value.ssrg"),
            "pub fn message -> String = \"fixed\"\n",
        )
        .unwrap();
        wait(|| built(root) == 2);
        assert_eq!(
            successful(bounded(&mut Command::new(executable(&output)), root)).stdout,
            b"fixed\n"
        );
        fs::write(&entry, "import { message } from \"value\"\npub effect fn main = println (message () + \" entry\")\n").unwrap();
        wait(|| built(root) == 3);
        assert_eq!(
            successful(bounded(&mut Command::new(executable(&output)), root)).stdout,
            b"fixed entry\n"
        );
        watcher.stop();
    }

    #[test]
    fn native_file_watch_recovers_from_initial_compile_error() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let source = root.join("main.ssrg");
        fs::write(&source, "pub effect fn main = missingName\n").unwrap();
        let mut watcher = Watcher::start(&source, root);
        wait(|| log(root).contains("Build failed"));
        assert!(!executable(&root.join(".seseragi/dev")).exists());
        fs::write(&source, "pub effect fn main = println \"recovered\"\n").unwrap();
        wait(|| built(root) == 1);
        assert_eq!(
            successful(bounded(
                &mut Command::new(executable(&root.join(".seseragi/dev"))),
                root
            ))
            .stdout,
            b"recovered\n"
        );
        watcher.stop();
    }
}

#[test]
fn native_deep_recursion_reports_a_defect_like_the_ts_target() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let recursion = "fn deep n: Int -> Int = if n == 0 then 0 else 1 + deep (n - 1)\n\nfn count n: Int -> acc: Int -> Int = if n == 0 then acc else count (n - 1) (acc + 1)\n";
    for (name, main) in [
        (
            "direct.ssrg",
            "pub effect fn main -> Unit with Console fails ConsoleError = do {\n  println $ show $ count 10000000 0\n  println $ show $ deep 1000000\n}\n",
        ),
        (
            "fiber.ssrg",
            "pub effect fn main -> Unit with Console fails ConsoleError = do {\n  println $ show $ count 10000000 0\n  worker <- effects.fork $ println (show (deep 1000000))\n  effects.join worker\n}\n",
        ),
    ] {
        let source = root.join(name);
        fs::write(
            &source,
            format!("import * as effects from \"std/effect\"\n\n{recursion}\n{main}"),
        )
        .unwrap();
        let run = |target: &str| {
            bounded(
                cli()
                    .arg("run")
                    .arg(&source)
                    .args(["--target", target]),
                root,
            )
        };
        let ts = run("process");
        let native = run("native");
        for output in [&ts, &native] {
            assert_eq!(output.status.code(), Some(70), "{name}: {output:?}");
            assert_eq!(output.stdout, b"10000000\n", "{name}: {output:?}");
        }
        let ts = String::from_utf8(ts.stderr).unwrap();
        assert!(
            ts.ends_with(": Seseragi Defect: Maximum call stack size exceeded.\n"),
            "{name}: {ts}"
        );
        // Native reports the declaration of the function that ran out of stack.
        assert_eq!(
            String::from_utf8(native.stderr).unwrap(),
            format!("{name}:3:1: Seseragi Defect: Maximum call stack size exceeded.\n"),
        );
    }
}

#[test]
fn values_that_recurse_too_deeply_are_defects_on_both_targets() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("deep.ssrg");
    // None of these recurse through a named function.
    fs::write(
        &source,
        r#"import * as process from "std/process"
import * as effects from "std/effect"
import * as arrays from "std/array"
import * as sets from "std/set"

type Chain deriving Eq, Ord, Hash =
  | End
  | Link (Int, Chain)

fn chain n: Int -> Chain =
  reduce End (\next value -> Link (value, next)) (arrays.fromIterable (1..=n))

fn nested n: Int -> (Int -> Int) =
  reduce (\x -> x) (\previous _ -> \x -> 1 + previous x) (arrays.fromIterable (1..=n))

fn answer operation: String -> n: Int -> String = match operation {
  "eq" -> show (chain n == chain n)
  "ord" -> show (chain n < chain n)
  "hash" -> show (sets.size (sets.fromIterable [chain n, chain n]))
  _ -> show ((nested n) 0)
}

pub effect fn main = do {
  operations <- effects.mapError show (process.arguments ())
  effects.mapError show (println (match operations {
    [operation, "deep"] -> answer operation 500000
    [operation, _] -> answer operation 50
    _ -> "usage"
  }))
}
"#,
    )
    .unwrap();
    let native = root.join("native");
    successful(bounded(
        cli()
            .arg("build")
            .arg(&source)
            .args(["--target", "native", "--out-dir"])
            .arg(&native),
        root,
    ));
    for (operation, shallow) in [
        ("eq", "True\n"),
        ("ord", "False\n"),
        ("hash", "1\n"),
        ("closure", "50\n"),
    ] {
        let run = |depth: &str| {
            let ts = bounded(
                cli().arg("run").arg(&source).args(["--", operation, depth]),
                root,
            );
            let native = bounded(
                Command::new(native.join("program")).args([operation, depth]),
                root,
            );
            [ts, native]
        };
        for output in run("shallow") {
            assert_eq!(output.status.code(), Some(0), "{operation}: {output:?}");
            assert_eq!(String::from_utf8(output.stdout).unwrap(), shallow);
        }
        for output in run("deep") {
            assert_eq!(output.status.code(), Some(70), "{operation}: {output:?}");
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(
                error.starts_with("deep.ssrg:")
                    && error.ends_with(": Seseragi Defect: Maximum call stack size exceeded.\n"),
                "{operation}: {error}"
            );
        }
    }
}

#[test]
fn native_run_starts_a_package_in_its_directory_as_ts_does() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let app = root.join("app");
    package(&app);
    fs::write(
        app.join("src/main.ssrg"),
        "import * as process from \"std/process\"\nimport * as paths from \"std/path\"\nimport * as effects from \"std/effect\"\npub effect fn main -> Unit with Console, Process fails String = do { here <- process.currentDirectory () |> effects.mapError show; println (paths.render here) |> effects.mapError show }\n",
    )
    .unwrap();
    successful(bounded(cli().arg("lock").arg("update").arg(&app), root));
    // Both run the package from its parent directory, by a relative path.
    let run = |native| {
        let mut command = cli();
        command.current_dir(root).arg("run").arg("app");
        if native {
            command.args(["--target", "native"]);
        }
        successful(bounded(&mut command, root))
    };
    let ts = run(false);
    let native = run(true);
    let expected = format!("{}\n", app.canonicalize().unwrap().display());
    assert_eq!(String::from_utf8_lossy(&ts.stdout), expected);
    assert_eq!(String::from_utf8_lossy(&native.stdout), expected);
}
