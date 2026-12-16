//! Two modules can export types of the same name. The name that a module writes
//! is the type it imports or declares, not one that an imported value mentions.

use seseragi_driver::{compile_project, ProjectCompileError, ProjectModuleInput};
use seseragi_project::ModuleGraph;

const MAIN: &str = "fixture/app@1.0.0::main";
const SHOP: &str = "fixture/app@1.0.0::shop";
const FARM: &str = "fixture/app@1.0.0::farm";

const SHOP_ITEM: &str =
    "pub type Item deriving Show = | Apple | Pear\npub fn pick -> Item = Apple\n";
const FARM_ITEM: &str = "pub type Item deriving Show = | Cow | Pig\npub fn herd -> Item = Cow\n";

fn check(shop: &str, farm: &str, main: &str) -> Result<(), Box<ProjectCompileError>> {
    let mut graph = ModuleGraph::new();
    graph.add_module(SHOP.to_owned(), []).unwrap();
    graph.add_module(FARM.to_owned(), []).unwrap();
    graph
        .add_module(
            MAIN.to_owned(),
            [("./shop", SHOP), ("./farm", FARM)]
                .into_iter()
                .filter(|(specifier, _)| main.contains(&format!("from \"{specifier}\"")))
                .map(|(specifier, module)| (specifier.to_owned(), module.to_owned())),
        )
        .unwrap();
    let module = |name: &str, identity: &str, source: &str| {
        ProjectModuleInput::new(
            format!("src/{name}.ssrg"),
            identity,
            source,
            format!("dist/{name}.js"),
        )
        .with_package_scope("fixture/app@1.0.0")
    };
    compile_project(
        graph,
        [
            module("shop", SHOP, shop),
            module("farm", FARM, farm),
            module("main", MAIN, main),
        ],
    )
    .map(|_| ())
    .map_err(Box::new)
}

#[track_caller]
fn assert_accepted(main: &str) {
    if let Err(error) = check(SHOP_ITEM, FARM_ITEM, main) {
        panic!("{main}\n{error:#?}");
    }
}

#[track_caller]
fn assert_rejected(shop: &str, farm: &str, main: &str, code: &str) {
    let Err(error) = check(shop, farm, main) else {
        panic!("accepted:\n{main}");
    };
    let error = format!("{error:?}");
    assert!(error.contains(code), "{main}\n{error}");
}

#[test]
fn an_annotation_keeps_the_instances_of_the_imported_type() {
    for imports in [
        "import { Item, pick } from \"./shop\"\nimport { herd } from \"./farm\"\n",
        "import { herd } from \"./farm\"\nimport { Item, pick } from \"./shop\"\n",
    ] {
        assert_accepted(&format!(
            "{imports}fn label item: Item -> String = show item\npub fn both -> String = label (pick ()) + show (herd ())\n"
        ));
    }
}

#[test]
fn a_local_struct_is_not_an_imported_type_of_the_same_name() {
    assert_accepted(
        "import { pick } from \"./shop\"\nstruct Item deriving Show { count: Int }\nfn make count: Int -> Item = Item { count: count }\npub fn both -> String = show (pick ()) + show (Item { count: 1 }) + show (make 2).count\n",
    );
}

#[test]
fn an_instance_of_another_type_of_the_same_name_is_not_used() {
    assert_rejected(
        "pub type Item = | Apple | Pear\npub fn pick -> Item = Apple\n",
        FARM_ITEM,
        "import { Item, pick } from \"./shop\"\nimport { herd } from \"./farm\"\nfn label item: Item -> String = show item\npub fn both -> String = label (pick ()) + show (herd ())\n",
        "SES-T0201",
    );
    assert_rejected(
        SHOP_ITEM,
        FARM_ITEM,
        "import { pick } from \"./shop\"\nstruct Item { count: Int }\npub fn both -> String = show (pick ()) + show (Item { count: 1 })\n",
        "SES-T0201",
    );
}

#[test]
fn types_of_the_same_name_do_not_mix() {
    let imports = "import { Item, pick } from \"./shop\"\nimport { herd } from \"./farm\"\n";
    for body in [
        "pub fn other -> Item = herd ()\n",
        "pub fn other -> Array<Item> = [pick (), herd ()]\n",
        "fn keep item: Item -> Item = item\npub fn other -> Item = keep (herd ())\n",
    ] {
        assert_rejected(
            SHOP_ITEM,
            FARM_ITEM,
            &format!("{imports}{body}"),
            "SES-T0101",
        );
    }
    assert_rejected(
        SHOP_ITEM,
        FARM_ITEM,
        "import { pick } from \"./shop\"\nstruct Item { count: Int }\npub fn other -> Item = pick ()\n",
        "SES-T0101",
    );
}

/// The result of a call has only its type to go by. The local struct was taken
/// for the sum type of the same name that the import mentions.
#[test]
fn a_call_result_is_not_taken_for_an_imported_type_of_the_same_name() {
    let shop = "pub type Item deriving Show = | Apple | Pear\npub struct Basket { top: Item }\npub type Wrap = | Wrap Item\npub fn pick -> Item = Apple\npub fn eat item: Item -> String = show item\n";
    for (import, value) in [
        ("Basket", "Basket { top: make () }"),
        ("Wrap", "Wrap (make ())"),
        ("pick", "[pick (), make ()]"),
        ("eat", "eat (make ())"),
    ] {
        assert_rejected(
            shop,
            FARM_ITEM,
            &format!(
                "import {{ {import} }} from \"./shop\"\nstruct Item {{ count: Int }}\nfn make u: Unit -> Item = Item {{ count: 1 }}\npub effect fn main = {{\n  let value = {value}\n  succeed ()\n}}\n"
            ),
            "SES-T0101",
        );
    }
}
