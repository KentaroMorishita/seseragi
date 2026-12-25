use seseragi_lowering::{
    emit_typescript_module, lower_core_module_to_typescript_ir_with_plan, lower_typed_module,
    TypeScriptDecisionTest, TypeScriptExpr, TypeScriptFunction, TypeScriptInstanceImplementation,
    TypeScriptLoweringError, TypeScriptOutputPlan, TypeScriptShowDictionaryReference,
};
use seseragi_project::{link_module, ModuleLinkTarget};
use seseragi_semantics::{analyze_linked_module, analyze_module_interface};
use seseragi_syntax::{parse_diagnostics, parse_unlinked_module_interface};
use std::collections::BTreeMap;

const UNICODE_IMPORT: &str = "import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from \"@seseragi/runtime/unicode-version\"";

fn with_unicode_guard(source_imports: &str) -> String {
    format!(
        "{}\n{UNICODE_IMPORT}\n$ssrg$assertUnicodeVersion({:?})\n\n",
        source_imports.trim_end(),
        seseragi_syntax::unicode::UNICODE_VERSION
    )
}

fn assert_only_unicode_runtime_import(typescript: &str) {
    assert_eq!(
        typescript
            .lines()
            .filter(|line| line.contains("@seseragi/runtime"))
            .collect::<Vec<_>>(),
        vec![UNICODE_IMPORT]
    );
}

#[test]
fn lowers_an_imported_alias_call_to_a_planned_typescript_module_import() {
    let domain_source = "pub fn increment value: Int -> Int = value + 1\n";
    let main_source =
        "import { increment as next } from \"./domain\"\n\npub fn run value: Int -> Int = next value\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let missing = lower_core_module_to_typescript_ir_with_plan(
        core.clone(),
        &TypeScriptOutputPlan::default(),
    )
    .unwrap_err();
    assert_eq!(
        missing,
        TypeScriptLoweringError::MissingOutputSpecifier {
            module: "fixture/game::domain".to_owned(),
            source_specifier: "./domain".to_owned(),
        }
    );
    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    assert_eq!(typescript.source_imports.len(), 1);
    assert_eq!(typescript.source_imports[0].specifier, "./domain.js");
    assert_eq!(typescript.source_imports[0].bindings.len(), 1);
    assert_eq!(typescript.source_imports[0].bindings[0].local, "next");
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction {
            body: TypeScriptExpr::Call { callee, .. },
            ..
        } if callee == "next"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { increment as next } from \"./domain.js\""
    )));
    assert!(!generated.typescript.contains(".ssrg"));
    assert!(generated
        .typescript
        .contains("export const run = (value: number) => next(value)"));
}

#[test]
fn lowers_an_imported_top_level_value_to_a_runtime_binding() {
    let domain_source = "pub let answer: Int = 42\n";
    let main_source =
        "import { answer as importedAnswer } from \"./domain\"\n\npub let result: Int = importedAnswer\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    assert_eq!(typescript.source_imports[0].bindings.len(), 1);
    assert_eq!(
        typescript.source_imports[0].bindings[0].canonical,
        "fixture/game::domain::answer"
    );
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(
        generated.typescript.starts_with(&with_unicode_guard(
            "import { answer as importedAnswer } from \"./domain.js\""
        )),
        "{}",
        generated.typescript
    );
    assert!(
        generated
            .typescript
            .contains("export const result: number = importedAnswer"),
        "{}",
        generated.typescript
    );
}

#[test]
fn a_facade_exports_the_operator_that_it_republishes() {
    let facade_source = "pub import { operator <^> } from \"./domain\"\n";
    let core = linked_core(
        facade_source,
        [(
            "./domain",
            "fixture/game::domain",
            "pub operator infixr 4 <^> left: Int -> right: Int -> Int = left - right\n",
        )],
    );
    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();
    let generated = emit_typescript_module(typescript, facade_source)
        .unwrap()
        .typescript;

    assert!(
        generated.contains("export { __ssrg$operator$3c5e3e"),
        "{generated}"
    );
}

#[test]
fn local_names_shadow_an_import_of_the_same_spelling() {
    let main_source = "import { answer } from \"./domain\"\n\nfn parameter answer: Int -> Int = answer\nfn local x: Int -> Int = {\n  let answer = x\n  answer\n}\npub let imported: Int = answer\n";
    let core = linked_core(
        main_source,
        [(
            "./domain",
            "fixture/game::domain",
            "pub let answer: Int = 42\n",
        )],
    );
    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();
    let generated = emit_typescript_module(typescript, main_source)
        .unwrap()
        .typescript;

    for expected in [
        "import { answer as answer_1 } from \"./domain.js\"",
        "const parameter = (answer: number) => answer\n",
        "return answer; })()",
        "export const imported: number = answer_1",
    ] {
        assert!(generated.contains(expected), "{expected}\n{generated}");
    }
}

#[test]
fn lowers_an_imported_custom_operator_to_its_provider_abi_name() {
    let domain_source = "pub operator infixr 4 <^> left: Int -> right: Int -> Int = left - right\n";
    let main_source = "import { operator <^> } from \"./domain\"\n\npub fn run left: Int -> right: Int -> Int = left <^> right\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );
    let canonical = "fixture/game::domain::operator(<^>)";

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    let binding = &typescript.source_imports[0].bindings[0];
    assert_eq!(binding.imported, "__ssrg$operator$3c5e3e");
    assert_eq!(binding.local, "__ssrg$operator$3c5e3e");
    assert_eq!(binding.source_local, "<^>");
    assert_eq!(binding.canonical, canonical);
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction {
            body: TypeScriptExpr::Call { callee, .. },
            ..
        } if callee == "__ssrg$operator$3c5e3e"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { __ssrg$operator$3c5e3e } from \"./domain.js\""
    )));
    assert!(generated.typescript.contains(
        "export const run = (left: number) => (right: number) => __ssrg$operator$3c5e3e(left)(right)"
    ));
    assert!(!generated.typescript.contains("<^>"));
}

#[test]
fn passes_an_imported_custom_operator_as_a_curried_function_value() {
    let domain_source = "pub operator infixr 4 <^> left: Int -> right: Int -> Int = left - right\n";
    let main_source = "\
import { operator <^> } from \"./domain\"

fn apply
  step: (Int -> Int -> Int)
  -> left: Int
  -> right: Int
  -> Int =
  step left right

pub fn run left: Int -> right: Int -> Int =
  apply (<^>) left right
";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    let binding = &typescript.source_imports[0].bindings[0];
    assert_eq!(binding.imported, "__ssrg$operator$3c5e3e");
    assert_eq!(binding.local, "__ssrg$operator$3c5e3e");

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { __ssrg$operator$3c5e3e } from \"./domain.js\""
    )));
    assert!(generated.typescript.contains(
        "export const run = (left: number) => (right: number) => apply(__ssrg$operator$3c5e3e)(left)(right)"
    ));
    assert!(!generated.typescript.contains("<^>"));
}

#[test]
fn captures_provider_evidence_for_an_imported_generic_operator_value() {
    let domain_source = "\
pub trait Difference<A> { fn difference left: A -> right: A -> A }
instance Difference<Int> {
  fn difference left: Int -> right: Int -> Int = left - right
}
pub operator<A> infixr 4 <^>
  left: A -> right: A -> A
where Difference<A> =
  difference left right
";
    let main_source = "\
import { operator <^> } from \"./domain\"

fn apply
  step: (Int -> Int -> Int)
  -> left: Int
  -> right: Int
  -> Int =
  step left right

pub fn run left: Int -> right: Int -> Int =
  apply (<^>) left right
";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );
    let identity = "fixture/game::domain::trait(Difference)<std/prelude::Int>";
    let output_plan = plan([("fixture/game::domain", "./domain.js")]).with_instance_exports([(
        ("fixture/game::domain".to_owned(), identity.to_owned()),
        "__ssrg$instance$Difference$0".to_owned(),
    )]);

    let typescript = lower_core_module_to_typescript_ir_with_plan(core, &output_plan).unwrap();
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");

    assert!(generated.typescript.contains("__ssrg$operator$3c5e3e"));
    assert!(generated
        .typescript
        .contains("__ssrg$instance$Difference$0"));
    assert!(generated.typescript.contains(
        "__ssrg$operator$3c5e3e<number>(__ssrg$partial$0)(__ssrg$partial$1)(__ssrg$instance$Difference$0)"
    ));
    assert!(!generated.typescript.contains("<^>"));
}

#[test]
fn freshens_an_imported_custom_operator_around_a_local_operator_abi_name() {
    let domain_source = "pub operator infixr 4 <^> left: Int -> right: Int -> Int = left - right\n";
    let main_source = "import { operator <^> } from \"./domain\"\n\nfn occupied unit: Unit -> Unit = ()\npub fn run left: Int -> right: Int -> Int = left <^> right\n";
    let mut core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );
    core.functions
        .iter_mut()
        .find(|function| function.symbol.ends_with("::occupied"))
        .expect("occupied function must lower")
        .symbol = "fixture/game::main::operator(<^>)".to_owned();

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    let binding = &typescript.source_imports[0].bindings[0];
    assert_eq!(binding.imported, "__ssrg$operator$3c5e3e");
    assert_eq!(binding.local, "__ssrg$operator$3c5e3e_1");
    let run = typescript
        .functions
        .iter()
        .find(|function| {
            matches!(function, TypeScriptFunction::ConstFunction { name, .. } if name == "run")
        })
        .expect("run function must lower");
    assert!(matches!(
        run,
        TypeScriptFunction::ConstFunction {
            body: TypeScriptExpr::Call { callee, .. },
            ..
        } if callee == "__ssrg$operator$3c5e3e_1"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { __ssrg$operator$3c5e3e as __ssrg$operator$3c5e3e_1 } from \"./domain.js\""
    )));
    assert!(generated
        .typescript
        .contains("const __ssrg$operator$3c5e3e = (unit: undefined) => undefined"));
    assert!(generated.typescript.contains(
        "export const run = (left: number) => (right: number) => __ssrg$operator$3c5e3e_1(left)(right)"
    ));
}

#[test]
fn passes_local_evidence_to_an_imported_constrained_function() {
    let domain_source = "\
pub trait Ready<A> { fn ready value: A -> String }
pub fn describe<T> value: T -> String
where Ready<T> =
  ready value
";
    let main_source = "\
import { Ready, describe } from \"./domain\"
pub type Badge = | Active
instance Ready<Badge> { fn ready value: Badge -> String = \"imported ready\" }
pub fn status value: Badge -> String = describe value
";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");

    assert!(generated
        .typescript
        .contains("import { describe } from \"./domain.js\""));
    assert!(generated.typescript.contains(
        "export const status = (value: Badge) => ((describe<Badge>(value)(__ssrg$instance$Ready$0)) as string)"
    ));
    assert_only_unicode_runtime_import(&generated.typescript);
}

#[test]
fn imports_provider_evidence_for_an_imported_constrained_function() {
    let domain_source = "\
pub type Badge = | Active
pub trait Ready<A> { fn ready value: A -> String }
instance Ready<Badge> { fn ready value: Badge -> String = \"provider ready\" }
pub fn describe<T> value: T -> String
where Ready<T> =
  ready value
";
    let main_source = "\
import { Active, describe } from \"./domain\"
pub fn status value: Unit -> String = describe Active
";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );
    let identity = "fixture/game::domain::trait(Ready)<fixture/game::domain::Badge>";
    let output_plan = plan([("fixture/game::domain", "./domain.js")]).with_instance_exports([(
        ("fixture/game::domain".to_owned(), identity.to_owned()),
        "__ssrg$instance$Ready$0".to_owned(),
    )]);

    let typescript = lower_core_module_to_typescript_ir_with_plan(core, &output_plan).unwrap();
    assert_eq!(typescript.source_imports.len(), 1);
    let provider = &typescript.source_imports[0];
    assert_eq!(provider.module, "fixture/game::domain");
    assert_eq!(
        provider
            .bindings
            .iter()
            .map(|binding| (binding.imported.as_str(), binding.type_only))
            .collect::<Vec<_>>(),
        vec![
            ("Active", false),
            ("describe", false),
            ("__ssrg$instance$Ready$0", false),
            ("Badge", true),
        ]
    );
    assert_eq!(
        provider.bindings[3].canonical,
        "fixture/game::domain::Badge"
    );
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");

    assert!(
        generated.typescript.contains(
            "import { Active, describe, __ssrg$instance$Ready$0, type Badge } from \"./domain.js\""
        ),
        "{}",
        generated.typescript
    );
    assert!(generated.typescript.contains(
        "export const status = (value: undefined) => ((describe<Badge>(Active)(__ssrg$instance$Ready$0)) as string)"
    ));
    assert_only_unicode_runtime_import(&generated.typescript);
}

#[test]
fn imports_provider_evidence_outside_the_direct_source_edge() {
    let domain_source = "\
pub type Badge = | Active
pub trait Ready<A> { fn ready value: A -> String }
instance Ready<Badge> { fn ready value: Badge -> String = \"provider ready\" }
pub fn describe<T> value: T -> String
where Ready<T> =
  ready value
";
    let main_source = "\
import { Active, describe } from \"./facade\"
pub fn status value: Unit -> String = describe Active
";
    let mut core = linked_core(
        main_source,
        [("./facade", "fixture/game::domain", domain_source)],
    );
    // The facade transports provider-owned canonical symbols and evidence.
    // The source edge remains the facade while the selected dictionary comes
    // from the provider's generated module.
    core.module_dependencies[0].module = "fixture/game::facade".to_owned();
    let identity = "fixture/game::domain::trait(Ready)<fixture/game::domain::Badge>";
    let output_plan = plan([
        ("fixture/game::facade", "./facade.js"),
        ("fixture/game::domain", "./domain.js"),
    ])
    .with_instance_exports([(
        ("fixture/game::domain".to_owned(), identity.to_owned()),
        "__ssrg$instance$Ready$0".to_owned(),
    )]);

    let typescript =
        lower_core_module_to_typescript_ir_with_plan(core.clone(), &output_plan).unwrap();
    let provider = typescript
        .source_imports
        .iter()
        .find(|import| import.module == "fixture/game::domain")
        .unwrap();
    assert_eq!(
        provider
            .bindings
            .iter()
            .map(|binding| (binding.imported.as_str(), binding.type_only))
            .collect::<Vec<_>>(),
        vec![("__ssrg$instance$Ready$0", false), ("Badge", true)]
    );
    assert_eq!(
        provider.bindings[1].canonical,
        "fixture/game::domain::Badge"
    );
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");

    assert!(generated
        .typescript
        .contains("import { Active, describe } from \"./facade.js\""));
    assert!(
        generated
            .typescript
            .contains("import { __ssrg$instance$Ready$0, type Badge } from \"./domain.js\""),
        "{}",
        generated.typescript
    );
    assert!(generated.typescript.contains(
        "export const status = (value: undefined) => ((describe<Badge>(Active)(__ssrg$instance$Ready$0)) as string)"
    ));

    let missing =
        TypeScriptOutputPlan::new([("fixture/game::facade".to_owned(), "./facade.js".to_owned())])
            .with_instance_exports([(
                ("fixture/game::domain".to_owned(), identity.to_owned()),
                "__ssrg$instance$Ready$0".to_owned(),
            )]);
    assert_eq!(
        lower_core_module_to_typescript_ir_with_plan(core, &missing).unwrap_err(),
        TypeScriptLoweringError::MissingInstanceOutputSpecifier {
            module: "fixture/game::domain".to_owned(),
            identity: identity.to_owned(),
        }
    );
}

#[test]
fn lowers_a_namespace_member_call_to_a_selected_named_import() {
    let domain_source = "pub fn identity<A> value: A -> A = value\n";
    let main_source = "import * as domain from \"./domain\"\n\npub fn run value: String -> String = domain.identity value\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    let binding = &typescript.source_imports[0].bindings[0];
    assert_eq!(binding.imported, "identity");
    assert_eq!(binding.local, "domain$member$identity");
    assert_eq!(binding.source_local, "domain.identity");
    assert_eq!(binding.canonical, "fixture/game::domain::identity");
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction {
            body: TypeScriptExpr::Call { callee, .. },
            ..
        } if callee == "domain$member$identity"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { identity as domain$member$identity } from \"./domain.js\""
    )));
    assert!(generated
        .typescript
        .contains("export const run = (value: string) => domain$member$identity<string>(value)"));
}

#[test]
fn lowers_a_namespace_type_member_to_a_selected_type_import() {
    let domain_source = "pub type Hand =\n  | Rock\n";
    let main_source = "import * as domain from \"./domain\"\n\npub fn keep value: domain.Hand -> domain.Hand = value\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    let binding = &typescript.source_imports[0].bindings[0];
    assert_eq!(binding.imported, "Hand");
    assert_eq!(binding.local, "domain$member$Hand");
    assert_eq!(binding.source_local, "domain.Hand");
    assert_eq!(binding.canonical, "fixture/game::domain::Hand");
    assert!(binding.type_only);
    assert!(matches!(
        &typescript.functions[0],
        TypeScriptFunction::ConstFunction { parameters, .. }
            if parameters[0].type_name == "domain$member$Hand"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { type Hand as domain$member$Hand } from \"./domain.js\"\nimport \"./domain.js\""
    )));
    assert!(generated
        .typescript
        .contains("export const keep = (value: domain$member$Hand) => value"));
}

#[test]
fn lowers_namespace_qualified_adt_values_and_patterns_to_selected_imports() {
    let domain_source = "pub type Hand =\n  | Rock\n  | Paper\n  | Scissors\n";
    let main_source = r#"import * as domain from "./domain"

fn domain_Rock unit: Unit -> Unit = ()

pub fn cycle hand: domain.Hand -> domain.Hand =
  match hand {
    domain.Rock -> domain.Paper
    domain.Paper -> domain.Scissors
    domain.Scissors -> domain.Rock
  }
"#;
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    let bindings = &typescript.source_imports[0].bindings;
    assert!(bindings.iter().any(|binding| {
        binding.imported == "Hand"
            && binding.local == "domain$member$Hand"
            && binding.source_local == "domain.Hand"
            && binding.canonical == "fixture/game::domain::Hand"
            && binding.type_only
    }));
    assert!(bindings.iter().any(|binding| {
        binding.imported == "Rock"
            && binding.local == "domain$member$Rock"
            && binding.source_local == "domain.Rock"
            && binding.canonical == "fixture/game::domain::Rock"
            && !binding.type_only
    }));
    for constructor in ["Paper", "Scissors"] {
        assert!(bindings.iter().any(|binding| {
            binding.imported == constructor
                && binding.local == format!("domain$member${constructor}")
                && binding.source_local == format!("domain.{constructor}")
                && binding.canonical == format!("fixture/game::domain::{constructor}")
                && !binding.type_only
        }));
    }

    let TypeScriptFunction::ConstFunction { body, .. } = typescript
        .functions
        .iter()
        .find(|function| {
            matches!(
                function,
                TypeScriptFunction::ConstFunction { name, .. } if name == "cycle"
            )
        })
        .unwrap();
    let TypeScriptExpr::Decision { branches, .. } = body else {
        panic!("expected the qualified constructor match to lower to a decision");
    };
    for (branch, (tag, result)) in branches[..2].iter().zip([
        ("Rock", "domain$member$Paper"),
        ("Paper", "domain$member$Scissors"),
    ]) {
        assert!(matches!(
            branch.tests.as_slice(),
            [TypeScriptDecisionTest::TagEquals { tag: actual, .. }] if actual == tag
        ));
        assert!(matches!(
            &branch.value,
            TypeScriptExpr::Identifier { name } if name == result
        ));
    }
    assert!(branches[2].tests.is_empty());
    assert!(matches!(
        &branches[2].value,
        TypeScriptExpr::Identifier { name } if name == "domain$member$Rock"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(
        generated.typescript.contains(
            "import { type Hand as domain$member$Hand, Rock as domain$member$Rock, Paper as domain$member$Paper, Scissors as domain$member$Scissors } from \"./domain.js\""
        ),
        "{}",
        generated.typescript
    );
    assert!(generated
        .typescript
        .contains("const domain_Rock = (unit: undefined) => undefined"));
    assert!(generated.typescript.contains(
        "$ssrg_match.tag === \"Rock\" ? domain$member$Paper : $ssrg_match.tag === \"Paper\" ? domain$member$Scissors : domain$member$Rock"
    ));
}

#[test]
fn imports_selected_derived_show_evidence_by_semantic_identity() {
    let domain_source = "pub type ImportedError deriving Show =\n  | Message String\n";
    let main_source = "import { ImportedError } from \"./domain\"\n\npub type AppError deriving Show =\n  | Invalid ImportedError\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );
    let output_plan = plan([("fixture/game::domain", "./domain.js")]).with_instance_exports([(
        (
            "fixture/game::domain".to_owned(),
            "Show<fixture/game::domain::ImportedError>".to_owned(),
        ),
        "__ssrg$instance$Show$0".to_owned(),
    )]);

    let typescript = lower_core_module_to_typescript_ir_with_plan(core, &output_plan).unwrap();

    let binding = typescript.source_imports[0]
        .bindings
        .iter()
        .find(|binding| binding.canonical == "Show<fixture/game::domain::ImportedError>")
        .unwrap();
    assert_eq!(binding.imported, "__ssrg$instance$Show$0");
    assert_eq!(binding.local, "__ssrg$instance$Show$0_1");
    assert_eq!(
        binding.source_local,
        "Show<fixture/game::domain::ImportedError>"
    );
    let TypeScriptInstanceImplementation::DerivedShow { variants, .. } =
        &typescript.instances[0].implementation
    else {
        panic!("expected derived Show instance");
    };
    assert!(matches!(
        &variants[0].payload.as_ref().unwrap().dictionary,
        TypeScriptShowDictionaryReference::Imported {
            identity,
            provider_module,
            local,
        } if identity == "Show<fixture/game::domain::ImportedError>"
            && provider_module == "fixture/game::domain"
            && local == "__ssrg$instance$Show$0_1"
    ));

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.contains(
        "import { type ImportedError, __ssrg$instance$Show$0 as __ssrg$instance$Show$0_1 } from \"./domain.js\""
    ));
    assert!(generated.typescript.contains(
        "case \"Invalid\": return \"Invalid\" + \" \" + payload(__ssrg$instance$Show$0_1, value.value);"
    ));
}

#[test]
fn rejects_imported_show_evidence_without_a_planned_dictionary_export() {
    let domain_source = "pub type ImportedError deriving Show =\n  | Message String\n";
    let main_source = "import { ImportedError } from \"./domain\"\n\npub type AppError deriving Show =\n  | Invalid ImportedError\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let error = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap_err();

    assert_eq!(
        error,
        TypeScriptLoweringError::MissingInstanceOutput {
            module: "fixture/game::domain".to_owned(),
            identity: "Show<fixture/game::domain::ImportedError>".to_owned(),
        }
    );
}

#[test]
fn keeps_a_namespace_only_edge_as_a_side_effect_import() {
    let domain_source = "pub let answer: Int = 42\n";
    let main_source =
        "import * as domain from \"./domain\"\n\npub fn run unit: Unit -> Unit = ()\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();
    assert!(typescript.source_imports[0].bindings.is_empty());

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated
        .typescript
        .starts_with(&with_unicode_guard("import \"./domain.js\"")));
}

#[test]
fn keeps_an_unknown_initialization_edge_for_an_unused_named_value_import() {
    let domain_source = "pub let answer: Int = 42\n";
    let main_source = "import { answer } from \"./domain\"\n\npub fn run unit: Unit -> Unit = ()\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();
    assert!(typescript.source_imports[0].bindings.is_empty());
    assert!(typescript.source_imports[0].runtime_edge);

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.contains("import \"./domain.js\""));
}

#[test]
fn omits_an_unused_named_value_import_when_checked_initialization_is_inert() {
    let domain_source = "pub fn answer -> Int = 42\n";
    let main_source = "import { answer } from \"./domain\"\n\npub fn run unit: Unit -> Unit = ()\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );
    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")])
            .with_initialization_requirements([("fixture/game::domain".into(), false)]),
    )
    .unwrap();
    assert!(typescript.source_imports[0].bindings.is_empty());
    assert!(!typescript.source_imports[0].runtime_edge);
    assert!(!emit_typescript_module(typescript, main_source)
        .expect("valid test lowering input")
        .typescript
        .contains("./domain.js"));
}

#[test]
fn emits_a_type_binding_and_a_runtime_edge_for_an_imported_adt_alias() {
    let domain_source = "pub type Hand =\n  | Rock\n";
    let main_source = "import { Hand as LocalHand, Rock } from \"./domain\"\n\npub fn keep hand: LocalHand -> LocalHand = hand\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();
    assert_eq!(typescript.source_imports[0].bindings.len(), 1);
    assert!(typescript.source_imports[0].bindings[0].type_only);

    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated.typescript.starts_with(&with_unicode_guard(
        "import { type Hand as LocalHand } from \"./domain.js\"\nimport \"./domain.js\""
    )));
    assert!(generated
        .typescript
        .contains("export const keep = (hand: LocalHand) => hand"));
}

#[test]
fn keeps_same_export_spelling_distinct_through_canonical_import_aliases() {
    let first_source = "pub fn render value: Int -> String = \"first\"\n";
    let second_source = "pub fn render value: Int -> String = \"second\"\n";
    let main_source = "import { render as renderFirst } from \"./first\"\nimport { render as renderSecond } from \"./second\"\n\npub fn both value: Int -> (String, String) = (renderFirst value, renderSecond value)\n";
    let core = linked_core(
        main_source,
        [
            ("./first", "fixture/game::first", first_source),
            ("./second", "fixture/game::second", second_source),
        ],
    );
    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([
            ("fixture/game::first", "./first.js"),
            ("fixture/game::second", "./second.js"),
        ]),
    )
    .unwrap();

    assert_eq!(
        typescript.source_imports[0].bindings[0].local,
        "renderFirst"
    );
    assert_eq!(
        typescript.source_imports[1].bindings[0].local,
        "renderSecond"
    );
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated
        .typescript
        .contains("import { render as renderFirst } from \"./first.js\""));
    assert!(generated
        .typescript
        .contains("import { render as renderSecond } from \"./second.js\""));
    assert!(generated
        .typescript
        .contains("[renderFirst(value), renderSecond(value)] as const"));
}

#[test]
fn freshens_a_runtime_helper_around_a_source_module_import() {
    let domain_source = "pub fn identity value: Int -> Int = value\n";
    let main_source = "import { identity as _ssrg_int_add } from \"./domain\"\n\npub fn addOne value: Int -> Int = _ssrg_int_add value + 1\n";
    let core = linked_core(
        main_source,
        [("./domain", "fixture/game::domain", domain_source)],
    );

    let typescript = lower_core_module_to_typescript_ir_with_plan(
        core,
        &plan([("fixture/game::domain", "./domain.js")]),
    )
    .unwrap();

    assert_eq!(
        typescript.source_imports[0].bindings[0].local,
        "_ssrg_int_add"
    );
    assert!(typescript
        .imports
        .iter()
        .any(|import| import.feature == "core.int.add" && import.local == "_ssrg_int_add_1"));
    let generated =
        emit_typescript_module(typescript, main_source).expect("valid test lowering input");
    assert!(generated
        .typescript
        .contains("import { identity as _ssrg_int_add } from \"./domain.js\""));
    assert!(generated
        .typescript
        .contains("import { add as _ssrg_int_add_1 } from \"@seseragi/runtime/int\""));
    assert!(generated
        .typescript
        .contains("_ssrg_int_add_1(_ssrg_int_add(value), 1)"));
}

fn linked_core<const N: usize>(
    main_source: &str,
    dependencies: [(&str, &str, &str); N],
) -> seseragi_lowering::CoreModule {
    let targets = dependencies
        .into_iter()
        .map(|(specifier, module, source)| {
            let unlinked = parse_unlinked_module_interface("dependency.ssrg", module, source);
            let interface = analyze_module_interface(
                parse_diagnostics("dependency.ssrg", source),
                unlinked.interface.clone(),
                source,
            )
            .unwrap()
            .typed_interface
            .into_link_interface();
            (
                specifier.to_owned(),
                ModuleLinkTarget::same_package(unlinked.header, interface).unwrap(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let main = parse_unlinked_module_interface("main.ssrg", "fixture/game::main", main_source);
    let linked = link_module(main, &targets).unwrap();
    let analyzed = analyze_linked_module(
        parse_diagnostics("main.ssrg", main_source),
        linked,
        main_source,
    )
    .unwrap();
    lower_typed_module(analyzed.typed_hir).expect("valid test lowering input")
}

fn plan<const N: usize>(entries: [(&str, &str); N]) -> TypeScriptOutputPlan {
    TypeScriptOutputPlan::new(
        entries
            .into_iter()
            .map(|(module, specifier)| (module.to_owned(), specifier.to_owned())),
    )
}
