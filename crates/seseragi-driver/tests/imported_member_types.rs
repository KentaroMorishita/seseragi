use seseragi_driver::{compile_project, ProjectCompileError, ProjectModuleInput};
use seseragi_project::ModuleGraph;

const ALIASES: &str = r#"
pub alias Count = Int
alias Label = String
pub alias Tagged<A> = (A, Int)
pub type Entry deriving Show =
  | Plain Count
  | Pair (Count, Label)
  | Many (Array<Count>)
  | Marked (Tagged<String>)
pub newtype Total deriving Show = Count
pub let made: Entry = Plain 1
"#;

/// `Hidden` is private, but public declarations name it.
const PRIVATE: &str = r#"
pub struct Hidden deriving Show { value: Int }
alias Alias = Hidden
pub type Entry deriving Show = | Direct Hidden | Aliased Alias
pub newtype Wrapped deriving Show = Hidden
pub struct Holder deriving Show { held: Hidden }
pub fn read hidden: Hidden -> Int = hidden.value
pub let stored: Hidden -> Int = \hidden -> hidden.value
pub let one: Hidden = Hidden { value: 1 }
"#;

fn compile(model: &str, main: &str) -> Result<(), ProjectCompileError> {
    let mut graph = ModuleGraph::new();
    graph
        .add_module("fixture/model@1.0.0::lib".to_owned(), [])
        .unwrap();
    graph
        .add_module(
            "fixture/app@1.0.0::main".to_owned(),
            [("model".to_owned(), "fixture/model@1.0.0::lib".to_owned())],
        )
        .unwrap();
    compile_project(
        graph,
        [
            ProjectModuleInput::new(
                "model/src/lib.ssrg",
                "fixture/model@1.0.0::lib",
                model,
                "dist/model/lib.js",
            )
            .with_package_scope("fixture/model@1.0.0"),
            ProjectModuleInput::new(
                "app/src/main.ssrg",
                "fixture/app@1.0.0::main",
                main,
                "dist/app/main.js",
            )
            .with_package_scope("fixture/app@1.0.0"),
        ],
    )
    .map(|_| ())
}

fn accepts(model: &str, main: &str) {
    compile(model, main).unwrap_or_else(|error| panic!("{main}\n{error:#?}"));
}

fn rejects(model: &str, main: &str) {
    let error = compile(model, main)
        .err()
        .unwrap_or_else(|| panic!("compiled:\n{main}"));
    assert!(
        matches!(&error, ProjectCompileError::Diagnostics { modules }
            if modules.iter().any(|module| module.diagnostics.diagnostics.iter()
                .any(|diagnostic| diagnostic.code == "SES-T0101"))),
        "{main}\n{error:#?}"
    );
}

#[test]
fn aliases_in_constructor_payloads_mean_their_target_in_another_package() {
    const IMPORT: &str =
        "import { Entry, Plain, Pair, Many, Marked, Total, made } from \"model\"\n";
    for value in [
        "Plain 1",
        "Pair (1, \"a\")",
        "Many [1, 2]",
        "Marked (\"a\", 1)",
        "Total 1",
        "match made { Plain n -> n + 1; _ -> 0 }",
        "match Total 1 { Total n -> n + 1 }",
    ] {
        accepts(
            ALIASES,
            &format!("{IMPORT}pub effect fn main = println (show ({value}))\n"),
        );
    }
    for value in [
        "Plain \"a\"",
        "Pair (1, 2)",
        "Many [\"a\"]",
        "Marked (1, 1)",
        "Total True",
    ] {
        rejects(
            ALIASES,
            &format!("{IMPORT}pub effect fn main = println (show ({value}))\n"),
        );
    }
}

#[test]
fn an_alias_keeps_its_builtin_target_beside_a_parameter_of_the_same_name() {
    const IMPORT: &str = "import { Entry, Plain } from \"model\"\n";
    accepts(
        ALIASES,
        &format!("{IMPORT}fn over<Int> x: Int -> (Int, Entry) = (x, Plain 1)\n"),
    );
    rejects(
        ALIASES,
        &format!("{IMPORT}fn over<Int> x: Int -> Entry = Plain x\n"),
    );
}

#[test]
fn private_types_in_public_declarations_keep_their_owner() {
    const IMPORT: &str =
        "import { Direct, Aliased, Wrapped, Holder, read, stored, one } from \"model\"\n";
    const LOCAL: &str = "struct Hidden deriving Show { text: String }\n";
    let uses = |value: &str| {
        [
            format!("Direct {value}"),
            format!("Aliased {value}"),
            format!("Wrapped {value}"),
            format!("Holder {{ held: {value} }}"),
            format!("read {value}"),
            format!("stored {value}"),
        ]
    };
    for local in ["", LOCAL] {
        for value in uses("one") {
            accepts(
                PRIVATE,
                &format!("{IMPORT}{local}pub effect fn main = println (show ({value}))\n"),
            );
        }
    }
    for value in uses("(Hidden { text: \"a\" })") {
        rejects(
            PRIVATE,
            &format!("{IMPORT}{LOCAL}pub effect fn main = println (show ({value}))\n"),
        );
    }
}

const UNITS: &str = r#"
pub alias Count = Int
pub newtype Meters = Int
"#;

/// The method signatures name aliases that `lib` imports from `units`.
const METHODS: &str = r#"
import { Count, Meters } from "./units"
pub struct U { n: Count }
impl U {
  pub fn twice self: U -> Count = self.n * 2
  pub fn add self: U -> m: Count -> Count = self.n + m
  pub fn pair self: U -> (Count, Count) = (self.n, self.n)
  pub fn pick<A> self: U -> value: A -> (Count, A) = (self.n, value)
  pub fn meters self: U -> Meters = Meters self.n
}
"#;

const FACADE: &str = "pub import { U } from \"./lib\"\n";

fn compile_methods(from: &str, main: &str) -> Result<(), ProjectCompileError> {
    const UNITS_ID: &str = "fixture/model@1.0.0::units";
    const LIB_ID: &str = "fixture/model@1.0.0::lib";
    const FACADE_ID: &str = "fixture/model@1.0.0::facade";
    const MAIN_ID: &str = "fixture/app@1.0.0::main";
    let mut graph = ModuleGraph::new();
    graph.add_module(UNITS_ID.to_owned(), []).unwrap();
    graph
        .add_module(
            LIB_ID.to_owned(),
            [("./units".to_owned(), UNITS_ID.to_owned())],
        )
        .unwrap();
    graph
        .add_module(
            FACADE_ID.to_owned(),
            [("./lib".to_owned(), LIB_ID.to_owned())],
        )
        .unwrap();
    graph
        .add_module(
            MAIN_ID.to_owned(),
            [(
                from.to_owned(),
                if from == "lib" { LIB_ID } else { FACADE_ID }.to_owned(),
            )],
        )
        .unwrap();
    let model = |name: &str, source: &str| {
        let id = format!("fixture/model@1.0.0::{name}");
        ProjectModuleInput::new(
            format!("model/src/{name}.ssrg"),
            id,
            source,
            format!("dist/model/{name}.js"),
        )
        .with_package_scope("fixture/model@1.0.0")
    };
    compile_project(
        graph,
        [
            model("units", UNITS),
            model("lib", METHODS),
            model("facade", FACADE),
            ProjectModuleInput::new("app/src/main.ssrg", MAIN_ID, main, "dist/app/main.js")
                .with_package_scope("fixture/app@1.0.0"),
        ],
    )
    .map(|_| ())
}

#[test]
fn aliases_in_inherent_method_signatures_mean_their_target_in_another_package() {
    for from in ["lib", "facade"] {
        let program = |body: &str| {
            format!(
                "import {{ U }} from \"{from}\"\n\
                 pub effect fn main = do {{\n  let u = U {{ n: 4 }}\n  {body}\n}}\n"
            )
        };
        for body in [
            "let t: Int = u.twice\n  println (show t)",
            "println (show (u.twice))",
            "println (show (u.add 1 + 1))",
            "println (show (match u.pair { (a, b) -> a + b }))",
            "println (show (match u.pick \"a\" { (n, s) -> n + 1 }))",
        ] {
            let main = program(body);
            compile_methods(from, &main).unwrap_or_else(|error| panic!("{main}\n{error:#?}"));
        }
        for body in [
            "let t: String = u.twice\n  println t",
            "println (show (u.add \"a\"))",
            "let t: Int = u.meters\n  println (show t)",
        ] {
            let main = program(body);
            let error = compile_methods(from, &main)
                .err()
                .unwrap_or_else(|| panic!("compiled:\n{main}"));
            assert!(
                matches!(&error, ProjectCompileError::Diagnostics { modules }
                    if modules.iter().any(|module| module.diagnostics.diagnostics.iter()
                        .any(|diagnostic| diagnostic.code == "SES-T0101"))),
                "{main}\n{error:#?}"
            );
        }
    }
}

/// Public traits whose method signatures name the private `Hidden`, directly,
/// through a private alias, inside another type, or as the result.
const PRIVATE_TRAITS: &str = r#"
pub struct Hidden deriving Show { value: Int }
alias Alias = Hidden
pub trait Direct<A> { fn direct a: A -> hidden: Hidden -> Int }
pub trait Aliased<A> { fn aliased a: A -> hidden: Alias -> Int }
pub trait Nested<A> { fn nested a: A -> hidden: Maybe<Hidden> -> Int }
pub trait Made<A> { fn made a: A -> Hidden }
instance Direct<Int> { fn direct a: Int -> hidden: Hidden -> Int = a + hidden.value }
instance Aliased<Int> { fn aliased a: Int -> hidden: Alias -> Int = a + hidden.value }
instance Nested<Int> {
  fn nested a: Int -> hidden: Maybe<Hidden> -> Int = match hidden { Just h -> a + h.value; Nothing -> a }
}
instance Made<Int> { fn made a: Int -> Hidden = Hidden { value: a } }
pub fn useDirect<A> a: A -> Int where Direct<A> = direct a (Hidden { value: 1 })
pub fn useAliased<A> a: A -> Int where Aliased<A> = aliased a (Hidden { value: 1 })
pub fn useNested<A> a: A -> Int where Nested<A> = nested a (Just (Hidden { value: 1 }))
pub fn useMade<A> a: A -> Int where Made<A> = (made a).value
"#;

#[test]
fn private_types_in_public_trait_methods_keep_their_owner() {
    const IMPORT: &str = "import { Direct, Aliased, Nested, Made, useDirect, useAliased, useNested, useMade } from \"model\"\n";
    const LOCAL: &str = "struct Hidden { text: String }\nalias Alias = Hidden\ntype Dog = | Dog\n";
    for local in ["", LOCAL] {
        accepts(
            PRIVATE_TRAITS,
            &format!(
                "{IMPORT}{local}pub effect fn main = println (show (useDirect 1 + useAliased 1 + useNested 1 + useMade 1))\n"
            ),
        );
    }
    for instance in [
        "instance Direct<Dog> { fn direct a: Dog -> hidden: Hidden -> Int = 0 }",
        "instance Aliased<Dog> { fn aliased a: Dog -> hidden: Alias -> Int = 0 }",
        "instance Nested<Dog> { fn nested a: Dog -> hidden: Maybe<Hidden> -> Int = 0 }",
        "instance Made<Dog> { fn made a: Dog -> Hidden = Hidden { text: \"a\" } }",
    ] {
        rejects(
            PRIVATE_TRAITS,
            &format!("{IMPORT}{LOCAL}{instance}\npub effect fn main = println \"x\"\n"),
        );
    }
}

/// Public traits whose method constraints name the public alias `Shown` and
/// the private `Hidden`, directly, through a private alias, or inside another
/// type.
const CONSTRAINED_TRAITS: &str = r#"
pub alias Shown<A> = Maybe<A>
pub struct Hidden deriving Show { value: Int }
alias Alias = Hidden
pub trait Public<T> { fn public<A> tag: T -> value: Maybe<A> -> String where Show<Shown<A>> }
pub trait Direct<T> { fn direct tag: T -> String where Show<Hidden> }
pub trait Aliased<T> { fn aliased tag: T -> String where Show<Alias> }
pub trait Nested<T> { fn nested tag: T -> String where Show<Maybe<Hidden>> }
"#;

#[test]
fn types_in_public_trait_method_constraints_keep_their_owner() {
    const IMPORT: &str = "import { Public, Direct, Aliased, Nested } from \"model\"\n";
    const LOCAL: &str =
        "struct Hidden deriving Show { text: String }\nalias Alias = Hidden\ntype Tag = | Tag\n";
    const MAIN: &str = "\npub effect fn main = println \"ok\"\n";
    let public = |constraint: &str| {
        format!(
            "instance Public<Tag> {{ fn public<A> tag: Tag -> value: Maybe<A> -> String where {constraint} = show value }}"
        )
    };
    for import in [
        IMPORT.to_owned(),
        format!("{IMPORT}import {{ Shown }} from \"model\"\n"),
    ] {
        accepts(
            CONSTRAINED_TRAITS,
            &format!("{import}{LOCAL}{}{MAIN}", public("Show<Maybe<A>>")),
        );
        for constraint in ["Show<Array<A>>", "Show<A>", "Eq<Maybe<A>>"] {
            rejects(
                CONSTRAINED_TRAITS,
                &format!("{import}{LOCAL}{}{MAIN}", public(constraint)),
            );
        }
    }
    // An alias of the importing module with the same name is another type.
    rejects(
        CONSTRAINED_TRAITS,
        &format!(
            "{IMPORT}{LOCAL}alias Shown<A> = Array<A>\n{}{MAIN}",
            public("Show<Shown<A>>")
        ),
    );
    for instance in [
        "instance Direct<Tag> { fn direct tag: Tag -> String where Show<Hidden> = \"a\" }",
        "instance Aliased<Tag> { fn aliased tag: Tag -> String where Show<Alias> = \"a\" }",
        "instance Nested<Tag> { fn nested tag: Tag -> String where Show<Maybe<Hidden>> = \"a\" }",
    ] {
        rejects(
            CONSTRAINED_TRAITS,
            &format!("{IMPORT}{LOCAL}{instance}\npub effect fn main = println \"x\"\n"),
        );
    }
}

/// The types that a field or a method mentions need no name in the module that
/// reads them, in another package as well.
#[test]
fn types_of_imported_fields_and_methods_need_no_import() {
    const SHOP: &str = r#"
pub type Item deriving Show, Eq = | Apple | Pear
pub struct Crate deriving Show { item: Item }
pub struct Basket { top: Item, crate: Crate, many: Array<Item> }
pub struct Box<A> { value: A, label: Item }
impl Basket {
  pub fn first self: Basket -> Item = self.top
}
pub fn basket -> Basket =
  Basket { top: Apple, crate: Crate { item: Pear }, many: [Apple] }
pub fn box -> Box<Int> = Box { value: 1, label: Pear }
"#;
    for expression in [
        "(basket ()).top",
        "(basket ()).crate",
        "(basket ()).crate.item",
        "(basket ()).many",
        "(basket ()).first",
        "(box ()).label",
    ] {
        accepts(
            SHOP,
            &format!(
                "import {{ basket, box }} from \"model\"\n\npub effect fn main = println (show ({expression}))\n"
            ),
        );
    }
    accepts(
        SHOP,
        "import * as shop from \"model\"\n\npub effect fn main = println (show (shop.basket ()).top)\n",
    );
    // A field keeps its own type beside a local type of the same name.
    accepts(
        SHOP,
        "import { basket } from \"model\"\n\nstruct Item { count: Int }\n\npub effect fn main = {\n  let item = Item { count: 1 }\n  println `${show item.count} ${show (basket ()).top}`\n}\n",
    );
    rejects(
        SHOP,
        "import { basket } from \"model\"\n\ntype Item = | Apple\n\nlet top: Item = (basket ()).top\n\npub effect fn main = println \"x\"\n",
    );
}
