#[path = "../../test-support/native_cache.rs"]
mod native_cache;

#[path = "../../test-support/native_runtime.rs"]
mod native_runtime;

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
            "seseragi-program-wasm-{}-{}",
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
fn build(source: &Path, destination: &Path, exports: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    command
        .args(["experimental", "build-wasm"])
        .arg(source)
        .arg("--out-dir")
        .arg(destination);
    for export in exports {
        command.args(["--export", export]);
    }
    command
}
fn image(path: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

fn copy_tree(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
}

fn artifact_image(path: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, path: &Path, image: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                visit(root, &entry.path(), image);
            } else {
                image.insert(
                    entry
                        .path()
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    fs::read(entry.path()).unwrap(),
                );
            }
        }
    }
    let mut result = std::collections::BTreeMap::new();
    visit(path, path, &mut result);
    result
}

fn standard_build(package: &Path, output: &Path, profile: &str) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    c.arg("build")
        .arg(package)
        .args(["--target", "web", "--profile", profile, "--out-dir"])
        .arg(output);
    c
}

#[test]
fn standard_web_build_owns_program_assets_types_and_the_selected_import_closure() {
    let root = root();
    let scratch = Scratch::new();
    let package = root.join("examples/spec/fixtures/rust-backend-projects/program-wasm-package");
    let selected = seseragi_project::load_local_project_module(
        &package,
        &seseragi_project::ModulePath::parse("calculation").unwrap(),
    )
    .unwrap();
    let core = seseragi_driver::compile_core_local_project(&selected).unwrap();
    let modules = core
        .compiled
        .order
        .iter()
        .map(|id| &core.compiled.modules[id].core_ir)
        .collect::<Vec<_>>();
    let native =
        seseragi_backend_rust::emit_rust_project(&modules, &core.entry_module, "probe").unwrap();
    native_runtime::write_program(scratch.0.join("oracle.rs"), native.source).unwrap();
    let binary = scratch.0.join(if cfg!(windows) {
        "oracle.exe"
    } else {
        "oracle"
    });
    successful(bounded(
        Command::new("rustc")
            .args(["--edition=2021", "--crate-name", "oracle", "-O"])
            .arg(scratch.0.join("oracle.rs"))
            .arg("-o")
            .arg(&binary),
        &scratch.0,
    ));
    let result = successful(bounded(
        Command::new(&binary)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
        &scratch.0,
    ));
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "合計: 42|3|negative\n"
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("managed-live=0"));
    for (profile, value) in [
        ("development", seseragi_project::BuildProfile::Development),
        ("release", seseragi_project::BuildProfile::Release),
    ] {
        let site = scratch.0.join(profile);
        successful(bounded(
            &mut standard_build(&package, &site, profile),
            &scratch.0,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["programs"].as_array().unwrap().len(), 1);
        let program = &manifest["programs"][0];
        assert_eq!(program["hostImport"], "@seseragi/programs/calculation");
        assert_eq!(program["wasm"], "programs/calculation/program.wasm");
        let directory = site.join("programs/calculation");
        let receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("program-wasm.json")).unwrap())
                .unwrap();
        assert_eq!(program["module"], receipt["module"]);
        assert_eq!(receipt["modules"].as_array().unwrap().len(), 2);
        let expected = selected
            .graph()
            .topological_order()
            .unwrap()
            .iter()
            .map(seseragi_project::logical_module_id)
            .collect::<Vec<_>>();
        assert_eq!(receipt["modules"], serde_json::json!(expected));
        for name in [
            "program.wasm",
            "program.mjs",
            "program.d.mts",
            "program-wasm.json",
            "index.mjs",
            "index.d.mts",
        ] {
            assert!(manifest["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|file| file["path"] == format!("programs/calculation/{name}")));
        }
        for engine in ["bun", "node"] {
            let result = successful(bounded(
                Command::new(engine)
                    .arg(root.join("scripts/probes/program-wasm-probe.mjs"))
                    .arg(&directory),
                &scratch.0,
            ));
            let proof: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(proof["calls"], 1000);
            assert_eq!(proof["normalManagedLiveAtClose"], 0);
        }
        // The generated virtual package declaration checks the original bridge,
        // without copying an implementation or weakening its declared types.
        let config = scratch.0.join(format!("types-{profile}.json"));
        fs::write(&config, serde_json::to_vec(&serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","lib":["ES2022","DOM"],"types":[],"skipLibCheck":true,"paths":{"@seseragi/programs/calculation":[site.join("programs/calculation/index.d.mts")] }},"files":[package.join("host/bridge.ts")]})).unwrap()).unwrap();
        successful(bounded(
            Command::new("node")
                .arg(root.join("node_modules/typescript/bin/tsc"))
                .arg("-p")
                .arg(&config),
            &scratch.0,
        ));
        let raw = scratch.0.join(format!("raw-{profile}"));
        fs::create_dir(&raw).unwrap();
        let compiled =
            seseragi_driver::compile_local_project_with_profile(&selected, Some(value)).unwrap();
        for module in compiled.compiled.modules.values() {
            let path = raw.join(&module.generated.metadata.outputs.typescript);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &module.generated.typescript).unwrap();
        }
        seseragi_runtime::stage_typescript_package(&raw).unwrap();
        let entry = &compiled.compiled.modules[&compiled.entry_module]
            .generated
            .metadata
            .outputs
            .typescript;
        fs::write(
            raw.join("oracle.ts"),
            format!("import {{ probe }} from './{entry}'; console.log(probe(undefined));\n"),
        )
        .unwrap();
        successful(bounded(
            Command::new("bun").current_dir(&raw).args([
                "build",
                "oracle.ts",
                "--target=node",
                "--outfile=oracle.mjs",
            ]),
            &scratch.0,
        ));
        for engine in ["bun", "node"] {
            let result = successful(bounded(
                Command::new(engine).arg(raw.join("oracle.mjs")),
                &scratch.0,
            ));
            assert_eq!(
                String::from_utf8(result.stdout).unwrap(),
                "合計: 42|3|negative\n"
            );
        }
    }
}

#[test]
fn failed_standard_program_build_preserves_the_complete_site() {
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    copy_tree(
        &root().join("examples/spec/fixtures/rust-backend-projects/program-wasm-package"),
        &package,
    );
    let site = scratch.0.join("site");
    successful(bounded(
        &mut standard_build(&package, &site, "development"),
        &scratch.0,
    ));
    let previous = artifact_image(&site);
    let source = package.join("src/calculation.ssrg");
    let original = fs::read_to_string(&source).unwrap();
    for replacement in [
        "pub fn label value: Ref<Int> -> Int = 1\n",
        "pub effect fn label -> Unit = ()\n",
        "pub fn label value: Unknown -> Int = 1\n",
        "pub fn missing value: Int -> Int = value\n",
    ] {
        fs::write(&source, replacement).unwrap();
        let result = bounded(
            &mut standard_build(&package, &site, "development"),
            &scratch.0,
        );
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("calculation"));
        assert_eq!(artifact_image(&site), previous);
    }
    fs::write(&source, original).unwrap();
    let result = bounded(
        standard_build(&package, &site, "development").env("PATH", ""),
        &scratch.0,
    );
    assert!(!result.status.success());
    assert_eq!(artifact_image(&site), previous);
    // An unused unsupported body in the selected closure must still fail
    // admission; exporting only pure functions does not license pruning it.
    fs::write(
        &source,
        format!(
            "{}\npub effect fn unsupported -> Unit = ()\n",
            fs::read_to_string(&source).unwrap()
        ),
    )
    .unwrap();
    let result = bounded(
        &mut standard_build(&package, &site, "development"),
        &scratch.0,
    );
    assert!(!result.status.success());
    assert_eq!(artifact_image(&site), previous);
    let original_source = fs::read_to_string(root().join(
        "examples/spec/fixtures/rust-backend-projects/program-wasm-package/src/calculation.ssrg",
    ))
    .unwrap();
    fs::write(&source, original_source).unwrap();
    let bad = scratch.0.join("bad");
    fs::create_dir_all(package.join("public/programs/calculation")).unwrap();
    fs::write(
        package.join("public/programs/calculation/program.wasm"),
        "host collision",
    )
    .unwrap();
    let toml = package.join("seseragi.toml");
    let original = fs::read_to_string(&toml).unwrap();
    fs::write(
        &toml,
        original.replace(
            "[web.programs.calculation]",
            "[web]\npublic='public'\n[web.programs.calculation]",
        ),
    )
    .unwrap();
    let lock = || {
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["lock", "update"])
                .arg(&package),
            &scratch.0,
        ));
    };
    lock();
    let result = bounded(
        &mut standard_build(&package, &bad, "development"),
        &scratch.0,
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("collides"));
    assert!(!bad.exists());
    assert_eq!(artifact_image(&site), previous);
    fs::write(&toml, &original).unwrap();
    lock();
    // Web watch is covered in tests/dev.rs. A process manifest still refuses
    // dev before rustc, even when it also configures a valid pure program.
    fs::write(
        &toml,
        original.replace("target = \"web\"", "target = \"process\""),
    )
    .unwrap();
    lock();
    let result = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("dev")
            .arg(&package)
            .args(["--port", "0"])
            .env("PATH", ""),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("dev does not support the `process` target"));
    assert!(!package.join(".seseragi/dev").exists());
    fs::write(&toml, &original).unwrap();
    lock();
    let shadow = package.join("host/node_modules/@seseragi/programs");
    fs::create_dir_all(&shadow).unwrap();
    fs::write(
        shadow.join("package.json"),
        "{\"name\":\"@seseragi/programs\",\"type\":\"module\"}",
    )
    .unwrap();
    lock();
    let result = bounded(
        &mut standard_build(&package, &site, "development"),
        &scratch.0,
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("reserved @seseragi/programs"));
    assert_eq!(artifact_image(&site), previous);
}

#[test]
fn multiple_programs_keep_path_package_identity_and_initialization() {
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    copy_tree(
        &root().join("examples/spec/fixtures/rust-backend-projects/program-wasm-package"),
        &package,
    );
    let dependency = scratch.0.join("dependency");
    fs::create_dir_all(dependency.join("src")).unwrap();
    fs::write(dependency.join("seseragi.toml"), "[package]\nname='fixture/program-wasm-dependency'\nversion='0.0.0'\nlanguage='^0.1.0'\n[exports]\n'.'='calculation'\n").unwrap();
    fs::write(
        dependency.join("src/calculation.ssrg"),
        "let initial = 0\npub fn zero -> Int = initial\n",
    )
    .unwrap();
    fs::write(package.join("src/constants.ssrg"), "import { zero } from \"math\"\npub let offset: Int = zero ()\npub fn get -> Int = offset\n").unwrap();
    let manifest = package.join("seseragi.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{original}\n[dependencies]\nmath={{package='fixture/program-wasm-dependency',path='../dependency'}}\n[web.programs.constants]\nmodule='constants'\nexports=['get']\n")).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    let site = scratch.0.join("site");
    successful(bounded(
        &mut standard_build(&package, &site, "release"),
        &scratch.0,
    ));
    let image = artifact_image(&site);
    let manifest: serde_json::Value =
        serde_json::from_slice(&image["artifact-manifest.json"]).unwrap();
    assert_eq!(manifest["programs"].as_array().unwrap().len(), 2);
    let calc: serde_json::Value =
        serde_json::from_slice(&image["programs/calculation/program-wasm.json"]).unwrap();
    assert_eq!(calc["modules"].as_array().unwrap().len(), 3);
    let selected = seseragi_project::load_local_project_module(
        &package,
        &seseragi_project::ModulePath::parse("calculation").unwrap(),
    )
    .unwrap();
    let expected = selected
        .graph()
        .topological_order()
        .unwrap()
        .iter()
        .map(seseragi_project::logical_module_id)
        .collect::<Vec<_>>();
    assert_eq!(calc["modules"], serde_json::json!(expected));
    fs::write(scratch.0.join("multi.mjs"), "import assert from 'node:assert/strict'; import {readFile} from 'node:fs/promises'; import {loadProgram} from './site/programs/calculation/index.mjs'; import {loadProgram as loadConstants} from './site/programs/constants/index.mjs'; const p=await loadProgram(await readFile(new URL('./site/programs/calculation/program.wasm',import.meta.url))); const q=await loadConstants(await readFile(new URL('./site/programs/constants/program.wasm',import.meta.url))); const prefix=p.exports.label('合計: ');const cb=prefix(40);prefix.dispose();assert.equal(cb(2),'合計: 42');assert.equal(q.exports.get(undefined),0);p.dispose();assert.equal(q.exports.get(undefined),0);q.dispose();assert.equal(p.ownership().managedLiveAtClose,0);assert.equal(q.ownership().managedLiveAtClose,0);console.log('two instances roots0');").unwrap();
    for engine in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(engine).arg(scratch.0.join("multi.mjs")),
            &scratch.0,
        ));
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            "two instances roots0"
        );
    }
    // Imported initialization is observed, including its first-stage Defect.
    fs::write(
        dependency.join("src/calculation.ssrg"),
        "let initial = 9007199254740991 + 1\npub fn zero -> Int = initial\n",
    )
    .unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    successful(bounded(
        &mut standard_build(&package, &site, "release"),
        &scratch.0,
    ));
    fs::write(scratch.0.join("initial-defect.mjs"), "import assert from 'node:assert/strict'; import {readFile} from 'node:fs/promises';import {loadProgram,ProgramWasmDefect} from './site/programs/calculation/index.mjs';await assert.rejects(()=>readFile(new URL('./site/programs/calculation/program.wasm',import.meta.url)).then(bytes=>loadProgram(bytes)),ProgramWasmDefect);console.log('imported initializer Defect');").unwrap();
    for engine in ["bun", "node"] {
        successful(bounded(
            Command::new(engine).arg(scratch.0.join("initial-defect.mjs")),
            &scratch.0,
        ));
    }
}

#[cfg(unix)]
#[test]
fn changing_checked_ui_during_bundle_cannot_publish_a_mixed_site() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    copy_tree(
        &root().join("examples/spec/fixtures/rust-backend-projects/program-wasm-package"),
        &package,
    );
    let site = scratch.0.join("site");
    successful(bounded(
        &mut standard_build(&package, &site, "development"),
        &scratch.0,
    ));
    let previous = artifact_image(&site);
    let bun = successful(bounded(
        Command::new("bun").args(["-e", "console.log(process.execPath)"]),
        &scratch.0,
    ));
    let bun = String::from_utf8(bun.stdout).unwrap().trim().to_owned();
    let shim = scratch.0.join("shim");
    fs::create_dir(&shim).unwrap();
    fn quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
    fs::write(shim.join("bun"), format!("#!/bin/sh\n{} \"$@\"\nstatus=$?\nif [ \"$status\" = 0 ] && [ \"$1\" = build ]; then printf '\\n' >> {}; fi\nexit $status\n", quote(&bun), quote(package.join("src/main.ssrg").to_str().unwrap()))).unwrap();
    fs::set_permissions(shim.join("bun"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(shim).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let result = bounded(
        standard_build(&package, &site, "development").env("PATH", path),
        &scratch.0,
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("source changed during program WASM build"));
    assert_eq!(artifact_image(&site), previous);
}

#[test]
fn checked_program_runs_on_bun_and_node_and_preserves_owned_lifetimes() {
    let scratch = Scratch::new();
    let source = root().join("examples/spec/fixtures/rust-backend/program-wasm.ssrg");
    let output = scratch.0.join("program");
    let other = scratch.0.join("different-contract");
    successful(bounded(
        build(
            &source,
            &output,
            &[
                "label",
                "validate",
                "enabled",
                "optional",
                "transport",
                "staged",
                "ready",
                "deep",
            ],
        )
        .current_dir(&scratch.0),
        &scratch.0,
    ));
    successful(bounded(
        build(&source, &other, &["label"]).current_dir(&scratch.0),
        &scratch.0,
    ));
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("program-wasm.json")).unwrap()).unwrap();
    assert!(
        metadata["rustc"]["version"]
            .as_str()
            .unwrap()
            .starts_with("rustc 1.97.1 "),
        "{metadata}"
    );
    assert_eq!(metadata["exports"][0]["sourceArity"], 2);
    assert_eq!(metadata["exports"][5]["sourceArity"], 1);
    // Both ordinary targets execute the same calculation body. Only the TS
    // process entry is appended; the WASM boundary does not accept Console.
    let oracle = scratch.0.join("oracle.ssrg");
    let original = fs::read_to_string(&source).unwrap();
    fs::write(
        &oracle,
        format!("{original}\npub effect fn main = println (probe ())\n"),
    )
    .unwrap();
    for profile in ["development", "release"] {
        let directory = scratch.0.join(profile);
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("build")
                .arg(&oracle)
                .args(["--profile", profile, "--out-dir"])
                .arg(&directory),
            &scratch.0,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("artifact-manifest.json")).unwrap())
                .unwrap();
        let entry = directory.join(manifest["entry"].as_str().unwrap());
        let profile_value = if profile == "development" {
            seseragi_project::BuildProfile::Development
        } else {
            seseragi_project::BuildProfile::Release
        };
        let raw = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new(
                source.to_str().unwrap(),
                "proof/program-wasm",
                &original,
            )
            .with_profile(profile_value),
        )
        .unwrap();
        fs::write(directory.join("raw.ts"), raw.generated.typescript).unwrap();
        let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],"baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2022","DOM"],"allowImportingTsExtensions":true},"files":["raw.ts"]});
        fs::write(
            directory.join("raw-tsconfig.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        successful(bounded(
            Command::new(runtime("node", &scratch.0))
                .arg(root().join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(directory.join("raw-tsconfig.json")),
            &scratch.0,
        ));
        for engine in ["bun", "node"] {
            let result = successful(bounded(
                Command::new(runtime(engine, &scratch.0))
                    .arg(&entry)
                    .env("PATH", ""),
                &scratch.0,
            ));
            assert_eq!(
                String::from_utf8(result.stdout).unwrap(),
                "合計: 42|3|negative\n"
            );
        }
    }
    let native = scratch.0.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&source)
            .args(["--entry", "probe", "--out-dir"])
            .arg(&native),
        &scratch.0,
    ));
    let native = native.join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    let result = successful(bounded(
        Command::new(&native)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
        &scratch.0,
    ));
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "合計: 42|3|negative\n"
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("managed-live=0"));
    for engine in ["bun", "node"] {
        let engine = runtime(engine, &scratch.0);
        let result = successful(bounded(
            Command::new(engine)
                .arg(root().join("scripts/probes/program-wasm-probe.mjs"))
                .arg(&output)
                .arg(&other)
                .current_dir(&scratch.0)
                .env("PATH", ""),
            &scratch.0,
        ));
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["normalManagedLiveAtClose"], 0);
        assert_eq!(report["engineStackTrap"], "retired");
        assert_eq!(report["recovery"], true);
    }
    fs::write(
        scratch.0.join("types.mts"),
        r#"
import {loadProgram, type OwnedCallback} from "./program/program.mjs";
const program=await loadProgram(new Uint8Array());
const prefix=program.exports.label("合計: ");
const f:OwnedCallback<number,string>=prefix(40);
const text:string=f(2);
f.dispose();
const result=program.exports.validate(2);
if(result.tag==="Left") { const message:string=result.value; }
else { const value:number=result.value; }
const pair:readonly [boolean,undefined]=program.exports.enabled(true);
// @ts-expect-error Int is a number, not a String
f("wrong");
// @ts-expect-error source Unit is distinct from the returned function's Unit
program.exports.ready(1);
// @ts-expect-error result variants must be narrowed
const wrong:string=result.value;
program.dispose();
"#,
    )
    .unwrap();
    fs::write(scratch.0.join("tsconfig.json"),r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"]},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
    let ui = scratch.0.join("ui-source");
    fs::create_dir_all(ui.join("program")).unwrap();
    for name in ["main.ssrg", "bridge.ts"] {
        fs::copy(
            root()
                .join("examples/spec/fixtures/rust-backend-projects/program-wasm-ui")
                .join(name),
            ui.join(name),
        )
        .unwrap();
    }
    for (name, bytes) in image(&output) {
        fs::write(ui.join("program").join(name), bytes).unwrap();
    }
    let web = scratch.0.join("web");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(ui.join("main.ssrg"))
            .args(["--target", "web", "--out-dir"])
            .arg(&web),
        &scratch.0,
    ));
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(web.join("artifact-manifest.json")).unwrap()).unwrap();
    assert!(web.join(manifest["entry"].as_str().unwrap()).is_file());
    // Check the handwritten host boundary against generated declarations too.
    fs::write(scratch.0.join("tsconfig-host.json"),r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":[],"lib":["ES2022","DOM"]},"files":["ui-source/bridge.ts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig-host.json")),
        &scratch.0,
    ));
}

#[test]
fn links_a_package_through_the_same_checked_core_graph() {
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(package.join("seseragi.toml"),"[package]\nname=\"fixture/program-wasm\"\nversion=\"0.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n[run]\nentry=\"main\"\ntarget=\"process\"\n").unwrap();
    fs::write(
        package.join("src/lib.ssrg"),
        "pub fn label value: Int -> String = `合計: ${value + 1}`\n",
    )
    .unwrap();
    fs::write(
        package.join("src/main.ssrg"),
        "import { label } from \"./lib\"\npub fn selected value: Int -> String = label value\n",
    )
    .unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    let output = scratch.0.join("program");
    successful(bounded(
        &mut build(&package, &output, &["selected"]),
        &scratch.0,
    ));
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("program-wasm.json")).unwrap()).unwrap();
    assert_eq!(metadata["modules"].as_array().unwrap().len(), 2);
    let inputs = metadata["sources"].as_array().unwrap();
    assert_eq!(inputs.len(), 3);
    let names = inputs
        .iter()
        .map(|input| {
            Path::new(input["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        names,
        ["main.ssrg", "lib.ssrg", "seseragi.toml"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    );
    for input in inputs {
        use sha2::{Digest, Sha256};
        assert_eq!(
            input["sha256"],
            format!(
                "{:x}",
                Sha256::digest(fs::read(input["path"].as_str().unwrap()).unwrap())
            )
        );
    }
    fs::write(scratch.0.join("package-probe.mjs"),"import {readFile} from 'node:fs/promises'; import assert from 'node:assert/strict'; import {loadProgram} from './program/program.mjs'; const p=await loadProgram(await readFile(new URL('./program/program.wasm',import.meta.url))); assert.equal(p.exports.selected(41),'合計: 42'); p.dispose(); assert.equal(p.ownership().managedLiveAtClose,0); console.log('package roots0');").unwrap();
    for engine in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("package-probe.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            "package roots0"
        );
    }
    let manifest = package.join("seseragi.toml");
    let configured = fs::read_to_string(&manifest).unwrap()
        + "\n[providers]\n\"std/fs::FileSystem\"=\"custom/storage#filesystem\"\n";
    fs::write(&manifest, configured).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    let rejected = scratch.0.join("provider-wasm");
    let result = bounded(
        build(&package, &rejected, &["selected"]).env("PATH", ""),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("this program WASM ABI does not accept provider configuration"),
        "{result:?}"
    );
    assert!(result.stdout.is_empty());
    assert!(!rejected.exists());
}

#[test]
fn initialization_defect_is_an_opaque_program_defect_before_exports_escape() {
    let scratch = Scratch::new();
    let source = scratch.0.join("initialization.ssrg");
    fs::write(
        &source,
        "pub let initial: Int = 9007199254740991 + 1\npub fn selected value: Int -> Int = value\n",
    )
    .unwrap();
    let output = scratch.0.join("program");
    successful(bounded(
        &mut build(&source, &output, &["selected"]),
        &scratch.0,
    ));
    fs::write(scratch.0.join("initialize.mjs"),"import {readFile} from 'node:fs/promises'; import assert from 'node:assert/strict'; import {loadProgram,ProgramWasmDefect} from './program/program.mjs'; await assert.rejects(loadProgram(await readFile(new URL('./program/program.wasm',import.meta.url))), e=>e instanceof ProgramWasmDefect && e.message.includes('initialization') && Object.getPrototypeOf(e.cause)===Object.prototype); console.log('initialization rejected');").unwrap();
    for engine in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("initialize.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            "initialization rejected"
        );
    }
}

#[test]
fn rejects_unproven_boundaries_before_rustc_and_preserves_existing_output() {
    let scratch = Scratch::new();
    for (index,source) in [
        "pub fn selected<A> value: A -> String where Show<A> = show value",
        "import * as decimal from \"std/decimal\"\npub fn selected value: decimal.DecimalContext -> Int = 1",
        "fn selected value: Int -> Int = value",
        "import * as refs from \"std/ref\"\npub effect fn selected<A> value: A -> A = do { cell <- refs.make value; refs.get cell }",
        "import * as effects from \"std/effect\"\npub fn selected value: Int -> Effect<{}, Never, Int> = effects.succeed (value + 1)",
        "import * as queues from \"std/queue\"\npub effect fn selected value: Int -> Int = do { queue <- queues.unbounded<Int> (); queues.size queue }",
        "import * as semaphores from \"std/semaphore\"\npub effect fn selected value: Int -> Int fails semaphores.SemaphoreCreateError = do { semaphore <- semaphores.make value; semaphores.available semaphore }",
        "import * as queues from \"std/queue\"\nfn unused -> (Int -> Effect<{}, queues.QueueCreateError, queues.Queue<Int>>) = queues.bounded\npub fn selected value: Int -> Int = value",
        "import * as streams from \"std/stream\"\nfn ints value: Int -> streams.Stream<{}, Never, Int> = streams.fromArray [value]\npub effect fn selected value: Int -> Array<(Int, Int)> = streams.zip (ints value) (ints value) |> streams.runCollect",
    ].iter().enumerate() {
        let path=scratch.0.join(format!("invalid-{index}-雪.ssrg"));
        fs::write(&path,source).unwrap();
        let destination=scratch.0.join(format!("invalid-{index}"));
        let result=bounded(build(&path,&destination,&["selected"]).env("PATH",""),&scratch.0);
        assert_eq!(result.status.code(),Some(2),"{result:?}");
        assert!(result.stdout.is_empty());
        let error=String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("SES-RUST-0001"),"{error}");
        assert!(error.contains("ssrg:"),"{error}");
        assert!(!error.contains("could not start rustc"),"{error}");
        assert!(!destination.exists());
    }
    let source = scratch.0.join("source.ssrg");
    fs::write(&source, "pub fn selected value: Int -> Int = value + 1\n").unwrap();
    let destination = scratch.0.join("owned");
    successful(bounded(
        &mut build(&source, &destination, &["selected"]),
        &scratch.0,
    ));
    let before = image(&destination);
    let result = bounded(
        build(&source, &destination, &["selected"]).env("PATH", ""),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("could not start rustc"));
    assert_eq!(image(&destination), before);
    // A valid rebuild replaces the complete artifact, never a partial directory.
    fs::write(&source, "pub fn selected value: Int -> Int = value + 2\n").unwrap();
    successful(bounded(
        &mut build(&source, &destination, &["selected"]),
        &scratch.0,
    ));
    assert_ne!(image(&destination)["program.wasm"], before["program.wasm"]);
    fs::write(scratch.0.join("rebuilt.mjs"),"import {readFile} from 'node:fs/promises'; import assert from 'node:assert/strict'; import {loadProgram} from './owned/program.mjs'; const p=await loadProgram(await readFile(new URL('./owned/program.wasm',import.meta.url))); assert.equal(p.exports.selected(40),42); p.dispose(); assert.equal(p.ownership().managedLiveAtClose,0); console.log('rebuilt body');").unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("rebuilt.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    fs::write(destination.join("program.mjs"), "user changes").unwrap();
    let edited = image(&destination);
    let result = bounded(&mut build(&source, &destination, &["selected"]), &scratch.0);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("modified program WASM output"));
    assert_eq!(image(&destination), edited);
    let unrelated = scratch.0.join("unrelated");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("keep.txt"), "keep").unwrap();
    let result = bounded(&mut build(&source, &unrelated, &["selected"]), &scratch.0);
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(
        fs::read_to_string(unrelated.join("keep.txt")).unwrap(),
        "keep"
    );
    assert!(!fs::read_dir(&scratch.0).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".seseragi-program-wasm-")));
}

#[test]
fn providerless_program_effects_run_cancel_and_release_on_bun_and_node() {
    let scratch = Scratch::new();
    let source = root().join("examples/spec/fixtures/rust-backend/program-wasm-effects.ssrg");
    let output = scratch.0.join("effect");
    successful(bounded(
        &mut build(
            &source,
            &output,
            &[
                "value",
                "rejection",
                "defect",
                "callback",
                "pending",
                "cleanup",
                "cancelCleanup",
                "saved",
                "staged",
                "transport",
                "late",
            ],
        ),
        &scratch.0,
    ));
    let former = scratch.0.join("former.ssrg");
    // This exact source was a pure-v1 rejection. It is now a checked positive
    // control; the negative suite retains an actual aborting arithmetic case.
    fs::write(&former, "import * as effects from \"std/effect\"\npub fn selected value: Int -> Effect<{}, Never, Int> = effects.succeed value").unwrap();
    let former_output = scratch.0.join("former");
    successful(bounded(
        &mut build(&former, &former_output, &["selected"]),
        &scratch.0,
    ));
    for engine in ["bun", "node"] {
        let engine = runtime(engine, &scratch.0);
        let result = successful(bounded(
            Command::new(engine)
                .arg(root().join("scripts/probes/program-wasm-effect-probe.mjs"))
                .arg(&output)
                .arg(&former_output)
                .current_dir(&scratch.0)
                .env("PATH", ""),
            &scratch.0,
        ));
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["abi"], "seseragi-program-wasm-effect-v3");
        assert_eq!(report["callbacks"], 3);
        assert_eq!(report["cancelled"], 2);
        assert_eq!(report["disposeDefectObservable"], true);
        assert_eq!(report["unexpectedTrapAndProtocolRetired"], true);
        assert_eq!(report["normalManagedLiveAtClose"], 0);
    }
    fs::write(scratch.0.join("types.mts"), r#"
import {loadProgram, type OwnedEffect, type OwnedCallback} from "./effect/program.mjs";
const owner=await loadProgram(new Uint8Array());
const plan:OwnedEffect<string,string>=owner.exports.value("input");
const execution=plan.run(); execution.cancel();
const exit=await execution.result;
if(exit.tag==="Failure") { const error:string=exit.error; }
if(exit.tag==="Success") { const value:string=exit.value; }
if(exit.tag==="Defect") { const errors:readonly string[]=exit.messages; }
const stage:OwnedCallback<undefined,OwnedEffect<never,OwnedCallback<string,string>>>=owner.exports.staged("prefix");
const closing:Promise<void>=owner.dispose(); await closing;
// @ts-expect-error Effect needs explicit execution, not a sync String result
const wrong:string=owner.exports.value("input");
// @ts-expect-error source Unit is separate from the returned String callback
stage("wrong");
// @ts-expect-error result must be narrowed before selecting a success value
const value:string=exit.value;
"#).unwrap();
    fs::write(scratch.0.join("tsconfig.json"),r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn literal_unit_values_match_native_and_strict_ts_profiles() {
    let scratch = Scratch::new();
    let root = root();
    let cli = Path::new(env!("CARGO_BIN_EXE_seseragi"));
    let fixtures = root.join("examples/spec/fixtures/rust-backend");
    let engines = [runtime("bun", &scratch.0), runtime("node", &scratch.0)];
    for (name, entry, code) in [
        ("effect-unit-values", "main", 0),
        ("effect-unit-finalizers", "failed", 1),
        ("effect-unit-finalizers", "crash", 70),
    ] {
        let case = scratch.0.join(format!("{name}-{entry}"));
        fs::create_dir(&case).unwrap();
        let mut text = fs::read_to_string(fixtures.join(format!("{name}.ssrg"))).unwrap();
        if entry != "main" {
            text.push_str(&format!("\npub effect fn main = {entry} ()\n"));
        }
        let source = case.join("main.ssrg");
        fs::write(&source, &text).unwrap();
        let expected = if code == 0 {
            fs::read(fixtures.join(format!("{name}.stdout"))).unwrap()
        } else {
            vec![]
        };
        let native = case.join("native");
        successful(bounded(
            Command::new(cli)
                .args(["experimental", "build-native"])
                .arg(&source)
                .args(["--entry", "main", "--out-dir"])
                .arg(&native),
            &scratch.0,
        ));
        let cwd = case.join("native-run");
        fs::create_dir(&cwd).unwrap();
        let result = bounded(
            Command::new(native.join(if cfg!(windows) {
                "program.exe"
            } else {
                "program"
            }))
            .current_dir(&cwd)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
            &scratch.0,
        );
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        assert_eq!(result.stdout, expected);
        assert!(String::from_utf8_lossy(&result.stderr).contains("managed-live=0"));
        if code != 0 {
            assert_eq!(
                fs::read(cwd.join("trace.txt")).unwrap(),
                b"acquire\nbody: ()\nrelease\n"
            );
        }
        for (profile, value) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let site = case.join(profile);
            successful(bounded(
                Command::new(cli)
                    .arg("build")
                    .arg(&source)
                    .args(["--target", "process", "--profile", profile, "--out-dir"])
                    .arg(&site),
                &scratch.0,
            ));
            let raw = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new("unit.ssrg", "proof/unit", &text)
                    .with_profile(value),
            )
            .unwrap();
            fs::write(site.join("raw.ts"), raw.generated.typescript).unwrap();
            let config = serde_json::json!({"compilerOptions":{"strict":true,"skipLibCheck":false,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","allowImportingTsExtensions":true,"lib":["ES2023","DOM","DOM.Iterable"],"types":["node"],"typeRoots":[root.join("node_modules/@types")],"baseUrl":root,"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]}},"files":["raw.ts"]});
            fs::write(
                site.join("unit-tsconfig.json"),
                serde_json::to_vec(&config).unwrap(),
            )
            .unwrap();
            successful(bounded(
                Command::new(&engines[1])
                    .arg(root.join("node_modules/typescript/bin/tsc"))
                    .arg("--project")
                    .arg(site.join("unit-tsconfig.json")),
                &scratch.0,
            ));
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                    .unwrap();
            for (index, engine) in engines.iter().enumerate() {
                let cwd = case.join(format!("{profile}-run-{index}"));
                fs::create_dir(&cwd).unwrap();
                let result = bounded(
                    Command::new(engine)
                        .arg(site.join(manifest["entry"].as_str().unwrap()))
                        .current_dir(&cwd)
                        .env("PATH", ""),
                    &scratch.0,
                );
                assert_eq!(result.status.code(), Some(code), "{result:?}");
                assert_eq!(result.stdout, expected);
                if code != 0 {
                    assert_eq!(
                        fs::read(cwd.join("trace.txt")).unwrap(),
                        b"acquire\nbody: ()\nrelease\n"
                    );
                }
            }
        }
    }
}

#[test]
fn imported_unit_projects_match_native_and_raw_strict_ts_profiles() {
    let scratch = Scratch::new();
    let root = root();
    let cli = Path::new(env!("CARGO_BIN_EXE_seseragi"));
    let fixtures = root.join("examples/spec/fixtures/rust-backend-projects");
    let engines = [runtime("bun", &scratch.0), runtime("node", &scratch.0)];
    for (fixture, entry, code) in [
        ("imported-unit-identity", "main", 0),
        ("imported-unit-reexport", "main", 0),
        ("imported-unit-package", "main", 0),
        ("imported-unit-package", "failed", 1),
        ("imported-unit-package", "crash", 70),
    ] {
        let case = scratch.0.join(format!("{fixture}-{entry}"));
        fs::create_dir(&case).unwrap();
        let package = case.join("package");
        copy_tree(&fixtures.join(fixture), &package);
        if entry != "main" {
            let source = package.join("src/main.ssrg");
            let original = fs::read_to_string(&source).unwrap();
            assert_eq!(original.matches("pub effect fn main =").count(), 1);
            let selected = original.replacen("pub effect fn main =", "effect fn ordinary =", 1);
            fs::write(
                source,
                format!("{selected}\npub effect fn main = {entry} ()\n"),
            )
            .unwrap();
        }
        successful(bounded(
            Command::new(cli).args(["lock", "update"]).arg(&package),
            &scratch.0,
        ));
        let expected = if code == 0 {
            fs::read(package.join("expected.stdout")).unwrap()
        } else {
            vec![]
        };
        let native = case.join("native");
        successful(bounded(
            Command::new(cli)
                .args(["experimental", "build-native"])
                .arg(&package)
                .args(["--entry", "main", "--out-dir"])
                .arg(&native),
            &scratch.0,
        ));
        let cwd = case.join("native-run");
        fs::create_dir(&cwd).unwrap();
        let executed = bounded(
            Command::new(native.join(if cfg!(windows) {
                "program.exe"
            } else {
                "program"
            }))
            .current_dir(&cwd)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
            &scratch.0,
        );
        assert_eq!(executed.status.code(), Some(code), "{executed:?}");
        assert_eq!(executed.stdout, expected);
        assert!(String::from_utf8_lossy(&executed.stderr).contains("managed-live=0"));
        if code != 0 {
            assert_eq!(
                fs::read(cwd.join("trace.txt")).unwrap(),
                b"acquire\nbody: ()\nrelease\n"
            );
        }
        let loaded = seseragi_project::load_local_project(&package).unwrap();
        for (profile, value) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let site = case.join(profile);
            successful(bounded(
                Command::new(cli)
                    .arg("build")
                    .arg(&package)
                    .args(["--target", "process", "--profile", profile, "--out-dir"])
                    .arg(&site),
                &scratch.0,
            ));
            // Check the original per-module TS for both profiles, independently
            // of whether the normal CLI artifact is bundled.
            let raw = case.join(format!("raw-{profile}"));
            fs::create_dir(&raw).unwrap();
            let compiled =
                seseragi_driver::compile_local_project_with_profile(&loaded, Some(value)).unwrap();
            let mut files = Vec::new();
            for module in compiled.compiled.modules.values() {
                let file = raw.join(&module.generated.metadata.outputs.typescript);
                assert!(file.starts_with(&raw));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, &module.generated.typescript).unwrap();
                files.push(file);
            }
            let config = serde_json::json!({"compilerOptions":{"strict":true,"skipLibCheck":false,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","allowImportingTsExtensions":true,"lib":["ES2023","DOM","DOM.Iterable"],"types":["node"],"typeRoots":[root.join("node_modules/@types")],"baseUrl":root,"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]}},"files":files});
            fs::write(
                raw.join("tsconfig.json"),
                serde_json::to_vec(&config).unwrap(),
            )
            .unwrap();
            successful(bounded(
                Command::new(&engines[1])
                    .arg(root.join("node_modules/typescript/bin/tsc"))
                    .arg("--project")
                    .arg(raw.join("tsconfig.json")),
                &scratch.0,
            ));
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                    .unwrap();
            for (index, engine) in engines.iter().enumerate() {
                let cwd = case.join(format!("{profile}-run-{index}"));
                fs::create_dir(&cwd).unwrap();
                let executed = bounded(
                    Command::new(engine)
                        .arg(site.join(manifest["entry"].as_str().unwrap()))
                        .current_dir(&cwd)
                        .env("PATH", ""),
                    &scratch.0,
                );
                assert_eq!(executed.status.code(), Some(code), "{executed:?}");
                assert_eq!(executed.stdout, expected);
                if code != 0 {
                    assert_eq!(
                        fs::read(cwd.join("trace.txt")).unwrap(),
                        b"acquire\nbody: ()\nrelease\n"
                    );
                }
            }
        }
    }
}

#[test]
fn nominal_unit_is_not_an_anonymous_imported_effect_argument() {
    let scratch = Scratch::new();
    let package = scratch.0.join("package");
    copy_tree(
        &root().join("examples/spec/fixtures/rust-backend-projects/imported-unit-reexport"),
        &package,
    );
    let source = package.join("src/main.ssrg");
    let text = fs::read_to_string(&source).unwrap();
    assert_eq!(text.matches("genuine argument").count(), 1);
    fs::write(&source, text.replace("genuine argument", "genuine owned")).unwrap();
    let cli = Path::new(env!("CARGO_BIN_EXE_seseragi"));
    successful(bounded(
        Command::new(cli).args(["lock", "update"]).arg(&package),
        &scratch.0,
    ));
    let refused = scratch.0.join("refused");
    let result = bounded(
        Command::new(cli)
            .args(["experimental", "build-native"])
            .arg(&package)
            .args(["--entry", "main", "--out-dir"])
            .arg(&refused),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2));
    let diagnostic = String::from_utf8(result.stderr).unwrap();
    assert!(
        diagnostic.contains("main.ssrg") && diagnostic.contains("SES-T"),
        "{diagnostic}"
    );
    assert!(!refused.exists());
}

#[test]
fn facade_generic_renames_keep_cold_ref_closures_and_raw_strict_ts() {
    let scratch = Scratch::new();
    let root = root();
    let cli = Path::new(env!("CARGO_BIN_EXE_seseragi"));
    let fixture = root.join("examples/spec/fixtures/rust-backend-projects/facade-generic-renames");
    let engines = [runtime("bun", &scratch.0), runtime("node", &scratch.0)];
    for (name, box_name, trait_name) in [
        ("control", "Box", "Render"),
        ("type", "ExportedBox", "Render"),
        ("trait", "Box", "ExportedTrait"),
        ("both", "ExportedBox", "ExportedTrait"),
    ] {
        let case = scratch.0.join(name);
        fs::create_dir(&case).unwrap();
        let package = case.join("package");
        copy_tree(&fixture, &package);
        fs::write(
            package.join("src/facade.ssrg"),
            format!("pub import {{Box as {box_name}, Render as {trait_name}, rendered, boxed}} from \"model\"\n"),
        ).unwrap();
        let main = package.join("src/main.ssrg");
        fs::write(
            &main,
            fs::read_to_string(&main)
                .unwrap()
                .replace("ExportedBox as Foreign", &format!("{box_name} as Foreign"))
                .replace(
                    "ExportedTrait as Display",
                    &format!("{trait_name} as Display"),
                ),
        )
        .unwrap();
        successful(bounded(
            Command::new(cli).args(["lock", "update"]).arg(&package),
            &scratch.0,
        ));
        for (entry, oracle) in [("main", "expected.stdout"), ("probe", "probe.stdout")] {
            let native = case.join(format!("native-{entry}"));
            successful(bounded(
                Command::new(cli)
                    .args(["experimental", "build-native"])
                    .arg(&package)
                    .args(["--entry", entry, "--out-dir"])
                    .arg(&native),
                &scratch.0,
            ));
            let cwd = case.join(format!("native-run-{entry}"));
            fs::create_dir(&cwd).unwrap();
            let executed = successful(bounded(
                Command::new(native.join(if cfg!(windows) {
                    "program.exe"
                } else {
                    "program"
                }))
                .current_dir(cwd)
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
                &scratch.0,
            ));
            assert_eq!(
                executed.stdout,
                fs::read(package.join(oracle)).unwrap(),
                "{name}/{entry}"
            );
            assert!(String::from_utf8_lossy(&executed.stderr).contains("managed-live=0"));
        }
        let loaded = seseragi_project::load_local_project(&package).unwrap();
        for (profile, value) in [
            ("development", seseragi_driver::BuildProfile::Development),
            ("release", seseragi_driver::BuildProfile::Release),
        ] {
            let site = case.join(profile);
            successful(bounded(
                Command::new(cli)
                    .arg("build")
                    .arg(&package)
                    .args(["--target", "process", "--profile", profile, "--out-dir"])
                    .arg(&site),
                &scratch.0,
            ));
            let raw = case.join(format!("raw-{profile}"));
            fs::create_dir(&raw).unwrap();
            let compiled =
                seseragi_driver::compile_local_project_with_profile(&loaded, Some(value)).unwrap();
            let mut files = Vec::new();
            for module in compiled.compiled.modules.values() {
                let file = raw.join(&module.generated.metadata.outputs.typescript);
                assert!(file.starts_with(&raw));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, &module.generated.typescript).unwrap();
                files.push(file);
            }
            let config = serde_json::json!({"compilerOptions":{"strict":true,"skipLibCheck":false,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","allowImportingTsExtensions":true,"lib":["ES2023","DOM","DOM.Iterable"],"types":["node"],"typeRoots":[root.join("node_modules/@types")],"baseUrl":root,"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]}},"files":files});
            fs::write(
                raw.join("tsconfig.json"),
                serde_json::to_vec(&config).unwrap(),
            )
            .unwrap();
            successful(bounded(
                Command::new(&engines[1])
                    .arg(root.join("node_modules/typescript/bin/tsc"))
                    .arg("--project")
                    .arg(raw.join("tsconfig.json")),
                &scratch.0,
            ));
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                    .unwrap();
            for (index, engine) in engines.iter().enumerate() {
                let cwd = case.join(format!("{profile}-run-{index}"));
                fs::create_dir(&cwd).unwrap();
                let executed = successful(bounded(
                    Command::new(engine)
                        .arg(site.join(manifest["entry"].as_str().unwrap()))
                        .current_dir(cwd)
                        .env("PATH", ""),
                    &scratch.0,
                ));
                assert_eq!(
                    executed.stdout,
                    fs::read(package.join("expected.stdout")).unwrap(),
                    "{name}/{profile}/{index}"
                );
                assert!(executed.stderr.is_empty());
            }
        }
    }
}

#[test]
fn literal_unit_program_effects_replay_and_finish_their_finalizers() {
    let scratch = Scratch::new();
    let source = root().join("examples/spec/fixtures/rust-backend/program-wasm-unit-values.ssrg");
    let output = scratch.0.join("unit");
    successful(bounded(
        &mut build(&source, &output, &["value", "scoped", "releaseCheck"]),
        &scratch.0,
    ));
    let probe = scratch.0.join("probe.mjs");
    fs::write(&probe, r#"
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {loadProgram,ProgramWasmClosed} from "./unit/program.mjs";
const program=await loadProgram(await readFile(new URL("./unit/program.wasm",import.meta.url)));
let runs=0;
try {
  for(const [name,expected] of [["value",{tag:"Success",value:undefined}],["scoped",{tag:"Success",value:"雪🙂"}],["releaseCheck",{tag:"Defect",messages:["released"]}]]) {
    const plan=program.exports[name]("雪🙂");
    assert.equal(program.ownership().running,false);
    assert.equal(program.ownership().plans,1);
    for(let replay=0;replay<2;replay++) { assert.deepEqual(await plan.run().result,expected); runs++; }
    plan.dispose();
    assert.throws(()=>plan.run(),ProgramWasmClosed);
    assert.equal(program.ownership().plans,0);
    assert.equal(program.ownership().retired,false);
  }
} finally { await program.dispose(); }
assert.equal(program.ownership().managedLiveAtClose,0);
assert.equal(program.ownership().callbacks,0);
console.log(JSON.stringify({runs,managedLiveAtClose:0}));
"#).unwrap();
    for engine in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(&probe)
                .env("PATH", ""),
            &scratch.0,
        ));
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["runs"], 6);
        assert_eq!(report["managedLiveAtClose"], 0);
    }
    fs::write(
        scratch.0.join("unit.mts"),
        r#"
import {loadProgram,type OwnedEffect} from "./unit/program.mjs";
const owner=await loadProgram(new Uint8Array());
const plan:OwnedEffect<never,undefined>=owner.exports.value("input");
// @ts-expect-error Unit is not a numeric success
const wrong:OwnedEffect<never,number>=owner.exports.value("input");
const exit=await plan.run().result;
if(exit.tag==="Success") { const value:undefined=exit.value; }
await owner.dispose();
"#,
    )
    .unwrap();
    fs::write(scratch.0.join("unit-tsconfig.json"), r#"{"compilerOptions":{"strict":true,"skipLibCheck":false,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"]},"files":["unit.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("unit-tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn providerless_program_effects_keep_the_same_body_on_ts_and_native() {
    let scratch = Scratch::new();
    let source = root().join("examples/spec/fixtures/rust-backend/program-wasm-effects.ssrg");
    let original = fs::read_to_string(&source).unwrap();
    let oracle = scratch.0.join("oracle.ssrg");
    fs::write(
        &oracle,
        format!(
            r#"{original}
pub effect fn oracle -> String fails String = do {{
  first <- value "cold"
  second <- rejection "typed" |> effects.recover (\message: String -> effects.succeed message)
  next <- callback "saved:"
  let rendered = next "closure"
  final <- late "scope"
  effects.succeed (first + "|" + second + "|" + rendered + "|" + final)
}}
effect fn unexpected message: String -> String = effects.die message
pub effect fn main = do {{
  answer <- oracle () |> effects.recover unexpected
  println answer
}}
"#
        ),
    )
    .unwrap();
    let native = scratch.0.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&oracle)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        &scratch.0,
    ));
    let binary = native.join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    let result = successful(bounded(
        Command::new(binary)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
        &scratch.0,
    ));
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "cold|typed|saved:closure|scope\n"
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("managed-live=0"));
    // Both ordinary targets use the identical Console runner and calculation
    // bodies. The raw program WASM boundary itself remains providerless.
    for (profile, profile_value) in [
        ("development", seseragi_project::BuildProfile::Development),
        ("release", seseragi_project::BuildProfile::Release),
    ] {
        let directory = scratch.0.join(profile);
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("build")
                .arg(&oracle)
                .args(["--profile", profile, "--out-dir"])
                .arg(&directory),
            &scratch.0,
        ));
        let raw = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new(
                "program-wasm-effects.ssrg",
                "proof/effects",
                &original,
            )
            .with_profile(profile_value),
        )
        .unwrap();
        fs::write(directory.join("raw.ts"), raw.generated.typescript).unwrap();
        let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],"baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2022","DOM"],"allowImportingTsExtensions":true,"skipLibCheck":false},"files":["raw.ts"]});
        fs::write(
            directory.join("tsconfig.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        successful(bounded(
            Command::new(runtime("node", &scratch.0))
                .arg(root().join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(directory.join("tsconfig.json")),
            &scratch.0,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("artifact-manifest.json")).unwrap())
                .unwrap();
        let entry = directory.join(manifest["entry"].as_str().unwrap());
        for engine in ["bun", "node"] {
            let result = successful(bounded(
                Command::new(runtime(engine, &scratch.0))
                    .arg(&entry)
                    .env("PATH", ""),
                &scratch.0,
            ));
            assert_eq!(
                String::from_utf8(result.stdout).unwrap(),
                "cold|typed|saved:closure|scope\n"
            );
        }
    }
}

#[test]
fn standard_web_effect_build_owns_async_program_types_and_lifetimes() {
    let scratch = Scratch::new();
    let package =
        root().join("examples/spec/fixtures/rust-backend-projects/program-wasm-effect-package");
    for profile in ["development", "release"] {
        let site = scratch.0.join(profile);
        successful(bounded(
            standard_build(&package, &site, profile).current_dir(&scratch.0),
            &scratch.0,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["profile"], profile);
        assert_eq!(manifest["programs"].as_array().unwrap().len(), 1);
        assert_eq!(
            manifest["programs"][0]["abi"],
            "seseragi-program-wasm-effect-v3"
        );
        assert_eq!(
            manifest["programs"][0]["hostImport"],
            "@seseragi/programs/calculation"
        );
        let directory = site.join("programs/calculation");
        for engine in ["bun", "node"] {
            for scenario in ["normal", "defect"] {
                let result = successful(bounded(
                    Command::new(runtime(engine, &scratch.0))
                        .arg(root().join("scripts/probes/program-wasm-effect-package-probe.mjs"))
                        .arg(&directory)
                        .arg(scenario)
                        .current_dir(&scratch.0)
                        .env("PATH", ""),
                    &scratch.0,
                ));
                let proof: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
                assert_eq!(proof["roots"], 2);
                assert_eq!(proof["normalManagedLiveAtClose"], 0);
                assert_eq!(proof["cleanupDefect"], scenario == "defect");
                assert_eq!(proof["lateFactoryClosed"], true);
            }
        }
        let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false,"paths":{"@seseragi/programs/calculation":[directory.join("index.d.mts")]}},"files":[package.join("host/bridge.ts")]});
        let config_path = scratch.0.join(format!("{profile}-types.json"));
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        successful(bounded(
            Command::new(runtime("node", &scratch.0))
                .arg(root().join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(config_path),
            &scratch.0,
        ));
    }
}

#[test]
fn effect_success_callbacks_return_cold_owned_effects() {
    let scratch = Scratch::new();
    let source =
        root().join("examples/spec/fixtures/rust-backend/program-wasm-effect-factory.ssrg");
    let output = scratch.0.join("factory");
    successful(bounded(
        &mut build(
            &source,
            &output,
            &[
                "create",
                "nested",
                "createChecked",
                "createDefect",
                "cleanupFactory",
                "pendingFactory",
            ],
        ),
        &scratch.0,
    ));
    for name in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(runtime(name, &scratch.0))
                .arg(root().join("scripts/probes/program-wasm-effect-factory-probe.mjs"))
                .arg(&output)
                .env("PATH", ""),
            &scratch.0,
        ));
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["factoryReplay"], true);
        assert_eq!(report["detachedCallbacksAndPlans"], true);
        assert_eq!(report["nestedEffect"], true);
        assert_eq!(report["typedFailureAndLanguageDefect"], true);
        assert_eq!(report["maskedLifoCancellationAndDispose"], true);
        assert_eq!(report["normalManagedLiveAtClose"], 0);
        assert_eq!(report["freshInstance"], true);
    }
    fs::write(scratch.0.join("types.mts"), r#"
import {loadProgram, type OwnedEffect, type OwnedCallback} from "./factory/program.mjs";
const owner=await loadProgram(new Uint8Array());
const creation:OwnedEffect<never,OwnedCallback<string,OwnedEffect<never,string>>>=owner.exports.create("seed:");
const first=await creation.run().result;
if(first.tag==="Success") {
  const plan:OwnedEffect<never,string>=first.value("one");
  const value=await plan.run().result;
  if(value.tag==="Success") { const answer:string=value.value; }
  // @ts-expect-error callback arguments retain their checked String codec
  first.value(42);
  // @ts-expect-error a returned Effect remains cold until explicitly run
  const eager:string=first.value("one");
}
const checked:OwnedEffect<never,OwnedCallback<boolean,OwnedEffect<string,string>>>=owner.exports.createChecked("typed");
const nested:OwnedEffect<never,OwnedEffect<never,string>>=owner.exports.nested("nested");
const pending:OwnedEffect<never,OwnedCallback<undefined,OwnedEffect<never,undefined>>>=owner.exports.pendingFactory(undefined);
// @ts-expect-error the factory itself returns an Effect, not an eager callback
const eager:OwnedCallback<string,OwnedEffect<never,string>>=owner.exports.create("seed:");
await owner.dispose();
"#).unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
    for (index, source) in [
        "import * as refs from \"std/ref\"\nimport * as effects from \"std/effect\"\nimport { Ref } from \"std/ref\"\npub effect fn selected value: Int -> Ref<Int> = refs.make value",
        "import * as refs from \"std/ref\"\nimport * as effects from \"std/effect\"\nfn identity value: Int -> Int = value\npub effect fn selected value: Int -> Int = do { cell <- refs.make identity; saved <- refs.get cell; effects.succeed (saved value) }",
        "import * as effects from \"std/effect\"\neffect fn add initial: Int -> delta: Int -> Int = effects.succeed (initial + delta)\npub effect fn selected initial: Int -> (Int -> Effect<{}, Never, Int>) = effects.succeed (add initial)",
        // The environment operations run natively, not in program WASM.
        "import * as effects from \"std/effect\"\npub effect fn selected value: Int -> Int = effects.provideSome (\\_environment: {} -> { offset: value }) (effects.service (\\environment: { offset: Int } -> environment.offset))",

    ].iter().enumerate() {
        let file = scratch.0.join(format!("unsupported-{index}.ssrg"));
        let destination = scratch.0.join(format!("unsupported-{index}"));
        fs::write(&file, source).unwrap();
        let result = bounded(build(&file, &destination, &["selected"]).env("PATH", ""), &scratch.0);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("SES-RUST-0001"), "{error}");
        assert!(!error.contains("could not start rustc"), "{error}");
        if index == 2 {
            assert!(error.contains("arithmetic requires fallible evaluation"), "{error}");
        }
        assert!(!destination.exists());
    }
}

#[test]
fn effect_success_callback_bodies_match_raw_ts_and_native() {
    let scratch = Scratch::new();
    let original = fs::read_to_string(
        root().join("examples/spec/fixtures/rust-backend/program-wasm-effect-factory.ssrg"),
    )
    .unwrap();
    let normal = r#"
effect fn oracle -> String = do {
  let creation = create "seed:"
  first <- creation
  second <- creation
  one <- first "one"
  two <- first "two"
  other <- second "one"
  inner <- nested "nested"
  nestedValue <- inner
  checked <- createChecked "typed failure"
  failure <- checked True |> effects.recover (\message: String -> effects.succeed message)
  effects.succeed (one + "|" + two + "|" + other + "|" + nestedValue + "|" + failure)
}

pub effect fn main = do { answer <- oracle (); println answer }
"#;
    for (label, main, code, expected) in [
        ("normal", normal, 0, "seed:one|seed:two|seed:one|nested|typed failure\n"),
        ("defect", "pub effect fn main = do { next <- createDefect \"factory defect\"; answer <- next (); println answer }\n", 70, ""),
        ("cleanup", "pub effect fn main = do { finish <- cleanupFactory (); finish () }\n", 70, ""),
    ] {
        let source = scratch.0.join(format!("{label}.ssrg"));
        let text = format!("{original}\n{main}");
        fs::write(&source, &text).unwrap();
        let native = scratch.0.join(format!("{label}-native"));
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["experimental", "build-native"])
                .arg(&source)
                .args(["--entry", "main", "--out-dir"])
                .arg(&native),
            &scratch.0,
        ));
        let result = bounded(
            Command::new(native.join(if cfg!(windows) { "program.exe" } else { "program" }))
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
            &scratch.0,
        );
        assert_eq!(result.status.code(), Some(code), "{label}: {result:?}");
        assert_eq!(result.stdout, expected.as_bytes());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("managed-live=0"), "{error}");
        if label == "defect" {
            assert!(error.contains("factory defect"), "{error}");
        }
        if label == "cleanup" {
            assert_eq!(error.matches("inner released").count(), 1, "{error}");
            assert_eq!(error.matches("outer released").count(), 1, "{error}");
        }
        for (profile, value) in [
            ("development", seseragi_project::BuildProfile::Development),
            ("release", seseragi_project::BuildProfile::Release),
        ] {
            let output = scratch.0.join(format!("{label}-{profile}"));
            successful(bounded(
                Command::new(env!("CARGO_BIN_EXE_seseragi"))
                    .arg("build")
                    .arg(&source)
                    .args(["--profile", profile, "--out-dir"])
                    .arg(&output),
                &scratch.0,
            ));
            let raw = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new("factory.ssrg", "proof/factory", &text)
                    .with_profile(value),
            ).unwrap();
            fs::write(output.join("raw.ts"), raw.generated.typescript).unwrap();
            let mut files = vec![output.join("raw.ts")];
            if profile == "development" {
                files.push(output.join("entry.ts"));
            }
            let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],"baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2022","DOM"],"allowImportingTsExtensions":true,"skipLibCheck":false},"files":files});
            fs::write(output.join("tsconfig.json"), serde_json::to_vec(&config).unwrap()).unwrap();
            successful(bounded(
                Command::new(runtime("node", &scratch.0))
                    .arg(root().join("node_modules/typescript/bin/tsc"))
                    .arg("--project")
                    .arg(output.join("tsconfig.json")),
                &scratch.0,
            ));
            let raw_runner = if label == "cleanup" {
                    // Inspect the original TypeScript outcome as well as the
                    // process diagnostic to retain both ordered cleanup errors.
                    fs::write(output.join("raw-check.mjs"), r##"
import assert from "node:assert/strict";
import { cleanupFactory } from "./raw.ts";
import { run } from "@seseragi/runtime/effect";
const creation=await run(cleanupFactory(undefined),{});
assert.equal(creation.kind,"success");
await assert.rejects(run(creation.value(undefined),{}),(error)=>{
  assert.equal(error.message,"inner released");
  assert.deepEqual(error.suppressed.map(value=>value.message),["outer released"]);
  return true;
});
console.log("raw cleanup checked");
"##).unwrap();
                    successful(bounded(
                        Command::new(runtime("bun", &scratch.0))
                            .arg("build")
                            .arg(output.join("raw-check.mjs"))
                            .args(["--target", "node", "--outfile"])
                            .arg(output.join("raw-check.js")),
                        &scratch.0,
                    ));

                Some(output.join("raw-check.js"))
            } else {
                None
            };
            for engine in ["bun", "node"] {
                let result = bounded(
                    Command::new(runtime(engine, &scratch.0))
                        .arg(output.join("entry.js"))
                        .env("PATH", ""),
                    &scratch.0,
                );
                assert_eq!(result.status.code(), Some(code), "{label}/{profile}: {result:?}");
                assert_eq!(result.stdout, expected.as_bytes());
                let error = String::from_utf8_lossy(&result.stderr);
                if code == 0 {
                    assert!(error.is_empty(), "{error}");
                } else {
                    assert!(error.contains("Seseragi Defect:"), "{error}");
                }
                if let Some(runner) = &raw_runner {
                    let raw_result = successful(bounded(
                        Command::new(runtime(engine, &scratch.0))
                            .arg(runner)
                            .env("PATH", ""),
                        &scratch.0,
                    ));
                    assert_eq!(raw_result.stdout, b"raw cleanup checked\n");
                    assert!(raw_result.stderr.is_empty(), "{raw_result:?}");
                }
            }
        }
    }
}

#[test]
fn effect_success_factory_standard_web_package_keeps_original_bridge_types() {
    let scratch = Scratch::new();
    let package = root()
        .join("examples/spec/fixtures/rust-backend-projects/program-wasm-effect-factory-package");
    assert_eq!(
        fs::read(package.join("src/calculation.ssrg")).unwrap(),
        fs::read(
            root().join("examples/spec/fixtures/rust-backend/program-wasm-effect-factory.ssrg")
        )
        .unwrap(),
    );
    for profile in ["development", "release"] {
        let site = scratch.0.join(profile);
        successful(bounded(
            standard_build(&package, &site, profile).current_dir(&scratch.0),
            &scratch.0,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["profile"], profile);
        assert_eq!(manifest["programs"].as_array().unwrap().len(), 1);
        assert_eq!(
            manifest["programs"][0]["abi"],
            "seseragi-program-wasm-effect-v3"
        );
        assert_eq!(
            manifest["programs"][0]["hostImport"],
            "@seseragi/programs/calculation"
        );
        let directory = site.join("programs/calculation");
        for engine in ["bun", "node"] {
            let result = successful(bounded(
                Command::new(runtime(engine, &scratch.0))
                    .arg(root().join("scripts/probes/program-wasm-effect-factory-probe.mjs"))
                    .arg(&directory)
                    .arg("package")
                    .env("PATH", ""),
                &scratch.0,
            ));
            let proof: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(proof["factoryReplay"], true);
            assert_eq!(proof["detachedCallbacksAndPlans"], true);
            assert_eq!(proof["maskedLifoCancellationAndDispose"], true);
            assert_eq!(proof["normalManagedLiveAtClose"], 0);
        }
        let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false,"paths":{"@seseragi/programs/calculation":[directory.join("index.d.mts")]}},"files":[package.join("host/bridge.ts")]});
        let config_path = scratch.0.join(format!("{profile}-types.json"));
        fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        successful(bounded(
            Command::new(runtime("node", &scratch.0))
                .arg(root().join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(config_path),
            &scratch.0,
        ));
    }
}

#[test]
fn fibers_and_deferreds_run_in_the_ts_target_order() {
    let scratch = Scratch::new();
    let fixture = root().join("examples/spec/fixtures/rust-backend/program-wasm-fibers.ssrg");
    let expected = "child waits;parent opens;child got go;result go\nchild holds;child released;interrupted;\n-1\nfirst won lost\nopen;running;won lost;holds seven;succeeded seven;succeeded seven;won failed boom;failed boom;cancelled;open\nchild runs;parent done\n";
    let destination = scratch.0.join("fibers");
    successful(bounded(
        &mut build(
            &fixture,
            &destination,
            &[
                "order", "cleanup", "failing", "first", "outcomes", "oneSided", "stuck", "yielded",
            ],
        ),
        &scratch.0,
    ));
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(destination.join("program-wasm.json")).unwrap()).unwrap();
    assert_eq!(manifest["abi"], "seseragi-program-wasm-effect-v3");
    for engine in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(root().join("scripts/probes/program-wasm-fibers-probe.mjs"))
                .arg(&destination)
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(
            String::from_utf8_lossy(&result.stdout),
            expected,
            "{engine}"
        );
        assert!(result.stderr.is_empty(), "{result:?}");
    }
    // The same bodies on the TS target and native print the same order.
    let main = "\npub effect fn main = do {\n  a <- order ()\n  println a\n  b <- cleanup ()\n  println b\n  c <- failing () |> effects.recover (\\message: String -> effects.succeed (-1))\n  println (show c)\n  d <- first ()\n  println d\n  e <- outcomes ()\n  println (outcomeText e)\n  f <- yielded ()\n  println f\n}\nfn exitText exit: effects.FiberExit<String, String> -> String = match exit {\n  effects.FiberSucceeded value -> \"succeeded \" + value\n  effects.FiberFailed error -> \"failed \" + error\n  effects.FiberCancelled -> \"cancelled\"\n}\nfn polledExit polled: Maybe<effects.FiberExit<String, String>> -> String = match polled { Nothing -> \"running\"; Just exit -> exitText exit }\nfn polledGate polled: Maybe<Either<String, String>> -> String = match polled {\n  Nothing -> \"open\"\n  Just (Left error) -> \"failed \" + error\n  Just (Right value) -> \"holds \" + value\n}\nfn flag value: Bool -> String = if value then \"won\" else \"lost\"\nfn outcomeText value: ((Maybe<Either<String, String>>, Maybe<effects.FiberExit<String, String>>, Bool, Bool), (Maybe<Either<String, String>>, effects.FiberExit<String, String>, Maybe<effects.FiberExit<String, String>>), (Bool, effects.FiberExit<String, String>, Maybe<Either<String, String>>), (effects.FiberExit<String, String>, Maybe<Either<String, String>>)) -> String = match value {\n  ((before, waiting, completed, late), (after, joined, finished), (failed, failedExit, brokenPoll), (cancelled, neverPoll)) ->\n    polledGate before + \";\" + polledExit waiting + \";\" + flag completed + \" \" + flag late + \";\" + polledGate after + \";\" + exitText joined + \";\" + polledExit finished + \";\" + flag failed + \" \" + exitText failedExit + \";\" + polledGate brokenPoll + \";\" + exitText cancelled + \";\" + polledGate neverPoll\n}\n";
    let source = scratch.0.join("oracle.ssrg");
    fs::write(
        &source,
        format!("{}{main}", fs::read_to_string(&fixture).unwrap()),
    )
    .unwrap();
    let ts = scratch.0.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&source)
            .args(["--target", "process", "--out-dir"])
            .arg(&ts),
        &scratch.0,
    ));
    let result = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(ts.join("entry.js"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(String::from_utf8_lossy(&result.stdout), expected);
    let native = scratch.0.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&source)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        &scratch.0,
    ));
    let result = successful(bounded(
        Command::new(native.join(if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        }))
        .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(String::from_utf8_lossy(&result.stdout), expected);
}

#[test]
fn private_ref_effect_callbacks_retain_state_and_release_the_instance() {
    let scratch = Scratch::new();
    let source = root().join("examples/spec/fixtures/rust-backend/program-wasm-private-ref.ssrg");
    let destination = scratch.0.join("cells");
    successful(bounded(
        &mut build(
            &source,
            &destination,
            &[
                "create", "reader", "unit", "failing", "snapshot", "session", "journal",
            ],
        ),
        &scratch.0,
    ));
    for engine in ["bun", "node"] {
        let result = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(root().join("scripts/probes/program-wasm-private-ref-probe.mjs"))
                .arg(&destination)
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(result.stdout, b"private cells: cold independent state, update/modify, retained plans, Failure/Defect/cancel, LIFO cleanup and roots released\n");
        assert!(result.stderr.is_empty(), "{result:?}");
    }
    fs::write(scratch.0.join("types.mts"), r#"
import {loadProgram, type OwnedEffect, type OwnedCallback} from "./cells/program.mjs";
const owner=await loadProgram(new Uint8Array());
const creation:OwnedEffect<never,OwnedCallback<string,OwnedEffect<never,string>>>=owner.exports.create("seed:");
const session:OwnedEffect<never,OwnedCallback<string,OwnedCallback<boolean,OwnedCallback<boolean,OwnedCallback<boolean,OwnedEffect<string,string>>>>>>=owner.exports.session("state");
// @ts-expect-error private Ref does not become a host argument
owner.exports.create({value:"seed:"});
// @ts-expect-error state is owned by the returned callback and remains cold
const eager:string=owner.exports.create("seed:");
const value:OwnedEffect<never,number>=owner.exports.snapshot(42);
await owner.dispose();
"#).unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn private_ref_bodies_match_raw_ts_and_native() {
    let scratch = Scratch::new();
    let original = fs::read_to_string(
        root().join("examples/spec/fixtures/rust-backend/program-wasm-private-ref.ssrg"),
    )
    .unwrap();
    let normal = r#"
effect fn oracle -> String fails String = do {
  let creation = create "seed:"
  first <- creation
  second <- creation
  one <- first "one"
  two <- first "two"
  other <- second "one"
  state <- session "state"
  initial <- state ":ok" False False False
  failed <- state ":bad" True False False |> effects.recover (\message: String -> effects.succeed message)
  after <- state "" False False False
  read <- reader "雪🙂"
  text <- read ()
  unit ()
  record <- journal "log:"
  let entry = record "a"
  logged <- entry
  relogged <- entry
  let journaled = match (logged, relogged) {
    (Just left, Just right) -> left + "," + right
    _ -> "missing"
  }
  effects.succeed (one + "|" + two + "|" + other + "|" + initial + "|" + failed + "|" + after + "|" + text + "|" + journaled)
}
effect fn unexpected message: String -> String = effects.die message
pub effect fn main = do {
  answer <- oracle () |> effects.recover unexpected
  println answer
  number <- snapshot 42
  println (show number)
}
"#;
    let defect = r#"
effect fn oracle -> String fails String = do {
  state <- session "state"
  state ":die" False True False
}
effect fn unexpected message: String -> String = effects.die message
pub effect fn main = do { answer <- oracle () |> effects.recover unexpected; println answer }
"#;

    for (label, main, code, expected) in [
        ("normal", normal, 0, "seed:one|seed:onetwo|seed:one|state:ok|typed failure|state:ok:inner:outer:bad:inner:outer|雪🙂|log:a,log:a;a\n42\n"),
        ("defect", defect, 70, ""),
    ] {
        let source = scratch.0.join(format!("{label}.ssrg"));
        let text = format!("{original}\n{main}");
        fs::write(&source, &text).unwrap();
        let native = scratch.0.join(format!("{label}-native"));
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["experimental", "build-native"])
                .arg(&source)
                .args(["--entry", "main", "--out-dir"])
                .arg(&native),
            &scratch.0,
        ));
        let result = bounded(
            Command::new(native.join(if cfg!(windows) { "program.exe" } else { "program" }))
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
            &scratch.0,
        );
        assert_eq!(result.status.code(), Some(code), "{label}: {result:?}");
        assert_eq!(result.stdout, expected.as_bytes());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("managed-live=0"), "{error}");
        if label == "defect" { assert!(error.contains("explicit defect"), "{error}"); }
        for (profile, value) in [("development", seseragi_project::BuildProfile::Development), ("release", seseragi_project::BuildProfile::Release)] {
            let output = scratch.0.join(format!("{label}-{profile}"));
            successful(bounded(
                Command::new(env!("CARGO_BIN_EXE_seseragi")).arg("build").arg(&source)
                    .args(["--profile", profile, "--out-dir"]).arg(&output),
                &scratch.0,
            ));
            let raw = seseragi_driver::compile_module(
                seseragi_driver::CompileInput::new("private-ref.ssrg", "proof/private-ref", &text).with_profile(value),
            ).unwrap();
            fs::write(output.join("raw.ts"), raw.generated.typescript).unwrap();
            let mut files=vec![output.join("raw.ts")];
            if profile == "development" { files.push(output.join("entry.ts")); }
            let config=serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":["bun","node"],"typeRoots":[root().join("node_modules/@types")],"baseUrl":root(),"paths":{"@seseragi/runtime/*":["runtime/ts/src/*"]},"lib":["ES2022","DOM"],"allowImportingTsExtensions":true,"skipLibCheck":false},"files":files});
            fs::write(output.join("tsconfig.json"),serde_json::to_vec(&config).unwrap()).unwrap();
            successful(bounded(Command::new(runtime("node", &scratch.0)).arg(root().join("node_modules/typescript/bin/tsc")).arg("--project").arg(output.join("tsconfig.json")),&scratch.0));
            for engine in ["bun", "node"] {
                let result=bounded(Command::new(runtime(engine,&scratch.0)).arg(output.join("entry.js")).env("PATH",""),&scratch.0);
                assert_eq!(result.status.code(),Some(code),"{label}/{profile}: {result:?}");
                assert_eq!(result.stdout,expected.as_bytes());
                let error=String::from_utf8_lossy(&result.stderr);
                if code==0 { assert!(error.is_empty(),"{error}"); }
                else { assert!(error.contains("Seseragi Defect:"),"{error}"); }
            }
        }
    }
}

#[test]
fn private_ref_standard_web_package_keeps_the_typed_ui_bridge() {
    let scratch = Scratch::new();
    let package = root()
        .join("examples/spec/fixtures/rust-backend-projects/program-wasm-private-ref-package");
    assert_eq!(
        fs::read(package.join("src/calculation.ssrg")).unwrap(),
        fs::read(root().join("examples/spec/fixtures/rust-backend/program-wasm-private-ref.ssrg"))
            .unwrap()
    );
    for profile in ["development", "release"] {
        let site = scratch.0.join(profile);
        successful(bounded(
            standard_build(&package, &site, profile).current_dir(&scratch.0),
            &scratch.0,
        ));
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(site.join("artifact-manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["profile"], profile);
        assert_eq!(manifest["programs"].as_array().unwrap().len(), 1);
        assert_eq!(
            manifest["programs"][0]["abi"],
            "seseragi-program-wasm-effect-v3"
        );
        assert_eq!(
            manifest["programs"][0]["hostImport"],
            "@seseragi/programs/calculation"
        );
        let directory = site.join("programs/calculation");
        for engine in ["bun", "node"] {
            let result = successful(bounded(
                Command::new(runtime(engine, &scratch.0))
                    .arg(root().join("scripts/probes/program-wasm-private-ref-probe.mjs"))
                    .arg(&directory)
                    .arg("package")
                    .env("PATH", ""),
                &scratch.0,
            ));
            assert_eq!(result.stdout,b"private cells: cold independent state, update/modify, retained plans, Failure/Defect/cancel, LIFO cleanup and roots released\n");
            assert!(result.stderr.is_empty(), "{result:?}");
        }
        let config = serde_json::json!({"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"ESNext","moduleResolution":"Bundler","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false,"paths":{"@seseragi/programs/calculation":[directory.join("index.d.mts")]}},"files":[package.join("host/bridge.ts")]});
        let path = scratch.0.join(format!("{profile}-types.json"));
        fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        successful(bounded(
            Command::new(runtime("node", &scratch.0))
                .arg(root().join("node_modules/typescript/bin/tsc"))
                .arg("--project")
                .arg(&path),
            &scratch.0,
        ));
    }
}

#[test]
fn float_power_matches_the_ts_special_values_and_stays_within_one_ulp() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-float-power.ssrg",
        &["raised", "power", "squares"],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const bits = (value) => { const view = new DataView(new ArrayBuffer(8)); view.setFloat64(0, value); return view.getBigInt64(0); };
// NaN bit patterns depend on the CPU and the JS engine and no program can
// observe them, so any NaN matches any NaN.
const exact = (left, right, label) => Number.isNaN(left) && Number.isNaN(right) ? undefined : assert.equal(bits(left), bits(right), label);
// ECMAScript leaves Math.pow of ordinary values implementation-approximated,
// so results may differ in the last place.
const near = (left, right, label) => { const distance = bits(left) - bits(right); assert.ok(Math.sign(left) === Math.sign(right) && distance >= -1n && distance <= 1n, `${label}: ${left} vs ${right}`); };
const specials = [NaN, Infinity, -Infinity, 0, -0, 1, -1, 0.5, -0.5, 2, -2, 3, -3, 1.5, -1.5, 1e308, -1e308, 5e-324, -5e-324];
for (const base of specials) for (const exponent of specials) {
  const label = `${base} ** ${exponent}`;
  const expected = ts.raised(base)(exponent);
  for (const name of ['raised', 'power']) {
    const actual = wasm[name](base)(exponent);
    if (Number.isFinite(expected) && expected !== 0 && !Number.isInteger(expected) && !Number.isInteger(1 / expected)) near(actual, expected, `${name} ${label}`);
    else exact(actual, expected, `${name} ${label}`);
  }
}
for (const [base, exponent] of [[2, 52], [2, -1074], [3, 33], [-2, 63], [10, 22], [0.5, 1074], [-0.5, 3], [4, 0.5], [1.5, 2], [7, 18]]) {
  for (const name of ['raised', 'power']) exact(wasm[name](base)(exponent), ts.raised(base)(exponent), `${name} ${base} ** ${exponent}`);
}
// Ordinary values are checked against the correctly rounded result rather
// than the TS target: JavaScriptCore computes `0.9 ** 1000` by repeated
// multiplication and lands about a hundred ulps away from it.
const rounded = [
  [2, 0.5, 1.4142135623730951], [10, -3, 0.001], [1.1, 2.5, 1.2690587062858836],
  [1e10, 0.3, 999.9999999999998], [0.9, 1000, 1.7478712517226947e-46],
  [1.0000001, 1e7, 2.7182816941320818], [123.456, -7.25, 6.863356189846384e-16],
  [Math.PI, Math.E, 22.45915771836104], [1.5, -3, 0.2962962962962963], [0.7, -41, 2243780.448498348],
];
for (const [base, exponent, expected] of rounded) {
  for (const name of ['raised', 'power']) near(wasm[name](base)(exponent), expected, `${name} ${base} ** ${exponent}`);
}
assert.deepStrictEqual(wasm.squares([0, -0, 3, -4, NaN, Infinity]).map(bits), ts.squares([0, -0, 3, -4, NaN, Infinity]).map((value) => Number.isNaN(value) ? bits(wasm.squares([NaN])[0]) : bits(value)));
program.dispose();
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn int_division_remainder_power_and_descending_comparison_match_ts() {
    let scratch = Scratch::new();
    let program = "pub fn divide left: Int -> right: Int -> Int = left / right\npub fn remainder left: Int -> right: Int -> Int = left % right\npub fn power base: Int -> exponent: Int -> Int = base ** exponent\npub fn greater left: Int -> right: Int -> Bool = left > right\npub fn atLeast left: Int -> right: Int -> Bool = left >= right\n";
    let source = scratch.0.join("arithmetic.ssrg");
    fs::write(&source, program).unwrap();
    let output = scratch.0.join("arithmetic");
    successful(bounded(
        &mut build(
            &source,
            &output,
            &["divide", "remainder", "power", "greater", "atLeast"],
        ),
        &scratch.0,
    ));
    // Results include truncation toward zero, the dividend's sign for
    // remainders, the safe integer bounds, `0 ** 0` and both comparisons.
    let values = [
        ("divide", "/", 7, 2),
        ("divide", "/", -7, 2),
        ("divide", "/", 7, -2),
        ("divide", "/", -7, -2),
        ("divide", "/", -1, 3),
        ("divide", "/", 9007199254740991, -1),
        ("divide", "/", -9007199254740991, -1),
        ("remainder", "%", 7, 2),
        ("remainder", "%", -7, 2),
        ("remainder", "%", 7, -2),
        ("remainder", "%", -6, 3),
        ("remainder", "%", -9007199254740991, 2),
        ("power", "**", 2, 52),
        ("power", "**", 0, 0),
        ("power", "**", -3, 3),
        ("power", "**", 1, 1000000),
        ("greater", ">", 3, 2),
        ("greater", ">", -9007199254740991, 9007199254740991),
        ("atLeast", ">=", 2, 2),
        ("atLeast", ">=", -1, 0),
    ];
    // TS reports each of these as a Defect: zero divisors, a negative
    // exponent and a result outside the safe integer range.
    let defects = [
        ("divide", "/", 5, 0),
        ("remainder", "%", 5, 0),
        ("power", "**", 2, -1),
        ("power", "**", 2, 53),
        ("power", "**", -2, 53),
    ];
    let ts = scratch.0.join("ts.ssrg");
    let mut main = String::from("pub effect fn main = do {\n");
    for (_, operator, left, right) in values {
        main.push_str(&format!(
            "  println (show (({left}) {operator} ({right})))\n"
        ));
    }
    main.push_str("}\n");
    fs::write(&ts, main).unwrap();
    let expected = successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(&ts),
        &scratch.0,
    ))
    .stdout;
    for (index, (_, operator, left, right)) in defects.iter().enumerate() {
        let file = scratch.0.join(format!("defect-{index}.ssrg"));
        fs::write(
            &file,
            format!("pub effect fn main = println (show (({left}) {operator} ({right})))\n"),
        )
        .unwrap();
        let result = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("run")
                .arg(&file),
            &scratch.0,
        );
        assert!(!result.status.success(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("Seseragi Defect"),
            "{result:?}"
        );
    }
    let cases = |cases: &[(&str, &str, i64, i64)]| {
        cases
            .iter()
            .map(|(name, _, left, right)| format!("[{name:?},{left},{right}]"))
            .collect::<Vec<_>>()
            .join(",")
    };
    fs::write(
        scratch.0.join("arithmetic.mjs"),
        format!(
            r#"import {{readFile}} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {{loadProgram,ProgramWasmDefect}} from './arithmetic/program.mjs';
const bytes = await readFile(new URL('./arithmetic/program.wasm', import.meta.url));
const show = (value) => typeof value === 'boolean' ? (value ? 'True' : 'False') : String(value);
const program = await loadProgram(bytes);
for (const [name, left, right] of [{values}]) {{
  console.log(show(program.exports[name](left)(right)));
}}
await program.dispose();
for (const [name, left, right] of [{defects}]) {{
  const failing = await loadProgram(bytes);
  assert.throws(() => failing.exports[name](left)(right), ProgramWasmDefect);
}}
"#,
            values = cases(&values),
            defects = cases(&defects),
        ),
    )
    .unwrap();
    let actual = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("arithmetic.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ))
    .stdout;
    assert_eq!(
        String::from_utf8(actual).unwrap(),
        String::from_utf8(expected).unwrap()
    );
}

#[test]
fn data_types_cross_the_boundary_in_the_same_shape_as_the_ts_target() {
    let scratch = Scratch::new();
    let root = root();
    let exports = [
        "shapes", "area", "point", "swap", "person", "greet", "items", "total", "lengths", "tree",
        "depth",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-data.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
// Values from WASM have the TS target's shape.
for (const [name, input] of [['shapes', 5], ['point', 9], ['person', '雪'], ['items', 4], ['lengths', ['a']], ['tree', 7]]) {
  assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), name);
}
// Values from the TS target are accepted by WASM, and the reverse.
for (const shape of ts.shapes(5)) assert.equal(wasm.area(shape), ts.area(shape));
assert.deepStrictEqual(plain(wasm.swap(ts.point(9))), plain(ts.swap(ts.point(9))));
assert.equal(wasm.greet(ts.person('雪')), ts.greet(ts.person('雪')));
assert.equal(wasm.total(ts.items(4)), ts.total(ts.items(4)));
assert.equal(wasm.depth(ts.tree(7)), ts.depth(ts.tree(7)));
assert.equal(ts.depth(wasm.tree(7)), 2);
// Values outside the checked shape are rejected before they reach WASM.
for (const input of [{tag: 'Square', value: 1}, {tag: 'Empty', value: 1}, {tag: 'Circle'}]) {
  assert.throws(() => wasm.area(input), TypeError);
}
assert.throws(() => wasm.swap({x: 1}), TypeError);
assert.throws(() => wasm.total({tag: 'Cons', head: 1}), TypeError);
const cycle = {tag: 'Cons', head: 1};
cycle.tail = cycle;
assert.throws(() => wasm.total(cycle), TypeError);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same shapes');
"#).unwrap();
    let node = runtime("node", &scratch.0);
    let output = successful(bounded(
        Command::new(&node)
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same shapes\n");
    fs::write(scratch.0.join("types.mts"), r#"import {loadProgram, type Shape, type Tree, type ProgramList} from './wasm/program.mjs';
const owner = await loadProgram(new Uint8Array());
const shapes: ReadonlyArray<Shape> = owner.exports.shapes(1);
const area: number = owner.exports.area({tag: 'Rect', value: [2, 3]});
// @ts-expect-error a variant name outside the checked type
owner.exports.area({tag: 'Square', value: 1});
const point: Readonly<{x: number; y: number}> = owner.exports.swap({x: 1, y: 2});
const list: ProgramList<number> = owner.exports.items(1);
const total: number = owner.exports.total({tag: 'Cons', head: 1, tail: {tag: 'Empty'}});
const tree: Tree = owner.exports.tree(1);
const pairs: ReadonlyArray<readonly [string, Readonly<{tag: 'Nothing'}> | Readonly<{tag: 'Just'; value: number}>]> = owner.exports.lengths(['a']);
"#).unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(&node)
            .arg(root.join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn newtypes_and_opaque_types_cross_the_boundary_in_the_ts_target_shape() {
    let scratch = Scratch::new();
    let fixture = root().join("examples/spec/fixtures/rust-backend/program-wasm-opaque.ssrg");
    let text = fs::read_to_string(&fixture).unwrap();
    let exports = [
        "score", "points", "door", "describe", "token", "use", "owner",
    ];
    // The release profile of the TS target erases newtype wrappers, so the
    // program passes a newtype in the shape of the profile it is built for.
    for (profile, value, score) in [
        (
            "development",
            seseragi_driver::BuildProfile::Development,
            "{tag: 'Score', value: 40}",
        ),
        ("release", seseragi_driver::BuildProfile::Release, "40"),
    ] {
        let wasm = scratch.0.join(format!("wasm-{profile}"));
        let mut command = build(&fixture, &wasm, &exports);
        command.args(["--profile", profile]);
        successful(bounded(&mut command, &scratch.0));
        let ts = scratch.0.join(format!("ts-{profile}"));
        fs::create_dir(&ts).unwrap();
        let module = seseragi_driver::compile_module(
            seseragi_driver::CompileInput::new("program.ssrg", "fixture/opaque", &text)
                .with_profile(value),
        )
        .unwrap();
        fs::write(ts.join("main.ts"), &module.generated.typescript).unwrap();
        seseragi_runtime::stage_typescript_package(&ts).unwrap();
        fs::write(ts.join("compare.ts"), format!(r#"import {{readFile}} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {{loadProgram}} from '../wasm-{profile}/program.mjs';
import * as ts from './main.ts';
const program = await loadProgram(await readFile({wasm}));
const wasm: any = program.exports;
const plain = (value: unknown) => JSON.parse(JSON.stringify(value));
assert.deepStrictEqual(plain(wasm.score(4)), {score});
// Values from WASM have the TS target's shape.
assert.deepStrictEqual(plain(wasm.score(4)), plain(ts.score(4)));
for (const code of [0, 1, 2]) assert.deepStrictEqual(plain(wasm.door(code)), plain(ts.door(code)));
assert.deepStrictEqual(plain(wasm.token('雪')), plain(ts.token('雪')));
assert.deepStrictEqual(plain(wasm.use(wasm.use(wasm.token('雪')))), plain(ts.use(ts.use(ts.token('雪')))));
// Values from the TS target are accepted by WASM, and the reverse.
assert.equal(wasm.points(ts.score(4)), 40);
assert.equal(ts.points(wasm.score(4)), 40);
for (const code of [0, 1, 2]) assert.equal(wasm.describe(ts.door(code)), ts.describe(wasm.door(code)));
assert.equal(wasm.owner(ts.use(ts.token('雪'))), '雪:1');
assert.equal(ts.owner(wasm.use(wasm.token('雪'))), '雪:1');
// Values outside the checked shape are rejected before they reach WASM.
assert.throws(() => wasm.points('{profile}' === 'release' ? {{tag: 'Score', value: 4}} : 4), TypeError);
assert.throws(() => wasm.describe({{tag: 'Locked'}}), TypeError);
assert.throws(() => wasm.owner({{owner: '雪'}}), TypeError);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same shapes');
"#, wasm = serde_json::to_string(&wasm.join("program.wasm").to_string_lossy()).unwrap())).unwrap();
        successful(bounded(
            Command::new("bun").current_dir(&ts).args([
                "build",
                "compare.ts",
                "--target=node",
                "--outfile=compare.mjs",
                "--external",
                "*/program.mjs",
            ]),
            &scratch.0,
        ));
        let output = successful(bounded(
            Command::new(runtime("node", &scratch.0))
                .arg(ts.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same shapes\n", "{profile}");
        let declared = fs::read_to_string(wasm.join("program.d.mts")).unwrap();
        assert!(
            declared.contains(if profile == "release" {
                "export type Score = number;"
            } else {
                "export type Score = Readonly<{tag: \"Score\"; value: number}>;"
            }),
            "{declared}"
        );
    }
    let node = runtime("node", &scratch.0);
    fs::write(scratch.0.join("types.mts"), r#"import {loadProgram, type Score, type Door, type Token} from './wasm-development/program.mjs';
const owner = await loadProgram(new Uint8Array());
const score: Score = owner.exports.score(1);
const points: number = owner.exports.points({tag: 'Score', value: 3});
const door: Door = owner.exports.door(0);
const text: string = owner.exports.describe({tag: 'Locked', value: 'key'});
const token: Token = owner.exports.use(owner.exports.token('雪'));
const name: string = owner.exports.owner(token);
// @ts-expect-error an opaque struct does not show its fields
const hidden: string = token.owner;
// @ts-expect-error the host cannot build an opaque struct
owner.exports.owner({owner: '雪', uses: 0});
// @ts-expect-error a variant name outside the checked type
owner.exports.describe({tag: 'Ajar'});
"#).unwrap();
    fs::write(
        scratch.0.join("release.mts"),
        r#"import {loadProgram, type Score} from './wasm-release/program.mjs';
const owner = await loadProgram(new Uint8Array());
const score: Score = owner.exports.score(1);
const points: number = owner.exports.points(score + 1);
// @ts-expect-error the release profile passes a newtype as its payload
owner.exports.points({tag: 'Score', value: 3});
"#,
    )
    .unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts","release.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(&node)
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn big_int_and_decimal_values_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "big", "grow", "render", "smaller", "quotient", "amount", "invoice", "shown", "share",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-exact-numbers.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram, capabilities} from './wasm/program.mjs';
import * as ts from './ts/main.js';
assert.deepStrictEqual([...capabilities], ['big-int', 'decimal']);
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const texts = ['0', '-1', '9007199254740993', '-123456789012345678901234567890', '12x', ''];
for (const text of texts) assert.deepStrictEqual(wasm.big(text), ts.big(text), text);
const bigs = texts.slice(0, 4).map((text) => ts.big(text).value);
for (const left of bigs) {
  assert.equal(wasm.grow(left), ts.grow(left));
  assert.equal(wasm.render(left), ts.render(left));
  for (const right of bigs) {
    assert.equal(wasm.smaller([left, right]), ts.smaller([left, right]));
    assert.deepStrictEqual(wasm.quotient([left, right]), ts.quotient([left, right]));
  }
}
const amounts = ['0', '12.50', '-0.75', '1e-30', '3', '123456789.123456789', 'x'];
for (const text of amounts) assert.deepStrictEqual(wasm.amount(text), ts.amount(text), text);
const decimals = amounts.slice(0, 6).map((text) => ts.amount(text).value);
for (const left of decimals) {
  assert.equal(wasm.shown(left), ts.shown(left));
  for (const right of decimals) {
    assert.deepStrictEqual(wasm.invoice([left, right]), ts.invoice([left, right]));
    assert.deepStrictEqual(wasm.share([left, right]), ts.share([left, right]));
  }
}
// Results are frozen like the TS target's, and both directions agree.
assert.ok(Object.isFrozen(wasm.amount('1.5').value));
assert.equal(ts.shown(wasm.invoice([decimals[1], decimals[2]])), wasm.shown(ts.invoice([decimals[1], decimals[2]])));
assert.equal(ts.render(wasm.grow(bigs[3])), wasm.render(ts.grow(bigs[3])));
// Values outside the checked shape are rejected before they reach WASM.
assert.throws(() => wasm.render(1), TypeError);
assert.throws(() => wasm.shown({coefficient: 10n, scale: 1n}), TypeError);
assert.throws(() => wasm.shown({coefficient: 0n, scale: 2n}), TypeError);
assert.throws(() => wasm.shown({coefficient: 1n, scale: 1}), TypeError);
assert.throws(() => wasm.shown({coefficient: 1n, scale: 0n, extra: 1}), TypeError);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let node = runtime("node", &scratch.0);
    let output = successful(bounded(
        Command::new(&node)
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
    fs::write(
        scratch.0.join("types.mts"),
        r#"import {loadProgram, type ProgramBigInt, type ProgramDecimal} from './wasm/program.mjs';
const owner = await loadProgram(new Uint8Array());
const parsed = owner.exports.big('1');
if (parsed.tag === 'Just') {
  const grown: ProgramBigInt = owner.exports.grow(parsed.value);
  const native: bigint = grown;
}
const amount = owner.exports.amount('1.5');
if (amount.tag === 'Just') {
  const total: ProgramDecimal = owner.exports.invoice([amount.value, amount.value]);
  const scale: bigint = total.scale;
}
// @ts-expect-error the host cannot pass a bigint it did not get from a program
owner.exports.grow(1n);
// @ts-expect-error the host cannot build a Decimal
owner.exports.shown({coefficient: 1n, scale: 0n});
"#,
    )
    .unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(&node)
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn maps_and_sets_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = ["histogram", "lookup", "pruned", "unique", "overlap"];
    wasm_and_ts(&scratch.0, "program-wasm-collections.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram, capabilities} from './wasm/program.mjs';
import * as ts from './ts/main.js';
assert.deepStrictEqual([...capabilities], ['hash', 'map', 'set']);
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const list = (values) => values.reduceRight((tail, head) => ({tag: 'Cons', head, tail}), {tag: 'Empty'});
const texts = [[], ['red'], ['red', 'blue', 'red', 'green', 'blue', 'red'], ['雪', '🙂', '雪', '', '']];
for (const words of texts) {
  for (const name of ['histogram', 'pruned']) {
    assert.deepStrictEqual(plain(wasm[name](list(words))), plain(ts[name](list(words))), `${name} ${words}`);
  }
}
for (const word of ['a', 'b', 'c']) assert.deepStrictEqual(plain(wasm.lookup(word)), plain(ts.lookup(word)));
const numbers = [[], [3, 1, 3, 2, 1], [-0, 0, 9007199254740991, -9007199254740991, 5]];
for (const left of numbers) {
  assert.deepStrictEqual(plain(wasm.unique(list(left))), plain(ts.unique(list(left))));
  for (const right of numbers) {
    assert.deepStrictEqual(plain(wasm.overlap([list(left), list(right)])), plain(ts.overlap([list(left), list(right)])));
  }
}
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn ranges_sorting_iterators_and_non_empty_lists_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "pairs",
        "sorted",
        "ranked",
        "grouped",
        "prefixSum",
        "rangeSum",
        "counted",
        "ends",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-ordering.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const list = (values) => values.reduceRight((tail, head) => ({tag: 'Cons', head, tail}), {tag: 'Empty'});
const same = (name, input) => assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name} ${JSON.stringify(input)}`);
for (const limit of [0, 1, 4, 7]) { same('pairs', limit); same('rangeSum', limit); same('counted', limit); }
const arrays = [[], [5], [22, 11, 42, 31, -7, 0, -0, 11], [3, 3, 1, 2, 9007199254740991, -9007199254740991]];
for (const values of arrays) {
  same('sorted', values);
  same('prefixSum', values);
  same('ranked', list(values));
  same('grouped', list(values));
}
for (const values of [[], ['only'], ['a', 'b', 'c'], ['雪', '🙂']]) same('ends', list(values));
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn exact_math_matches_the_ts_target_bit_for_bit() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-math.ssrg",
        &["constants", "root", "diagonal"],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram, capabilities} from './wasm/program.mjs';
import * as ts from './ts/main.js';
assert.deepStrictEqual([...capabilities], ['float', 'math']);
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const bits = (value) => { const view = new DataView(new ArrayBuffer(8)); view.setFloat64(0, value); return view.getBigUint64(0); };
// NaN bit patterns depend on the CPU and the JS engine and no program can
// observe them, so any NaN matches any NaN; every other value matches bit for bit.
const same = (left, right, label) => Number.isNaN(left) && Number.isNaN(right) ? undefined : assert.equal(bits(left), bits(right), label);
wasm.constants(undefined).forEach((value, index) => same(value, ts.constants(undefined)[index], `constant ${index}`));
for (const value of [0, -0, 1, 2, 0.5, 1e-310, 5e-324, 1.7976931348623157e308, -1, NaN, Infinity, -Infinity, 123456.789]) {
  same(wasm.root(value), ts.root(value), `root ${value}`);
  same(wasm.diagonal(value), ts.diagonal(value), `diagonal ${value}`);
}
program.dispose();
console.log('same bits');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same bits\n", "{engine}");
    }
    // Other math functions round differently in each host's math library.
    let source = scratch.0.join("wave.ssrg");
    fs::write(
        &source,
        "import * as math from \"std/math\"\npub fn wave value: Float -> Float = math.sin value\n",
    )
    .unwrap();
    let result = bounded(
        build(&source, &scratch.0.join("wave"), &["wave"]).env("PATH", ""),
        &scratch.0,
    );
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr)
        .contains("rounds differently from the TS target's Math"));
}

/// Builds `fixture` as program WASM in `wasm/` and for the TS target in
/// `ts/`. The TS target needs an entry, which program WASM rejects when it
/// uses Console, so only the TS copy gets one.
fn wasm_and_ts(scratch: &Path, fixture: &str, exports: &[&str]) {
    let text = fs::read_to_string(
        root()
            .join("examples/spec/fixtures/rust-backend")
            .join(fixture),
    )
    .unwrap();
    let source = scratch.join("program.ssrg");
    fs::write(&source, &text).unwrap();
    successful(bounded(
        &mut build(&source, &scratch.join("wasm"), exports),
        scratch,
    ));
    let ts_source = scratch.join("ts-source");
    fs::create_dir(&ts_source).unwrap();
    fs::write(
        ts_source.join("program.ssrg"),
        format!("{text}\npub effect fn main = println \"entry\"\n"),
    )
    .unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(ts_source.join("program.ssrg"))
            .args(["--target", "process", "--out-dir"])
            .arg(scratch.join("ts")),
        scratch,
    ));
}

#[test]
fn int_and_float_conversion_operations_match_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-numbers.ssrg",
        &["checked", "limits", "text", "rounded"],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const [min, max] = ts.limits(undefined);
assert.deepStrictEqual(wasm.limits(undefined), [min, max]);
for (const left of [0, 1, -1, 3, -7, 52, 53, 54, min, max])
  for (const right of [0, 1, -1, 2, -2, 10, -10, 0x7fffffff, min, max])
    assert.deepStrictEqual(wasm.checked([left, right]), ts.checked([left, right]), `checked ${left} ${right}`);
for (const radix of [0, 1, 2, 8, 10, 16, 36, 37])
  for (const source of ['', '0', '-0', '+7', '1010', 'ff', 'FF', 'zz', '-80', '9007199254740991', '9007199254740992', '-9007199254740992', '12x', ' 1'])
    assert.deepStrictEqual(wasm.text([radix, source]), ts.text([radix, source]), `text ${radix} ${source}`);
for (const value of [0, -0, 0.5, 1.5, 2.5, -0.5, -1.5, -2.5, 2.4999999999999996, 1e-310, 123.456, -123.456, 9007199254740991, 9007199254740992, -9007199254740993, 1e300, NaN, Infinity, -Infinity])
  assert.deepStrictEqual(wasm.rounded(value), ts.rounded(value), `rounded ${value}`);
program.dispose();
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn traversals_and_user_monoid_reducible_instances_match_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-instances.ssrg",
        &[
            "traverseMaybe",
            "sequenceMaybe",
            "traverseEither",
            "sequenceEither",
            "boxMaybe",
            "boxEither",
            "marks",
            "reversed",
            "totals",
        ],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const same = (name, input) => assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(input)})`);
const arrays = [[], [1], [1, 2, 3], [1, 0, 3], [-1, -2], [4, 5, 6, 7]];
for (const input of arrays) for (const name of ['traverseMaybe', 'traverseEither', 'marks', 'reversed', 'totals']) same(name, input);
const just = (value) => ({tag: 'Just', value});
for (const input of [[], [just(1)], [just(1), just(2)], [just(1), {tag: 'Nothing'}, just(3)]]) same('sequenceMaybe', input);
const right = (value) => ({tag: 'Right', value});
const left = (value) => ({tag: 'Left', value});
for (const input of [[], [right(1)], [right(1), right(2)], [right(1), left('a'), left('b')]]) same('sequenceEither', input);
for (const input of [{tag: 'Empty'}, {tag: 'Full', value: 3}, {tag: 'Full', value: 0}]) { same('boxMaybe', input); same('boxEither', input); }
program.dispose();
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn standard_dictionaries_and_derived_instances_match_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-dictionaries.ssrg",
        &["shown", "compared", "ordered", "points", "validated"],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const arrays = [[], [0], [1, 2], [3, -1, 0, 2], [-4, -4, 5, 0, 1], [7, 1, 4, 1, -9]];
for (const input of arrays) for (const name of ['shown', 'compared', 'ordered', 'points', 'validated']) {
  assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(input)})`);
}
program.dispose();
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn bytes_utf8_slices_and_sized_windows_match_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-bytes.ssrg",
        &["utf8", "decoded", "parsed", "sliced", "sized"],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const same = (name, input) => assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(input)})`);
for (const input of ['', 'a', 'a雪🙂', '\0\n\u00e9']) same('utf8', input);
for (const input of [[], [104, 105], [104, 255, 105], [0xe9, 0x9b], [0xf0, 0x9f, 0x99, 0x82], [300], [-1]]) same('decoded', input);
for (const input of ['', 'zz', '6869', '686', 'aGk=', 'aGk', 'aG==', '+/8=']) same('parsed', input);
for (const input of [[0, 0], [1, 3], [0, 4], [3, 1], [-1, 2], [2, 9]]) same('sliced', input);
for (const input of [-2, 0, 1, 2, 5, 6, 9007199254740991]) same('sized', input);
program.dispose();
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn json_parsing_and_derived_codecs_match_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-json.ssrg",
        &["reformatted", "items", "statuses", "labels"],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const same = (name, input) => assert.equal(wasm[name](input), ts[name](input), `${name}(${JSON.stringify(input)})`);
const sources = [
  '', 'null', ' [1, 2.5, -0, 1e21, 1.5e-7, true, "a\\u00e9\\n🙂"] ', '{"b": {"c": []}, "a": null}', '[1,', '"\\ud800"',
  '[{"name": "x", "count": 2, "tags": ["a"]}]', '[{"name": "x", "count": 2.5, "tags": []}]', '[{"name": "x", "tags": []}]',
  '[{"name": "x", "count": 1, "tags": [], "extra": 0}]', '[{"tag": "Open"}, {"tag": "Closed", "value": 3}, {"tag": "Moved", "to": "y"}]',
  '[{"tag": "Gone"}]', '"label"', '9007199254740993', '{"name": "x"}',
];
for (const input of sources) for (const name of ['reformatted', 'items', 'statuses', 'labels']) same(name, input);
program.dispose();
console.log('same results');
"#).unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("compare.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same results\n", "{engine}");
    }
}

#[test]
fn text_operations_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "trimmed", "upper", "lower", "folded", "pieces", "joined", "lined", "worded", "replaced",
        "first", "has", "starts", "ends", "scalars", "bytes", "empty", "glued",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-text.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
import {capabilities} from './wasm/program.mjs';
const manifest = JSON.parse(await readFile(new URL('./wasm/program-wasm.json', import.meta.url), 'utf8'));
assert.ok(capabilities.includes('text'));
assert.deepStrictEqual([...capabilities], manifest.capabilities);
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
// Unicode case rules, combining marks, separators, line endings and the
// replacement pattern's `$` are where hosts most often differ.
const strings = ['', '\ufeffa\ufeff', '  雪 🙂 ab\t', 'a,b,,c', 'İstanbul ß ǅ Σσς', 'line1\nline2\r\nline3\r', 'banana!', '雪国', 'Ａ\u0301 e\u0301', '   ', 'a$1a'];
const arrays = [[], ['a'], ['雪', '', '🙂'], ['x', 'y', 'z']];
for (const name of Object.keys(wasm)) {
  for (const input of ['joined', 'glued'].includes(name) ? arrays : strings) {
    assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(input)})`);
  }
}
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
}

#[test]
fn float_and_char_values_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "add", "divide", "negate", "missing", "render", "floats", "same", "echo", "letters",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-scalars.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
// Object.is tells negative zero and NaN apart from other numbers.
const same = (actual, expected, label) => {
  if (typeof actual === 'number') assert.ok(Object.is(actual, expected), `${label}: ${actual} vs ${expected}`);
  else assert.deepStrictEqual(actual, expected, label);
};
const floats = [0, -0, 1.5, -2.25, NaN, Infinity, -Infinity, 1e300, 5e-324, 0.1 + 0.2];
for (const x of floats) {
  for (const y of floats) {
    same(wasm.add([x, y]), ts.add([x, y]), `add ${x} ${y}`);
    same(wasm.divide([x, y]), ts.divide([x, y]), `divide ${x} ${y}`);
  }
  same(wasm.negate(x), ts.negate(x), `negate ${x}`);
  same(wasm.missing(x), ts.missing(x), `missing ${x}`);
  same(wasm.render(x), ts.render(x), `render ${x}`);
  const actual = wasm.floats(x);
  const expected = ts.floats(x);
  assert.equal(actual.length, expected.length);
  actual.forEach((value, index) => same(value, expected[index], `floats ${x}[${index}]`));
}
for (const value of ['a', '雪', '🙂', '\u0000']) {
  same(wasm.echo(value), ts.echo(value), `echo ${value}`);
  same(wasm.same([value, 'a']), ts.same([value, 'a']), `same ${value}`);
  assert.deepStrictEqual([...wasm.letters(value)], [...ts.letters(value)]);
}
// A Char is exactly one Unicode scalar value.
for (const invalid of ['', 'ab', '\ud800', 1]) assert.throws(() => wasm.echo(invalid), TypeError);
assert.throws(() => wasm.negate('1'), TypeError);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
}

#[test]
fn array_operations_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "size", "reversed", "none", "first", "rest", "evens", "large", "third", "front", "back",
        "longer", "halves", "twice",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-arrays.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
for (const name of Object.keys(wasm)) {
  for (const input of [[], [1], [1, 2, 3, 4, 5], [-4, 0, 9007199254740991]]) {
    assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(input)})`);
  }
}
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
}

#[test]
fn sequence_operations_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "last",
        "init",
        "flat",
        "position",
        "small",
        "large",
        "pairs",
        "split",
        "sums",
        "folded",
        "listHalves",
        "listTwice",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-sequences.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const list = (values) => values.reduceRight((tail, head) => ({tag: 'Cons', head, tail}), {tag: 'Empty'});
for (const name of Object.keys(wasm)) {
  for (const values of [[], [1], [1, 2, 3, 4, 5], [-4, 0, 9]]) {
    const input = name.startsWith('list') ? list(values) : values;
    assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(values)})`);
  }
}
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
}

#[test]
fn maybe_and_either_operations_match_the_ts_target() {
    let scratch = Scratch::new();
    let exports = [
        "fallback", "other", "lefts", "rights", "both", "folded", "swapped",
    ];
    wasm_and_ts(&scratch.0, "program-wasm-options.ssrg", &exports);
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const maybes = [{tag: 'Nothing'}, {tag: 'Just', value: 3}];
const eithers = [{tag: 'Left', value: ''}, {tag: 'Left', value: '雪'}, {tag: 'Right', value: -4}];
for (const name of Object.keys(wasm)) {
  for (const input of ['fallback', 'other'].includes(name) ? maybes : eithers) {
    assert.deepStrictEqual(plain(wasm[name](input)), plain(ts[name](input)), `${name}(${JSON.stringify(input)})`);
  }
}
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
}

#[test]
fn recursive_structs_builtin_named_types_and_sequence_limits_keep_their_boundary() {
    let scratch = Scratch::new();
    let source = scratch.0.join("program.ssrg");
    fs::write(
        &source,
        r#"import * as arrays from "std/array"
import * as lists from "std/list"

pub struct Link { value: Int, next: Maybe<Link> }

pub type Readonly =
  | Box Int

pub type ReadonlyArray =
  | Many (Array<Int>)

pub type Promise =
  | Done

pub fn chain size: Int -> Link =
  Link { value: size, next: Just (Link { value: size + 1, next: Nothing }) }

pub fn total link: Link -> Int = match link {
  Link { value, next } -> match next {
    Just rest -> value + total rest
    Nothing -> value
  }
}

pub fn boxed value: Int -> Readonly = Box value

pub fn many value: Int -> ReadonlyArray = Many [value, value]

pub fn done value: Int -> Promise = Done

pub fn units values: Array<Unit> -> Int = arrays.length values

pub fn unitList values: List<Unit> -> Int = lists.length values
"#,
    )
    .unwrap();
    successful(bounded(
        &mut build(
            &source,
            &scratch.0.join("wasm"),
            &[
                "chain", "total", "boxed", "many", "done", "units", "unitList",
            ],
        ),
        &scratch.0,
    ));
    let declarations = fs::read_to_string(scratch.0.join("wasm/program.d.mts")).unwrap();
    // A recursive struct is declared by name, and a source name that would
    // shadow a TS global gets a generated name.
    assert!(
        declarations.contains("export type Link = Readonly<{"),
        "{declarations}"
    );
    assert!(
        !declarations.contains("export type Readonly "),
        "{declarations}"
    );
    assert!(
        !declarations.contains("export type ReadonlyArray "),
        "{declarations}"
    );
    assert!(
        !declarations.contains("export type Promise "),
        "{declarations}"
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
assert.deepStrictEqual(JSON.parse(JSON.stringify(wasm.chain(4))), {next: {tag: 'Just', value: {next: {tag: 'Nothing'}, value: 5}}, value: 4});
assert.equal(wasm.total(wasm.chain(4)), 9);
assert.deepStrictEqual({...wasm.boxed(3)}, {tag: 'Box', value: 3});
assert.deepStrictEqual({...wasm.done(3)}, {tag: 'Done'});
// The loader and WASM accept the same longest sequence; a longer input is
// rejected before it reaches WASM, so the instance stays usable.
const limit = 1 << 20;
const list = (count) => {
  let cells = {tag: 'Empty'};
  for (let index = 0; index < count; index++) cells = {tag: 'Cons', head: undefined, tail: cells};
  return cells;
};
assert.equal(wasm.units(new Array(limit).fill(undefined)), limit);
assert.throws(() => wasm.units(new Array(limit + 1).fill(undefined)), TypeError);
assert.equal(wasm.unitList(list(limit)), limit);
assert.throws(() => wasm.unitList(list(limit + 1)), TypeError);
assert.equal(wasm.units([undefined]), 1);
assert.equal(program.ownership().alive, true);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same boundary');
"#).unwrap();
    let node = runtime("node", &scratch.0);
    let output = successful(bounded(
        Command::new(&node)
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same boundary\n");
    fs::write(
        scratch.0.join("types.mts"),
        r#"import {loadProgram, type Link} from './wasm/program.mjs';
const owner = await loadProgram(new Uint8Array());
const link: Link = owner.exports.chain(1);
const next: Link | undefined = link.next.tag === 'Just' ? link.next.value : undefined;
const boxed: Readonly<{tag: 'Box'; value: number}> = owner.exports.boxed(1);
const many: ReadonlyArray<number> = owner.exports.many(1).value;
const done: Promise<number> = Promise.resolve(owner.exports.done(1).tag === 'Done' ? 1 : 0);
"#,
    )
    .unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(&node)
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn generic_adts_and_structs_keep_host_values_like_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-generic-data.ssrg",
        &["wrap", "unwrap", "pair", "swap", "single", "size"],
    );
    fs::write(
        scratch.0.join("compare.mjs"),
        r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
const plain = (value) => JSON.parse(JSON.stringify(value));
const object = {name: '雪'};
const callback = () => 1;
// A type parameter's value inside an ADT or struct is the same host value.
assert.equal(wasm.wrap(object).value, object);
assert.deepStrictEqual(plain(wasm.wrap(object)), plain(ts.wrap(object)));
assert.equal(wasm.unwrap(callback)(ts.wrap(object)), object);
assert.equal(wasm.unwrap(callback)({tag: 'Empty'}), callback);
assert.equal(ts.unwrap(callback)(wasm.wrap(object)), object);
const made = wasm.pair(object)(callback);
assert.ok(made.first === object && made.second === callback);
const swapped = wasm.swap(ts.pair(object)(callback));
assert.ok(swapped.first === callback && swapped.second === object);
assert.deepStrictEqual(plain(wasm.swap(made)), plain(ts.swap(ts.pair(object)(callback))));
// A recursive ADT over a type parameter crosses in both directions.
const tree = {tag: 'Node', value: [ts.single(object), callback, {tag: 'Leaf'}]};
assert.equal(wasm.size(tree), ts.size(tree));
assert.equal(wasm.single(object).value[1], object);
assert.equal(ts.size(wasm.single(object)), 1);
// Values outside the checked shape are rejected before they reach WASM.
assert.throws(() => wasm.unwrap(1)({tag: 'Full'}), TypeError);
assert.throws(() => wasm.size({tag: 'Node', value: [{tag: 'Leaf'}, 1]}), TypeError);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#,
    )
    .unwrap();
    let node = runtime("node", &scratch.0);
    let output = successful(bounded(
        Command::new(&node)
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
    // The declarations are generic over the same type parameters.
    let declared = fs::read_to_string(scratch.0.join("wasm/program.d.mts")).unwrap();
    assert!(declared.contains("export type Box<A> = "), "{declared}");
    assert!(declared.contains("export type Tree<A> = "), "{declared}");
    fs::write(
        scratch.0.join("types.mts"),
        r#"import {loadProgram, type Box, type Tree} from './wasm/program.mjs';
const owner = await loadProgram(new Uint8Array());
const box: Box<{name: string}> = owner.exports.wrap({name: 'a'});
const value: number = owner.exports.unwrap(1)({tag: 'Full', value: 2});
const pair: Readonly<{first: number; second: string}> = owner.exports.pair(1)('a');
const swapped: Readonly<{first: string; second: number}> = owner.exports.swap(pair);
const tree: Tree<boolean> = owner.exports.single(true);
const size: number = owner.exports.size(tree);
// @ts-expect-error the payload has the type parameter's type
owner.exports.unwrap(1)({tag: 'Full', value: 'a'});
// @ts-expect-error swap returns the fields in the other order
const wrong: Readonly<{first: number; second: string}> = owner.exports.swap(pair);
"#,
    )
    .unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(&node)
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn generic_effect_exports_return_host_values_unchanged() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("wasm");
    successful(bounded(
        &mut build(
            &root().join("examples/spec/fixtures/rust-backend/program-wasm-generic-effect.ssrg"),
            &destination,
            &["keep", "reject", "later", "both"],
        ),
        &scratch.0,
    ));
    fs::write(
        scratch.0.join("run.mjs"),
        r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const run = async (plan) => { try { return await plan.run().result } finally { plan.dispose() } };
const object = {name: '雪'};
const callback = () => 1;
for (const value of [object, callback, undefined, null, NaN, -0]) {
  const kept = await run(program.exports.keep(value));
  assert.equal(kept.tag, 'Success');
  assert.ok(Object.is(kept.value, value));
}
const failed = await run(program.exports.reject(object));
assert.equal(failed.tag, 'Failure');
assert.equal(failed.error, object);
const factory = await run(program.exports.later(object));
assert.equal(factory.tag, 'Success');
const later = factory.value(undefined);
factory.value.dispose();
assert.equal((await run(later)).value, object);
const stage = program.exports.both(object);
const pair = await run(stage(callback));
stage.dispose();
assert.ok(pair.value[0] === callback && pair.value[1] === object);
// Plans, runs and returned callbacks keep host values only while they live.
const hosted = () => program.ownership().hostValues;
assert.equal(hosted(), 0);
for (let index = 0; index < 200; index++) await run(program.exports.keep({index}));
assert.equal(hosted(), 0);
const plan = program.exports.later(object);
assert.equal(hosted(), 1);
const execution = plan.run();
plan.dispose();
const made = await execution.result;
assert.equal(hosted(), 1);
const inner = made.value(undefined);
made.value.dispose();
assert.equal(hosted(), 1);
assert.equal((await run(inner)).value, object);
assert.equal(hosted(), 0);
await program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same values');
"#,
    )
    .unwrap();
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("run.mjs"))
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(output.stdout, b"same values\n", "{engine}");
    }
    // TS infers each type parameter from the call that first receives it.
    fs::write(scratch.0.join("types.mts"), r#"import {loadProgram, type OwnedEffect, type OwnedCallback} from './wasm/program.mjs';
const owner = await loadProgram(new Uint8Array());
const kept: OwnedEffect<never, {name: string}> = owner.exports.keep({name: 'a'});
const failed: OwnedEffect<boolean, number> = owner.exports.reject(true);
const later: OwnedEffect<never, OwnedCallback<undefined, OwnedEffect<never, number>>> = owner.exports.later(1);
const both: OwnedEffect<never, readonly [string, number]> = owner.exports.both(1)('a');
// @ts-expect-error the success has the argument's type
const wrong: OwnedEffect<never, string> = owner.exports.keep(1);
"#).unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn constrained_generic_exports_use_the_instances_the_checker_selects() {
    let scratch = Scratch::new();
    let fixture = root().join("examples/spec/fixtures/rust-backend/program-wasm-constrained.ssrg");
    let label_line = fs::read_to_string(&fixture)
        .unwrap()
        .lines()
        .position(|line| line.starts_with("pub fn label<"))
        .unwrap()
        + 1;
    let destination = scratch.0.join("wasm");
    successful(bounded(
        &mut build(
            &fixture,
            &destination,
            &[
                "label<Int>",
                "labelColor=label<Color>",
                "same<String>",
                "larger<Int>",
            ],
        ),
        &scratch.0,
    ));
    let probe = r#"import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const directory = process.argv[2];
const {loadProgram} = await import(pathToFileURL(resolve(directory, 'program.mjs')).href);
const program = await loadProgram(await readFile(resolve(directory, 'program.wasm')));
const exports = program.exports;
const lines = [exports.label(3), exports.labelColor({tag: 'Green'}), String(exports.same('a')('a')), String(exports.same('a')('b')), String(exports.larger(2)(5))];
await program.dispose();
if (program.ownership().managedLiveAtClose !== 0) throw new Error('live values');
console.log(lines.join('\n'));
"#;
    fs::write(scratch.0.join("probe.mjs"), probe).unwrap();
    let expected = "<3>\n<green>\ntrue\nfalse\n5\n";
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &scratch.0))
                .arg(scratch.0.join("probe.mjs"))
                .arg(&destination)
                .env("PATH", ""),
            &scratch.0,
        ));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{engine}"
        );
    }
    // The same calls on the TS target print the same results.
    let source = scratch.0.join("oracle.ssrg");
    fs::write(&source, format!("{}\npub effect fn main = do {{\n  println (label 3)\n  println (label Green)\n  println (if same \"a\" \"a\" then \"true\" else \"false\")\n  println (if same \"a\" \"b\" then \"true\" else \"false\")\n  println (show (larger 2 5))\n}}\n", fs::read_to_string(&fixture).unwrap())).unwrap();
    let ts = scratch.0.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&source)
            .args(["--target", "process", "--out-dir"])
            .arg(&ts),
        &scratch.0,
    ));
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(ts.join("entry.js"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    // The declarations name each instantiation by its export name.
    let declared = fs::read_to_string(destination.join("program.d.mts")).unwrap();
    for line in [
        "readonly \"label\": OwnedCallback<number, string>;",
        "readonly \"labelColor\": OwnedCallback<Color, string>;",
        "readonly \"same\": OwnedCallback<string, OwnedCallback<string, boolean>>;",
    ] {
        assert!(declared.contains(line), "{declared}");
    }
    // A type without the instance is the checker's diagnostic, and two
    // instantiations need their own names.
    for (exports, needle) in [
        (&["label<Int -> Int>"][..], "no Show<Int -> Int> instance"),
        (
            &["label<Int>", "label<Color>"][..],
            "name each instantiation as name=function<Type>",
        ),
        (
            &["label<Int"][..],
            "write type arguments as function<Type, ...>",
        ),
        (
            &["labelInt=label"][..],
            "a renamed export selects type arguments",
        ),
    ] {
        let output = scratch.0.join("refused");
        let result = bounded(
            build(&fixture, &output, exports).env("PATH", ""),
            &scratch.0,
        );
        assert_eq!(result.status.code(), Some(2), "{exports:?}: {result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(needle), "{exports:?}: {error}");
        assert!(!output.exists());
    }
    // The checker's diagnostic points at the declaration in the source file
    // and names the export, not at the binding the build adds.
    let result = bounded(
        build(&fixture, &scratch.0.join("refused"), &["label<Int -> Int>"]).env("PATH", ""),
        &scratch.0,
    );
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains(&format!("program-wasm-constrained.ssrg:{label_line}:"))
            && error.contains("(selected for program WASM as `label<Int -> Int>`)")
            && !error.contains("__seseragi_export"),
        "{error}"
    );
    // A web package selects instantiations in its manifest.
    let package = scratch.0.join("package");
    copy_tree(
        &root().join("examples/spec/fixtures/rust-backend-projects/program-wasm-package"),
        &package,
    );
    fs::copy(&fixture, package.join("src/constrained.ssrg")).unwrap();
    let manifest = package.join("seseragi.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{original}\n[web.programs.constrained]\nmodule='constrained'\nexports=['labelInt=label<Int>', 'labelColor=label<Color>']\n")).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    let site = scratch.0.join("site");
    successful(bounded(
        &mut standard_build(&package, &site, "development"),
        &scratch.0,
    ));
    let built = fs::read_to_string(&manifest).unwrap();
    let lock = fs::read(package.join("seseragi.lock")).unwrap();
    // The package build reports the same place for its manifest's exports.
    fs::write(&manifest, format!("{original}\n[web.programs.constrained]\nmodule='constrained'\nexports=['labelFn=label<Int -> Int>']\n")).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    let refused = bounded(
        &mut standard_build(&package, &scratch.0.join("refused-site"), "development"),
        &scratch.0,
    );
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(
        error.contains(&format!("constrained.ssrg:{label_line}:"))
            && error.contains("(selected for program WASM as `labelFn=label<Int -> Int>`)"),
        "{error}"
    );
    fs::write(&manifest, built).unwrap();
    fs::write(package.join("seseragi.lock"), lock).unwrap();
    fs::write(
        scratch.0.join("package-probe.mjs"),
        r#"import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const directory = process.argv[2];
const {loadProgram} = await import(pathToFileURL(resolve(directory, 'program.mjs')).href);
const program = await loadProgram(await readFile(resolve(directory, 'program.wasm')));
console.log(program.exports.labelInt(7) + program.exports.labelColor({tag: 'Red'}));
await program.dispose();
"#,
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("package-probe.mjs"))
            .arg(site.join("programs/constrained"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"<7><red>\n");
}

#[test]
fn exports_accept_language_identifiers_and_bindings_avoid_entry_names() {
    let scratch = Scratch::new();
    // The entry module already defines the first generated binding name,
    // and two functions use a Unicode name and a trailing `'`.
    let source = "let __seseragi_export_0 = 7\n\npub fn identity<A> value: A -> A = value\n\npub fn value' input: Int -> Int = input + __seseragi_export_0\n\npub fn 次の値 input: Int -> Int = input + 1\n";
    let fixture = scratch.0.join("names.ssrg");
    fs::write(&fixture, source).unwrap();
    let destination = scratch.0.join("wasm");
    successful(bounded(
        &mut build(
            &fixture,
            &destination,
            &["identity<Int>", "value'", "次の値", "整数'=identity<Int>"],
        ),
        &scratch.0,
    ));
    let probe = r#"import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const directory = process.argv[2];
const {loadProgram} = await import(pathToFileURL(resolve(directory, 'program.mjs')).href);
const program = await loadProgram(await readFile(resolve(directory, 'program.wasm')));
const exports = program.exports;
console.log([exports.identity(4), exports["value'"](1), exports["次の値"](1), exports["整数'"](5)].join(' '));
await program.dispose();
"#;
    fs::write(scratch.0.join("probe.mjs"), probe).unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("probe.mjs"))
            .arg(&destination)
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, "4 8 2 5\n".as_bytes());
    let declared = fs::read_to_string(destination.join("program.d.mts")).unwrap();
    for line in [
        "readonly \"value'\": OwnedCallback<number, number>;",
        "readonly \"次の値\": OwnedCallback<number, number>;",
        "readonly \"整数'\": OwnedCallback<number, number>;",
    ] {
        assert!(declared.contains(line), "{declared}");
    }
    // A web package binds its manifest instantiations the same way.
    let package = scratch.0.join("package");
    copy_tree(
        &root().join("examples/spec/fixtures/rust-backend-projects/program-wasm-package"),
        &package,
    );
    fs::write(package.join("src/names.ssrg"), source).unwrap();
    let manifest = package.join("seseragi.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{original}\n[web.programs.names]\nmodule='names'\nexports=['identity<Int>', \"value'\", '次の値']\n")).unwrap();
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["lock", "update"])
            .arg(&package),
        &scratch.0,
    ));
    let site = scratch.0.join("site");
    successful(bounded(
        &mut standard_build(&package, &site, "development"),
        &scratch.0,
    ));
    fs::write(
        scratch.0.join("package-probe.mjs"),
        r#"import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const directory = process.argv[2];
const {loadProgram} = await import(pathToFileURL(resolve(directory, 'program.mjs')).href);
const program = await loadProgram(await readFile(resolve(directory, 'program.wasm')));
const exports = program.exports;
console.log([exports.identity(4), exports["value'"](1), exports["次の値"](1)].join(' '));
await program.dispose();
"#,
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("package-probe.mjs"))
            .arg(site.join("programs/names"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, "4 8 2\n".as_bytes());
}

#[test]
fn generic_exports_return_host_values_unchanged_like_the_ts_target() {
    let scratch = Scratch::new();
    wasm_and_ts(
        &scratch.0,
        "program-wasm-generic.ssrg",
        &[
            "identity",
            "pair",
            "firsts",
            "swapped",
            "repeated",
            "shadowing",
        ],
    );
    fs::write(scratch.0.join("compare.mjs"), r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
import * as ts from './ts/main.js';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
const wasm = program.exports;
// Values of a type parameter come back as the same host values, as in TS.
const object = {name: '雪'};
const callback = () => 1;
for (const value of [object, callback, undefined, null, 'text', 1.5, NaN, [1, 2]]) {
  assert.ok(Object.is(wasm.identity(value), ts.identity(value)));
}
// +0 and -0 stay apart in either order.
assert.ok(Object.is(wasm.identity(0), 0));
assert.ok(Object.is(wasm.identity(-0), -0));
assert.ok(Object.is(wasm.identity(0), 0));
assert.deepStrictEqual([...wasm.shadowing(object)], ts.shadowing(object));
const [right, left] = wasm.pair(object)(callback);
assert.ok(right === callback && left === object);
assert.deepStrictEqual(wasm.firsts([object, 2]), ts.firsts([object, 2]));
assert.equal(wasm.firsts([object]).value, object);
assert.deepStrictEqual({...wasm.firsts([])}, ts.firsts([]));
assert.equal(wasm.swapped({tag: 'Left', value: object}).value, object);
assert.deepStrictEqual({...wasm.swapped({tag: 'Right', value: 1})}, ts.swapped({tag: 'Right', value: 1}));
assert.deepStrictEqual([...wasm.repeated(object)], ts.repeated(object));
// A host value no callback keeps is released when its call returns, so a
// long-lived instance does not grow with every call.
// The callback `wasm.pair(object)` above still keeps `object`.
const hosted = () => program.ownership().hostValues;
const baseline = hosted();
for (let index = 0; index < 1000; index++) wasm.identity({index});
assert.equal(hosted(), baseline);
// A returned callback keeps its input's host values until it is disposed,
// and a value it shares with another callback stays until both are gone.
const shared = {name: 'shared'};
const first = wasm.pair(shared);
const second = wasm.pair(shared);
assert.equal(hosted(), baseline + 1);
assert.ok(first(callback)[1] === shared);
assert.equal(hosted(), baseline + 1);
first.dispose();
assert.equal(hosted(), baseline + 1);
assert.ok(second(1)[1] === shared);
second.dispose();
assert.equal(hosted(), baseline);
// The same host value crosses again after its token was released.
assert.ok(Object.is(wasm.identity(shared), shared));
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('same results');
"#).unwrap();
    let node = runtime("node", &scratch.0);
    let output = successful(bounded(
        Command::new(&node)
            .arg(scratch.0.join("compare.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"same results\n");
    // TS infers each type parameter from the call that first receives it.
    fs::write(scratch.0.join("types.mts"), r#"import {loadProgram} from './wasm/program.mjs';
const owner = await loadProgram(new Uint8Array());
const same: {name: string} = owner.exports.identity({name: 'a'});
const pair: readonly [string, number] = owner.exports.pair(1)('a');
const first: Readonly<{tag: 'Nothing'}> | Readonly<{tag: 'Just'; value: boolean}> = owner.exports.firsts([true]);
const repeated: ReadonlyArray<number> = owner.exports.repeated(1);
const shadowing: ReadonlyArray<string> = owner.exports.shadowing('a');
// @ts-expect-error the second call returns the first argument's type second
const wrong: readonly [number, string] = owner.exports.pair(1)('a');
"#).unwrap();
    fs::write(scratch.0.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true,"noEmit":true,"target":"ES2022","module":"NodeNext","moduleResolution":"NodeNext","types":[],"lib":["ES2022","DOM"],"skipLibCheck":false},"files":["types.mts"]}"#).unwrap();
    successful(bounded(
        Command::new(&node)
            .arg(root().join("node_modules/typescript/bin/tsc"))
            .arg("--project")
            .arg(scratch.0.join("tsconfig.json")),
        &scratch.0,
    ));
}

#[test]
fn defects_report_their_source_location_like_the_ts_target() {
    let scratch = Scratch::new();
    let source = scratch.0.join("defects.ssrg");
    let program = "pub fn divide left: Int -> right: Int -> Int = left / right\npub fn power base: Int -> exponent: Int -> Int = base ** exponent\npub fn deep depth: Int -> Int = if depth == 0 then 0 else 1 + deep (depth - 1)\n";
    fs::write(&source, program).unwrap();
    successful(bounded(
        &mut build(
            &source,
            &scratch.0.join("wasm"),
            &["divide", "power", "deep"],
        ),
        &scratch.0,
    ));
    // The TS target reports each Defect as `file:line:column: Seseragi Defect: message`.
    let mut expected = Vec::new();
    for (index, call) in ["divide 5 0", "power 2 (-1)"].iter().enumerate() {
        let ts = scratch.0.join(format!("ts-{index}"));
        fs::create_dir(&ts).unwrap();
        fs::write(
            ts.join("defects.ssrg"),
            format!("{program}pub effect fn main = println (show ({call}))\n"),
        )
        .unwrap();
        let result = bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .arg("run")
                .arg(ts.join("defects.ssrg")),
            &scratch.0,
        );
        assert!(!result.status.success(), "{result:?}");
        expected.push(
            String::from_utf8_lossy(&result.stderr)
                .lines()
                .next()
                .unwrap()
                .to_owned(),
        );
    }
    assert!(
        expected[0].starts_with("defects.ssrg:1:48: Seseragi Defect: "),
        "{expected:?}"
    );
    fs::write(
        scratch.0.join("defects.mjs"),
        format!(
            r#"import {{readFile}} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {{loadProgram, ProgramWasmDefect}} from './wasm/program.mjs';
const bytes = await readFile(new URL('./wasm/program.wasm', import.meta.url));
const expected = {expected};
const fail = async (call) => {{
  const program = await loadProgram(bytes);
  try {{ call(program.exports); }} catch (error) {{ return error; }}
  assert.fail('expected a Defect');
}};
for (const [index, call] of [(e) => e.divide(5)(0), (e) => e.power(2)(-1)].entries()) {{
  const defect = await fail(call);
  assert.ok(defect instanceof ProgramWasmDefect);
  assert.equal(defect.kind, 'defect');
  assert.equal(defect.message, expected[index]);
  assert.equal(defect.location.file, 'defects.ssrg');
}}
// A trap without a recorded Defect, such as running out of stack, is
// reported apart from a Defect.
const trap = await fail((e) => e.deep(100000000));
assert.ok(trap instanceof ProgramWasmDefect);
assert.equal(trap.kind, 'trap');
assert.equal(trap.location, undefined);
console.log('located defects');
"#,
            expected = serde_json::to_string(&expected).unwrap()
        ),
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("defects.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"located defects\n");
}

#[test]
fn effect_failures_and_defects_carry_their_source_location() {
    let scratch = Scratch::new();
    let program = "import * as effects from \"std/effect\"\n\npub effect fn failing value: Int -> Unit fails String =\n  effects.fail \"boom\"\n\npub effect fn broken value: Int -> Unit =\n  effects.die \"broken\"\n";
    let source = scratch.0.join("effects.ssrg");
    fs::write(&source, program).unwrap();
    successful(bounded(
        &mut build(&source, &scratch.0.join("wasm"), &["failing", "broken"]),
        &scratch.0,
    ));
    // The TS target prints the same Defect at the same location.
    let ts = scratch.0.join("ts");
    fs::create_dir(&ts).unwrap();
    fs::write(
        ts.join("effects.ssrg"),
        format!("{program}\npub effect fn main = broken 1\n"),
    )
    .unwrap();
    let result = bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .arg(ts.join("effects.ssrg")),
        &scratch.0,
    );
    assert!(!result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8_lossy(&result.stderr).lines().next(),
        Some("effects.ssrg:7:3: Seseragi Defect: broken")
    );
    fs::write(
        scratch.0.join("effects.mjs"),
        r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
// The location is readable but not part of the outcome's compared shape.
const failure = await program.exports.failing(1).run().result;
assert.deepStrictEqual(failure, {tag: 'Failure', error: 'boom'});
assert.deepStrictEqual(failure.location, {file: 'effects.ssrg', line: 4, column: 3});
const defect = await program.exports.broken(1).run().result;
assert.deepStrictEqual(defect, {tag: 'Defect', messages: ['broken']});
assert.deepStrictEqual(defect.locations, [{file: 'effects.ssrg', line: 7, column: 3}]);
await program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('located outcomes');
"#,
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("effects.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"located outcomes\n");
}

#[test]
fn empty_sequences_of_a_self_containing_struct_cross_the_boundary() {
    let scratch = Scratch::new();
    let source = scratch.0.join("loop.ssrg");
    fs::write(
        &source,
        "pub struct Loop { next: Loop }\n\npub fn same values: Array<Loop> -> Array<Loop> = values\n\npub fn sameList values: List<Loop> -> List<Loop> = values\n",
    )
    .unwrap();
    successful(bounded(
        &mut build(&source, &scratch.0.join("wasm"), &["same", "sameList"]),
        &scratch.0,
    ));
    fs::write(
        scratch.0.join("loop.mjs"),
        r#"import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import {loadProgram} from './wasm/program.mjs';
const program = await loadProgram(await readFile(new URL('./wasm/program.wasm', import.meta.url)));
// No Loop value exists, but empty sequences of it are valid inputs.
assert.deepStrictEqual([...program.exports.same([])], []);
assert.deepStrictEqual({...program.exports.sameList({tag: 'Empty'})}, {tag: 'Empty'});
assert.equal(program.ownership().alive, true);
program.dispose();
assert.equal(program.ownership().managedLiveAtClose, 0);
console.log('empty loops');
"#,
    )
    .unwrap();
    let output = successful(bounded(
        Command::new(runtime("node", &scratch.0))
            .arg(scratch.0.join("loop.mjs"))
            .env("PATH", ""),
        &scratch.0,
    ));
    assert_eq!(output.stdout, b"empty loops\n");
}
