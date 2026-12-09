use seseragi_backend_rust::{
    diagnose_rust_project, emit_program_wasm, emit_rust_module, RustDiagnosticTarget,
    RustTargetOptions,
};
use seseragi_driver::{compile_core_module, compile_module, CompileInput};

#[test]
fn diagnostics_match_native_refusals_without_changing_checked_core_or_ts() {
    for source in [
        "import * as nav from \"std/web/navigation\"\npub fn main -> Int = { let saved: nav.Url -> String = nav.renderUrl; 1 }\n",
        "import * as nav from \"std/web/navigation\"\npub let saved: nav.Url -> String = nav.renderUrl\npub fn main -> Int = 1\n",
    ] {
        let input = CompileInput::new("target-雪🙂.ssrg", "target/main", source);
        let core = compile_core_module(input).unwrap().core_ir;
        let ts = compile_module(input).unwrap();
        assert_eq!(core, ts.core_ir);
        let before = core.clone();
        let expected = emit_rust_module(&core, "main").unwrap_err();
        let diagnostics = diagnose_rust_project(
            &[&core],
            &core.module,
            RustDiagnosticTarget::Native,
            &RustTargetOptions::default(),
        );
        assert_eq!(diagnostics, vec![expected]);
        assert_eq!(core, before);
        assert_eq!(compile_module(input).unwrap(), ts);
        assert!(emit_rust_module(&core, "main").is_err());
    }
}

#[test]
fn diagnostics_collect_multiple_uses_in_bindings_and_functions_without_an_entry() {
    let source = concat!(
        "import { renderUrl as compete, Url } from \"std/web/navigation\"\n",
        "pub fn first connection: Url -> String = compete connection\n",
        "pub fn pair connection: Url -> (String, String) = { let _prefix = \"雪🙂\"; (compete connection, compete connection) }\n",
        "pub fn renderUrl value: Int -> Int = value\n",
        "pub fn ordinary -> Int = renderUrl 42\n",
    );
    let core = compile_core_module(CompileInput::new("uses.ssrg", "target/uses", source))
        .unwrap()
        .core_ir;
    let diagnostics = diagnose_rust_project(
        &[&core],
        &core.module,
        RustDiagnosticTarget::Native,
        &RustTargetOptions::default(),
    );
    assert_eq!(diagnostics.len(), 3, "{diagnostics:?}");
    let starts = source
        .match_indices("compete connection")
        .map(|(start, _)| start)
        .collect::<Vec<_>>();
    for (diagnostic, start) in diagnostics.iter().zip(starts) {
        assert_eq!(diagnostic.code, "SES-RUST-0001");
        assert!(diagnostic.message.contains("std/web/navigation::renderUrl"));
        assert_eq!(diagnostic.module.as_deref(), Some("target/uses"));
        let origin = diagnostic.origin.as_ref().unwrap();
        assert_eq!(origin.source, "uses.ssrg");
        assert_eq!(origin.start, start);
        assert!(source[origin.start..origin.end].starts_with("compete"));
    }
}

#[test]
fn native_support_is_not_confused_with_program_wasm_support() {
    for source in [
        include_str!("../../../examples/spec/fixtures/rust-backend/filesystem-transform.ssrg"),
        "pub fn main -> Int = { let power: Float = 2.0 ** 3.0; 8 }\n",
    ] {
        let core = compile_core_module(CompileInput::new("supported.ssrg", "target/main", source))
            .unwrap()
            .core_ir;
        emit_rust_module(&core, "main").unwrap();
        assert!(diagnose_rust_project(
            &[&core],
            &core.module,
            RustDiagnosticTarget::Native,
            &RustTargetOptions::default(),
        )
        .is_empty());
    }
    // Math functions that round differently from JS Math stay native-only.
    let core = compile_core_module(CompileInput::new(
        "sine.ssrg",
        "target/sine",
        "import * as math from \"std/math\"\npub fn main -> Int = { let sine: Float = math.sin 1.0; 8 }\n",
    ))
    .unwrap()
    .core_ir;
    let expected = emit_program_wasm(&[&core], &core.module, &["main".into()]).unwrap_err();
    let wasm = diagnose_rust_project(
        &[&core],
        &core.module,
        RustDiagnosticTarget::ProgramWasm,
        &RustTargetOptions::default(),
    );
    assert_eq!(wasm, vec![expected]);
}

#[test]
fn batch_native_apis_keep_their_checked_support_in_diagnostics() {
    for source in [
        include_str!("../../../examples/spec/fixtures/rust-backend/child-process-config.ssrg"),
        include_str!("../../../examples/spec/fixtures/rust-backend/child-process.ssrg"),
        include_str!("../../../examples/spec/fixtures/rust-backend/child-process-callables.ssrg"),
        include_str!("../../../examples/spec/fixtures/rust-backend/std-benchmark.ssrg"),
        include_str!("../../../examples/spec/fixtures/rust-backend/std-test.ssrg"),
    ] {
        let input = CompileInput::new("batch.ssrg", "target/batch", source);
        let core = compile_core_module(input).unwrap().core_ir;
        assert_eq!(compile_module(input).unwrap().core_ir, core);
        emit_rust_module(&core, "main").unwrap();
        assert_eq!(
            diagnose_rust_project(
                &[&core],
                &core.module,
                RustDiagnosticTarget::Native,
                &RustTargetOptions::default(),
            ),
            [],
        );
    }
}

#[test]
fn wasm_diagnostics_match_batch_api_refusals_at_calls_and_saved_references() {
    for (imports, declaration, expression, message) in [
        (
            "import * as c from \"std/child-process\"",
            "fn probe -> c.CaptureLimit",
            "c.defaultCaptureLimit ()",
            "native child process",
        ),
        (
            "import * as c from \"std/child-process\"",
            "fn probe -> (Unit -> c.CaptureLimit)",
            "c.defaultCaptureLimit",
            "native child process",
        ),
        (
            "import * as c from \"std/child-process\"",
            "effect fn probe command:c.Command -> c.ChildExitStatus with childProcesses:c.ChildProcesses fails c.ChildProcessError",
            "c.runInherited command",
            "native child process",
        ),
        (
            "import * as b from \"std/benchmark\"",
            "fn probe -> Int",
            "b.blackBox 42",
            "std/benchmark",
        ),
        (
            "import * as b from \"std/benchmark\"",
            "fn probe -> (Int -> Int)",
            "b.blackBox",
            "std/benchmark",
        ),
        (
            "import * as b from \"std/benchmark\"",
            "fn probe -> Effect<{},b.BenchmarkFailure,Unit>",
            "b.fail \"boom\"",
            "std/benchmark",
        ),
        (
            "import * as t from \"std/test\"",
            "fn probe -> Effect<{},t.TestFailure,Unit>",
            "t.equal 1 1",
            "std/test",
        ),
        (
            "import * as t from \"std/test\"",
            "fn probe -> (Bool -> Effect<{},t.TestFailure,Unit>)",
            "t.isTrue",
            "std/test",
        ),
        (
            "import * as s from \"std/signal\"",
            "fn probe -> Task<s.MutableSignal<Int>>",
            "s.make 1",
            "Signal",
        ),
        (
            "import * as p from \"std/process\"\nimport * as n from \"std/non-empty-list\"\nimport * as s from \"std/stream\"",
            "fn probe watched:n.NonEmptyList<p.ProcessSignal> -> s.Stream<{process:p.Process},p.ProcessError,p.ProcessSignal>",
            "p.signals watched",
            "native Process",
        ),
    ] {
        let source = format!("// 雪🙂\n{imports}\n{declaration} = {expression}\npub fn main -> Int = 42\n");
        let input = CompileInput::new("batch-雪.ssrg", "target/batch", &source);
        let core = compile_core_module(input).unwrap().core_ir;
        assert_eq!(compile_module(input).unwrap().core_ir, core);
        emit_rust_module(&core, "main").unwrap();
        assert!(diagnose_rust_project(
            &[&core],
            &core.module,
            RustDiagnosticTarget::Native,
            &RustTargetOptions::default(),
        ).is_empty());
        let expected = emit_program_wasm(&[&core], &core.module, &["main".into()]).unwrap_err();
        assert!(expected.message.contains(message), "{expression}: {expected}");
        let start = source.rfind(expression).unwrap();
        let origin = expected.origin.as_ref().unwrap();
        assert_eq!(origin.source, "batch-雪.ssrg");
        assert_eq!(origin.start, start, "{expression}");
        assert_eq!(origin.end, start + expression.len(), "{expression}");
        assert_eq!(diagnose_rust_project(
            &[&core],
            &core.module,
            RustDiagnosticTarget::ProgramWasm,
            &RustTargetOptions::default(),
        ), vec![expected], "{expression}");
    }
}

// A foreign member runs on the native target only through a native bridge.
// Members that nothing uses need none; each used member is refused at its own
// declaration.
#[test]
fn foreign_members_without_native_bridges_are_refused_only_where_used() {
    let declarations = "pub foreign \"typescript\" from \"./host.mjs\" { pure fn first -> Int }\npub foreign \"typescript\" from \"./other.mjs\" { pure fn second -> Int\n  task fn third -> Int }\n";
    let unused = format!("{declarations}pub fn main -> Int = 42\n");
    let core = compile_core_module(CompileInput::new("foreign.ssrg", "target/main", &unused))
        .unwrap()
        .core_ir;
    let diagnostics = diagnose_rust_project(
        &[&core],
        &core.module,
        RustDiagnosticTarget::Native,
        &RustTargetOptions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    emit_rust_module(&core, "main").unwrap();

    let used = format!("{declarations}pub fn main -> Int = first () + second ()\n");
    let core = compile_core_module(CompileInput::new("foreign.ssrg", "target/main", &used))
        .unwrap()
        .core_ir;
    let diagnostics = diagnose_rust_project(
        &[&core],
        &core.module,
        RustDiagnosticTarget::Native,
        &RustTargetOptions::default(),
    );
    let expected = [
        ("first", "./host.mjs", "pure fn first -> Int"),
        ("second", "./other.mjs", "pure fn second -> Int"),
    ];
    assert_eq!(diagnostics.len(), expected.len(), "{diagnostics:?}");
    for (diagnostic, (name, specifier, declaration)) in diagnostics.iter().zip(expected) {
        let start = used.find(declaration).unwrap();
        let origin = diagnostic.origin.as_ref().unwrap();
        assert_eq!(
            (origin.start, origin.end),
            (start, start + declaration.len()),
            "{name}"
        );
        assert_eq!(diagnostic.module.as_deref(), Some("target/main"));
        assert_eq!(
            diagnostic.message,
            format!(
                "Rust backend: foreign member `{name}` from \"{specifier}\" has no native bridge"
            )
        );
    }
    assert_eq!(emit_rust_module(&core, "main").unwrap_err(), diagnostics[0]);
}
