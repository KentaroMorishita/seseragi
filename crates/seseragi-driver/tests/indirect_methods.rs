//! A method of a type whose module the source does not import.

use seseragi_driver::{compile_project, ProjectCompileError, ProjectModuleInput};
use seseragi_project::ModuleGraph;

const MODEL: &str = r#"
pub struct Holder { count: Int }
impl Holder {
  pub fn kind self: Holder -> Int = self.count
  fn hidden self: Holder -> Int = self.count
}
pub type Shape = | Circle Int | Dot
impl Shape {
  pub fn size self: Shape -> Int = match self { Circle n -> n; Dot -> 0 }
}
pub newtype Meters = Int
impl Meters {
  pub fn raw self: Meters -> Int = match self { Meters n -> n }
}
pub opaque struct Secret { value: Int }
impl Secret {
  pub fn reveal self: Secret -> Int = self.value
}
pub opaque type Token = | Token Int
impl Token {
  pub fn read self: Token -> Int = match self { Token n -> n }
  fn hidden self: Token -> Int = 0
}
pub fn holder -> Holder = Holder { count: 1 }
pub fn shape -> Shape = Circle 2
pub fn meters -> Meters = Meters 3
pub fn secret -> Secret = Secret { value: 4 }
pub fn token -> Token = Token 5
"#;

const FACADE: &str = r#"
import { Holder, Meters, Secret, Shape, Token, holder, meters, secret, shape, token } from "model"
pub fn madeHolder -> Holder = holder ()
pub fn madeShape -> Shape = shape ()
pub fn madeMeters -> Meters = meters ()
pub fn madeSecret -> Secret = secret ()
pub fn madeToken -> Token = token ()
"#;

const IMPORT: &str =
    "import { madeHolder, madeMeters, madeSecret, madeShape, madeToken } from \"facade\"\n";

/// Compiles `main` in a package that depends on the package of `FACADE` but
/// not on the package of `MODEL`.
fn compile(main: &str) -> Result<(), ProjectCompileError> {
    let modules = [
        ("model", "lib", MODEL, vec![]),
        ("facade", "lib", FACADE, vec!["model"]),
        ("app", "main", main, vec!["facade"]),
    ];
    let mut graph = ModuleGraph::new();
    let mut inputs = Vec::new();
    for (package, module, source, imports) in modules {
        let identity = format!("fixture/{package}@1.0.0::{module}");
        graph
            .add_module(
                identity.clone(),
                imports.into_iter().map(|target: &str| {
                    (target.to_owned(), format!("fixture/{target}@1.0.0::lib"))
                }),
            )
            .unwrap();
        inputs.push(
            ProjectModuleInput::new(
                format!("{package}/src/{module}.ssrg"),
                identity,
                source,
                format!("dist/{package}/{module}.js"),
            )
            .with_package_scope(format!("fixture/{package}@1.0.0")),
        );
    }
    compile_project(graph, inputs).map(|_| ())
}

#[test]
fn a_method_needs_no_import_of_the_module_that_declares_it() {
    for value in [
        "(madeHolder ()).kind",
        "(madeShape ()).size",
        "(madeMeters ()).raw",
        "(madeSecret ()).reveal",
        "(madeToken ()).read",
        "match madeToken () { value -> value.read }",
    ] {
        let main = format!("{IMPORT}pub effect fn main = println (show ({value}))\n");
        compile(&main).unwrap_or_else(|error| panic!("{main}\n{error:#?}"));
    }
}

#[test]
fn what_the_module_hides_stays_hidden() {
    for (value, code) in [
        ("(madeHolder ()).hidden", "SES-T0101"),
        ("(madeSecret ()).value", "SES-T0101"),
        (
            "match madeShape () { Circle n -> n; Dot -> 0 }",
            "SES-N0001",
        ),
        ("(madeToken ()).hidden", "SES-T0101"),
        ("match madeToken () { Token n -> n }", "SES-N0001"),
        ("(Token 1).read", "SES-N0001"),
        ("match madeMeters () { Meters n -> n }", "SES-N0001"),
        ("(Circle 1).size", "SES-N0001"),
        ("(Meters 1).raw", "SES-N0001"),
        ("(Secret { value: 1 }).reveal", "SES-N0001"),
        (
            "(\\value: Holder -> value.kind) (madeHolder ())",
            "SES-N0001",
        ),
    ] {
        let main = format!("{IMPORT}pub effect fn main = println (show ({value}))\n");
        let Err(ProjectCompileError::Diagnostics { modules }) = compile(&main) else {
            panic!("compiled, or failed without a diagnostic:\n{main}");
        };
        let codes = modules
            .iter()
            .flat_map(|module| &module.diagnostics.diagnostics)
            .map(|diagnostic| diagnostic.code.as_str())
            .collect::<Vec<_>>();
        assert!(codes.contains(&code), "{main}\n{codes:?}");
    }
}
