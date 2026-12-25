//! The environment of an `Effect` or a `Stream` is a record without optional
//! fields (spec 5.5).
use seseragi_driver::{compile_module, CompileInput};

const PRELUDE: &str = "import { Stream } from \"std/stream\"\nalias App<R> = Effect<R, Never, Int>\nalias Flags = { seed?: Int }\npub effect fn main = println \"x\"\n";

fn compile(source: &str) -> Vec<(String, String, String)> {
    let source = format!("{PRELUDE}{source}\n");
    let Err(error) = compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)) else {
        return Vec::new();
    };
    error
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            let at = &source[diagnostic.primary.start..diagnostic.primary.end];
            (diagnostic.code, diagnostic.message_key, at.to_owned())
        })
        .collect()
}

fn refused(source: &str, message_key: &str, at: &str) {
    assert_eq!(
        compile(source),
        [(
            "SES-E0001".to_owned(),
            message_key.to_owned(),
            at.to_owned()
        )],
        "{source}"
    );
}

#[test]
fn an_optional_field_is_refused_where_it_is_written() {
    for (source, at) in [
        (
            "pub fn a u: Unit -> Effect<{ seed?: Int }, Never, Int> = succeed 1",
            "seed",
        ),
        (
            "pub fn a u: Unit -> Effect<Flags, Never, Int> = succeed 1",
            "Flags",
        ),
        (
            "pub fn a u: Unit -> App<{ seed?: Int }> = succeed 1",
            "seed",
        ),
        (
            "pub fn a s: Stream<{ seed?: Int }, Never, Int> -> Int = 1",
            "seed",
        ),
        (
            "alias Bad<A> = Effect<{ seed?: Int }, Never, A>\npub fn a e: Bad<Int> -> Int = 1",
            "seed",
        ),
    ] {
        refused(source, "effect.environment-optional-field", at);
    }
}

#[test]
fn an_environment_that_is_not_a_record_is_refused() {
    for (environment, at) in [
        ("Int", "Int"),
        ("(Int, Int)", "(Int, Int)"),
        ("Int -> Int", "Int -> Int"),
    ] {
        refused(
            &format!("pub fn a e: Effect<{environment}, Never, Int> -> Int = 1"),
            "effect.environment-not-record",
            at,
        );
    }
    refused(
        "pub fn a e: App<Int> -> Int = 1",
        "effect.environment-not-record",
        "Int",
    );
}

#[test]
fn records_and_type_parameters_are_environments() {
    for source in [
        "pub fn a u: Unit -> Effect<{}, Never, Int> = succeed 1",
        "pub fn a u: Unit -> Effect<{ seed: Int }, Never, Int> = succeed 1",
        "pub fn a u: Unit -> Effect<{ config: { seed?: Int } }, Never, Int> = succeed 1",
        "pub fn a<R> e: Effect<R, Never, Int> -> Int = 1",
        "pub fn a<R> e: Effect<R & { seed: Int }, Never, Int> -> Int = 1",
        "alias Env<A> = { seed: A }\npub fn a u: Unit -> Effect<Env<Int>, Never, Int> = succeed 1",
        "alias Same<R> = R\npub fn a<R> e: Effect<Same<Same<R>>, Never, Int> -> Int = 1",
        "alias Handler<R> = Int -> Effect<R, Never, Int>\npub fn a<R> h: Handler<R> -> Int = 1",
        "alias Maybes<F<_>> = F<Int>\npub fn a h: Maybes<Maybe> -> Int = 1",
        "alias Both<R, A> = Effect<R, Never, A>\npub fn a e: Both<{}, { seed?: Int }> -> Int = 1",
    ] {
        assert_eq!(compile(source), [], "{source}");
    }
}

#[test]
fn an_alias_reports_the_argument_that_it_uses_as_an_environment() {
    let optional = "effect.environment-optional-field";
    let not_record = "effect.environment-not-record";
    for (alias, used, message_key, at) in [
        (
            "Handler<R> = Int -> Effect<R, Never, Int>",
            "Handler<{ seed?: Int }>",
            optional,
            "seed",
        ),
        (
            "Rec<R> = { run: Effect<R, Never, Int> }",
            "Rec<Flags>",
            optional,
            "Flags",
        ),
        (
            "M<R> = Maybe<Effect<R, Never, Int>>",
            "M<Int>",
            not_record,
            "Int",
        ),
        (
            "Logged<R> = Effect<R & { console: Console }, Never, Int>",
            "Logged<{ seed?: Int }>",
            optional,
            "seed",
        ),
        (
            "Logged<R> = Effect<R & { console: Console }, Never, Int>",
            "Logged<Int>",
            not_record,
            "Int",
        ),
        (
            "Twice<R> = Maybe<App<R>>",
            "Twice<{ seed?: Int }>",
            optional,
            "seed",
        ),
    ] {
        refused(
            &format!("alias {alias}\npub fn a h: {used} -> Int = 1"),
            message_key,
            at,
        );
    }
}

#[test]
fn the_success_type_with_the_same_type_is_not_reported() {
    let source = format!(
        "{PRELUDE}alias Both<A, R> = Effect<R, Never, A>\npub fn a h: Both<Int, Int> -> Int = 1\n"
    );
    let error = compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)).unwrap_err();
    let [diagnostic] = error.diagnostics.as_slice() else {
        panic!("{:#?}", error.diagnostics);
    };
    let second = source.find("Int, Int>").unwrap() + "Int, ".len();
    assert_eq!(diagnostic.primary.start, second);
}

const OPTIONAL: &str = "effect.environment-optional-field";
const NOT_RECORD: &str = "effect.environment-not-record";

/// Each source uses `{ seed?: Int }` once where only an environment fits.
fn refused_with_both(source: &str) {
    refused(source, OPTIONAL, "seed");
    let source = source.replace("{ seed?: Int }", "Bool");
    refused(&source, NOT_RECORD, "Bool");
}

#[test]
fn a_type_argument_that_a_declaration_uses_as_an_environment_is_checked() {
    for declaration in [
        "pub struct Job<R> { run: Effect<R, Never, Int> }",
        "pub struct Job<R> { run: Int -> Maybe<Stream<R, Never, Int>> }",
        "pub struct Job<R> { run: Effect<R & { console: Console }, Never, Int> }",
        "pub newtype Job<R> = Effect<R, Never, Int>",
        "pub type Job<R> = | Once (Effect<R, Never, Int>) | Off",
        "pub type Job<R> = | Once (Effect<R, Never, Int>) | Both (Job<R>, Job<R>)",
        "pub type Job<R> = | Later (Next<R>) | Off\npub type Next<R> = | Next (Job<R>) | Run (Effect<R, Never, Int>)",
        "alias Same<R> = R\npub struct Job<R> { run: Effect<Same<R>, Never, Int> }",
        "alias Same<R> = R\nalias Twice<R> = Same<Same<R>>\npub struct Job<R> { run: Effect<Twice<R>, Never, Int> }",
        "pub struct Inner<A, R> { value: A, run: Effect<R, Never, A> }\nalias Job<R> = Inner<Int, R>",
    ] {
        refused_with_both(&format!(
            "{declaration}\npub fn a j: Job<{{ seed?: Int }}> -> Int = 1"
        ));
    }
}

#[test]
fn an_explicit_type_argument_of_a_function_is_checked() {
    let pass = "pub fn pass<R> job: Effect<R, Never, Int> -> Effect<R, Never, Int> = job";
    refused_with_both(&format!(
        "{pass}\npub fn a u: Unit -> Int = {{\n  let f = pass<{{ seed?: Int }}>\n  1\n}}"
    ));
    for declaration in [
        "alias Same<R> = R\npub fn f<R> job: Effect<Same<R>, Never, Int> -> Int = 1",
        "pub struct Job<R> { run: Effect<R, Never, Int> }\npub effect fn f<R> -> Int with job: Job<R> = succeed 1",
        "pub trait Named<A> { fn name value: A -> String }\npub struct Job<R> { run: Effect<R, Never, Int> }\ninstance<R> Named<Job<R>> { fn name value: Job<R> -> String = \"job\" }\npub fn f<R> x: R -> Int where Named<Job<R>> = 1",
    ] {
        refused_with_both(&format!(
            "{declaration}\npub fn a u: Unit -> Int = {{\n  let g = f<{{ seed?: Int }}>\n  1\n}}"
        ));
    }
    refused_with_both(
        "pub fn id<A> x: A -> A = x\npub fn a u: Unit -> Int = {\n  let f = id<Effect<{ seed?: Int }, Never, Int>>\n  1\n}",
    );
    refused_with_both(
        "pub fn a u: Unit -> Int = {\n  fn pass<R> job: Effect<R, Never, Int> -> Int = 1\n  let f = pass<{ seed?: Int }>\n  1\n}",
    );
}

const JOB: &str = "pub struct Job<R> { run: Effect<R, Never, Int> }\nimpl<R> Job<R> { pub fn swap<S> self: Job<R> -> next: Job<S> -> Job<S> = next }\npub fn a j: Job<{}> -> Int = {\n  let next: Job<{ seed: Int }> = Job { run: succeed 1 }\n";

#[test]
fn an_explicit_type_argument_of_a_method_is_checked() {
    for expression in [
        "j.swap<{}, { seed?: Int }>",
        "Job.swap<{}, { seed?: Int }>",
        "Job.swap<{}, { seed?: Int }> j",
    ] {
        refused_with_both(&format!("{JOB}  let f = {expression}\n  1\n}}"));
    }
    assert_eq!(
        compile(&format!(
            "{JOB}  let f = j.swap<{{}}, {{ seed: Int }}> next\n  1\n}}"
        )),
        []
    );
}

#[test]
fn an_explicit_type_argument_of_a_prelude_function_is_checked() {
    for expression in [
        "succeed<{ seed?: Int }, Never, Int>",
        "fail<{ seed?: Int }, Int, Int>",
        "fromEither<{ seed?: Int }, Int, Int>",
        "mapError<{ seed?: Int }, Int, Int, Int>",
        "forEach<Array<Int>, { seed?: Int }, Never, Int>",
    ] {
        refused_with_both(&format!(
            "pub fn a u: Unit -> Int = {{\n  let f = {expression}\n  1\n}}"
        ));
    }
    refused_with_both(
        "pub effect fn a u: Unit -> Int = do {\n  let f = succeed<{ seed?: Int }, Never, Int> 1\n  succeed 1\n}",
    );
}

#[test]
fn a_type_argument_that_is_not_an_environment_may_be_any_type() {
    for source in [
        "pub fn a u: Unit -> Int = {\n  let f = succeed<{}, Never, { seed?: Int }>\n  1\n}",
        "pub struct Job<R> { run: Effect<R, Never, Int> }\nimpl<R> Job<R> { pub fn keep<A> self: Job<R> -> x: A -> A = x }\npub fn a j: Job<{}> -> Int = j.keep<{}, Int> 1",
        "pub struct Job<R, A> { run: Effect<R, Never, A> }\npub fn a j: Job<{}, { seed?: Int }> -> Int = 1",
        "pub type Tag<A> = | Tag\npub struct Job<A> { run: Effect<{}, Never, Tag<A>> }\npub fn a j: Job<Int> -> Int = 1",
        "pub fn id<A> x: A -> A = x\npub fn a u: Unit -> Int = id<Int> 1",
        "alias First<A, B> = A\npub struct Job<A, B> { run: Effect<First<A, B>, Never, B> }\npub fn a j: Job<{}, { seed?: Int }> -> Int = 1",
        "alias Config<A> = { config: A }\npub struct Job<A> { run: Effect<Config<A>, Never, Int> }\npub fn a j: Job<{ seed?: Int }> -> Int = 1",
        "pub type Rose<A> = | Rose (A, Array<Rose<A>>)\npub fn a r: Rose<{ seed?: Int }> -> Int = 1",
        "pub struct Job<R> { run: Effect<R, Never, Int> }\npub fn a<R> j: Job<R> -> Int = 1\npub fn b j: Job<{ seed: Int }> -> Int = a<{ seed: Int }> j",
    ] {
        assert_eq!(compile(source), [], "{source}");
    }
}

fn compile_modules(main: &str) -> Vec<(String, String)> {
    use seseragi_driver::{compile_project, ProjectModuleInput};
    let base = "pub opaque struct Job<R> { run: Effect<R, Never, Int> }\n\
        pub struct Pair<A, B> { first: A, second: B }\n\
        impl<R> Job<R> { pub fn swap<S> self: Job<R> -> next: Job<S> -> Job<S> = next }\n\
        pub type Step<R> = | Step (Effect<R, Never, Int>) | Stop\n\
        pub fn pass<R> job: Effect<R, Never, Int> -> Effect<R, Never, Int> = job\n";
    let middle = "import { Job } from \"./base\"\npub import { Pair } from \"./base\"\n\
        pub opaque struct Wrapped<R> { job: Job<R> }\npub alias Also<R> = Job<R>\n\
        pub alias Same<R> = R\npub alias Twice<R> = Same<Same<R>>\n";
    let mut graph = seseragi_project::ModuleGraph::new();
    graph.add_module("fixture/base".into(), vec![]).unwrap();
    graph
        .add_module(
            "fixture/middle".into(),
            vec![("./base".into(), "fixture/base".into())],
        )
        .unwrap();
    let imports: Vec<_> = ["base", "middle"]
        .into_iter()
        .filter(|name| main.contains(&format!("\"./{name}\"")))
        .map(|name| (format!("./{name}"), format!("fixture/{name}")))
        .collect();
    graph.add_module("fixture/main".into(), imports).unwrap();
    let main = format!("{main}\npub effect fn main = println \"x\"\n");
    let inputs = [("base", base), ("middle", middle), ("main", &main)].map(|(name, source)| {
        ProjectModuleInput::new(
            format!("{name}.ssrg"),
            format!("fixture/{name}"),
            source,
            format!("{name}.js"),
        )
    });
    match compile_project(graph, inputs) {
        Ok(_) => Vec::new(),
        Err(seseragi_driver::ProjectCompileError::Diagnostics { modules }) => modules
            .into_iter()
            .flat_map(|module| module.diagnostics.diagnostics)
            .map(|diagnostic| {
                let at = &main[diagnostic.primary.start..diagnostic.primary.end];
                (diagnostic.message_key, at.to_owned())
            })
            .collect(),
        Err(error) => panic!("{error:?}"),
    }
}

#[test]
fn declarations_of_other_modules_are_checked() {
    for source in [
        "import { Job } from \"./base\"\npub fn a j: Job<ARG> -> Int = 1",
        "import { Job as Task } from \"./base\"\npub fn a j: Task<ARG> -> Int = 1",
        "import * as base from \"./base\"\npub fn a j: base.Job<ARG> -> Int = 1",
        "import { Wrapped } from \"./middle\"\npub fn a j: Wrapped<ARG> -> Int = 1",
        "import { Also } from \"./middle\"\npub fn a j: Also<ARG> -> Int = 1",
        "import { Same } from \"./middle\"\npub struct Mine<R> { run: Effect<Same<R>, Never, Int> }\npub fn a j: Mine<ARG> -> Int = 1",
        "import { Twice } from \"./middle\"\npub struct Mine<R> { run: Effect<Twice<R>, Never, Int> }\npub fn a j: Mine<ARG> -> Int = 1",
        "import { pass } from \"./base\"\npub fn a u: Unit -> Int = {\n  let f = pass<ARG>\n  1\n}",
        "import * as base from \"./base\"\npub fn a u: Unit -> Int = {\n  let f = base.pass<ARG>\n  1\n}",
        "import { Step, Stop } from \"./base\"\npub fn a j: Step<ARG> -> Int = 1",
        "import { Job } from \"./base\"\npub fn a j: Job<{}> -> Int = {\n  let f = j.swap<{}, ARG>\n  1\n}",
        "import * as base from \"./base\"\npub fn a j: base.Job<{}> -> Int = {\n  let f = j.swap<{}, ARG>\n  1\n}",
        "import { Body } from \"std/http\"\npub fn a j: Body<ARG, Never> -> Int = 1",
        "import { emptyBody } from \"std/http\"\npub fn a u: Unit -> Int = {\n  let f = emptyBody<ARG, Never>\n  1\n}",
    ] {
        for (argument, message_key, at) in [
            ("{ seed?: Int }", OPTIONAL, "seed"),
            ("Bool", NOT_RECORD, "Bool"),
        ] {
            assert_eq!(
                compile_modules(&source.replace("ARG", argument)),
                [(message_key.to_owned(), at.to_owned())],
                "{source}"
            );
        }
        assert_eq!(
            compile_modules(&source.replace("ARG", "{ seed: Int }")),
            [],
            "{source}"
        );
    }
    assert_eq!(
        compile_modules(
            "import { Pair } from \"./middle\"\npub fn a j: Pair<{ seed?: Int }, Int> -> Int = 1"
        ),
        []
    );
}
