use super::*;

#[test]
fn external_package_edges_do_not_expose_private_headers() {
    let mut graph = ModuleGraph::new();
    graph
        .add_module(
            "fixture/app@1.0.0::main".to_owned(),
            [("math".to_owned(), "fixture/math@1.0.0::lib".to_owned())],
        )
        .unwrap();
    graph
        .add_module("fixture/math@1.0.0::lib".to_owned(), [])
        .unwrap();

    let error = compile_project(
        graph,
        [
            ProjectModuleInput::new(
                "math/src/lib.ssrg",
                "fixture/math@1.0.0::lib",
                "fn hidden value: Int -> Int = value\npub fn double value: Int -> Int = value * 2\n",
                "dist/packages/fixture/math/1.0.0/lib.js",
            )
            .with_package_scope("fixture/math@1.0.0"),
            ProjectModuleInput::new(
                "app/src/main.ssrg",
                "fixture/app@1.0.0::main",
                "import { hidden } from \"math\"\npub fn answer -> Int = hidden 42\n",
                "dist/packages/fixture/app/1.0.0/main.js",
            )
            .with_package_scope("fixture/app@1.0.0"),
        ],
    )
    .unwrap_err();

    let ProjectCompileError::Diagnostics { modules } = error else {
        panic!("{error:?}");
    };
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].module, "fixture/app@1.0.0::main");
    let [diagnostic] = modules[0].diagnostics.diagnostics.as_slice() else {
        panic!("{modules:?}");
    };
    // The other package keeps its private name to itself.
    assert_eq!(diagnostic.code, "SES-N0104");
    assert_eq!(
        diagnostic.related[0].message,
        "`math` has no export `hidden`"
    );
}
