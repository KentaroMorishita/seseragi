//! `with Name` in an `effect fn` takes a standard service, without an import,
//! and reports any other name where it is written (spec 5.4).
use seseragi_driver::{compile_module, CompileInput};
use seseragi_syntax::Diagnostic;

const MAIN: &str = "pub effect fn main = println \"x\"\n";

fn compiles(source: &str) {
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", source))
        .unwrap_or_else(|error| panic!("{source}\n{error:#?}"));
}

/// The only diagnostic of `source`, which must be at `at`.
fn refused(source: &str, at: &str) -> Diagnostic {
    let diagnostics = compile_module(CompileInput::new("main.ssrg", "main.ssrg", source))
        .err()
        .unwrap_or_else(|| panic!("{source}"))
        .diagnostics;
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("{source}\n{diagnostics:#?}");
    };
    assert_eq!(
        &source[diagnostic.primary.start..diagnostic.primary.end],
        at,
        "{source}"
    );
    diagnostic.clone()
}

#[test]
fn a_public_function_can_require_any_standard_service_without_an_import() {
    for (_, service) in seseragi_project::standard_services() {
        compiles(&format!(
            "pub effect fn six -> Int with {service} = succeed 6\n{MAIN}"
        ));
    }
}

#[test]
fn every_spelling_of_clock_requires_the_standard_field() {
    for (import, requirement) in [
        ("", "Clock"),
        ("import * as c from \"std/clock\"\n", "Clock"),
        ("import * as c from \"std/clock\"\n", "c.Clock"),
        ("import * as c from \"std/clock\"\n", "{ clock: c.Clock }"),
        ("import { Clock } from \"std/clock\"\n", "Clock"),
        ("import { Clock as Time } from \"std/clock\"\n", "Time"),
        (
            "import { Clock } from \"std/clock\"\nalias Time = Clock\n",
            "Time",
        ),
    ] {
        // The body needs the field `clock`.
        compiles(&format!(
            "import {{ now }} from \"std/clock\"\n{import}pub effect fn six -> Int with {requirement}, Console = do {{\n  _ <- now ()\n  succeed 6\n}}\npub effect fn main = do {{\n  _ <- six ()\n  println \"x\"\n}}\n"
        ));
    }
}

/// One module may reach the same service in several ways. A function that
/// requires it can call another that does, whichever way each is written.
#[test]
fn the_spellings_of_one_service_agree_within_a_module() {
    for (service, module, field) in [
        ("Clock", "std/clock", "clock"),
        ("HttpClient", "std/http", "httpClient"),
        ("FileSystem", "std/fs", "fileSystem"),
        ("Process", "std/process", "process"),
        ("TimeZones", "std/time", "timeZones"),
    ] {
        let spellings = [
            service.to_owned(),
            format!("m.{service}"),
            "Other".to_owned(),
            "Alias".to_owned(),
            format!("{field}: m.{service}"),
        ];
        for callee in &spellings {
            for caller in &spellings {
                compiles(&format!(
                    "import * as m from \"{module}\"\nimport {{ {service} as Other }} from \"{module}\"\nalias Alias = m.{service}\neffect fn low -> Int with {callee} = succeed 1\neffect fn high -> Int with {caller} = do {{\n  n <- low ()\n  succeed (n + 1)\n}}\neffect fn both = do {{\n  a <- low ()\n  b <- high ()\n  succeed (a + b)\n}}\n{MAIN}"
                ));
            }
        }
    }
}

#[test]
fn an_unknown_service_name_is_unresolved_where_it_is_written() {
    for (name, suggestion) in [
        ("Consol", Some("Console")),
        ("HttpClint", Some("HttpClient")),
        ("Nonexistent", None),
        ("nonexistent.Clock", None),
    ] {
        for body in [
            format!("effect fn six -> Int with {name} = succeed 6\n{MAIN}"),
            // Neither the body nor the caller repeats the error.
            format!("effect fn six -> Unit with {name} fails ConsoleError = println \"a\"\npub effect fn main = six ()\n"),
            format!("pub fn six -> Int = {{\n  effect fn inner -> Int with {name} = succeed 6\n  6\n}}\n"),
        ] {
            let diagnostic = refused(&body, name);
            assert_eq!(diagnostic.code, "SES-N0001", "{body}");
            assert_eq!(
                diagnostic
                    .fixes
                    .first()
                    .map(|fix| fix.edits[0].replacement.as_str()),
                suggestion,
                "{body}"
            );
        }
    }
}

#[test]
fn a_name_missing_from_a_module_suggests_one_of_its_exports() {
    let diagnostic = refused(
        &format!(
            "import * as c from \"std/clock\"\neffect fn six -> Int with c.Clok = succeed 6\n{MAIN}"
        ),
        "c.Clok",
    );
    assert_eq!(diagnostic.code, "SES-N0104");
    assert_eq!(diagnostic.fixes[0].edits[0].replacement, "c.Clock");
}

#[test]
fn a_type_that_is_not_a_standard_service_needs_a_field_name() {
    for (declaration, requirement, label) in [
        ("", "Int", "`Int` is not a service"),
        ("", "Maybe<Int>", "`Maybe` is not a service"),
        ("", "Console<Int>", "`Console` takes no type arguments"),
        (
            "pub struct Database { size: Int }\n",
            "Database",
            "`Database` has no field name of its own; write one, as in `database: Database`",
        ),
        (
            "type Clock = | Clock\n",
            "Clock",
            "`Clock` has no field name of its own; write one, as in `clock: Clock`",
        ),
    ] {
        let diagnostic = refused(
            &format!(
                "{declaration}effect fn six -> Int with Console, {requirement} = succeed 6\n{MAIN}"
            ),
            requirement,
        );
        assert_eq!(diagnostic.code, "SES-E0001");
        assert_eq!(
            diagnostic.message_key,
            "effect.requirement-without-field-name"
        );
        assert_eq!(diagnostic.related[0].message, label);
    }
    compiles(&format!(
        "pub struct Database {{ size: Int }}\npub effect fn six -> Int with primary: Database, replica: Database = succeed 6\n{MAIN}"
    ));
}

/// A record alias names an environment, not a service, so it has no field name
/// either. The missing field name is the only error: the body and a caller do
/// not add one about a field that the source never names.
#[test]
fn a_record_alias_needs_a_field_name() {
    let label = "`AppEnv` has no field name of its own; write one, as in `appEnv: AppEnv`";
    for declaration in [
        "alias AppEnv = { console: Console }\n",
        "alias AppEnv = {}\n",
        "struct AppEnv { console: Console }\n",
    ] {
        for body in [
            format!("effect fn six -> Int with AppEnv = succeed 6\n{MAIN}"),
            "pub effect fn main -> Unit with AppEnv fails ConsoleError = println \"a\"\n".to_owned(),
            "effect fn say -> Unit with AppEnv fails ConsoleError = println \"a\"\npub effect fn main -> Unit with Console fails ConsoleError = say ()\n".to_owned(),
            "effect fn say -> Unit with AppEnv fails ConsoleError = println \"a\"\npub effect fn main = say ()\n".to_owned(),
        ] {
            let diagnostic = refused(&format!("{declaration}{body}"), "AppEnv");
            assert_eq!(
                diagnostic.message_key,
                "effect.requirement-without-field-name"
            );
            assert_eq!(diagnostic.related[0].message, label);
        }
    }
}

#[test]
fn a_record_alias_still_names_the_environment_of_an_effect() {
    compiles(&format!(
        "alias AppEnv = {{ console: Console }}\nalias App<A> = Effect<AppEnv, ConsoleError, A>\nfn say -> App<Unit> = println \"a\"\neffect fn five -> Int with appEnv: AppEnv = succeed 5\neffect fn six -> Int with {{ console: Console }} = succeed 6\n{MAIN}"
    ));
}
