//! A diagnostic that shows two types writes a type with its full name when the
//! same short name stands for another type in the same message (#1683). The
//! cases that need `std/effect` are in the CLI's `shared_type_names` tests.

use seseragi_semantics::semantic_diagnostics;
use seseragi_syntax::Diagnostic;

fn only_diagnostic(source: &str) -> Diagnostic {
    let artifact = semantic_diagnostics("main.ssrg", source);
    assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
    artifact.diagnostics.into_iter().next().unwrap()
}

#[test]
fn names_a_module_type_that_takes_a_prelude_name() {
    let diagnostic = only_diagnostic(
        "type Bool =\n  | Yes\n  | No\n\
         let flag: Bool = 1 == 1\n\
         pub effect fn main = println \"ok\"\n",
    );

    assert_eq!(
        diagnostic.related[0].message,
        "declared main::Bool, initializer produces Bool"
    );
}
