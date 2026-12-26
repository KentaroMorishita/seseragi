use super::{analyze_project_recovering, analyze_project_reusing, AnalysisCache};
use crate::ProjectModuleInput;
use seseragi_project::ModuleGraph;
use seseragi_semantics::AnalysisDocument;
use std::collections::BTreeMap;
use std::sync::Arc;

const BASE: &str = "pub struct Item { size: Int }\npub fn make size: Int -> Item = Item { size: size }\nfn hidden -> Int = 1\n";
const MIDDLE: &str =
    "import { Item, make } from \"base\"\npub fn first size: Int -> Item = make size\n";
const TOP: &str = "import { first } from \"middle\"\npub fn total -> Int = (first 1).size\n";
const OTHER: &str = "pub let label: String = \"a\"\n";

/// A project whose modules import each other by module name.
struct Project {
    sources: BTreeMap<&'static str, String>,
    scopes: BTreeMap<&'static str, &'static str>,
    cache: AnalysisCache,
    last: BTreeMap<String, Arc<AnalysisDocument>>,
}

impl Project {
    fn new() -> Self {
        let sources = [
            ("base", BASE),
            ("middle", MIDDLE),
            ("top", TOP),
            ("other", OTHER),
        ];
        let mut project = Self {
            sources: sources
                .map(|(name, source)| (name, source.to_owned()))
                .into(),
            scopes: BTreeMap::new(),
            cache: AnalysisCache::default(),
            last: BTreeMap::new(),
        };
        assert_eq!(project.analyze(), ["base", "middle", "other", "top"]);
        project
    }

    fn edit(&mut self, module: &'static str, source: &str) -> Vec<String> {
        self.sources.insert(module, source.to_owned());
        self.analyze()
    }

    /// Checks the result against an analysis from nothing, and returns the
    /// modules that were analyzed again.
    fn analyze(&mut self) -> Vec<String> {
        let mut graph = ModuleGraph::new();
        for (name, source) in &self.sources {
            let imports = self
                .sources
                .keys()
                .filter(|other| source.contains(&format!("from \"{other}\"")))
                .map(|other| ((*other).to_owned(), (*other).to_owned()));
            graph
                .add_module((*name).to_owned(), imports.collect::<Vec<_>>())
                .unwrap();
        }
        let inputs = self
            .sources
            .iter()
            .map(|(name, source)| {
                ProjectModuleInput::new(format!("{name}.ssrg"), *name, source, format!("{name}.js"))
                    .with_package_scope(self.scopes.get(name).copied().unwrap_or("root"))
            })
            .collect::<Vec<_>>();
        let fresh = analyze_project_recovering(graph.clone(), inputs.clone())
            .unwrap()
            .documents;
        let reused = analyze_project_reusing(graph, inputs, &mut self.cache).unwrap();
        assert_eq!(
            fresh.keys().collect::<Vec<_>>(),
            reused.keys().collect::<Vec<_>>()
        );
        for (module, document) in &fresh {
            assert_eq!(document, &*reused[module], "{module}");
        }
        let analyzed = reused
            .iter()
            .filter(|(module, document)| {
                !self
                    .last
                    .get(*module)
                    .is_some_and(|last| Arc::ptr_eq(last, document))
            })
            .map(|(module, _)| module.clone())
            .collect();
        self.last = reused;
        analyzed
    }

    fn errors(&self, module: &str) -> usize {
        self.last[module].diagnostics.diagnostics.len()
    }
}

#[test]
fn only_what_a_change_reaches_is_analyzed_again() {
    let mut project = Project::new();
    assert!(project.analyze().is_empty());
    assert_eq!(project.edit("top", &format!("{TOP}\n")), ["top"]);
    assert_eq!(project.edit("other", "pub let label: Int = 1\n"), ["other"]);
    // A private body does not change what the module offers.
    let body = BASE.replace("Int = 1", "Int = 2");
    assert_eq!(project.edit("base", &body), ["base"]);
    // `top` does not import `base`, but uses the type of its field.
    let field = BASE.replace("size: Int }", "size: String }");
    let field = field.replace("size: Int ->", "size: String ->");
    let field = field.as_str();
    assert!(project.edit("base", field).contains(&"top".to_owned()));
    assert!(project.errors("middle") > 0);
    project.edit("base", BASE);
    assert_eq!((project.errors("middle"), project.errors("top")), (0, 0));
}

#[test]
fn a_series_of_edits_ends_where_a_new_analysis_does() {
    let mut project = Project::new();
    let edits: &[(&'static str, &str)] = &[
        // Syntax errors, in a module that others use and in one that none does.
        ("base", "pub struct Item { size: Int }\npub fn make size: Int ->\n"),
        ("top", "import { first } from \"middle\"\nlet = \n"),
        ("base", BASE),
        ("top", TOP),
        // A name that goes away, or that is no longer public, and comes back.
        ("base", "pub struct Item { size: Int }\n"),
        ("other", "pub let label: String = 1\n"),
        ("base", "pub struct Item { size: Int }\nfn make size: Int -> Item = Item { size: size }\n"),
        ("base", BASE),
        // An import that does not resolve, below a module that did not change.
        ("middle", "import { none } from \"nowhere\"\nimport { Item, make } from \"base\"\npub fn first size: Int -> Item = make size\n"),
        ("top", "import { first } from \"middle\"\npub fn total -> Int = (first 2).size\n"),
        ("middle", MIDDLE),
        // Dependencies that appear and disappear.
        ("other", "import { make } from \"base\"\npub let size: Int = (make 3).size\n"),
        ("middle", "import { size } from \"other\"\nimport { Item, make } from \"base\"\npub fn first by: Int -> Item = make (by + size)\n"),
        ("other", OTHER),
        ("middle", MIDDLE),
        // A new instance and a deprecation, both seen through `middle`.
        ("base", "pub struct Item { size: Int } deriving Eq, Show\npub fn make size: Int -> Item = Item { size: size }\n"),
        ("top", "import { first } from \"middle\"\npub fn same -> Bool = first 1 == first 2\n"),
        ("base", BASE),
        ("middle", "import { Item, make } from \"base\"\npub deprecated \"Use make\" since \"0.1.0\"\nfn first size: Int -> Item = make size\n"),
        ("base", "// moved\n\npub struct Item { size: Int }\npub fn make size: Int -> Item = Item { size: size }\n"),
    ];
    for (module, source) in edits {
        project.edit(module, source);
        assert!(project.analyze().is_empty(), "{module}: {source}");
    }
    // Another package sees only the public names.
    project.scopes.insert("base", "vendor");
    project.analyze();
    project.scopes.clear();
    project.analyze();
    // A module that is no longer part of the project.
    project.sources.remove("top");
    project.analyze();
    project.edit("top", TOP);
}
