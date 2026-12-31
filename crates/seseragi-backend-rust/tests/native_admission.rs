#[path = "support/native.rs"]
mod support;

use seseragi_backend_rust::emit_rust_module;
use seseragi_driver::{compile_core_module, CompileInput};
use support::run;

#[test]
fn math_cbrt_keeps_the_original_previously_unsupported_source() {
    let source = "import * as math from \"std/math\"\npub fn probe -> Float = math.cbrt 4.0\n";
    let core = compile_core_module(CompileInput::new("bad.ssrg", "native/bad", source))
        .unwrap()
        .core_ir;
    let artifact = emit_rust_module(&core, "probe").unwrap();
    assert!(artifact
        .metadata
        .capabilities
        .iter()
        .any(|capability| capability == "math"));
    assert!(artifact.source.contains("std/math::cbrt"));
}

#[test]
fn unsupported_features_have_target_codes_and_source_ranges() {
    run(
        "pub fn probe -> List<Int> = `[n | n <- `[1, 2]]\n",
        "`[1, 2]",
    );
    let source =
        "import * as nav from \"std/web/navigation\"\npub let saved: nav.Url -> String = nav.renderUrl\npub fn probe -> Int = 1\n";
    let core = compile_core_module(CompileInput::new("bad.ssrg", "native/bad", source))
        .unwrap()
        .core_ir;
    let error = emit_rust_module(&core, "probe").unwrap_err();
    assert_eq!(error.code, "SES-RUST-0001");
    let origin = error.origin.unwrap();
    assert!(origin.end > origin.start);
    assert!(error.message.contains("std/web/navigation::renderUrl"));
}

#[test]
fn a_long_do_copies_only_the_values_that_each_continuation_reads() {
    let emitted_length = |pairs: usize| {
        let body = (0..pairs)
            .map(|at| format!("  let x{at} = {at} + 1\n  println (show x{at})\n"))
            .collect::<String>();
        let source = format!("pub effect fn probe = do {{\n{body}}}\n");
        let core = compile_core_module(CompileInput::new("long.ssrg", "native/long", &source))
            .unwrap()
            .core_ir;
        emit_rust_module(&core, "probe").unwrap().source.len()
    };
    let (short, long) = (emitted_length(10), emitted_length(40));
    assert!(long < short * 5, "{short} bytes grew to {long}");
}
