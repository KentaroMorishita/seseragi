#[path = "../../test-support/native_runtime.rs"]
mod native_runtime;

#[allow(dead_code)]
#[path = "support/runtime_diagnostics.rs"]
mod diagnostics;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static SERIAL: AtomicUsize = AtomicUsize::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-cli-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        let scratch = Self(path.canonicalize().unwrap());
        let dependencies = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../node_modules");
        if dependencies.is_dir() {
            let link = scratch.0.join("node_modules");
            #[cfg(unix)]
            std::os::unix::fs::symlink(&dependencies, link).unwrap();
            #[cfg(windows)]
            prefix_process::successful(prefix_process::bounded(
                Command::new("node")
                    .args([
                        "-e",
                        "require('node:fs').symlinkSync(process.argv[1], process.argv[2], 'junction')",
                    ])
                    .arg(&dependencies)
                    .arg(link),
                &scratch.0,
            ));
        }
        scratch
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let dependencies = self.0.join("node_modules");
        #[cfg(unix)]
        let _ = fs::remove_file(dependencies);
        #[cfg(windows)]
        let _ = fs::remove_dir(dependencies);
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    native_runtime::configure(&mut command);
    command
}

#[test]
fn located_tail_calls_stay_stack_safe_and_keep_defect_positions() {
    let scratch = Scratch::new();
    let evidence = include_str!("../../../examples/spec/fixtures/rust-backend/tail-evidence.ssrg");
    let scalar = "fn count remaining: Int -> total: Int -> Int = if remaining == 0 then total else count (remaining - 1) (total + 1)\n";
    let failure = "fn broken remaining: Int -> Int = if remaining == 0 then 1 / 0 else broken (remaining - 1)\n";
    for (name, source, expected, code) in [
        ("deep", format!("{evidence}\n{scalar}pub effect fn main = do {{ println (show (probe ())); println (show (count 200000 0)) }}\n"), "(35, 42)\n200000\n", 0),
        ("defect", format!("{failure}pub effect fn main = println (show (broken 200000))\n"), "", 70),
    ] {
        let path = scratch.0.join(format!("{name}.ssrg"));
        fs::write(&path, &source).unwrap();
        for profile in ["development", "release"] {
            let output = scratch.0.join(format!("{name}-{profile}"));
            let built = cli().arg("build").arg(&path).args(["--profile", profile, "--out-dir"]).arg(&output).output().unwrap();
            assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
            if profile == "development" {
                let raw = fs::read_to_string(output.join("main.ts")).unwrap();
                assert!(raw.contains("while (true)"), "{raw}");
                assert!(raw.contains("$ssrg$atSource"), "locations must survive loop emission");
                if name == "deep" {
                    assert!(raw.contains("const $ssrg$scalarNext0 = $ssrg$atSource("), "scalar tail transfers must retain their call-site location");
                }
            }
            let manifest: serde_json::Value = serde_json::from_slice(&fs::read(output.join("artifact-manifest.json")).unwrap()).unwrap();
            for engine in ["bun", "node"] {
                let result = Command::new(engine).arg(output.join(manifest["entry"].as_str().unwrap())).output().unwrap();
                assert_eq!(result.status.code(), Some(code), "{name}/{profile}/{engine}: {}", String::from_utf8_lossy(&result.stderr));
                assert_eq!(result.stdout, expected.as_bytes());
                let diagnostic = if code == 70 {
                    diagnostics::defect_at_source(&path, &source, "1 / 0", "Seseragi Int division by zero")
                } else { String::new() };
                assert_eq!(result.stderr, diagnostic.as_bytes(), "{name}/{profile}/{engine}");
            }
        }
    }
}

#[path = "support/generic_impl_process.rs"]
mod prefix_process;

fn compare_raw_ts_and_native_fixtures(fixtures: &[(&str, i32)]) {
    use prefix_process::{bounded, runtime, successful};
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    for &(fixture, exit) in fixtures {
        let original = root.join(format!(
            "examples/spec/fixtures/rust-backend/{fixture}.ssrg"
        ));
        let expected = fs::read(original.with_extension("stdout")).unwrap();
        let source = fs::read_to_string(original).unwrap();
        let effect = source.contains("pub effect fn main");
        let directory = scratch.0.join(fixture);
        fs::create_dir(&directory).unwrap();
        let input = directory.join("main.ssrg");
        fs::write(
            &input,
            if effect {
                source.clone()
            } else {
                format!("{source}\npub effect fn main = println (show (probe ()))\n")
            },
        )
        .unwrap();
        let native = directory.join("native");
        successful(bounded(
            cli()
                .args(["experimental", "build-native"])
                .arg(&input)
                .args(["--entry", "main", "--out-dir"])
                .arg(&native),
            &directory,
        ));
        let output = bounded(
            Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
            &directory,
        );
        assert_eq!(output.status.code(), Some(exit), "{fixture}: {output:?}");
        assert_eq!(output.stdout, expected, "{fixture}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("managed-live=0"));
        let expected_defect = exit == 70;
        let expected_defect =
            expected_defect.then(|| diagnostics::ts_defect_from_native(&output.stderr));
        for (profile, build_profile) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let destination = directory.join(profile);
            successful(bounded(
                cli()
                    .arg("build")
                    .arg(&input)
                    .args(["--target", "process", "--profile", profile, "--out-dir"])
                    .arg(&destination),
                &directory,
            ));
            let raw = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new(
                    "main.ssrg",
                    "prefix/main",
                    &fs::read_to_string(&input).unwrap(),
                )
                .with_profile(build_profile),
            )
            .unwrap();
            let raw_path = destination.join("raw-original.ts");
            fs::write(&raw_path, raw.generated.typescript).unwrap();
            let config = serde_json::json!({"compilerOptions":{
                "strict":true,"noEmit":true,"skipLibCheck":false,"target":"ES2022",
                "module":"ESNext","moduleResolution":"Bundler","allowImportingTsExtensions":true,
                "types":["bun","node"],"typeRoots":[root.join("node_modules/@types")],
                "baseUrl":root,"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},
                "lib":["ES2023","DOM","DOM.Iterable"]},"files":[raw_path]});
            let config_path = destination.join("raw-tsconfig.json");
            fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
            successful(bounded(
                Command::new(runtime("node", &directory))
                    .arg(root.join("node_modules/typescript/bin/tsc"))
                    .args(["--project"])
                    .arg(&config_path),
                &directory,
            ));
            let manifest: serde_json::Value = serde_json::from_slice(
                &fs::read(destination.join("artifact-manifest.json")).unwrap(),
            )
            .unwrap();
            let entry = destination.join(manifest["entry"].as_str().unwrap());
            for engine in ["bun", "node"] {
                let output = bounded(
                    Command::new(runtime(engine, &directory))
                        .arg(&entry)
                        .env("PATH", ""),
                    &directory,
                );
                assert_eq!(
                    output.status.code(),
                    Some(exit),
                    "{fixture}/{profile}/{engine}: {output:?}"
                );
                assert_eq!(output.stdout, expected, "{fixture}/{profile}/{engine}");
                if exit == 70 {
                    assert_eq!(output.stderr, expected_defect.as_ref().unwrap().as_bytes());
                } else {
                    assert!(output.stderr.is_empty(), "{output:?}");
                }
            }
        }
    }
}

#[test]
fn returned_unit_functions_match_raw_strict_ts_and_native() {
    compare_raw_ts_and_native_fixtures(&[
        ("returned-unit-functions", 0),
        ("returned-unit-function-defect", 70),
    ]);
}

#[test]
fn returned_unit_functions_reject_nominal_and_generic_units_in_both_targets() {
    for source in [
        "pub type Unit = | FakeUnit\npub fn make -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "pub struct Unit { value: Int }\npub fn make -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "pub type Token = | FakeUnit\nalias Unit = Token\npub fn make -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "pub fn make<Unit> -> (Unit -> Int) = { fn value -> Int = 42; value }\n",
        "alias PreludeUnit = Unit\npub fn make<Unit> -> (PreludeUnit -> Int) = { fn value unit: Unit -> Int = 42; value }\n",
    ] {
        for profile in [
            seseragi_driver::BuildProfile::Development,
            seseragi_driver::BuildProfile::Release,
        ] {
            let input = seseragi_driver::CompileInput::new(
                "main.ssrg",
                "fixture/returned-unit-functions",
                source,
            )
            .with_profile(profile);
            let native = seseragi_driver::compile_core_module(input.clone()).unwrap_err();
            let ts = seseragi_driver::compile_module(input).unwrap_err();
            assert_eq!(native, ts, "{source}");
            assert_eq!(ts.diagnostics.len(), 1, "{source}\n{ts:#?}");
            assert_eq!(ts.diagnostics[0].code, "SES-T0101");
            assert_eq!(ts.diagnostics[0].message_key, "function.return-type-mismatch");
        }
    }
}

#[test]
fn native_polymorphic_globals_match_ts_in_both_profiles() {
    use prefix_process::{bounded, successful};
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-polymorphic-globals-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )));
    fs::create_dir(&scratch.0).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec/fixtures");
    for (input, expected) in [
        (
            fixtures.join("rust-backend/polymorphic-globals.ssrg"),
            fixtures.join("rust-backend/polymorphic-globals.stdout"),
        ),
        (
            fixtures.join("rust-backend-projects/polymorphic-globals"),
            fixtures.join("rust-backend-projects/polymorphic-globals/expected.stdout"),
        ),
    ] {
        let directory = scratch
            .0
            .join(if input.is_dir() { "package" } else { "file" });
        let input = prefix_process::copy_input(&input, &scratch.0);
        successful(bounded(
            cli()
                .args(["experimental", "build-native"])
                .arg(&input)
                .args(["--entry", "main", "--out-dir"])
                .arg(&directory),
            &scratch.0,
        ));
        let native = successful(bounded(
            Command::new(directory.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
            &scratch.0,
        ));
        assert_eq!(native.stdout, fs::read(expected).unwrap());
        assert!(String::from_utf8_lossy(&native.stderr).contains("managed-live=0"));
        for profile in ["development", "release"] {
            let ts = successful(bounded(
                cli().arg("run").arg(&input).args(["--profile", profile]),
                &scratch.0,
            ));
            assert_eq!(native.stdout, ts.stdout, "{input:?}: {profile}");
        }
    }
}

#[test]
fn list_prefix_decisions_and_effects_match_raw_strict_ts_and_native() {
    compare_raw_ts_and_native_fixtures(&[
        ("list-prefix-kernel", 0),
        ("list-prefix-decisions", 0),
        ("list-prefix-effects", 0),
    ]);
}

#[test]
fn closed_display_dictionaries_keep_raw_types_values_cold_effects_and_cleanup() {
    compare_raw_ts_and_native_fixtures(&[
        ("tuple-show-kernel", 0),
        ("closed-display-values", 0),
        ("closed-collection-display", 0),
        ("tuple-display", 0),
        ("tuple-nominal", 0),
        ("closed-display-effects", 0),
        ("tuple-effects", 0),
        ("closed-display-defect", 70),
        ("tuple-defect", 70),
    ]);
}

#[test]
fn array_index_matches_keep_values_order_defects_and_cleanup() {
    compare_raw_ts_and_native_fixtures(&[
        ("array-index-match", 0),
        ("array-index-effects", 0),
        ("array-index-match-defect", 70),
    ]);
}

#[test]
fn closed_display_factories_are_lazy_on_fresh_bun_and_node_modules() {
    use prefix_process::{bounded, runtime, successful};
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let source =
        include_str!("../../../examples/spec/fixtures/rust-backend/tuple-show-kernel.ssrg");
    for (name, profile) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let compiled = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new("main.ssrg", "display/main", source)
                .with_profile(profile),
        )
        .unwrap();
        assert_eq!(compiled.typescript_ir.closed_display_dictionaries.len(), 1);
        let directory = scratch.0.join(name);
        fs::create_dir(&directory).unwrap();
        let file = directory.join("original.ts");
        fs::write(&file, compiled.generated.typescript).unwrap();
        let output = bounded(
            Command::new(runtime("bun", &directory))
                .arg(root.join("scripts/probes/closed-display-probe.ts"))
                .arg(&file)
                .current_dir(&root),
            &directory,
        );
        successful(output.clone());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout)
                .matches("\"zeroStepCold\":true")
                .count(),
            2
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout)
                .matches("\"changingInputs\":1000")
                .count(),
            2
        );
    }
}

#[test]
fn native_int_division_matches_ts_profiles_and_awaits_cleanup_on_defect() {
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let fixtures = root.join("examples/spec/fixtures/rust-backend");
    let engines = ["bun", "node"].map(|name| {
        let located = Command::new(if cfg!(windows) { "where" } else { "which" })
            .arg(name)
            .output()
            .unwrap();
        assert!(located.status.success());
        PathBuf::from(
            String::from_utf8(located.stdout)
                .unwrap()
                .lines()
                .next()
                .unwrap(),
        )
    });
    for (name, code) in [
        ("int-division", 0),
        ("int-division-effects", 0),
        ("int-division-defect", 70),
    ] {
        let source = fixtures.join(format!("{name}.ssrg"));
        let source = prefix_process::copy_input(&source, &scratch.0);
        let expected = if code == 0 {
            fs::read(fixtures.join(format!("{name}.stdout"))).unwrap()
        } else {
            vec![]
        };
        let destination = scratch.0.join(format!("{name}-native"));
        let built = cli()
            .args(["experimental", "build-native"])
            .arg(&source)
            .args(["--entry", "main", "--out-dir"])
            .arg(&destination)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let cwd = scratch.0.join(format!("{name}-native-run"));
        fs::create_dir(&cwd).unwrap();
        let native = Command::new(destination.join(if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        }))
        .current_dir(&cwd)
        .env("PATH", "")
        .env("SESERAGI_NATIVE_METRICS", "1")
        .output()
        .unwrap();
        assert_eq!(
            native.status.code(),
            Some(code),
            "{name}: {}",
            String::from_utf8_lossy(&native.stderr)
        );
        assert_eq!(native.stdout, expected, "{name}");
        assert!(String::from_utf8_lossy(&native.stderr).contains("managed-live=0"));
        if code == 70 {
            assert!(String::from_utf8_lossy(&native.stderr).contains("Int division by zero"));
            assert_eq!(
                fs::read(cwd.join("trace.txt")).unwrap(),
                b"acquire\nsaved\nrelease\n"
            );
        }
        let expected_defect = code == 70;
        let expected_defect =
            expected_defect.then(|| diagnostics::ts_defect_from_native(&native.stderr));
        for (profile, value) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let output = scratch.0.join(format!("{name}-{profile}"));
            let built = cli()
                .arg("build")
                .arg(&source)
                .args(["--profile", profile, "--out-dir"])
                .arg(&output)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{name}/{profile}: {}",
                String::from_utf8_lossy(&built.stderr)
            );
            let text = fs::read_to_string(&source).unwrap();
            let raw = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new("division.ssrg", "proof/division", &text)
                    .with_profile(value),
            )
            .unwrap();
            fs::write(output.join("raw.ts"), raw.generated.typescript).unwrap();
            let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root.join("node_modules/@types")],"baseUrl":root,"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2022","DOM"],"allowImportingTsExtensions":true,"skipLibCheck":false},"files":["raw.ts"]});
            fs::write(
                output.join("tsconfig.json"),
                serde_json::to_vec(&config).unwrap(),
            )
            .unwrap();
            let strict = Command::new(&engines[1])
                .arg(root.join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(output.join("tsconfig.json"))
                .output()
                .unwrap();
            assert!(
                strict.status.success(),
                "{name}/{profile}: {}{}",
                String::from_utf8_lossy(&strict.stdout),
                String::from_utf8_lossy(&strict.stderr)
            );
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(output.join("artifact-manifest.json")).unwrap())
                    .unwrap();
            for (index, engine) in engines.iter().enumerate() {
                let cwd = scratch.0.join(format!("{name}-{profile}-run-{index}"));
                fs::create_dir(&cwd).unwrap();
                let result = Command::new(engine)
                    .arg(output.join(manifest["entry"].as_str().unwrap()))
                    .current_dir(&cwd)
                    .env("PATH", "")
                    .output()
                    .unwrap();
                assert_eq!(
                    result.status.code(),
                    Some(code),
                    "{name}/{profile}/{index}: {}",
                    String::from_utf8_lossy(&result.stderr)
                );
                assert_eq!(result.stdout, expected, "{name}/{profile}/{index}");
                if code == 70 {
                    assert_eq!(result.stderr, expected_defect.as_ref().unwrap().as_bytes());
                    assert_eq!(
                        fs::read(cwd.join("trace.txt")).unwrap(),
                        b"acquire\nsaved\nrelease\n"
                    );
                } else {
                    assert!(
                        result.stderr.is_empty(),
                        "{name}/{profile}/{index}: {}",
                        String::from_utf8_lossy(&result.stderr)
                    );
                }
            }
        }
    }
}

#[test]
fn represented_repeated_alias_head_emits_without_changing_the_original_source() {
    let declarations = "type Pair<A, B> = | Pair (A, B)\nalias Repeated<A> = Pair<A, A>\ntrait Tag<F<_>> { fn tag<A> value: F<A> -> String }\ninstance Tag<Repeated> { fn tag<A> value: Pair<A, A> -> String = \"box\" }\n";
    assert_represented_alias_head(declarations);
}

#[test]
fn represented_structural_alias_heads_emit_without_changing_the_original_sources() {
    // Preserve the exact declarations that were formerly refused, including
    // the contravariant function slot. Emission/build must not run the entry.
    for declarations in [
        "alias Arrow<A> = A -> Int\ntrait Tag<F<_>> { fn tag<A> value: F<A> -> String }\ninstance Tag<Arrow> { fn tag<A> value: (A -> Int) -> String = \"arrow\" }\n",
        "alias Fields<A> = { value: A }\ntrait Tag<F<_>> { fn tag<A> value: F<A> -> String }\ninstance Tag<Fields> { fn tag<A> value: { value: A } -> String = \"fields\" }\n",
    ] {
        assert_represented_alias_head(declarations);
    }
}

fn assert_represented_alias_head(declarations: &str) {
    let scratch = Scratch::new();
    let source = format!("// 雫\n{declarations}\npub effect fn main = println \"MUST_NOT_RUN\"\n");
    let path = scratch.0.join("represented-constructor-λ.ssrg");
    fs::write(&path, &source).unwrap();
    let rust = scratch.0.join("represented-constructor.rs");
    let output = cli()
        .env("PATH", "")
        .args(["experimental", "emit-rust"])
        .arg(&path)
        .args(["--entry", "main", "--output"])
        .arg(&rust)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("MUST_NOT_RUN"));
    assert!(rust.is_file());
    assert!(rust.with_extension("rust-backend.json").is_file());
    for profile in ["development", "release"] {
        let directory = scratch.0.join(profile);
        let output = cli()
            .arg("build")
            .arg(&path)
            .args(["--profile", profile, "--out-dir"])
            .arg(&directory)
            .output()
            .unwrap();
        assert!(output.status.success(), "{profile}: {output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("MUST_NOT_RUN"));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("artifact-manifest.json")).unwrap())
                .unwrap();
        assert!(directory
            .join(manifest["entry"].as_str().unwrap())
            .is_file());
    }
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn alias_head_conflicts_and_unrepresented_parameters_reject_before_output() {
    let scratch = Scratch::new();
    for (name, source, code) in [
        ("generic-unit-callback-owner", "fn invoke<A> callback: (Unit -> A) -> A = callback ()\nfn selected<Unit> value: Unit -> String where Show<Unit> = invoke (\\_: Unit -> show value)\n", "SES-T0101"),
        ("generic-unit-show-annotation-owner", "alias PreludeUnit = Unit\nfn selected<Unit> value: Unit -> String where Show<Unit> = { let display: Unit -> String = \\_: PreludeUnit -> \"wrong\"; display value }\n", "SES-T0101"),
        ("omitted-unit-nonunit", "fn selected<Unit> -> (Unit -> Bool) = \\value -> False\nfn probe -> Bool = { let next: Int -> Bool = selected<Int> 7; next 1 }\n", "SES-T0101"),
        ("omitted-unit-nominal", "type Unit = | LocalUnit\nfn selected<A> -> (A -> Bool) = \\value -> False\nfn probe -> Bool = { let next: Int -> Bool = selected<Int> LocalUnit; next 1 }\n", "SES-T0101"),
        ("explicit-unit-generic", "fn selected<Unit> value: Unit -> Unit = value\nfn probe -> Int = selected<Int> ()\n", "SES-T0101"),
        ("duplicate", "type Label = | Label\nalias Name = Label\ninstance Show<Name> { fn show value: Label -> String = \"alias\" }\ninstance Show<Label> { fn show value: Label -> String = \"label\" }\n", "SES-T0202"),
        ("generic-concrete", "type Box<A> = | Box A\nalias Wrapped<A> = Box<A>\ninstance<A> Show<Wrapped<A>> { fn show value: Box<A> -> String = \"generic\" }\ninstance Show<Box<Int>> { fn show value: Box<Int> -> String = \"int\" }\n", "SES-T0202"),
        ("fundep-output", "type Box<A> = | Box A\ninstance<A> Add<Box<A>, Int, Int> { fn add left: Box<A> -> right: Int -> Int = right }\ninstance Add<Box<Bool>, Int, String> { fn add left: Box<Bool> -> right: Int -> String = \"bad\" }\n", "SES-T0202"),
        ("generic-duplicate", "type Box<A> = | Box A\nalias Wrapped<A> = Box<A>\ninstance<A> Show<Wrapped<A>> { fn show value: Box<A> -> String = \"alias\" }\ninstance<B> Show<Box<B>> { fn show value: Box<B> -> String = \"box\" }\n", "SES-T0202"),
        ("standard-duplicate", "alias Number = Int\ninstance Show<Number> { fn show value: Int -> String = \"number\" }\n", "SES-T0202"),
        ("erased-parameter", "type Label = | Label\nalias Erased<A> = Label\ninstance<A> Show<Erased<A>> { fn show value: Label -> String = \"label\" }\n", "SES-T0101"),
        ("method-hole-contract", "alias Id<A> = A\ntrait Tag<A> { fn tag value: Int -> String }\ninstance Tag<Int> { fn tag value: Id<_> -> String = \"unused\" }\n", "SES-T0601"),
        ("invalid-function-method", "alias Arrow<A> = A -> Int\ntrait Tag<F<_>> { fn tag<A> value: F<A> -> String }\ninstance Tag<Arrow> { fn tag<A> value: (Bool -> Int) -> String = \"arrow\" }\n", "SES-T0101"),
        ("invalid-record-method", "alias Fields<A> = { value: A }\ntrait Tag<F<_>> { fn tag<A> value: F<A> -> String }\ninstance Tag<Fields> { fn tag<A> value: { value: Bool } -> String = \"fields\" }\n", "SES-T0101"),
        ("unrepresented-erased-prefix", "alias Shape<T, A> = { value: A }\ntrait Tag<F<_>> { fn tag<A, B> value: F<A> -> String }\ninstance<T> Tag<Shape<T>> { fn tag<A, B> value: { value: A } -> String = \"unused\" }\n", "SES-T0101"),
    ] {
        let path = scratch.0.join(format!("{name}-λ.ssrg"));
        let full_source = format!("// 雫\n{source}\npub effect fn main = println \"MUST_NOT_RUN\"\n");
        fs::write(&path, &full_source).unwrap();
        let rust = scratch.0.join(format!("{name}.rs"));
        let output = cli().env("PATH", "").args(["experimental", "emit-rust"])
            .arg(&path).args(["--entry", "main", "--output"]).arg(&rust).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{name}: {output:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(code), "{output:?}");
        assert!(!rust.exists());
        assert!(!rust.with_extension("rust-backend.json").exists());
        for profile in ["development", "release"] {
            let directory = scratch.0.join(format!("{name}-{profile}"));
            let output = cli().env("PATH", "").arg("build").arg(&path)
                .args(["--profile", profile, "--out-dir"]).arg(&directory).output().unwrap();
            assert_eq!(output.status.code(), Some(2), "{name}/{profile}: {output:?}");
            assert!(output.stdout.is_empty());
            assert!(!directory.exists());
            let output = cli().env("PATH", "").arg("run").arg(&path)
                .args(["--profile", profile, "--diagnostic-format", "json"]).output().unwrap();
            assert_eq!(output.status.code(), Some(2), "{name}/{profile}: {output:?}");
            assert!(output.stdout.is_empty());
            let diagnostics: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
            assert!(diagnostics.to_string().contains(code));
            assert!(diagnostics.to_string().contains("utf-8"));
            if name.starts_with("unrepresented-") || name.starts_with("invalid-") {
                let modules = diagnostics["diagnostics"].as_array().unwrap();
                assert_eq!(modules.len(), 1);
                assert_eq!(modules[0]["path"], path.to_str().unwrap());
                let artifact = &modules[0]["diagnostics"];
                assert_eq!(artifact["positionEncoding"], "utf-8");
                let key = if name.starts_with("invalid-") {
                    "trait.instance-method-signature-mismatch"
                } else {
                    "trait.instance-head-unresolved"
                };
                let error = artifact["diagnostics"].as_array().unwrap()
                    .iter()
                    .find(|error| error["messageKey"] == key)
                    .unwrap_or_else(|| panic!("{diagnostics}"));
                let start = error["primary"]["start"].as_u64().unwrap() as usize;
                let end = error["primary"]["end"].as_u64().unwrap() as usize;
                let instance = source.lines().find(|line| line.starts_with("instance")).unwrap();
                let expected = if name.starts_with("invalid-") {
                    instance.split_once("{ ").unwrap().1.strip_suffix(" }").unwrap()
                } else {
                    instance
                };
                assert_eq!(&full_source[start..end], expected);
            }
        }
        assert_eq!(fs::read_to_string(path).unwrap(), full_source);
    }
}

#[test]
fn incomplete_instance_contracts_reject_before_emission_or_execution() {
    let scratch = Scratch::new();
    let artifacts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec/artifacts");
    for (schema, name, code) in [
        ("schema-1", "incomplete-trait-method", "SES-P0001"),
        (
            "semantic-diagnostics-schema-1",
            "unit-method-nonunit-argument",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "unit-method-extra-argument",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "unit-method-nominal-argument",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "saved-unit-nominal-argument",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "saved-unit-parameter-argument",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "implicit-unit-provider-mismatch",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "implicit-unit-result-mismatch",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "implicit-unit-owner-mismatch",
            "SES-T0101",
        ),
        ("schema-1", "incomplete-instance-method", "SES-P0001"),
        ("schema-1", "missing-instance-result", "SES-P0001"),
        ("schema-1", "trait-method-body", "SES-P0001"),
        (
            "semantic-diagnostics-schema-1",
            "missing-standard-instance-method",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "missing-custom-instance-method",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "wrong-standard-instance-signature",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "missing-generic-instance-method",
            "SES-T0101",
        ),
        (
            "semantic-diagnostics-schema-1",
            "trait-method-type-parameter-shadow",
            "SES-N0002",
        ),
        (
            "semantic-diagnostics-schema-1",
            "local-function-type-parameter-shadow",
            "SES-N0002",
        ),
    ] {
        let source = scratch.0.join(format!("{name}-λ.ssrg"));
        fs::write(
            &source,
            fs::read_to_string(artifacts.join(schema).join(name).join("main.ssrg")).unwrap()
                + "\npub effect fn main = println \"must not run\"\n",
        )
        .unwrap();
        let rust = scratch.0.join(format!("{name}.rs"));
        let output = cli()
            .env("PATH", "")
            .args(["experimental", "emit-rust"])
            .arg(&source)
            .args(["--entry", "main"])
            .arg("--output")
            .arg(&rust)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{name}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{name}: {output:?}"
        );
        assert!(output.stdout.is_empty());
        assert!(!rust.exists());
        assert!(!rust.with_extension("rust-backend.json").exists());
        let native_directory = scratch.0.join(format!("{name}-native"));
        let output = cli()
            .env("PATH", "")
            .args(["experimental", "build-native"])
            .arg(&source)
            .args(["--entry", "main"])
            .arg("--out-dir")
            .arg(&native_directory)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{name}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{name}: {output:?}"
        );
        assert!(output.stdout.is_empty());
        assert!(!native_directory.exists());
        for profile in ["development", "release"] {
            let directory = scratch.0.join(format!("{name}-{profile}"));
            let output = cli()
                .env("PATH", "")
                .arg("build")
                .arg(&source)
                .args(["--profile", profile, "--out-dir"])
                .arg(&directory)
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(2),
                "{name}/{profile}: {output:?}"
            );
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(code),
                "{output:?}"
            );
            assert!(output.stdout.is_empty());
            assert!(!directory.exists());
            let output = cli()
                .env("PATH", "")
                .arg("run")
                .arg(&source)
                .args(["--profile", profile])
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(2),
                "{name}/{profile}: {output:?}"
            );
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(code),
                "{output:?}"
            );
            assert!(output.stdout.is_empty());
        }
    }
}

#[test]
fn native_project_links_path_packages_dictionaries_and_ref_callbacks() {
    let scratch = Scratch::new();
    for (fixture, count) in [
        ("linked", 5),
        ("globals", 4),
        ("scalar-globals", 4),
        ("tuple-display", 3),
        ("array-display", 3),
        ("deprecation", 3),
        ("instance-alias", 3),
        ("instance-disjoint", 3),
        ("alias-constructor", 3),
        ("imported-return", 3),
        ("local-dictionaries", 3),
        ("method-dictionaries", 3),
        ("hkt-return", 3),
        ("array-index", 3),
        ("generalized-methods", 3),
        ("trait-methods", 3),
        ("constructor-methods", 3),
        ("method-constructors", 3),
        ("method-direct-wheres", 3),
        ("unit-providers", 3),
        ("unit-methods", 3),
        ("saved-unit-methods", 3),
        ("implicit-unit-functions", 3),
        ("unit-binder-functions", 3),
        ("method-wheres", 3),
    ] {
        let project = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/spec/fixtures/rust-backend-projects")
            .join(fixture);
        let project = prefix_process::copy_input(&project, &scratch.0);
        for entry in ["main", "probe"] {
            let directory = scratch.0.join(fixture).join(entry);
            let built = cli()
                .args(["experimental", "build-native"])
                .arg(&project)
                .args(["--entry", entry, "--out-dir"])
                .arg(&directory)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{}",
                String::from_utf8_lossy(&built.stderr)
            );
            let executable = directory.join(if cfg!(windows) {
                "program.exe"
            } else {
                "program"
            });
            let native = Command::new(executable)
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1")
                .output()
                .unwrap();
            assert!(
                native.status.success(),
                "{}",
                String::from_utf8_lossy(&native.stderr)
            );
            let expected = fs::read(project.join(if entry == "main" {
                "expected.stdout"
            } else {
                "probe.stdout"
            }))
            .unwrap();
            assert_eq!(native.stdout, expected);
            if entry == "main" {
                assert!(String::from_utf8_lossy(&native.stderr).contains("managed-live=0"));
                for profile in ["development", "release"] {
                    let ts = cli()
                        .arg("run")
                        .arg(&project)
                        .args(["--profile", profile])
                        .output()
                        .unwrap();
                    assert!(
                        ts.status.success(),
                        "{}",
                        String::from_utf8_lossy(&ts.stderr)
                    );
                    assert_eq!(native.stdout, ts.stdout, "{profile}");
                }
            }
            let metadata: serde_json::Value =
                serde_json::from_slice(&fs::read(directory.join("rust-backend.json")).unwrap())
                    .unwrap();
            assert_eq!(metadata["modules"].as_array().unwrap().len(), count);
            assert!(metadata["entry"]
                .as_str()
                .unwrap()
                .ends_with(&format!("::main::{entry}")));
        }
    }
}

fn copy_project(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_project(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn write_project_lock(project: &Path) {
    let lock = seseragi_project::generate_lockfile(project).unwrap();
    fs::write(
        project.join("seseragi.lock"),
        seseragi_project::write_lockfile(&lock),
    )
    .unwrap();
}

#[test]
fn native_project_rejects_imported_boundaries_and_stale_locks_without_outputs() {
    let scratch = Scratch::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/rust-backend-projects/linked");
    for kind in ["private", "opaque", "unsupported", "stale", "missing"] {
        let project = scratch.0.join(kind);
        copy_project(&fixture, &project);
        let library = project.join("vendor/model/src/lib.ssrg");
        let main = project.join("src/main.ssrg");
        let (expected, source, needle) = match kind {
            "private" => {
                fs::write(&main, "import { privateValue } from \"model\"\npub fn probe -> Int = privateValue ()\n").unwrap();
                ("SES-N0104", Some(main.clone()), "privateValue")
            }
            "opaque" => {
                fs::write(&library, "pub opaque struct Secret { value: Int }\npub fn secret -> Secret = Secret { value: 1 }\n").unwrap();
                fs::write(
                    &main,
                    "import { secret } from \"model\"\npub fn probe -> Int = (secret ()).value\n",
                )
                .unwrap();
                ("error[", Some(main.clone()), "value")
            }
            "unsupported" => {
                let import = "import * as nav from \"std/web/navigation\"\n";
                let addition = "\npub let unsupported: nav.Url -> String = nav.renderUrl\n";
                let source = fs::read_to_string(&library).unwrap();
                fs::write(&library, format!("{import}{source}{addition}")).unwrap();
                ("SES-RUST-0001", Some(library.clone()), "nav.renderUrl")
            }
            _ => ("SES-K0102", None, ""),
        };
        if kind != "stale" && kind != "missing" {
            write_project_lock(&project);
        } else if kind == "stale" {
            fs::write(
                &library,
                fs::read_to_string(&library).unwrap() + "\n// changed source\n",
            )
            .unwrap();
        } else {
            fs::remove_file(project.join("seseragi.lock")).unwrap();
        }
        let directory = scratch.0.join(format!("out-{kind}"));
        let output = cli()
            .args(["experimental", "build-native"])
            .arg(&project)
            .args(["--entry", "probe", "--out-dir"])
            .arg(&directory)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{kind}");
        let diagnostics = String::from_utf8(output.stderr).unwrap();
        assert!(diagnostics.contains(expected), "{kind}: {diagnostics}");
        if let Some(source) = source {
            assert!(
                diagnostics.contains(source.to_str().unwrap()),
                "{kind}: {diagnostics}"
            );
            assert!(
                diagnostics.contains(needle) || diagnostics.contains(".."),
                "{kind}: {diagnostics}"
            );
            if kind == "unsupported" {
                // The backend error points at the expression by line and column.
                let text = fs::read_to_string(&source).unwrap();
                let start = text.find(needle).unwrap();
                let line = text[..start].matches('\n').count() + 1;
                let column = start - text[..start].rfind('\n').map_or(0, |at| at + 1) + 1;
                assert!(
                    diagnostics.contains(&format!(
                        "{}:{line}:{column}: error[SES-RUST-0001]",
                        source.display()
                    )),
                    "{kind}: {diagnostics}"
                );
                assert!(
                    diagnostics.contains(&format!("^{}", "^".repeat(needle.len() - 1))),
                    "{kind}: {diagnostics}"
                );
                assert!(!diagnostics.contains("seseragi:"), "{kind}: {diagnostics}");
            }
        }
        assert!(
            !directory.exists(),
            "unsupported project created outputs: {kind}"
        );
    }
}

#[test]
fn native_project_accepts_formerly_unsupported_imported_operations() {
    let scratch = Scratch::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/rust-backend-projects/linked");
    for (name, import, addition) in [
        ("power", "", "\npub fn unsupported -> Float = 2.0 ** 3.0\n"),
        ("regex", "import * as regex from \"std/regex\"\n", "\npub fn unsupported -> Either<regex.RegexCompileError, regex.Regex> = regex.compile \"x\"\n"),
    ] {
        let project = scratch.0.join(name);
        copy_project(&fixture, &project);
        let library = project.join("vendor/model/src/lib.ssrg");
        let source = fs::read_to_string(&library).unwrap();
        fs::write(&library, format!("{import}{source}{addition}")).unwrap();
        write_project_lock(&project);
        let output = scratch.0.join(format!("{name}.rs"));
        let result = cli()
            .env("PATH", "")
            .args(["experimental", "emit-rust"])
            .arg(&project)
            .args(["--entry", "probe", "--output"])
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(output.is_file());
        assert!(output.with_extension("rust-backend.json").is_file());
    }
}

#[test]
fn native_cli_and_ts_backend_agree_on_canonical_fixtures() {
    let scratch = Scratch::new();
    for name in [
        "ownership",
        "shared-values",
        "recursive-adt",
        "structural-record",
        "higher-kinded",
        "nested-dictionary",
        "tail-recursion",
        "tail-capture",
        "tail-evidence",
        "let-shadowing",
        "scalar-tail-loop",
        "scalar-tail-operators",
        "scalar-global",
        "char-unicode",
        "integer-literals",
        "float-values",
        "list-core",
        "list-tail",
        "tuple-display",
        "tuple-nominal",
        "array-display",
        "array-nominal",
        "array-index",
        "instance-contracts",
        "deprecation",
        "instance-alias",
        "instance-disjoint",
        "constructor-disjoint",
        "alias-constructor",
        "local-dictionaries",
        "local-dictionaries-inherited",
        "method-dictionaries",
        "hkt-callables",
        "binding-scope",
        "unit-binder-function-values",
        "unit-binder-function-trace",
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../examples/spec/fixtures/rust-backend/{name}.ssrg"
        ));
        let path = prefix_process::copy_input(&path, &scratch.0);
        let destination = scratch.0.join(name);
        let built = cli()
            .args(["experimental", "build-native"])
            .arg(&path)
            .args(["--entry", "probe", "--out-dir"])
            .arg(&destination)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let executable = destination.join(if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        });
        let native = Command::new(&executable).env("PATH", "").output().unwrap();
        assert!(
            native.status.success(),
            "{}",
            String::from_utf8_lossy(&native.stderr)
        );
        assert!(
            native.stderr.is_empty(),
            "experimental metrics must not leak into ordinary output"
        );
        let metadata: serde_json::Value =
            serde_json::from_slice(&fs::read(destination.join("rust-backend.json")).unwrap())
                .unwrap();
        assert_eq!(metadata["backend"], "rust");
        assert_eq!(metadata["stability"], "experimental");
        assert_eq!(metadata["module"], "experimental/main");
        let source = fs::read_to_string(&path).unwrap();
        // A fixture may already provide the same oracle through its Effect main.
        let source = if source.contains("pub effect fn main") {
            source
        } else {
            format!("{source}\npub effect fn main = println (show (probe ()))\n")
        };
        let oracle_path = scratch.0.join(format!("{name}-oracle.ssrg"));
        fs::write(&oracle_path, source).unwrap();
        for profile in ["development", "release"] {
            let ts = cli()
                .arg("run")
                .arg(&oracle_path)
                .args(["--profile", profile])
                .output()
                .unwrap();
            assert!(
                ts.status.success(),
                "{name}/{profile}: {}",
                String::from_utf8_lossy(&ts.stderr)
            );
            assert_eq!(native.stdout, ts.stdout, "{name}/{profile}");
        }
    }
}

#[test]
fn collection_normal_bodies_typecheck_and_match_fresh_bun_and_node() {
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for fixture in [
        "list-core",
        "list-tail",
        "tuple-display",
        "tuple-nominal",
        "array-display",
        "array-nominal",
        "array-index",
        "instance-alias",
        "instance-disjoint",
        "constructor-disjoint",
        "alias-constructor",
        "local-dictionaries",
        "method-dictionaries",
        "hkt-callables",
        "binding-scope",
    ] {
        let fixture_path = root.join(format!(
            "examples/spec/fixtures/rust-backend/{fixture}.ssrg"
        ));
        let source = fs::read_to_string(&fixture_path).unwrap();
        for (name, profile) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let compiled = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new("main.ssrg", "lists/main", &source)
                    .with_profile(profile),
            )
            .unwrap();
            let directory = scratch.0.join(format!("{fixture}-{name}"));
            fs::create_dir_all(&directory).unwrap();
            let emitted = directory.join("generated.ts");
            fs::write(&emitted, compiled.generated.typescript).unwrap();
            let output = Command::new("bun")
                .arg(root.join("scripts/probes/list-probe.ts"))
                .arg(&emitted)
                .arg(fixture_path.with_extension("stdout"))
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{fixture}/{name}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stdout)
                    .matches("\"normalBody\":true")
                    .count(),
                2
            );
        }
    }
}

#[test]
fn unicode_character_fixture_agrees_on_bun_and_node() {
    let scratch = Scratch::new();
    let source = include_str!("../../../examples/spec/fixtures/rust-backend/char-unicode.ssrg");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (name, profile) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let compiled = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new("main.ssrg", "chars/main", source)
                .with_profile(profile),
        )
        .unwrap();
        let directory = scratch.0.join(name);
        fs::create_dir_all(&directory).unwrap();
        let emitted = directory.join("generated.ts");
        fs::write(&emitted, compiled.generated.typescript).unwrap();
        let output = Command::new("bun")
            .arg(root.join("scripts/probes/char-probe.ts"))
            .arg(&emitted)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout)
                .matches("\"unicodeCodePoints\":1114113")
                .count(),
            2
        );
    }
}

#[test]
fn float_normal_bodies_typecheck_and_match_bun_node_across_binary64_values() {
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = include_str!("../../../examples/spec/fixtures/rust-backend/float-values.ssrg");
    let core = seseragi_driver::compile_core_module(seseragi_driver::CompileInput::new(
        "floats.ssrg",
        "floats/main",
        source,
    ))
    .unwrap();
    let artifact = seseragi_backend_rust::emit_rust_module(&core.core_ir, "probe").unwrap();
    let display = format!(
        "v_{}_direct",
        "floats/main::display"
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    // Invoke the unchanged generated callable. Only the standalone test entry
    // is replaced, so the compiler's Float body and runtime are the product's.
    let harness = r#"
fn main() {
 let mut state=0x5eed6123_u64; let mut digest=0xcbf29ce484222325_u64;
 let mut cases=0;
 let mut check=|bits| {
  let text=<DISPLAY>(vec![],V::Float(f64::from_bits(bits))).render();
  for byte in text.bytes().chain(std::iter::once(0)) {
   digest=(digest ^ byte as u64).wrapping_mul(0x100000001b3);
  }
  cases+=1;
 };
 for _ in 0..100000 { state^=state<<13;state^=state>>7;state^=state<<17;check(state); }
 for exponent in -1074..=1023 {
  let bits=if exponent < -1022 {1_u64 << (exponent+1074)} else {((exponent+1023) as u64)<<52};
  check(bits);check(bits+1);check(bits-1);
 }
 clear_dictionaries();assert_eq!(LIVE.with(Cell::get),0);
 println!("{{\"formatCases\":{},\"digest\":\"{:x}\"}}",cases,digest);
}
"#
    .replace("<DISPLAY>", &display);
    let main = artifact.source.rfind("fn main()").unwrap();
    let rust = scratch.0.join("format.rs");
    native_runtime::write_program(&rust, artifact.source[..main].to_owned() + &harness).unwrap();
    let executable = scratch.0.join(if cfg!(windows) {
        "format.exe"
    } else {
        "format"
    });
    let compiled = Command::new("rustc")
        .args(["--edition=2021", "-O", "-o"])
        .arg(&executable)
        .arg(&rust)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let native = Command::new(&executable).env("PATH", "").output().unwrap();
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    let expected: serde_json::Value = serde_json::from_slice(&native.stdout).unwrap();
    assert_eq!(expected["formatCases"], 106294);
    for (name, profile) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let compiled = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new("floats.ssrg", "floats/main", source)
                .with_profile(profile),
        )
        .unwrap();
        let directory = scratch.0.join(name);
        fs::create_dir_all(&directory).unwrap();
        let emitted = directory.join("generated.ts");
        fs::write(&emitted, compiled.generated.typescript).unwrap();
        let output = Command::new("bun")
            .arg(root.join("scripts/probes/float-probe.ts"))
            .arg(&emitted)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{name}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let lines = String::from_utf8(output.stdout).unwrap();
        let lines = lines.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), 2);
        for line in lines {
            let (_, json) = line.split_once(": ").unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(json).unwrap(),
                expected,
                "{name}: {line}"
            );
        }
    }
}

#[test]
fn integer_literal_fixture_typechecks_and_executes_on_bun_and_node() {
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = include_str!("../../../examples/spec/fixtures/rust-backend/integer-literals.ssrg");
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../../examples/spec/fixtures/rust-backend/integer-literals.stdout"
    ))
    .unwrap();
    for (name, profile) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let compiled = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new("numbers.ssrg", "numbers/main", source)
                .with_profile(profile),
        )
        .unwrap();
        let directory = scratch.0.join(name);
        fs::create_dir_all(&directory).unwrap();
        let emitted = directory.join("generated.ts");
        fs::write(&emitted, compiled.generated.typescript).unwrap();
        let checked = Command::new("bun")
            .arg(root.join("node_modules/typescript/bin/tsc"))
            .args([
                "--noEmit",
                "--strict",
                "--skipLibCheck",
                "--target",
                "ES2022",
                "--module",
                "ESNext",
                "--moduleResolution",
                "bundler",
            ])
            .arg(&emitted)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            checked.status.success(),
            "{name}: {}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
        let harness = directory.join("harness.ts");
        fs::write(
            &harness,
            "import { probe } from './generated'; console.log(JSON.stringify(probe()));\n",
        )
        .unwrap();
        let module = directory.join("harness.mjs");
        let built = Command::new("bun")
            .arg("build")
            .arg(&harness)
            .args(["--target", "node", "--outfile"])
            .arg(&module)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        for runtime in ["bun", "node"] {
            let output = Command::new(runtime).arg(&module).output().unwrap();
            assert!(
                output.status.success(),
                "{name}/{runtime}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.stderr.is_empty());
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
                expected,
                "{name}/{runtime}"
            );
        }
    }
}

#[test]
fn invalid_numeric_spellings_reject_before_rust_emission_or_execution() {
    let scratch = Scratch::new();
    for (index, raw) in [
        "0b102",
        "0o78",
        "0xFFz",
        "0x_FF",
        "1__0",
        "42suffix",
        "0x1.fp+2",
        "0x20000000000000",
        "-0b100000000000000000000000000000000000000000000000000000",
    ]
    .iter()
    .enumerate()
    {
        let source = scratch.0.join(format!("bad-{index}.ssrg"));
        fs::write(&source, format!("pub fn probe -> Int = {raw}\n")).unwrap();
        let destination = scratch.0.join(format!("bad-{index}.rs"));
        let output = cli()
            .env("PATH", "")
            .args(["experimental", "emit-rust"])
            .arg(&source)
            .args(["--entry", "probe", "--output"])
            .arg(&destination)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{raw}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("SES-P0203"),
            "{raw}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.is_empty(), "{raw}");
        assert!(!destination.exists(), "{raw}");
        assert!(
            !destination.with_extension("rust-backend.json").exists(),
            "{raw}"
        );
    }
}

#[test]
fn scalar_tail_loops_preserve_primitive_traces_on_bun_and_node() {
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for fixture in ["scalar-tail-loop", "scalar-global"] {
        let source = fs::read_to_string(root.join(format!(
            "examples/spec/fixtures/rust-backend/{fixture}.ssrg"
        )))
        .unwrap();
        for (name, profile) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let compiled = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new("main.ssrg", "scalar/main", &source)
                    .with_profile(profile),
            )
            .unwrap();
            let directory = scratch.0.join(fixture).join(name);
            fs::create_dir_all(&directory).unwrap();
            let emitted = directory.join("generated.ts");
            fs::write(&emitted, compiled.generated.typescript).unwrap();
            let output = Command::new("bun")
                .arg(root.join("scripts/probes/scalar-tail-probe.ts"))
                .arg(&emitted)
                .args(if fixture == "scalar-global" {
                    vec!["globals"]
                } else {
                    vec![]
                })
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stdout)
                    .matches("\"cases\":69")
                    .count(),
                2
            );
        }
    }
}

#[test]
fn emission_does_not_launch_rustc_and_invalid_targets_write_nothing() {
    let scratch = Scratch::new();
    let source_path = scratch.0.join("pure.ssrg");
    fs::write(&source_path, "pub fn answer unit: Unit -> Int = 42\n").unwrap();
    let output_path = scratch.0.join("generated.rs");
    let output = cli()
        .env("PATH", "")
        .args(["experimental", "emit-rust"])
        .arg(&source_path)
        .args(["--entry", "answer", "--output"])
        .arg(&output_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output_path.exists());
    let float_path = scratch.0.join("float-parse.ssrg");
    fs::write(&float_path, "import * as floats from \"std/float\"\npub fn answer -> Either<floats.FloatParseError, Float> = floats.parse \"1.5\"\n").unwrap();
    let float_output = scratch.0.join("float-parse.rs");
    let parsed = cli()
        .env("PATH", "")
        .args(["experimental", "emit-rust"])
        .arg(&float_path)
        .args(["--entry", "answer", "--output"])
        .arg(&float_output)
        .output()
        .unwrap();
    assert!(
        parsed.status.success(),
        "{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
    assert!(float_output.exists());
    let metadata: serde_json::Value = serde_json::from_slice(
        &fs::read(float_output.with_extension("rust-backend.json")).unwrap(),
    )
    .unwrap();
    assert!(metadata["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|capability| capability == "float-parse"));
    // Newly admitted native operations retain the empty-PATH emission proof;
    // the remaining unsupported targets below keep their original refusals.
    for (name, source, capability) in [
        ("list-sort", "import * as lists from \"std/list\"\npub fn answer -> List<Int> = lists.sort `[2, 1]\n", "sequence-order"),
        ("float-rounding", "import * as floats from \"std/float\"\nimport * as numbers from \"std/number\"\npub fn answer -> Float = floats.roundIntegral numbers.HalfEven 1.5\n", "float-conversion"),
        ("float-convert", "import * as floats from \"std/float\"\nimport * as numbers from \"std/number\"\npub fn answer -> Either<floats.FloatConversionError, Int> = floats.toInt numbers.HalfEven 1.5\n", "float-conversion"),
        ("float-power", "pub fn answer -> Float = 1.5 ** 2.0\n", "float"),
        ("float-named-power", "import * as floats from \"std/float\"\npub fn answer -> Float = floats.power 2.0 1.5\n", "float"),
        ("float-math-sqrt", "import * as math from \"std/math\"\npub fn answer -> Float = math.sqrt 4.0\n", "math"),
        ("float-math-cbrt", "import * as math from \"std/math\"\npub fn answer -> Float = math.cbrt 4.0\n", "math"),
        ("hash-char", "pub fn answer -> Int = hash 'λ'\n", "hash"),
        ("hash-big-int", "import * as big from \"std/big-int\"\npub fn answer -> Int = hash (big.fromInt 1)\n", "big-int"),
        ("regex-compile", "import * as regex from \"std/regex\"\npub fn answer -> Either<regex.RegexCompileError, regex.Regex> = regex.compile \"x\"\n", "regex"),
    ] {
        let path = scratch.0.join(format!("{name}.ssrg"));
        fs::write(&path, source).unwrap();
        let output = scratch.0.join(format!("{name}.rs"));
        let result = cli().env("PATH", "").args(["experimental", "emit-rust"])
            .arg(&path).args(["--entry", "answer", "--output"]).arg(&output).output().unwrap();
        assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
        assert!(output.is_file());
        let metadata: serde_json::Value = serde_json::from_slice(&fs::read(output.with_extension("rust-backend.json")).unwrap()).unwrap();
        assert!(metadata["capabilities"].as_array().unwrap().iter().any(|c| c == capability));
    }
    for (name, source) in [("navigation-url", "import * as nav from \"std/web/navigation\"\npub let saved: nav.Url -> String = nav.renderUrl\npub fn answer -> Int = 1\n")] {
        let bad_path = scratch.0.join(format!("{name}.ssrg"));
        fs::write(&bad_path, source).unwrap();
        let bad_output = scratch.0.join(format!("{name}.rs"));
        let bad = cli()
            .env("PATH", "")
            .args(["experimental", "emit-rust"])
            .arg(&bad_path)
            .args(["--entry", "answer", "--output"])
            .arg(&bad_output)
            .output()
            .unwrap();
        assert_eq!(bad.status.code(), Some(2));
        let diagnostic = String::from_utf8_lossy(&bad.stderr);
        assert!(diagnostic.contains("SES-RUST-0001"), "{name}: {diagnostic}");
        assert!(
            diagnostic.contains(&format!("{name}.ssrg:")),
            "{diagnostic}"
        );
        assert!(!bad_output.exists());
        assert!(!bad_output.with_extension("rust-backend.json").exists());
    }
    let non_debug_path = scratch.0.join("float-parse-error-debug.ssrg");
    fs::write(
        &non_debug_path,
        "import * as floats from \"std/float\"\npub fn answer -> String = debug floats.EmptyFloat\n",
    )
    .unwrap();
    let non_debug_output = scratch.0.join("float-parse-error-debug.rs");
    let non_debug = cli()
        .args(["experimental", "emit-rust"])
        .arg(&non_debug_path)
        .args(["--entry", "answer", "--output"])
        .arg(&non_debug_output)
        .output()
        .unwrap();
    assert_eq!(non_debug.status.code(), Some(2));
    let diagnostic = String::from_utf8_lossy(&non_debug.stderr);
    assert!(diagnostic.contains("SES-T0201"), "{diagnostic}");
    assert!(
        diagnostic.contains("Debug<FloatParseError>"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("float-parse-error-debug.ssrg:"),
        "{diagnostic}"
    );
    assert!(!non_debug_output.exists());
    assert!(!non_debug_output
        .with_extension("rust-backend.json")
        .exists());
    let original = fs::read(&source_path).unwrap();
    let collision = cli()
        .args(["experimental", "emit-rust"])
        .arg(&source_path)
        .args(["--entry", "answer", "--output"])
        .arg(&source_path)
        .output()
        .unwrap();
    assert_eq!(collision.status.code(), Some(2));
    assert_eq!(fs::read(source_path).unwrap(), original);
}

#[test]
fn float_does_not_acquire_eq_ord_or_hash_through_native_emission() {
    let scratch = Scratch::new();
    for (name, source) in [
        ("eq", "pub fn answer -> Bool = 1.0 == 1.0\n"),
        ("ord", "pub fn answer -> Bool = 1.0 < 2.0\n"),
        ("hash", "pub fn answer -> Int = hash 1.0\n"),
    ] {
        let path = scratch.0.join(format!("{name}.ssrg"));
        fs::write(&path, source).unwrap();
        let output = scratch.0.join(format!("{name}.rs"));
        let result = cli()
            .env("PATH", "")
            .args(["experimental", "emit-rust"])
            .arg(&path)
            .args(["--entry", "answer", "--output"])
            .arg(&output)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(diagnostic.contains("SES-T0201"), "{name}: {diagnostic}");
        assert!(
            diagnostic.contains(&format!("{name}.ssrg:")),
            "{diagnostic}"
        );
        assert!(!output.exists());
        assert!(!output.with_extension("rust-backend.json").exists());
    }
}

#[test]
fn native_effect_cli_preserves_ts_results_scopes_and_typed_payloads() {
    let scratch = Scratch::new();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spec");
    for (name, relative, expected, exit) in [
        (
            "trait-method-values",
            "fixtures/rust-backend/trait-method-values.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/trait-method-values.stdout"),
            0,
        ),
        (
            "trait-method-trace",
            "fixtures/rust-backend/trait-method-trace.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/trait-method-trace.stdout"),
            0,
        ),
        (
            "trait-method-defect",
            "fixtures/rust-backend/trait-method-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/trait-method-defect.stdout"),
            70,
        ),
        (
            "trait-method-effects",
            "fixtures/rust-backend/trait-method-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/trait-method-effects.stdout"
            ),
            0,
        ),
        (
            "trait-method-children",
            "fixtures/rust-backend/trait-method-children.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/trait-method-children.stdout"
            ),
            70,
        ),
        (
            "generalized-method-values",
            "fixtures/rust-backend/generalized-method-values.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/generalized-method-values.stdout"
            ),
            0,
        ),
        (
            "generalized-method-defect",
            "fixtures/rust-backend/generalized-method-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/generalized-method-defect.stdout"
            ),
            70,
        ),
        (
            "generalized-method-effects",
            "fixtures/rust-backend/generalized-method-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/generalized-method-effects.stdout"
            ),
            0,
        ),
        (
            "generalized-method-children",
            "fixtures/rust-backend/generalized-method-children.ssrg",
            "",
            70,
        ),
        (
            "scoped-method-values",
            "fixtures/rust-backend/scoped-method-values.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/scoped-method-values.stdout"
            ),
            0,
        ),
        (
            "scoped-method-defect",
            "fixtures/rust-backend/scoped-method-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/scoped-method-defect.stdout"
            ),
            70,
        ),
        (
            "scoped-method-effects",
            "fixtures/rust-backend/scoped-method-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/scoped-method-effects.stdout"
            ),
            0,
        ),
        (
            "scoped-method-children",
            "fixtures/rust-backend/scoped-method-children.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/scoped-method-children.stdout"
            ),
            70,
        ),
        (
            "method-references",
            "fixtures/rust-backend/method-references.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/method-references.stdout"),
            0,
        ),
        (
            "method-reference-trace",
            "fixtures/rust-backend/method-reference-trace.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-reference-trace.stdout"
            ),
            0,
        ),
        (
            "method-reference-effects",
            "fixtures/rust-backend/method-reference-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-reference-effects.stdout"
            ),
            0,
        ),
        (
            "method-reference-defect",
            "fixtures/rust-backend/method-reference-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-reference-defect.stdout"
            ),
            70,
        ),
        (
            "method-reference-children",
            "fixtures/rust-backend/method-reference-children.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-reference-children.stdout"
            ),
            70,
        ),
        (
            "equality-partials",
            "fixtures/rust-backend/equality-partials.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/equality-partials.stdout"),
            0,
        ),
        (
            "equality-partial-trace",
            "fixtures/rust-backend/equality-partial-trace.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/equality-partial-trace.stdout"
            ),
            0,
        ),
        (
            "equality-partial-defect",
            "fixtures/rust-backend/equality-partial-defect.ssrg",
            "",
            70,
        ),
        (
            "equality-partial-children",
            "fixtures/rust-backend/equality-partial-children.ssrg",
            "",
            70,
        ),
        (
            "equality-partial-effects",
            "fixtures/rust-backend/equality-partial-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/equality-partial-effects.stdout"
            ),
            0,
        ),
        (
            "operator-partials",
            "fixtures/rust-backend/operator-partials.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/operator-partials.stdout"),
            0,
        ),
        (
            "operator-partial-defect",
            "fixtures/rust-backend/operator-partial-defect.ssrg",
            "",
            70,
        ),
        (
            "operator-partial-effects",
            "fixtures/rust-backend/operator-partial-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/operator-partial-effects.stdout"
            ),
            0,
        ),
        (
            "operator-partial-children",
            "fixtures/rust-backend/operator-partial-children.ssrg",
            "",
            70,
        ),
        (
            "operator-partial-trace",
            "fixtures/rust-backend/operator-partial-trace.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/operator-partial-trace.stdout"
            ),
            0,
        ),
        (
            "comparison-partial-defect",
            "fixtures/rust-backend/comparison-partial-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/comparison-partial-defect.stdout"
            ),
            70,
        ),
        (
            "comparison-partial-effects",
            "fixtures/rust-backend/comparison-partial-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/comparison-partial-effects.stdout"
            ),
            0,
        ),
        (
            "array-index-effects",
            "fixtures/rust-backend/array-index-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/array-index-effects.stdout"),
            0,
        ),
        (
            "array-index-defect",
            "fixtures/rust-backend/array-index-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/array-index-defect.stdout"),
            70,
        ),
        (
            "unit-method-values",
            "fixtures/rust-backend/unit-method-values.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-method-values.stdout"),
            0,
        ),
        (
            "unit-binder-function-values",
            "fixtures/rust-backend/unit-binder-function-values.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-binder-function-values.stdout"),
            0,
        ),
        (
            "unit-binder-function-trace",
            "fixtures/rust-backend/unit-binder-function-trace.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-binder-function-trace.stdout"),
            0,
        ),
        (
            "unit-binder-function-callbacks",
            "fixtures/rust-backend/unit-binder-function-callbacks.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-binder-function-callbacks.stdout"),
            0,
        ),
        (
            "unit-binder-function-defect",
            "fixtures/rust-backend/unit-binder-function-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-binder-function-defect.stdout"),
            70,
        ),
        (
            "unit-binder-function-cold",
            "fixtures/rust-backend/unit-binder-function-cold.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-binder-function-cold.stdout"),
            0,
        ),
        (
            "unit-binder-function-effects",
            "fixtures/rust-backend/unit-binder-function-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-binder-function-effects.stdout"),
            0,
        ),
        (
            "implicit-unit-function-values",
            "fixtures/rust-backend/implicit-unit-function-values.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/implicit-unit-function-values.stdout"),
            0,
        ),
        (
            "implicit-unit-function-trace",
            "fixtures/rust-backend/implicit-unit-function-trace.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/implicit-unit-function-trace.stdout"),
            0,
        ),
        (
            "implicit-unit-function-alpha",
            "fixtures/rust-backend/implicit-unit-function-alpha.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/implicit-unit-function-alpha.stdout"),
            0,
        ),
        (
            "implicit-unit-function-defect",
            "fixtures/rust-backend/implicit-unit-function-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/implicit-unit-function-defect.stdout"),
            70,
        ),
        (
            "implicit-unit-function-cold",
            "fixtures/rust-backend/implicit-unit-function-cold.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/implicit-unit-function-cold.stdout"),
            0,
        ),
        (
            "implicit-unit-function-effects",
            "fixtures/rust-backend/implicit-unit-function-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/implicit-unit-function-effects.stdout"),
            0,
        ),
        (
            "saved-unit-method-values",
            "fixtures/rust-backend/saved-unit-method-values.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/saved-unit-method-values.stdout"
            ),
            0,
        ),
        (
            "saved-unit-method-alpha",
            "fixtures/rust-backend/saved-unit-method-alpha.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/saved-unit-method-alpha.stdout"
            ),
            0,
        ),
        (
            "saved-unit-method-trace",
            "fixtures/rust-backend/saved-unit-method-trace.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/saved-unit-method-trace.stdout"
            ),
            0,
        ),
        (
            "saved-unit-method-defect",
            "fixtures/rust-backend/saved-unit-method-defect.ssrg",
            "",
            70,
        ),
        (
            "saved-unit-method-cold",
            "fixtures/rust-backend/saved-unit-method-cold.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/saved-unit-method-cold.stdout"
            ),
            0,
        ),
        (
            "saved-unit-method-effects",
            "fixtures/rust-backend/saved-unit-method-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/saved-unit-method-effects.stdout"
            ),
            0,
        ),
        (
            "unit-method-trace",
            "fixtures/rust-backend/unit-method-trace.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-method-trace.stdout"),
            0,
        ),
        (
            "unit-method-defect",
            "fixtures/rust-backend/unit-method-defect.ssrg",
            "",
            70,
        ),
        (
            "unit-method-cold",
            "fixtures/rust-backend/unit-method-cold.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-method-cold.stdout"),
            0,
        ),
        (
            "unit-method-effects",
            "fixtures/rust-backend/unit-method-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-method-effects.stdout"),
            0,
        ),
        (
            "unit-provider-values",
            "fixtures/rust-backend/unit-provider-values.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/unit-provider-values.stdout"
            ),
            0,
        ),
        (
            "unit-provider-defect",
            "fixtures/rust-backend/unit-provider-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/unit-provider-defect.stdout"
            ),
            70,
        ),
        (
            "unit-provider-cold",
            "fixtures/rust-backend/unit-provider-cold.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/unit-provider-cold.stdout"),
            0,
        ),
        (
            "method-direct-where-values",
            "fixtures/rust-backend/method-direct-where-values.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-direct-where-values.stdout"
            ),
            0,
        ),
        (
            "method-direct-where-trace",
            "fixtures/rust-backend/method-direct-where-trace.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-direct-where-trace.stdout"
            ),
            0,
        ),
        (
            "method-direct-where-operator",
            "fixtures/rust-backend/method-direct-where-operator.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-direct-where-operator.stdout"
            ),
            0,
        ),
        (
            "method-direct-where-defect",
            "fixtures/rust-backend/method-direct-where-defect.ssrg",
            "",
            70,
        ),
        (
            "method-direct-where-effects",
            "fixtures/rust-backend/method-direct-where-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-direct-where-effects.stdout"
            ),
            0,
        ),
        (
            "method-direct-where-cold",
            "fixtures/rust-backend/method-direct-where-cold.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-direct-where-cold.stdout"
            ),
            0,
        ),
        (
            "method-direct-where-children",
            "fixtures/rust-backend/method-direct-where-children.ssrg",
            "",
            70,
        ),
        (
            "method-where-values",
            "fixtures/rust-backend/method-where-values.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/method-where-values.stdout"),
            0,
        ),
        (
            "method-where-defect",
            "fixtures/rust-backend/method-where-defect.ssrg",
            "",
            70,
        ),
        (
            "method-where-effects",
            "fixtures/rust-backend/method-where-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-where-effects.stdout"
            ),
            0,
        ),
        (
            "method-where-cold",
            "fixtures/rust-backend/method-where-cold.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/method-where-cold.stdout"),
            0,
        ),
        (
            "method-where-children",
            "fixtures/rust-backend/method-where-children.ssrg",
            "",
            70,
        ),
        (
            "method-dictionary-effects",
            "fixtures/rust-backend/method-dictionary-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-dictionary-effects.stdout"
            ),
            0,
        ),
        (
            "method-dictionary-defect",
            "fixtures/rust-backend/method-dictionary-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/method-dictionary-defect.stdout"
            ),
            70,
        ),
        (
            "hkt-callable-effects",
            "fixtures/rust-backend/hkt-callable-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/hkt-callable-effects.stdout"
            ),
            0,
        ),
        (
            "hkt-callable-defect",
            "fixtures/rust-backend/hkt-callable-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/hkt-callable-defect.stdout"),
            70,
        ),
        (
            "local-dictionary-effects",
            "fixtures/rust-backend/local-dictionary-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/local-dictionary-effects.stdout"
            ),
            0,
        ),
        (
            "local-dictionary-defect",
            "fixtures/rust-backend/local-dictionary-defect.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/local-dictionary-defect.stdout"
            ),
            70,
        ),
        (
            "instance-alias-effects",
            "fixtures/rust-backend/instance-alias-effects.ssrg",
            include_str!(
                "../../../examples/spec/fixtures/rust-backend/instance-alias-effects.stdout"
            ),
            0,
        ),
        (
            "deprecation-effects",
            "fixtures/rust-backend/deprecation-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/deprecation-effects.stdout"),
            0,
        ),
        (
            "array-effects",
            "fixtures/rust-backend/array-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/array-effects.stdout"),
            0,
        ),
        (
            "array-defect",
            "fixtures/rust-backend/array-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/array-defect.stdout"),
            70,
        ),
        (
            "tuple-effects",
            "fixtures/rust-backend/tuple-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/tuple-effects.stdout"),
            0,
        ),
        (
            "tuple-defect",
            "fixtures/rust-backend/tuple-defect.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/tuple-defect.stdout"),
            70,
        ),
        (
            "list-effects",
            "fixtures/rust-backend/list-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/list-effects.stdout"),
            0,
        ),
        (
            "resource-lesson",
            "lessons/18-resource-scope.ssrg",
            "released: True\n",
            0,
        ),
        (
            "ref-cycle",
            "fixtures/rust-backend-research/ref-cycle.ssrg",
            "answer: 42\n",
            0,
        ),
        (
            "cold-effect",
            "fixtures/rust-backend-research/cold-effect.ssrg",
            "before: 0\nafter: 2\n",
            0,
        ),
        (
            "nested-scope",
            "fixtures/rust-backend-research/nested-scope.ssrg",
            "order: 3241\n",
            0,
        ),
        (
            "escaped-callback",
            "fixtures/rust-backend-research/escaped-callback.ssrg",
            "escaped: 42\n",
            0,
        ),
        (
            "failure-scope",
            "fixtures/rust-backend-research/failure-scope.ssrg",
            "failure released: 42\n",
            0,
        ),
        (
            "deep-effect",
            "fixtures/rust-backend-research/deep-effect.ssrg",
            "deep: 42\n",
            0,
        ),
        (
            "typed-payload",
            "fixtures/rust-backend/typed-effect-failure.ssrg",
            "typed payload: 42\n",
            0,
        ),
        (
            "ref-modify",
            "fixtures/rust-backend/ref-modify.ssrg",
            "modify: 41, 42\n",
            0,
        ),
        (
            "effect-evidence",
            "fixtures/rust-backend/effect-evidence.ssrg",
            "42\nbox 42\n",
            0,
        ),
        (
            "char-console",
            "fixtures/rust-backend/char-console.ssrg",
            "🙂\nλ\n",
            0,
        ),
        (
            "char-effects",
            "fixtures/rust-backend/char-effects.ssrg",
            "chars: λ -> 🙂\nrecovered: 128578\n🙂\n'λ'\nreleased: λ\n",
            0,
        ),
        (
            "float-effects",
            "fixtures/rust-backend/float-effects.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/float-effects.stdout"),
            0,
        ),
        (
            "float-console",
            "fixtures/rust-backend/float-console.ssrg",
            include_str!("../../../examples/spec/fixtures/rust-backend/float-console.stdout"),
            0,
        ),
        (
            "release-defect",
            "fixtures/rust-backend-research/release-callback-timing.ssrg",
            "body before release defect\n",
            70,
        ),
        (
            "console-values",
            "fixtures/rust-backend/console-values.ssrg",
            "True\n42\nhello\n()\nTrue\n",
            0,
        ),
        (
            "qualified-console",
            "fixtures/rust-backend/qualified-console.ssrg",
            "True\n",
            0,
        ),
        (
            "unhandled-failure",
            "fixtures/rust-backend/unhandled-effect-failure.ssrg",
            "",
            1,
        ),
    ] {
        let path = fixtures.join(relative);
        let path = prefix_process::copy_input(&path, &scratch.0);
        let destination = scratch.0.join(name);
        let built = cli()
            .args(["experimental", "build-native"])
            .arg(&path)
            .args(["--entry", "main", "--out-dir"])
            .arg(&destination)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let program = destination.join(if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        });
        let native = Command::new(&program)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1")
            .output()
            .unwrap();
        assert_eq!(
            native.status.code(),
            Some(exit),
            "{name}: {}",
            String::from_utf8_lossy(&native.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&native.stdout), expected, "{name}");
        assert!(
            String::from_utf8_lossy(&native.stderr).contains("managed-live=0"),
            "{name}: {}",
            String::from_utf8_lossy(&native.stderr)
        );
        let ts = cli().arg("run").arg(&path).output().unwrap();
        assert_eq!(
            ts.status.code(),
            Some(exit),
            "{name}: {}",
            String::from_utf8_lossy(&ts.stderr)
        );
        assert_eq!(native.stdout, ts.stdout, "{name}");
        if exit != 70 {
            let native_error = String::from_utf8_lossy(&native.stderr)
                .lines()
                .filter(|line| !line.starts_with("native managed-live="))
                .collect::<Vec<_>>()
                .join("\n");
            let native_error = if name == "unhandled-failure" {
                native_error
                    .strip_prefix(&format!("{}:3:40: ", path.file_name().unwrap().to_string_lossy()))
                    .expect("unhandled failure must identify its original source position")
            } else {
                native_error.as_str()
            };
            assert_eq!(
                native_error,
                String::from_utf8_lossy(&ts.stderr).trim_end(),
                "{name}"
            );
        }
        if name == "cold-effect" {
            let ordinary = Command::new(&program)
                .env("PATH", "")
                .env_remove("SESERAGI_NATIVE_METRICS")
                .output()
                .unwrap();
            assert!(ordinary.status.success());
            assert!(ordinary.stderr.is_empty());
            assert_eq!(ordinary.stdout, ts.stdout);
        }
        let metadata: serde_json::Value =
            serde_json::from_slice(&fs::read(destination.join("rust-backend.json")).unwrap())
                .unwrap();
        assert_eq!(metadata["abi"], "rust-erased-sync-v2");
        assert_eq!(metadata["entryKind"], "effect");
    }
}

#[test]
fn unsupported_standard_operation_has_a_source_range_and_writes_nothing() {
    let scratch = Scratch::new();
    let path = scratch.0.join("async.ssrg");
    fs::write(
        &path,
        "import * as nav from \"std/web/navigation\"\npub let saved: nav.Url -> String = nav.renderUrl\npub fn main -> Int = 1\n",
    )
    .unwrap();
    let output = scratch.0.join("unsupported.rs");
    let result = cli()
        .env("PATH", "")
        .args(["experimental", "emit-rust"])
        .arg(&path)
        .args(["--entry", "main", "--output"])
        .arg(&output)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        error.contains("SES-RUST-0001") && error.contains("std/web/navigation::renderUrl"),
        "{error}"
    );
    assert!(error.contains("async.ssrg:"), "{error}");
    assert!(!output.exists());
    assert!(!output.with_extension("rust-backend.json").exists());
}

#[test]
fn native_globals_share_initialization_diagnostics_and_write_nothing() {
    let scratch = Scratch::new();
    for (index, source) in [
        "// λ🙂\nlet first: Int = later\nlet later: Int = 42\npub fn probe -> Int = first\n",
        "// λ🙂\nfn read -> Int = value\nlet value: Int = read ()\npub fn probe -> Int = value\n",
        "// λ🙂\nfn read -> Int = later\nlet first: Int = read ()\nlet later: Int = 42\npub fn probe -> Int = first\n",
    ].iter().enumerate() {
        let path = scratch.0.join(format!("invalid-{index}.ssrg"));
        fs::write(&path, source).unwrap();
        let output_path = scratch.0.join(format!("invalid-{index}.rs"));
        let output = cli().args(["experimental", "emit-rust"]).arg(&path)
            .args(["--entry", "probe", "--output"]).arg(&output_path).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(!output_path.exists());
        assert!(String::from_utf8_lossy(&output.stderr).contains("SES-N0201"));
        for profile in ["development", "release"] {
            let ts = cli().arg("run").arg(&path).args(["--profile", profile]).output().unwrap();
            assert_eq!(ts.status.code(), Some(2));
            assert!(ts.stdout.is_empty());
            assert!(String::from_utf8_lossy(&ts.stderr).contains("SES-N0201"));
        }
    }
}

#[test]
fn native_globals_initialize_eagerly_before_entry_and_release_partial_roots() {
    let scratch = Scratch::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/rust-backend-projects/globals");
    for kind in [
        "dependency",
        "source",
        "siblings",
        "unused-import",
        "unreferenced",
    ] {
        let project = scratch.0.join(kind);
        copy_project(&fixture, &project);
        let library = project.join("vendor/model/src/lib.ssrg");
        let main = project.join("src/main.ssrg");
        let first = "\nlet firstDefect: Int = 9007199254740991 + 1\n";
        let second = "\nlet secondDefect: Int = 9007199254740991 * 9007199254740991\n";
        match kind {
            "dependency" => {
                fs::write(&library, fs::read_to_string(&library).unwrap() + first).unwrap();
                fs::write(&main, fs::read_to_string(&main).unwrap() + second).unwrap();
            }
            "source" => {
                fs::write(&main, fs::read_to_string(&main).unwrap() + first + second).unwrap()
            }
            "siblings" => {
                let left = project.join("src/left.ssrg");
                let lib = project.join("src/lib.ssrg");
                fs::write(&left, fs::read_to_string(&left).unwrap() + first).unwrap();
                fs::write(&lib, fs::read_to_string(&lib).unwrap() + second).unwrap();
            }
            "unused-import" => {
                fs::write(&library, fs::read_to_string(&library).unwrap() + first).unwrap();
                fs::write(&main,"import { reader } from \"model\"\npub effect fn main = println \"must not run\"\n").unwrap();
            }
            _ => fs::write(project.join("src/unreferenced.ssrg"), first).unwrap(),
        }
        write_project_lock(&project);
        let directory = scratch.0.join(format!("out-{kind}"));
        let built = cli()
            .args(["experimental", "build-native"])
            .arg(&project)
            .args(["--entry", "main", "--out-dir"])
            .arg(&directory)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{kind}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let native = Command::new(directory.join(if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        }))
        .env("PATH", "")
        .env("SESERAGI_NATIVE_METRICS", "1")
        .output()
        .unwrap();
        let code = if kind == "unreferenced" { 0 } else { 70 };
        assert_eq!(native.status.code(), Some(code), "{kind}");
        if code == 0 {
            assert_eq!(
                native.stdout,
                fs::read(fixture.join("expected.stdout")).unwrap()
            );
        } else {
            assert!(native.stdout.is_empty());
        }
        let errors = String::from_utf8_lossy(&native.stderr);
        if code != 0 {
            let first_defect = if kind == "siblings" {
                "Seseragi Defect: Int overflow"
            } else {
                "Seseragi Defect: Seseragi Int overflow"
            };
            assert!(errors.contains(first_defect), "{kind}: {errors}");
        }
        assert!(errors.contains("managed-live=0"), "{kind}: {errors}");
        for profile in ["development", "release"] {
            let ts = cli()
                .arg("run")
                .arg(&project)
                .args(["--profile", profile])
                .output()
                .unwrap();
            assert_eq!(
                ts.status.code(),
                Some(code),
                "{kind}: {}",
                String::from_utf8_lossy(&ts.stderr)
            );
            assert_eq!(ts.stdout, native.stdout);
            if code != 0 {
                assert!(String::from_utf8_lossy(&ts.stderr).contains("Int overflow"));
            }
            // The release application-pruning pass and bundler must retain
            // eager initialization even when no imported/global name is used.
            let output = scratch.0.join(format!("{kind}-ts-{profile}"));
            let built = cli()
                .arg("build")
                .arg(&project)
                .args(["--profile", profile, "--out-dir"])
                .arg(&output)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{}",
                String::from_utf8_lossy(&built.stderr)
            );
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(output.join("artifact-manifest.json")).unwrap())
                    .unwrap();
            for runtime in ["bun", "node"] {
                let ts = Command::new(runtime)
                    .arg(output.join(manifest["entry"].as_str().unwrap()))
                    .output()
                    .unwrap();
                assert_eq!(
                    ts.status.code(),
                    Some(code),
                    "{kind}/{profile}/{runtime}: {}",
                    String::from_utf8_lossy(&ts.stderr)
                );
                assert_eq!(ts.stdout, native.stdout, "{kind}/{profile}/{runtime}");
                if code != 0 {
                    assert!(String::from_utf8_lossy(&ts.stderr).contains("module initialization"));
                }
            }
        }
    }
}

#[test]
fn invalid_deprecation_prefixes_fail_before_output_or_execution() {
    let scratch = Scratch::new();
    for (index, clause) in [
        "deprecated 41",
        "deprecated \"\"",
        "deprecated \"old\" since \"01.2.3\"",
        "deprecated \"old\";",
    ]
    .iter()
    .enumerate()
    {
        let source = scratch.0.join(format!("deprecated-{index}-λ.ssrg"));
        fs::write(&source, format!("// λ\n{clause}\nfn historical -> Int = 41\npub effect fn main = println \"must not run\"\n")).unwrap();
        let rust = scratch.0.join(format!("deprecated-{index}.rs"));
        let result = cli()
            .env("PATH", "")
            .args(["experimental", "emit-rust"])
            .arg(&source)
            .args(["--entry", "main", "--output"])
            .arg(&rust)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("SES-P0001"));
        assert!(!rust.exists());
        assert!(!rust.with_extension("rust-backend.json").exists());
        for profile in ["development", "release"] {
            let directory = scratch.0.join(format!("deprecated-{index}-{profile}"));
            let result = cli()
                .env("PATH", "")
                .arg("build")
                .arg(&source)
                .args(["--profile", profile, "--out-dir"])
                .arg(&directory)
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            assert!(result.stdout.is_empty());
            assert!(!directory.exists());
            let result = cli()
                .env("PATH", "")
                .arg("run")
                .arg(&source)
                .args(["--profile", profile, "--diagnostic-format", "json"])
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(2));
            assert!(result.stdout.is_empty());
            let json: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
            assert!(json.to_string().contains("SES-P0001"));
        }
    }
}

#[test]
fn merged_constructor_reexports_typecheck_and_run_in_both_profiles() {
    strict_project_reexports("deprecation");
    strict_project_reexports("instance-alias");
    strict_project_reexports("instance-disjoint");
    strict_project_reexports("alias-constructor");
    strict_project_reexports("imported-return");
    strict_project_reexports("local-dictionaries");
}

fn strict_project_reexports(name: &str) {
    let scratch = Scratch::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture = root
        .join("examples/spec/fixtures/rust-backend-projects")
        .join(name);
    let loaded = seseragi_project::load_local_project(&fixture).unwrap();
    let tsc = root.join("node_modules/typescript/bin/tsc");
    for (name, profile) in [
        ("development", seseragi_driver::BuildProfile::Development),
        ("release", seseragi_driver::BuildProfile::Release),
    ] {
        let project =
            seseragi_driver::compile_local_project_with_profile(&loaded, Some(profile)).unwrap();
        let directory = scratch.0.join(name);
        fs::create_dir_all(&directory).unwrap();
        let mut inputs = Vec::new();
        for module in project.compiled.modules.values() {
            let input = directory.join(&module.generated.metadata.outputs.typescript);
            fs::create_dir_all(input.parent().unwrap()).unwrap();
            fs::write(&input, &module.generated.typescript).unwrap();
            inputs.push(input);
        }
        let checked = Command::new("node")
            .arg(&tsc)
            .args([
                "--noEmit",
                "--strict",
                "--skipLibCheck",
                "--target",
                "ES2022",
                "--module",
                "ESNext",
                "--moduleResolution",
                "bundler",
            ])
            .args(&inputs)
            .output()
            .unwrap();
        assert!(
            checked.status.success(),
            "{name}: {}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
        let harness = directory.join("harness.ts");
        let entry = Path::new(
            &project.compiled.modules[&project.entry_module]
                .generated
                .metadata
                .outputs
                .typescript,
        )
        .with_extension("js");
        let relative = format!("./{}", entry.to_string_lossy().replace('\\', "/"));
        fs::write(&harness, "import {main} from './main.js'; import {run} from '@seseragi/runtime/effect'; import {liveConsole} from '@seseragi/runtime/console'; const result = await run(main(undefined), {console:liveConsole}); if (result.kind !== 'success') throw new Error('unexpected failure');\n".replace("./main.js", &relative)).unwrap();
        let bundle = directory.join("program.mjs");
        let built = Command::new("bun")
            .arg("build")
            .arg(&harness)
            .args(["--target=node", "--outfile"])
            .arg(&bundle)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        for runtime in ["bun", "node"] {
            let output = Command::new(runtime).arg(&bundle).output().unwrap();
            assert!(
                output.status.success(),
                "{name}/{runtime}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                output.stdout,
                fs::read(fixture.join("expected.stdout")).unwrap()
            );
            assert!(output.stderr.is_empty());
        }
    }
}

#[test]
fn imported_blanket_overlap_rejects_before_project_output_or_execution() {
    let scratch = Scratch::new();
    let root = scratch.0.join("overlap-λ");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("seseragi.toml"), "[package]\nname=\"fixture/overlap\"\nversion=\"0.0.0\"\nlanguage=\"^0.1.0\"\n[run]\nentry=\"main\"\n").unwrap();
    fs::write(root.join("src/provider.ssrg"), "pub trait Tag<A> { fn tag value: A -> String }\ninstance<A> Tag<A> { fn tag value: A -> String = \"generic\" }\n").unwrap();
    fs::write(root.join("src/main.ssrg"), "// 雫🙂\nimport { Tag } from \"./provider\"\ntype Box<A> = | Box A\ninstance Tag<Box<Int>> { fn tag value: Box<Int> -> String = \"concrete\" }\npub effect fn main = println \"MUST_NOT_RUN\"\n").unwrap();
    assert!(cli()
        .env("PATH", "")
        .args(["lock", "update"])
        .arg(&root)
        .output()
        .unwrap()
        .status
        .success());
    for profile in ["development", "release"] {
        let destination = scratch.0.join(profile);
        let output = cli()
            .env("PATH", "")
            .arg("build")
            .arg(&root)
            .args(["--profile", profile, "--out-dir"])
            .arg(&destination)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(!destination.exists());
        let output = cli()
            .env("PATH", "")
            .arg("run")
            .arg(&root)
            .args(["--profile", profile, "--diagnostic-format", "json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let report: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert!(report.to_string().contains("trait.instance-ambiguous"));
        assert!(report.to_string().contains("main.ssrg"));
    }
    let emitted = scratch.0.join("rejected.rs");
    let output = cli()
        .env("PATH", "")
        .args(["experimental", "emit-rust"])
        .arg(&root)
        .args(["--entry", "main", "--output"])
        .arg(&emitted)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(!emitted.exists());
}

#[test]
fn constructor_coherence_rejects_before_output_or_execution() {
    let scratch = Scratch::new();
    for (fixture, key) in [
        ("constructor-section-duplicate", "trait.instance-duplicate"),
        (
            "constructor-coherence-unproved",
            "trait.instance-coherence-unproved",
        ),
    ] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/spec/artifacts/semantic-diagnostics-schema-1")
            .join(fixture)
            .join("main.ssrg");
        for native in [false, true] {
            let output = scratch.0.join(format!("{fixture}-{native}"));
            let result = if native {
                cli()
                    .env("PATH", "")
                    .args(["experimental", "build-native"])
                    .arg(&source)
                    .args(["--entry", "main", "--out-dir"])
                    .arg(&output)
                    .output()
                    .unwrap()
            } else {
                cli()
                    .env("PATH", "")
                    .args(["experimental", "emit-rust"])
                    .arg(&source)
                    .args(["--entry", "main", "--output"])
                    .arg(&output)
                    .output()
                    .unwrap()
            };
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            assert!(result.stdout.is_empty());
            assert!(!output.exists());
            assert!(!output.with_extension("rust-backend.json").exists());
        }
        for profile in ["development", "release"] {
            let output = scratch.0.join(format!("{fixture}-{profile}"));
            let result = cli()
                .env("PATH", "")
                .arg("build")
                .arg(&source)
                .args(["--profile", profile, "--out-dir"])
                .arg(&output)
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            assert!(result.stdout.is_empty());
            assert!(!output.exists());
            let result = cli()
                .env("PATH", "")
                .arg("run")
                .arg(&source)
                .args(["--profile", profile, "--diagnostic-format", "json"])
                .output()
                .unwrap();
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            assert!(result.stdout.is_empty());
            let artifact: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
            assert!(artifact.to_string().contains(key), "{artifact:#}");
            assert!(artifact.to_string().contains("utf-8"));
        }
    }
}

#[test]
fn constrained_method_project_modules_typecheck_in_both_profiles() {
    strict_project_reexports("method-dictionaries");
}

#[test]
fn unconstrained_hkt_project_modules_typecheck_in_both_profiles() {
    strict_project_reexports("hkt-return");
}

#[test]
fn array_index_project_modules_typecheck_in_both_profiles() {
    strict_project_reexports("array-index");
}

#[test]
fn operator_partial_project_modules_typecheck_in_both_profiles() {
    strict_project_reexports("operator-partials");
}

#[test]
fn equality_partial_project_modules_typecheck_in_both_profiles() {
    strict_project_reexports("equality-partials");
}

#[test]
fn strict_method_references_keep_imported_owners() {
    strict_project_reexports("method-references");
}

#[test]
fn scoped_method_values_keep_imported_owners_and_dictionary_frames() {
    strict_project_reexports("scoped-methods");
}

#[test]
fn trait_operator_stages_keep_imported_owners_and_source_order() {
    strict_project_reexports("trait-operator-order");
}

#[test]
fn generalized_method_factories_keep_imported_owners_and_dictionary_frames() {
    strict_project_reexports("generalized-methods");
}

#[test]
fn declared_trait_project_types_preserve_both_strict_profiles() {
    strict_project_reexports("trait-methods");
    strict_project_reexports("constructor-methods");
    strict_project_reexports("method-wheres");
    strict_project_reexports("method-direct-wheres");
    strict_project_reexports("unit-providers");
    strict_project_reexports("unit-methods");
    strict_project_reexports("saved-unit-methods");
    strict_project_reexports("implicit-unit-functions");
}
