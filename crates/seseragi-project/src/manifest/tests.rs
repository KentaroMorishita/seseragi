use super::{parse_manifest, ManifestDependency, ManifestError, RunSeed};
use semver::Version;

#[test]
fn program_wasm_selection_is_explicit_canonical_and_portable() {
    let header = "[package]\nname='fixture/programs'\nversion='0.0.0'\nlanguage='^0.1.0'\n";
    let source =
        format!("{header}[web.programs.calc]\nmodule='compute/main'\nexports=['label', 'ready']\n");
    let web = parse_manifest(&source).unwrap().web.unwrap();
    assert_eq!(web.programs["calc"].module.as_str(), "compute/main");
    assert_eq!(web.programs["calc"].exports, ["label", "ready"]);
    for (name, module, exports) in [
        ("../escape", "calc", "['label']"),
        ("con", "calc", "['label']"),
        ("com1", "calc", "['label']"),
        ("Upper", "calc", "['label']"),
        ("calc", "../compute", "['label']"),
        ("calc", "compute", "[]"),
        ("calc", "compute", "['label', 'label']"),
    ] {
        let source =
            format!("{header}[web.programs.'{name}']\nmodule='{module}'\nexports={exports}\n");
        let error = parse_manifest(&source).unwrap_err();
        assert_eq!(error.code(), "SES-K0101");
    }
    assert!(parse_manifest(&format!("{source}output='../other'\n")).is_err());
}

#[test]
fn wasm_run_target_selects_entry_exports_without_process_policy() {
    let header = "[package]\nname='fixture/library'\nversion='0.0.0'\nlanguage='^0.1.0'\n";
    let run = parse_manifest(&format!(
        "{header}[run]\nentry='calculation'\ntarget='wasm'\nexports=['label', 'sameText=same<String>']\n"
    ))
    .unwrap()
    .run
    .unwrap();
    assert_eq!(run.entry.as_str(), "calculation");
    assert_eq!(run.target.unwrap().as_str(), "wasm");
    assert_eq!(run.exports, ["label", "sameText=same<String>"]);
    // Other targets keep the selection for an invocation-level `--target wasm`.
    let process =
        parse_manifest(&format!("{header}[run]\nentry='main'\nexports=['label']\n")).unwrap();
    assert_eq!(process.run.unwrap().exports, ["label"]);
    for (run, expected) in [
        (
            "target='wasm'\n",
            "the wasm target needs nonempty run.exports",
        ),
        (
            "exports=[]\n",
            "select nonempty, distinct public function names",
        ),
        (
            "exports=['label', 'label']\n",
            "select nonempty, distinct public function names",
        ),
        ("exports=['1label']\n", "run: exports:"),
        (
            "target='wasm'\nexports=['label']\nsignal_mode='cancel'\n",
            "the wasm target has no signal_mode",
        ),
        (
            "target='wasm'\nexports=['label']\nhash_seed=1\n",
            "the wasm target has no signal_mode",
        ),
        (
            "target='wasm'\nexports=['label']\nrandom_seed='entropy'\n",
            "the wasm target has no signal_mode",
        ),
        (
            "target='wasm'\nexports=['label']\nshutdown_grace_ms=0\n",
            "the wasm target has no signal_mode",
        ),
    ] {
        let error =
            parse_manifest(&format!("{header}[run]\nentry='calculation'\n{run}")).unwrap_err();
        assert_eq!(error.code(), "SES-K0101");
        assert!(error.to_string().contains(expected), "{run}: {error}");
    }
}

#[test]
fn parses_executable_manifest_with_canonical_defaults() {
    let manifest = parse_manifest(include_str!(
        "../../../../examples/spec/fixtures/projects/modules-reexport-run/seseragi.toml"
    ))
    .unwrap();

    assert_eq!(
        manifest.package.name.as_str(),
        "fixture/modules-reexport-run"
    );
    assert_eq!(manifest.package.version, Version::new(0, 0, 0));
    assert_eq!(manifest.package.language.as_str(), ">=0.1.0 <0.2.0");
    assert_eq!(manifest.layout.source.as_str(), "src");
    assert_eq!(manifest.layout.generated.as_str(), ".seseragi/generated");
    assert_eq!(manifest.exports["."].as_str(), "facade");
    let run = manifest.run.expect("run table");
    assert_eq!(run.entry.as_str(), "main");
    assert_eq!(run.target.unwrap().as_str(), "process");
    assert_eq!(run.shutdown_grace_ms, Some(10_000));
    assert_eq!(run.hash_seed, RunSeed::Entropy);
}

#[test]
fn rejects_unknown_core_tables_at_the_toml_range() {
    let source = include_str!(
        "../../../../examples/spec/fixtures/projects/package-invalid-manifest/seseragi.toml"
    );
    let error = parse_manifest(source).unwrap_err();

    assert_eq!(error.code(), "SES-K0101");
    let range = error.range().expect("TOML decoder provides a source range");
    assert_eq!(&source[range], "[compiler]");
}

#[test]
fn rejects_overlapping_layout_roots() {
    let error = parse_manifest(
        "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[layout]\nsource = \"src\"\ntests = \"src/tests\"\n",
    )
    .unwrap_err();

    assert_eq!(
        error,
        ManifestError::OverlappingLayoutRoots {
            left: "layout.source",
            right: "layout.tests"
        }
    );
}

#[test]
fn web_rejects_explicit_process_signal_settings_only() {
    let header =
        "[package]\nname='demo'\nversion='1.0.0'\nlanguage='>=0.1.0'\n[run]\nentry='main'\n";
    parse_manifest(&format!("{header}target='web'\n")).unwrap();
    for (key, value) in [
        ("signal_mode", "'forward'"),
        ("signal_mode", "'cancel'"),
        ("shutdown_grace_ms", "0"),
        ("shutdown_grace_ms", "10000"),
    ] {
        let source = |target: &str| format!("{header}target='{target}'\n{key}={value}\n");
        let error = parse_manifest(&source("web")).unwrap_err();
        assert_eq!(error, ManifestError::WebSignalSetting(key));
        parse_manifest(&source("process")).unwrap();
    }
}

#[test]
fn rejects_noncanonical_entry_target_and_run_policy() {
    for (run, expected) in [
        ("entry = \"main.ssrg\"\n", "invalid run entry `main.ssrg`"),
        (
            "entry = \"main\"\ntarget = \"Node\"\n",
            "invalid target id `Node`",
        ),
        (
            "entry = \"main\"\nsignal_mode = \"forward\"\nshutdown_grace_ms = 1\n",
            "run.shutdown_grace_ms is only valid",
        ),
    ] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"~0.1.0\"\n\n[run]\n{run}"
        );
        let error = parse_manifest(&source).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn parses_path_dependencies_without_assigning_resolved_identity() {
    let manifest = parse_manifest(include_str!(
        "../../../../examples/spec/fixtures/projects/package-path-dependency/seseragi.toml"
    ))
    .unwrap();

    assert_eq!(manifest.dependencies.len(), 1);
    let (key, dependency) = manifest.dependencies.first_key_value().unwrap();
    assert_eq!(key.as_str(), "math");
    assert!(matches!(
        dependency,
        ManifestDependency::Path { package, path }
            if package.as_str() == "fixture/math" && path.as_str() == "vendor/math"
    ));
    assert!(manifest.deferred.foreign.is_none());
    assert!(manifest.test.is_none());
    assert!(manifest.benchmark.is_none());
    assert!(manifest.deferred.tool.is_none());
}

#[test]
fn parses_foreign_typescript_host_inputs_as_package_relative_files() {
    let manifest = parse_manifest(
        "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[foreign.typescript]\nresolver = \"node\"\nmanifest = \"host/package.json\"\nlockfile = \"host/bun.lock\"\nbindings = \"host/seseragi.bindings.toml\"\n",
    )
    .unwrap();
    let foreign = manifest.foreign_typescript.expect("foreign TypeScript");
    assert_eq!(foreign.resolver.as_str(), "node");
    assert_eq!(foreign.manifest.as_str(), "host/package.json");
    assert_eq!(foreign.lockfile.as_str(), "host/bun.lock");
    assert_eq!(
        foreign.bindings.expect("bindings").as_str(),
        "host/seseragi.bindings.toml"
    );
}

#[test]
fn rejects_unsupported_foreign_resolvers_and_escaping_host_paths() {
    for (setting, expected) in [
        (
            "resolver = \"deno\"\nmanifest = \"package.json\"\nlockfile = \"deno.lock\"",
            "unsupported foreign TypeScript resolver",
        ),
        (
            "resolver = \"node\"\nmanifest = \"../package.json\"\nlockfile = \"bun.lock\"",
            "not a package-relative file",
        ),
    ] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[foreign.typescript]\n{setting}\n"
        );
        let error = parse_manifest(&source).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn parses_the_native_bridge_crate_of_foreign_blocks() {
    let manifest = parse_manifest(
        "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[foreign.native]\ncrate = \"native/bridge\"\n\n[foreign.native.modules]\n\"./host.mjs\" = \"host\"\n\"node:path\" = \"path_bridge\"\n",
    )
    .unwrap();
    assert!(manifest.foreign_typescript.is_none());
    let native = manifest.foreign_native.expect("foreign native");
    assert_eq!(native.crate_path.as_str(), "native/bridge");
    assert_eq!(
        native.modules.into_iter().collect::<Vec<_>>(),
        [
            ("./host.mjs".to_owned(), "host".to_owned()),
            ("node:path".to_owned(), "path_bridge".to_owned()),
        ]
    );
}

#[test]
fn rejects_escaping_bridge_crates_and_non_rust_bridge_functions() {
    for (setting, expected) in [
        (
            "crate = \"../bridge\"",
            "foreign.native.crate is not a package-relative file",
        ),
        (
            "crate = \"native\"\nmodules = { \"./host.mjs\" = \"host-bridge\" }",
            "`host-bridge` for \"./host.mjs\" is not a Rust function name",
        ),
        (
            "crate = \"native\"\nmodules = { \"./host.mjs\" = \"fn\" }",
            "`fn` for \"./host.mjs\" is not a Rust function name",
        ),
        (
            "crate = \"native\"\nmodules = { \"\" = \"host\" }",
            "a module specifier is empty",
        ),
        ("crate = \"native\"\nbridges = \"x\"", "unknown field"),
    ] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[foreign.native]\n{setting}\n"
        );
        let error = parse_manifest(&source).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn parses_test_settings_and_rejects_non_positive_limits() {
    let manifest = parse_manifest(
        "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[test]\ntarget = \"node\"\njobs = 4\ntimeout_ms = 250\ncleanup_grace_ms = 10\nseed = -7\n",
    )
    .unwrap();
    let test = manifest.test.expect("test table");
    assert_eq!(test.target.unwrap().as_str(), "node");
    assert_eq!(test.jobs, 4);
    assert_eq!(test.timeout_ms, 250);
    assert_eq!(test.cleanup_grace_ms, 10);
    assert_eq!(test.seed, -7);

    for setting in ["jobs = 0", "timeout_ms = 0"] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[test]\n{setting}\n"
        );
        assert!(matches!(
            parse_manifest(&source),
            Err(ManifestError::InvalidTestSetting(_))
        ));
    }
}

#[test]
fn parses_short_and_aliased_registry_dependencies() {
    let manifest = parse_manifest(
        "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[dependencies]\n\"acme/json\" = \"~1.4.2\"\nhttp = { package = \"acme/http\", version = \"^2.1.0\" }\n",
    )
    .unwrap();

    assert!(matches!(
        manifest.dependencies.get("acme/json").unwrap(),
        ManifestDependency::Registry { package, version }
            if package.as_str() == "acme/json" && version.as_str() == "~1.4.2"
    ));
    assert!(matches!(
        manifest.dependencies.get("http").unwrap(),
        ManifestDependency::Registry { package, version }
            if package.as_str() == "acme/http" && version.as_str() == "^2.1.0"
    ));
}

#[test]
fn rejects_ambiguous_or_invalid_dependency_contracts() {
    for (dependency, expected) in [
        ("std = \"^1.0.0\"", "invalid dependency key"),
        (
            "\"acme/app\" = \"^1.0.0\"",
            "conflicts with the current package",
        ),
        (
            "http = { package = \"Acme/http\", version = \"^1.0.0\" }",
            "invalid package name",
        ),
        (
            "http = { package = \"acme/http\", version = \"1.*\" }",
            "invalid version requirement",
        ),
        (
            "http = { package = \"acme/http\" }",
            "must specify exactly one",
        ),
        (
            "http = { package = \"acme/http\", version = \"^1.0.0\", path = \"../http\" }",
            "cannot specify both",
        ),
        (
            "http = { package = \"acme/http\", path = \"/tmp/http\" }",
            "not package-relative",
        ),
    ] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[dependencies]\n{dependency}\n"
        );
        let error = parse_manifest(&source).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn parses_provider_artifacts_and_root_selections_without_resolving_them() {
    let manifest = parse_manifest(
        "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[provider]\nartifacts = [\"providers/http.json\"]\n\n[providers]\n\"std/http::HttpClient\" = \"acme/undici-provider#http-client\"\n",
    )
    .unwrap();
    assert_eq!(
        manifest.provider_artifacts[0].as_str(),
        "providers/http.json"
    );
    assert_eq!(
        manifest.providers["std/http::HttpClient"],
        "acme/undici-provider#http-client"
    );
}

#[test]
fn rejects_unsafe_duplicate_artifacts_and_invalid_provider_selections() {
    for tables in [
        "[provider]\nartifacts = [\"../provider.json\"]\n",
        "[provider]\nartifacts = [\"providers/a.json\", \"providers/a.json\"]\n",
        "[provider]\nartifacts = [\"C:/provider.json\"]\n",
        "[providers]\nClock = \"acme/provider#clock\"\n",
        "[providers]\n\"typescript/http::HttpClient\" = \"acme/provider#http-client\"\n",
        "[providers]\n\"std/http::Http_Client\" = \"acme/provider#http-client\"\n",
        "[providers]\n\"std/clock::Clock\" = \"invalid\"\n",
        "[providers]\n\"std/clock::Clock\" = \"acme/provider#2clock\"\n",
    ] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n{tables}"
        );
        assert!(parse_manifest(&source).is_err());
    }
}

#[test]
fn validates_build_profile_without_duplicating_run_target() {
    let base = "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n";
    assert_eq!(parse_manifest(base).unwrap().build_profile, None);
    for (value, expected) in [
        ("development", crate::BuildProfile::Development),
        ("release", crate::BuildProfile::Release),
    ] {
        assert_eq!(
            parse_manifest(&format!("{base}[build]\nprofile = \"{value}\"\n"))
                .unwrap()
                .build_profile,
            Some(expected)
        );
    }
    for invalid in ["profile = \"fast\"", "target = \"web\"", "profile = 1"] {
        assert!(parse_manifest(&format!("{base}[build]\n{invalid}\n")).is_err());
    }
}

#[test]
fn benchmark_settings_have_validated_defaults_and_safe_integers() {
    let base = "[package]\nname = \"fixture/benchmark\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0\"\n[benchmark]\n";
    let parsed = parse_manifest(base).unwrap().benchmark.unwrap();
    assert_eq!(
        (parsed.warmup, parsed.samples, parsed.minimum_sample_ms),
        (10, 50, 100)
    );
    assert_eq!(parsed.regression_threshold_percent, 5.0);
    assert!(parsed.target.is_none());
    for setting in [
        "warmup = -1",
        "samples = 2",
        "minimum_sample_ms = 0",
        "regression_threshold_percent = -1",
        "regression_threshold_percent = nan",
        "regression_threshold_percent = inf",
        "samples = 9007199254740992",
        "warmup = 9007199254740992",
        "unknown = 1",
    ] {
        assert!(
            parse_manifest(&format!("{base}{setting}\n")).is_err(),
            "{setting}"
        );
    }
    assert!(parse_manifest(&format!(
        "{base}warmup = 0\nsamples = 3\nregression_threshold_percent = 0\n"
    ))
    .is_ok());
}

#[test]
fn rejects_module_drive_prefixes_created_by_nfc() {
    let header = "[package]\nname='acme/app'\nversion='1.0.0'\nlanguage='^0.1.0'\n";
    for path in ["\u{212A}:/lib", "\u{212A}:lib"] {
        for field in [
            format!("[run]\nentry='{path}'"),
            format!("[exports]\n'.'='{path}'"),
            format!("[exports]\n'{path}'='lib'"),
        ] {
            let error = parse_manifest(&format!("{header}{field}")).unwrap_err();
            assert_eq!(error.code(), "SES-K0101", "{field}");
            assert!(
                error
                    .to_string()
                    .contains("module path must be relative to its root"),
                "{error}"
            );
        }
    }
}

#[test]
fn package_paths_reject_windows_drive_prefixes_on_every_host() {
    let header = "[package]\nname='acme/app'\nversion='1.0.0'\nlanguage='^0.1.0'\n";
    for path in ["C:/dir", "d:dir", "E:"] {
        for field in ["source", "tests", "benchmarks", "generated"] {
            let source = format!("{header}[layout]\n{field}='{path}'");
            assert!(matches!(
                parse_manifest(&source),
                Err(ManifestError::InvalidLayoutPath { .. })
            ));
        }
        let source = format!("{header}[dependencies]\nlib={{package='acme/lib', path='{path}'}}");
        assert!(matches!(
            parse_manifest(&source),
            Err(ManifestError::InvalidDependencyPath { .. })
        ));
        let source = format!("{header}[run]\nentry='{path}'");
        assert!(matches!(
            parse_manifest(&source),
            Err(ManifestError::InvalidRunEntry(..))
        ));
    }
    let valid = format!(
        "{header}[dependencies]\nlib={{package='acme/lib', path='../lib'}}\n\
         [layout]\nsource='code/src'\n[run]\nentry='app/main'"
    );
    parse_manifest(&valid).unwrap();
}

#[test]
fn tool_settings_require_tables_but_preserve_their_contents() {
    let base = "[package]\nname='demo'\nversion='1.0.0'\nlanguage='>=0.1.0'\n[tool]\n";
    for value in ["true", "42", "'text'", "['a']", "[{x=1}]"] {
        let error = parse_manifest(&format!("{base}formatter={value}")).unwrap_err();
        assert_eq!(error.code(), "SES-K0101", "{value}");
    }
    let source = format!("{base}formatter={{enabled=true}}\n[tool.other.nested]\nitems=[1,2]");
    let tools = parse_manifest(&source).unwrap().deferred.tool.unwrap();
    assert_eq!(tools["formatter"]["enabled"].as_bool(), Some(true));
    assert_eq!(tools["other"]["nested"]["items"][1].as_integer(), Some(2));
}

#[test]
fn rejects_reserved_provider_package_and_malformed_target_ids() {
    for provider in ["std/http#default", "self/app#clock", "gen/api#mock"] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"0.1.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\
             [providers]\n\"acme/service::Service\" = \"{provider}\"\n"
        );
        assert!(parse_manifest(&source).is_err(), "{provider}");
    }
    for target in ["node-", "node--1", "process-"] {
        let source = format!(
            "[package]\nname = \"acme/app\"\nversion = \"0.1.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\
             [run]\nentry = \"main\"\ntarget = \"{target}\"\n"
        );
        assert!(parse_manifest(&source).is_err(), "{target}");
    }
}

#[test]
fn a_value_of_the_wrong_kind_names_the_forms_that_the_manifest_takes() {
    let package = "[package]\nname = \"a/b\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n";
    for (settings, expected) in [
        (
            "[dependencies]\n\"x/y\" = { path = \"../y\" }",
            "missing field `package`",
        ),
        (
            "[dependencies]\n\"x/y\" = { package = \"x/y\", git = \"u\" }",
            "unknown field `git`, expected one of `package`, `version`, `path`",
        ),
        (
            "[dependencies]\n\"x/y\" = 1",
            "expected a version range, or a table with `package` and one of `version` and `path`",
        ),
        (
            "[run]\nentry = \"main\"\nhash_seed = true",
            "expected `\"entropy\"` or an integer",
        ),
        (
            "[run]\nentry = \"main\"\nshutdown_grace_ms = -1",
            "expected a non-negative integer",
        ),
        ("[test]\nseed = \"x\"", "expected an integer"),
        ("[test]\njobs = \"x\"", "expected a non-negative integer"),
        (
            "[benchmark]\nregression_threshold_percent = \"x\"",
            "expected a number",
        ),
        ("[provider]\nartifacts = \"p.json\"", "expected an array"),
        ("[foreign]\ntypescript = 1", "expected a table"),
    ] {
        let error = parse_manifest(&format!("{package}{settings}\n")).unwrap_err();
        assert!(error.to_string().ends_with(expected), "{settings}: {error}");
    }
    for table in [
        "build",
        "layout",
        "exports",
        "dependencies",
        "provider",
        "providers",
        "foreign",
        "web",
        "run",
        "test",
        "benchmark",
        "tool",
    ] {
        let error = parse_manifest(&format!("{table} = 1\n{package}")).unwrap_err();
        assert!(
            error.to_string().ends_with("expected a table"),
            "{table}: {error}"
        );
    }
}

#[test]
fn duplicate_nfc_export_points_to_the_later_key_even_for_the_same_target() {
    for target in ["lib", "other"] {
        let source = format!("[package]\nname='fixture/app'\nversion='1.0.0'\nlanguage='^0.1.0'\n[exports]\n'café'='lib'\n\"cafe\\u0301\"='{target}'\n");
        let error = parse_manifest(&source).unwrap_err();
        assert_eq!(error.code(), "SES-K0101");
        assert!(error.to_string().contains("duplicate export key"));
        assert_eq!(&source[error.range().unwrap()], "\"cafe\\u0301\"");
    }
}

#[test]
fn normalized_export_keeps_the_original_target_location() {
    let source = "[exports]\n'cafe\u{301}'='missing'\n";
    assert_eq!(
        &source[super::export_target_range(source, "café").unwrap()],
        "'missing'"
    );
}

#[test]
fn language_and_registry_ranges_keep_bounds_at_u64_max() {
    let max = u64::MAX;
    let prev = max - 1;
    for (range, candidate, expected) in [
        (format!("^0.0.{max}"), Version::new(0, 1, 0), false),
        (format!("^0.{max}.0"), Version::new(1, 0, 0), false),
        (format!("~1.{max}.0"), Version::new(2, 0, 0), false),
        (format!("~1.{max}.0"), Version::new(1, max, 1), true),
        (format!("^0.0.{prev}"), Version::new(0, 1, 0), false),
        (format!("^0.0.{prev}"), Version::new(0, 0, max), false),
        (format!("^0.0.{max}+ci"), Version::new(0, 0, max), true),
        (format!("^0.0.{max}"), Version::new(0, 0, prev), false),
        (format!("^0.{max}.0"), Version::new(0, max, 1), true),
        (format!("^{max}.0.0"), Version::new(max, 1, 0), true),
        (format!("~1.{prev}.0"), Version::new(1, max, 0), false),
    ] {
        let manifest = parse_manifest(&format!(
            "[package]\nname='acme/app'\nversion='1.0.0'\nlanguage='{range}'\n[dependencies]\n'acme/lib'='{range}'"
        )).unwrap();
        let ManifestDependency::Registry { version, .. } = &manifest.dependencies["acme/lib"]
        else {
            panic!("expected a registry dependency");
        };
        assert_eq!(
            (
                manifest.package.language.matches(&candidate),
                version.matches(&candidate)
            ),
            (expected, expected),
            "{range} with {candidate}"
        );
    }
}
