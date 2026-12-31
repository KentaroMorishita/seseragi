use crate::{RustArtifact, RustBackendError, RustMetadata};
use seseragi_lowering::{
    core_expr_origin, core_free_variables, is_closed_local_evidence, known_pure_call_shape,
    CoreCallShape,
};
use seseragi_lowering::{
    CoreCallEvidence, CoreDecisionBranch, CoreDecisionProjection, CoreDecisionTest, CoreExpr,
    CoreInstanceEvidence, CoreInstanceImplementation, CoreModule, CoreParameter,
    CoreRecordValueItem, CoreStatement, CoreTemplatePart, CoreType,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

mod array_operations;
mod arrays;
mod benchmark;
mod big_int;
mod big_int_traits;
mod binary;
mod booleans;
mod bytes;
mod bytes_traits;
mod calls;
mod canonical;
mod characters;
mod check;
mod child_process;
mod clock;
mod collection_control;
mod collections;
mod comparisons;
mod comprehension;
mod concurrency;
mod console;
mod decimal;
mod derived;
mod diagnostics;
mod display;
mod effect_control;
mod effect_conversions;
mod effect_defects;
mod either;
mod entropy;
mod environment;
mod equality;
mod filesystem;
mod floats;
mod foreign;
pub(crate) use foreign::member_symbols as foreign_member_symbols;
mod hashing;
mod html;
mod html_flow;
mod http;
mod http_server;
mod iterable;
mod iterator;
mod json;
mod json_codecs;
mod json_container_codecs;
mod json_decoders;
mod json_derived_adts;
mod json_derived_newtypes;
mod json_derived_structs;
mod lists;
mod local;
mod log;
mod math;
mod maybe;
mod methods;
mod monads;
mod non_empty_list;
mod number_parse;
mod operators;
mod postgres;
mod prelude_collections;
mod prelude_effects;
mod process;
mod random;
mod range;
mod regex;
mod returned_calls;
mod scalar;
mod sequence_operations;
mod sequence_order;
mod signal;
mod sqlite;
mod sse;
mod standard_errors;
mod standard_instances;
mod standard_values;
mod stdin;
mod stream;
mod svg;
mod tail;
mod test;
mod text;
mod time;
mod transformer_either;
mod transformer_maybe;
mod transformer_reader;
mod transformer_state;
mod transformer_writer;
mod validation;
mod variables;
mod websocket;

pub(crate) use check::diagnose;
use local::{LocalCallable, Scope};
type Result<T> = std::result::Result<T, RustBackendError>;

fn id(name: &str) -> String {
    format!(
        "v_{}",
        name.bytes().map(|b| format!("{b:02x}")).collect::<String>()
    )
}
fn quoted(value: &str) -> String {
    format!("{value:?}")
}

pub fn emit(
    module: &CoreModule,
    entry: &str,
    owners: &BTreeMap<String, String>,
    scalar_globals: &seseragi_lowering::CoreScalarGlobals,
    type_names: &BTreeMap<(String, String), String>,
    trait_names: &BTreeMap<(String, String), String>,
    options: &crate::RustTargetOptions,
) -> Result<RustArtifact> {
    emit_body(
        module,
        Some(entry),
        owners,
        scalar_globals,
        type_names,
        trait_names,
        options,
        None,
        None,
    )
}

pub(crate) fn emit_library(
    module: &CoreModule,
    owners: &BTreeMap<String, String>,
    scalar_globals: &seseragi_lowering::CoreScalarGlobals,
    type_names: &BTreeMap<(String, String), String>,
    trait_names: &BTreeMap<(String, String), String>,
    options: &crate::RustTargetOptions,
) -> Result<RustArtifact> {
    emit_body(
        module,
        None,
        owners,
        scalar_globals,
        type_names,
        trait_names,
        options,
        None,
        None,
    )
}

pub(crate) fn emit_tests(
    module: &CoreModule,
    tests: &[(String, String)],
    benchmark: bool,
    owners: &BTreeMap<String, String>,
    scalar_globals: &seseragi_lowering::CoreScalarGlobals,
    type_names: &BTreeMap<(String, String), String>,
    trait_names: &BTreeMap<(String, String), String>,
    options: &crate::RustTargetOptions,
) -> Result<RustArtifact> {
    emit_body(
        module,
        None,
        owners,
        scalar_globals,
        type_names,
        trait_names,
        options,
        Some((tests, benchmark)),
        None,
    )
}

/// A function that a Rust host calls.
pub(crate) struct HostCall {
    /// The Core symbol of the function.
    pub symbol: String,
    /// The Core symbol of the binding that holds `function<Type>`.
    pub binding: Option<String>,
    pub effect: bool,
}

pub(crate) fn emit_host(
    module: &CoreModule,
    calls: &[HostCall],
    owners: &BTreeMap<String, String>,
    scalar_globals: &seseragi_lowering::CoreScalarGlobals,
    type_names: &BTreeMap<(String, String), String>,
    trait_names: &BTreeMap<(String, String), String>,
    options: &crate::RustTargetOptions,
) -> Result<RustArtifact> {
    emit_body(
        module,
        None,
        owners,
        scalar_globals,
        type_names,
        trait_names,
        options,
        None,
        Some(calls),
    )
}

pub(crate) fn canonical_boundary_type(module: &CoreModule, ty: &CoreType) -> Option<CoreType> {
    let names = crate::type_names::for_boundary(module).ok()?;
    display::canonical_type(ty, &module.module, &BTreeMap::new(), &names, true)
}

/// A type written in `module`'s declarations, with the declaration's type
/// parameters replaced by already canonical `substitutions`.
pub(crate) fn canonical_declared_type(
    module: &CoreModule,
    ty: &CoreType,
    substitutions: &BTreeMap<String, CoreType>,
) -> Option<CoreType> {
    let names = crate::type_names::for_boundary(module).ok()?;
    display::canonical_type(ty, &module.module, substitutions, &names, true)
}

/// The checked type of `body`, with the function's type parameters replaced
/// by `substitutions`.
pub(crate) fn checked_declared_body_type(
    module: &CoreModule,
    body: &CoreExpr,
    substitutions: &BTreeMap<String, CoreType>,
) -> Option<CoreType> {
    canonical_declared_type(module, &local::method_argument_type(body)?, substitutions)
}

pub(crate) fn checked_boundary_body_type(module: &CoreModule, body: &CoreExpr) -> Option<CoreType> {
    canonical_boundary_type(module, &local::method_argument_type(body)?)
}

fn emit_body(
    module: &CoreModule,
    entry: Option<&str>,
    owners: &BTreeMap<String, String>,
    scalar_globals: &seseragi_lowering::CoreScalarGlobals,
    type_names: &BTreeMap<(String, String), String>,
    trait_names: &BTreeMap<(String, String), String>,
    options: &crate::RustTargetOptions,
    tests: Option<(&[(String, String)], bool)>,
    host: Option<&[HostCall]>,
) -> Result<RustArtifact> {
    let mut backend = Backend::new(
        module,
        owners,
        scalar_globals,
        type_names,
        trait_names,
        options,
        entry.is_none() && tests.is_none() && host.is_none(),
        tests.is_some_and(|(_, benchmark)| !benchmark),
    );
    let entry = entry
        .map(|entry| {
            module
                .functions
                .iter()
                .find(|function| function.symbol == entry)
                .ok_or("Rust backend: resolved entry function not found")
        })
        .transpose()?;
    if let Some(entry) = entry {
        if entry.parameters.len() != 1
            || !canonical::primitive(&entry.parameters[0].type_ref, "Unit")
            || !entry.constraints.is_empty()
        {
            return Err(crate::project::at(
                "Rust backend: entry must be an unconstrained Unit function",
                &entry.origin,
                &module.module,
            ));
        }
    }
    let mut output = String::from("// Generated by Seseragi experimental Rust backend.\n");
    if host.is_some() {
        // A module of the crate that `native_embedding` writes.
        output.push_str(
            "use crate::runtime::*;\nuse std::{cell::{Cell, RefCell}, collections::BTreeMap};\n",
        );
    } else {
        output.push_str("#![recursion_limit = \"1024\"]\n#![allow(dead_code, unused_variables, unused_imports)]\n");
        if backend.program_wasm_library {
            output.push_str(crate::native_runtime::SOURCE);
        } else {
            output.push_str("use seseragi_native_runtime::*;\nuse std::{cell::{Cell, RefCell}, collections::BTreeMap};\n");
        }
    }
    let mut initialization = String::new();
    if !module.bindings.is_empty() {
        let names = module
            .bindings
            .iter()
            .map(|binding| {
                let symbol = binding.symbol.as_str();
                quoted(symbol.rsplit_once("::").map_or(symbol, |(_, name)| name))
            })
            .collect::<Vec<_>>();
        initialization.push_str(&format!("name_globals(&[{}]);\n", names.join(", ")));
    }
    for (index, binding) in module.bindings.iter().enumerate() {
        backend.owner = &owners[&binding.symbol];
        let mut scope = Scope::new();
        scope.type_parameters(
            binding
                .type_parameters
                .iter()
                .map(|p| (p.name.clone(), p.arity)),
            &binding.symbol,
        );
        let value = backend.expr(&binding.value, &scope)?;
        initialization.push_str(&format!("set_global({index}, {value});\n"));
    }
    output.push_str(&format!(
        "\nfn initialize_globals() {{ {initialization} }}\n"
    ));
    for (symbol, payload) in &backend.constructors {
        let value = if *payload {
            format!(
                "V::fun(vec![], |_, payload| V::adt({}, payload))",
                quoted(symbol)
            )
        } else {
            format!("V::adt({}, V::Unit)", quoted(symbol))
        };
        output.push_str(&format!("\nfn {}() -> V {{ {value} }}\n", id(symbol)));
    }
    for instance in &module.instances {
        output.push_str(&backend.instance(instance)?);
    }
    for function in &module.functions {
        output.push_str(&backend.function_definition(function)?);
    }
    // Bridged `foreign` blocks register before the program starts, like
    // external providers (spec 7.16).
    let (foreign_glue, foreign_startup) = backend.foreign_glue(host.is_some());
    if !foreign_glue.is_empty() {
        output.push_str(&crate::clock_provider::bridge_glue(host.is_some()));
        output.push_str(&foreign_glue);
    }
    if let Some((tests, benchmark)) = tests {
        let kind = if benchmark { "Benchmark" } else { "Test" };
        let runner = if benchmark {
            "run_native_benchmarks_entry"
        } else {
            "run_native_tests_entry"
        };
        let mut values = Vec::new();
        for (name, symbol) in tests {
            let binding = module
                .bindings
                .iter()
                .find(|binding| &binding.symbol == symbol)
                .ok_or("Rust backend: test export is not a value binding")?;
            backend.owner = &owners[symbol];
            let ty = local::method_argument_type(&binding.value)
                .ok_or("Rust backend: test binding has no checked type")?;
            if !binding.type_parameters.is_empty()
                || backend.local_canonical_type(&ty, &Scope::new())?
                    != (CoreType::Named {
                        name: if benchmark {
                            "std/benchmark::Benchmark"
                        } else {
                            "std/test::Test"
                        }
                        .into(),
                        arguments: vec![],
                    })
            {
                return Err(
                    format!("Rust backend: tool export must have canonical {kind} type").into(),
                );
            }
            values.push(format!(
                "({}.to_owned(), get_global({}))",
                quoted(name),
                backend.globals[symbol]
            ));
        }
        output.push_str(&format!("\nfn main() {{ std::process::exit(run_native_main(|| {runner}(|| {{ {foreign_startup}initialize_globals(); vec![{}] }}))); }}\n", values.join(",")));
    }
    let mut provider_startup = String::new();
    if entry.is_some() || host.is_some() {
        // External providers register before `main` (spec 15.58).
        let mut glue = Vec::new();
        if let Some(crate::NativeClockProvider::External(external)) =
            &backend.options.clock_provider
        {
            let used = [("clock-now", "now"), ("clock-sleep", "sleep")]
                .into_iter()
                .filter(|(capability, _)| backend.capabilities.contains(*capability))
                .map(|(_, operation)| operation)
                .collect::<Vec<_>>();
            if !used.is_empty() {
                glue.push(crate::clock_provider::external_glue(external, &used));
                provider_startup.push_str("__ssrg_external_clock::register(); ");
            }
        }
        for (service, capability, module) in [
            (crate::ENTROPY_SERVICE, "entropy", "entropy"),
            (crate::RANDOM_SERVICE, "random", "random"),
            (
                crate::CHILD_PROCESSES_SERVICE,
                "child-process",
                "child_processes",
            ),
            (crate::FILESYSTEM_SERVICE, "filesystem-async", "filesystem"),
            (crate::TIMEZONES_SERVICE, "time-zones", "timezones"),
            (
                crate::WEBSOCKET_CLIENT_SERVICE,
                "websocket-client",
                "websocket",
            ),
            (crate::HTTP_CLIENT_SERVICE, "http-client", "http_client"),
            (crate::HTTP_SERVER_SERVICE, "http-server", "http_server"),
            (
                crate::WEBSOCKET_SERVER_SERVICE,
                "websocket-server",
                "websocket_server",
            ),
            (crate::SQLITE_SERVICE, "sqlite", "sqlite"),
            (crate::POSTGRES_SERVICE, "postgres", "postgres"),
        ] {
            if let Some(external) = backend.options.external_providers.get(service) {
                if backend.capabilities.contains(capability) {
                    let used = backend
                        .provider_operations
                        .get(service)
                        .map(|operations| operations.iter().copied().collect::<Vec<_>>())
                        .unwrap_or_default();
                    glue.push(crate::clock_provider::external_service_glue(
                        service, external, &used,
                    ));
                    provider_startup.push_str(&format!("__ssrg_external_{module}::register(); "));
                }
            }
        }
        provider_startup.push_str(&foreign_startup);
        if !glue.is_empty() {
            if foreign_glue.is_empty() {
                output.push_str(&crate::clock_provider::bridge_glue(host.is_some()));
            }
            for glue in glue {
                output.push_str(&glue);
            }
        }
    }
    let startup = if backend.capabilities.contains("map") || backend.capabilities.contains("set") {
        "let _ = native_process_hash_seed(); "
    } else {
        ""
    };
    let trace = ["ref", "fiber", "deferred"]
        .into_iter()
        .any(|capability| backend.capabilities.contains(capability));
    if let Some(calls) = host {
        output.push_str(&backend.host_calls(
            calls,
            owners,
            &format!("{provider_startup}{startup}"),
            trace,
        )?);
    }
    if let Some(entry) = entry {
        backend.owner = &owners[&entry.symbol];
        let process = &backend.options.process;
        let process_startup = format!(
            "configure_native_process_shutdown({}, {}); {provider_startup}",
            process.forward_signals, process.shutdown_grace_ms
        );
        if entry.is_effect {
            output.push_str(&backend.entry_failure_show(entry).map_err(|error| {
                crate::project::at(&error.message, &entry.origin, backend.owner)
            })?);
        }
        let entry_value = format!("{}(vec![]).apply(V::Unit)", id(&entry.symbol));
        let entry_value = if entry.is_effect && backend.capabilities.contains("effect-environment")
        {
            let environment = backend.entry_environment(entry).map_err(|error| {
                crate::project::at(&error.message, &entry.origin, backend.owner)
            })?;
            format!("native_operation(\"std/effect::provide\", vec![{environment}, {entry_value}])")
        } else {
            entry_value
        };
        if entry.is_effect {
            let runner = if backend.capabilities.contains("clock-sleep")
                || backend.capabilities.contains("clock-now")
            {
                "run_native_clock_entry_with_show"
            } else {
                "run_native_entry_with_show"
            };
            output.push_str(&format!("\nfn main() {{ std::process::exit(run_native_main(|| {{ {process_startup}{runner}(|| {{ {startup}initialize_globals(); {entry_value} }}, {trace}, entry_failure_show) }})); }}\n"));
        } else {
            output.push_str(&format!("\nfn main() {{ std::process::exit(run_native_main(|| run_native_pure_entry(|| {{ {startup}initialize_globals(); {}(vec![]).apply(V::Unit) }}, {trace}))); }}\n", id(&entry.symbol)));
        }
    }
    Ok(RustArtifact {
        globals: backend
            .globals
            .iter()
            .map(|(symbol, index)| (symbol.clone(), *index))
            .collect(),
        source: output,
        metadata: RustMetadata {
            schema: 1,
            backend: "rust".into(),
            stability: "experimental".into(),
            abi: if backend.capabilities.contains("clock-now") {
                "rust-erased-clock-v5"
            } else if backend.capabilities.contains("clock-sleep") {
                "rust-erased-clock-sleep-v5"
            } else if backend.capabilities.contains("filesystem-async")
                || backend.capabilities.contains("child-process")
            {
                "rust-erased-async-v4"
            } else if backend.capabilities.contains("fiber")
                || backend.capabilities.contains("deferred")
            {
                "rust-erased-cooperative-v3"
            } else if backend.capabilities.contains("effect-sync") {
                "rust-erased-sync-v2"
            } else {
                "rust-erased-pure-v1"
            }
            .into(),
            module: module.module.clone(),
            entry: entry.map(|entry| entry.symbol.clone()).unwrap_or_default(),
            edition: "2021".into(),
            direct_calls: backend.direct_calls,
            self_tail_calls: backend.self_tail_calls,
            closed_dictionary_sites: backend.closed_dictionary_sites,
            entry_kind: match entry {
                Some(entry) if entry.is_effect => "effect",
                Some(_) => "pure",
                None if tests.is_some_and(|(_, benchmark)| benchmark) => "benchmark",
                None if tests.is_some() => "test",
                None => "library",
            }
            .into(),
            capabilities: backend.capabilities.into_iter().collect(),
            modules: Vec::new(),
            providers: if backend.clock_origins.is_empty() {
                Vec::new()
            } else {
                vec![crate::clock_provider::receipt(
                    options,
                    backend.clock_origins,
                )?]
            },
        },
    })
}

fn dictionary_parameters(
    constraints: &[seseragi_lowering::CoreInstanceConstraint],
    scope: &mut Scope,
) -> String {
    scope.dictionaries = constraints.to_vec();
    (0..constraints.len())
        .map(|n| {
            let name = format!("\0dictionary_{n}");
            scope.insert(name.clone());
            format!("let {} = dicts[{n}].clone();", id(&name))
        })
        .collect()
}

struct Backend<'a> {
    html_ordered_records: BTreeSet<(String, usize, usize)>,
    module: &'a CoreModule,
    // The explicit library emission path currently backs program WASM.
    program_wasm_library: bool,
    test_runner: bool,
    owners: &'a BTreeMap<String, String>,
    owner: &'a str,
    functions: BTreeSet<String>,
    globals: BTreeMap<String, usize>,
    scalar_globals: &'a seseragi_lowering::CoreScalarGlobals,
    type_names: &'a BTreeMap<(String, String), String>,
    trait_names: &'a BTreeMap<(String, String), String>,
    constructors: BTreeMap<String, bool>,
    serial: usize,
    direct_calls: usize,
    self_tail_calls: usize,
    /// Addresses of the saturated self calls in the tail positions of the
    /// `effect fn` being emitted. Each is applied when its Effect runs.
    effect_tail_calls: BTreeSet<usize>,
    closed_dictionary_sites: usize,
    capabilities: BTreeSet<String>,
    /// The Contract operations the program calls, by service, for an
    /// external provider's registration check.
    provider_operations: BTreeMap<&'static str, BTreeSet<&'static str>>,
    /// The bridged `foreign` blocks the program uses (spec 7.16).
    foreign_uses: BTreeMap<(String, String), foreign::ForeignUse>,
    options: &'a crate::RustTargetOptions,
    clock_origins: Vec<seseragi_lowering::SourceSpan>,
    diagnostics: Option<Vec<RustBackendError>>,
}

impl<'a> Backend<'a> {
    fn new(
        module: &'a CoreModule,
        owners: &'a BTreeMap<String, String>,
        scalar_globals: &'a seseragi_lowering::CoreScalarGlobals,
        type_names: &'a BTreeMap<(String, String), String>,
        trait_names: &'a BTreeMap<(String, String), String>,
        options: &'a crate::RustTargetOptions,
        program_wasm_library: bool,
        test_runner: bool,
    ) -> Self {
        Self {
            module,
            owners,
            scalar_globals,
            type_names,
            trait_names,
            options,
            clock_origins: Vec::new(),
            html_ordered_records: html_flow::ordered_records(module, owners),
            program_wasm_library,
            test_runner,
            owner: &module.module,
            functions: module.functions.iter().map(|f| f.symbol.clone()).collect(),
            globals: module
                .bindings
                .iter()
                .enumerate()
                .map(|(i, b)| (b.symbol.clone(), i))
                .collect(),
            constructors: module
                .adts
                .iter()
                .flat_map(|a| {
                    a.variants
                        .iter()
                        .map(|v| (v.symbol.clone(), v.payload.is_some()))
                })
                .collect(),
            diagnostics: None,
            serial: 0,
            direct_calls: 0,
            self_tail_calls: 0,
            effect_tail_calls: BTreeSet::new(),
            closed_dictionary_sites: 0,
            capabilities: BTreeSet::new(),
            provider_operations: BTreeMap::new(),
            foreign_uses: BTreeMap::new(),
        }
    }

    fn instance(&mut self, instance: &seseragi_lowering::CoreInstance) -> Result<String> {
        let mut output = String::new();
        self.owner = &self.owners[&instance.identity];
        let mut scope = Scope::new();
        scope.type_parameters(
            instance
                .type_parameters
                .iter()
                .map(|p| (p.name.clone(), p.arity)),
            &instance.identity,
        );
        let setup = dictionary_parameters(&instance.constraints, &mut scope);
        if let Some(dictionary) = self
            .derived_dictionary(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            output.push_str(&format!(
                "\nfn {}(dicts: Vec<V>) -> V {{ {setup} {dictionary} }}\n",
                id(&instance.identity)
            ));
            return Ok(output);
        }
        if let Some(dictionary) = self
            .json_derived_dictionary(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            output.push_str(&format!(
                "\nfn {}(dicts: Vec<V>) -> V {{ {setup} {dictionary} }}\n",
                id(&instance.identity)
            ));
            return Ok(output);
        }
        let CoreInstanceImplementation::UserDefined { methods } = &instance.implementation else {
            return Err(crate::project::at(
                "Rust backend: derived instances are unsupported",
                &instance.origin,
                self.owner,
            ));
        };
        self.validate_eq_instance(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?;
        self.validate_hash_instance(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?;
        let mut values = Vec::new();
        let inherited = self
            .user_supertraits(instance)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?;
        if inherited > 0 {
            // A user trait's dictionary carries every member of its parent
            // dictionaries, as the TS target spreads them, so a parent method
            // or a parent constraint can use the child dictionary directly.
        } else if let Some(fields) = self
            .monad_supertrait(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            for field in fields {
                values.push(format!(
                    "({field:?}, {}.field({field:?}))",
                    id("\0dictionary_0")
                ));
            }
        } else if self
            .traversable_supertrait(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            values.push(format!(
                "(\"map\", {}.field(\"map\"))",
                id("\0dictionary_0")
            ));
        } else if self
            .reducible_supertrait(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            values.push(format!(
                "(\"iterate\", {}.field(\"iterate\"))",
                id("\0dictionary_0")
            ));
        } else if self
            .monoid_supertrait(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            values.push(format!(
                "(\"append\", {}.field(\"append\"))",
                id("\0dictionary_0")
            ));
        } else if self
            .ord_supertrait(instance, &scope)
            .map_err(|error| crate::project::at(&error.message, &instance.origin, self.owner))?
        {
            values.push(format!("(\"eq\", {}.field(\"eq\"))", id("\0dictionary_0")));
        }
        if monads::tail_bind(instance) {
            values.push("(\"\\0nativeTailBind\", V::Bool(true))".into());
        }
        for method in methods {
            let mut method_scope = scope.clone();
            method_scope.type_parameters(
                method
                    .type_parameters
                    .iter()
                    .map(|p| (p.name.clone(), p.arity)),
                &format!("{}::{}", instance.identity, method.name),
            );
            self.validate_method_value_provider(instance, method, &method_scope)
                .map_err(|error| crate::project::at(&error.message, &method.origin, self.owner))?;
            let value = self
                .method_function(method, &method_scope)
                .map_err(|mut error| {
                    if error.origin.is_none() {
                        error.origin = Some(method.origin.clone());
                        error.module = Some(self.owner.to_owned());
                    }
                    error
                })?;
            values.push(format!("({}, {value})", quoted(&method.name)));
            if !method.constraints.is_empty() && !method.parameters.is_empty() {
                let value = self
                    .method_value_function(method, &method_scope)
                    .map_err(|error| {
                        crate::project::at(&error.message, &method.origin, self.owner)
                    })?;
                values.push(format!(
                    "({}, {value})",
                    quoted(&seseragi_lowering::method_value_factory_name(&method.name))
                ));
            }
        }
        let dictionary = if inherited == 0 {
            format!("V::dict(vec![{}])", values.join(","))
        } else {
            let parents = (0..inherited)
                .map(|index| format!("&{}", id(&format!("\0dictionary_{index}"))))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{ let mut fields = Fields::new(); \
                 for parent in [{parents}] {{ let V::Dict(parent) = parent else {{ panic!(\"Rust ABI: expected dictionary\") }}; \
                 fields.extend(parent.get().iter().map(|(name, value)| (name.clone(), value.clone()))); }} \
                 fields.extend(vec![{}].into_iter().map(|(name, value): (&'static str, V)| (name.into(), value))); \
                 V::Dict(Shared::new(fields)) }}",
                values.join(",")
            )
        };
        output.push_str(&format!(
            "\nfn {}(dicts: Vec<V>) -> V {{ {setup} {dictionary} }}\n",
            id(&instance.identity)
        ));
        Ok(output)
    }

    /// The number of parent dictionaries a user-defined trait's instance
    /// inherits. Standard traits keep their own checked parent layouts.
    fn user_supertraits(&self, instance: &seseragi_lowering::CoreInstance) -> Result<usize> {
        if instance.supertrait_count == 0 || instance.identity.starts_with("std/") {
            return Ok(0);
        }
        let Some(parents) = instance.constraints.get(..instance.supertrait_count) else {
            return Err("Rust backend: missing user supertrait evidence".into());
        };
        let Some(declaration) = self.module.trait_supertraits.iter().find(|declaration| {
            instance
                .identity
                .starts_with(&format!("{}<", declaration.trait_identity))
        }) else {
            return Err("Rust backend: undeclared user supertrait".into());
        };
        if parents.len() != declaration.supertraits.len()
            || parents
                .iter()
                .zip(&declaration.supertraits)
                .any(|(parent, declared)| {
                    parent.trait_identity.is_none()
                        || parent.trait_identity != declared.trait_identity
                })
        {
            return Err("Rust backend: unproven user supertrait identity".into());
        }
        Ok(instance.supertrait_count)
    }

    fn function_definition(
        &mut self,
        function: &seseragi_lowering::CoreFunction,
    ) -> Result<String> {
        self.effect_tail_calls = if function.is_effect {
            tail::effect_self_tail_calls(function)
        } else {
            BTreeSet::new()
        };
        let output = self.function_definition_body(function);
        self.effect_tail_calls.clear();
        output
    }

    fn function_definition_body(
        &mut self,
        function: &seseragi_lowering::CoreFunction,
    ) -> Result<String> {
        if let Some(code) = self.sqlite_function_definition(function)? {
            return Ok(code);
        }
        if let Some(code) = self.postgres_function_definition(function)? {
            return Ok(code);
        }
        let mut output = String::new();
        self.owner = &self.owners[&function.symbol];
        if function.is_effect {
            self.capabilities.insert("effect-sync".into());
        }
        let mut scope = Scope::new();
        scope.type_parameters(
            function
                .type_parameters
                .iter()
                .map(|p| (p.name.clone(), p.arity)),
            &function.symbol,
        );
        let setup = dictionary_parameters(&function.constraints, &mut scope);
        if function.parameters.is_empty() {
            self.validate_global_method_factory(function, &scope)
                .map_err(|error| {
                    crate::project::at(&error.message, &function.origin, self.owner)
                })?;
            let body = self.expr(&function.body, &scope)?;
            output.push_str(&format!(
                "\nfn {}(dicts: Vec<V>) -> V {{ {setup} {body} }}\n",
                id(&function.symbol)
            ));
            return Ok(output);
        }
        let guard = self.stack_guard(&function.origin);
        let body = self.function(&function.parameters, &function.body, &scope, &guard)?;
        output.push_str(&format!(
            "\nfn {}(dicts: Vec<V>) -> V {{ {setup} {body} }}\n",
            id(&function.symbol)
        ));
        for parameter in &function.parameters {
            scope.insert(parameter.id.clone());
        }
        output.push_str(&self.direct_function(function, &setup, &scope)?);
        Ok(output)
    }

    fn fresh(&mut self) -> String {
        self.serial += 1;
        format!("temporary_{}", self.serial)
    }

    /// A function's curried stages; the last one checks the stack first.
    fn function(
        &mut self,
        parameters: &[CoreParameter],
        body: &CoreExpr,
        scope: &Scope,
        guard: &str,
    ) -> Result<String> {
        self.function_inner(parameters, body, scope, None, guard)
    }

    /// The code that checks the remaining stack on entry to a function, so
    /// deep recursion reports a Defect at `origin` (spec 14.8).
    fn stack_guard(&self, origin: &seseragi_lowering::SourceSpan) -> String {
        match self.source_location(origin) {
            Some(source) => format!("native_stack_guard(Some({source}));"),
            None => "native_stack_guard(None);".into(),
        }
    }

    fn function_inner(
        &mut self,
        parameters: &[CoreParameter],
        body: &CoreExpr,
        scope: &Scope,
        local: Option<&LocalCallable>,
        guard: &str,
    ) -> Result<String> {
        if let Some((parameter, rest)) = parameters.split_first() {
            let mut inner = scope.clone();
            inner.insert(parameter.id.clone());
            let mut captures = scope.clone();
            if let Some(mut free) = core_free_variables(body) {
                for parameter in parameters {
                    free.names.remove(&parameter.id);
                }
                for index in free.evidence_parameters {
                    free.names.insert(format!("\0dictionary_{index}"));
                }
                captures.retain_free(&free.names);
            }
            let body = self.function_inner(rest, body, &inner, local, guard)?;
            Ok(Self::closure(&parameter.id, &body, &captures))
        } else if let Some(callable) = local {
            self.local_tail_body(callable, body, scope)
        } else {
            Ok(format!("{{ {guard} {} }}", self.expr(body, scope)?))
        }
    }

    fn closure(parameter: &str, body: &str, scope: &Scope) -> String {
        // Captures are explicit runtime graph edges. Code is a function
        // pointer, so no hidden Rust closure can retain an untraceable value.
        // A new parameter shadows any captured term with the same source name.
        // The body names every value that it reads, so a term that it does not
        // name stays out: a long `do` would otherwise copy its whole scope into
        // each continuation.
        let named = body
            .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .collect::<HashSet<_>>();
        let mut captures = scope.clone();
        captures.retain(|name| name != parameter && named.contains(id(name).as_str()));
        let scope = &captures;
        let values = scope
            .iter()
            .map(|name| format!("{}.clone()", id(name)))
            .collect::<Vec<_>>()
            .join(",");
        let restore = scope
            .iter()
            .enumerate()
            .map(|(index, name)| format!("let {} = captures[{index}].clone();", id(name)))
            .collect::<String>();
        // A capture array lets the runtime keep a few captures in the
        // function's own node.
        let values = if scope.iter().next().is_none() {
            "vec![]".to_owned()
        } else {
            format!("[{values}]")
        };
        format!(
            "V::fun({values}, |captures, {}| {{ {restore} {body} }})",
            id(parameter)
        )
    }

    /// Builds a closed standard tuple or collection display dictionary once
    /// per program, at its first read, and shares it afterwards.
    fn closed_display(
        &mut self,
        selected: &CoreCallEvidence,
        scope: &Scope,
        dictionary: String,
    ) -> String {
        match seseragi_lowering::closed_standard_display_key(selected, scope.bound_type_names()) {
            Some(key) => {
                self.closed_dictionary_sites += 1;
                format!(
                    "cached({}, || {dictionary})",
                    quoted(&format!("closed-standard-display:{key}"))
                )
            }
            None => dictionary,
        }
    }

    fn evidence(&mut self, evidence: &[CoreCallEvidence], scope: &Scope) -> Result<String> {
        let mut values = Vec::new();
        for selected in evidence {
            self.validate_parameter_evidence(selected, scope)?;
            if let Some(dictionary) = self.standard_composite_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.standard_value_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.monad_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.derived_structural_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if selected.constraint.trait_identity.as_deref() == Some("std/prelude::Hash") {
                self.validate_hash_evidence(selected, scope)?;
            }
            if let Some(dictionary) = self.decimal_trait_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.big_int_trait_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.bytes_trait_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.prelude_collection_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.iterable_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.signal_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.traversable_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.primitive_hash_dictionary(selected, scope)? {
                self.capabilities.insert("hash".into());
                values.push(dictionary);
                continue;
            }
            if selected.constraint.name == "Ord" {
                self.validate_ord_evidence(selected, scope)?;
            }
            if matches!(
                selected.evidence,
                CoreInstanceEvidence::Local { .. } | CoreInstanceEvidence::Imported { .. }
            ) {
                for method in ["Show", "Debug"] {
                    if selected.constraint.name == method
                        && selected
                            .constraint
                            .trait_identity
                            .as_deref()
                            .is_none_or(|identity| identity == format!("std/prelude::{method}"))
                    {
                        self.validate_display_child(selected, method, scope)?;
                    }
                }
            }
            if let Some(dictionary) = self.structural_display_dictionary(selected, scope)? {
                values.push(self.closed_display(selected, scope, dictionary));
                continue;
            }
            if let Some(dictionary) = self.html_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.filesystem_display_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.int_parse_show_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.decimal_show_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.big_int_display_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.standard_error_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.json_codec_dictionary(selected, scope)? {
                values.push(dictionary);
                continue;
            }
            if let Some(dictionary) = self.list_dictionary(selected, scope)? {
                values.push(self.closed_display(selected, scope, dictionary));
                continue;
            }
            if let Some(dictionary) = lists::primitive_display(selected) {
                values.push(dictionary?);
                continue;
            }
            if let Some(dictionary) = floats::float_dictionary(selected) {
                if let Some(validation) = self.primitive_operator_dictionary(selected, scope) {
                    validation?;
                }
                self.capabilities.insert("float".into());
                values.push(dictionary?);
                continue;
            }
            if let Some(dictionary) = characters::character_dictionary(selected) {
                values.push(dictionary?);
                continue;
            }
            if let Some(dictionary) = comparisons::int_ord_dictionary(selected) {
                values.push(dictionary?);
                continue;
            }
            if let Some(dictionary) = self.primitive_equality_dictionary(selected, scope) {
                values.push(dictionary?);
                continue;
            }
            if let Some(dictionary) = self.primitive_operator_dictionary(selected, scope) {
                if matches!(&selected.evidence, CoreInstanceEvidence::Standard { identity, .. } if identity.starts_with("std/big-int::"))
                {
                    self.capabilities.insert("big-int".into());
                }
                if matches!(&selected.evidence, CoreInstanceEvidence::Standard { identity, .. } if identity.starts_with("std/decimal::"))
                {
                    self.capabilities.insert("decimal".into());
                }
                values.push(dictionary?);
                continue;
            }
            let value = match &selected.evidence {
                CoreInstanceEvidence::Parameter { index } => {
                    let name = format!("\0dictionary_{index}");
                    if !scope.contains(&name) {
                        return Err("Rust backend: dictionary parameter out of scope".into());
                    }
                    format!("{}.clone()", id(&name))
                }
                CoreInstanceEvidence::Local {
                    identity,
                    evidence_arguments,
                    ..
                }
                | CoreInstanceEvidence::Imported {
                    identity,
                    evidence_arguments,
                    ..
                } => {
                    let provider = match &selected.evidence {
                        CoreInstanceEvidence::Imported {
                            provider_module, ..
                        } => provider_module.as_str(),
                        _ => self.owner,
                    };
                    if !self
                        .module
                        .instances
                        .iter()
                        .any(|i| &i.identity == identity)
                        || self.owners.get(identity).map(String::as_str) != Some(provider)
                    {
                        return Err(format!(
                            "Rust backend: unknown dictionary or provider owner {identity}"
                        )
                        .into());
                    }
                    let arguments = self.evidence(evidence_arguments, scope)?;
                    let factory = format!("{}({arguments})", id(identity));
                    if is_closed_local_evidence(self.module, &selected.evidence) {
                        self.closed_dictionary_sites += 1;
                        format!(
                            "cached({}, || {factory})",
                            quoted(&format!("{:?}", selected.evidence))
                        )
                    } else {
                        factory
                    }
                }
                other => {
                    return Err(format!("Rust backend: unsupported dictionary {other:?}").into())
                }
            };
            values.push(value);
        }
        Ok(format!("vec![{}]", values.join(",")))
    }

    fn reference(
        &mut self,
        name: &str,
        evidence: &[CoreCallEvidence],
        scope: &Scope,
    ) -> Result<String> {
        if scope.is_blocked(name) {
            return Err("Rust backend: recursive local function is unsupported".into());
        }
        if scope.contains(name) {
            if let Some(callable) = scope.callables.get(name) {
                self.validate_local_evidence(callable, evidence, scope)?;
                let values = self.evidence(evidence, scope)?;
                let value = self.fresh();
                let function = scope.recursive.get(name).map_or_else(
                    || format!("{}.clone()", id(name)),
                    |recursive| recursive.reference(),
                );
                Ok(format!("{{ let mut {value} = {function}; for dictionary in {values} {{ {value} = {value}.apply(dictionary); }} {value} }}"))
            } else if evidence.is_empty() {
                Ok(format!("{}.clone()", id(name)))
            } else {
                Err("Rust backend: evidence for an unproven local callable".into())
            }
        } else if let Some(index) = self.globals.get(name).or_else(|| {
            // CoreIr also uses module-local spellings for let-bound values and
            // generated pattern temporaries. Resolve those only in their owner.
            (!name.contains("::"))
                .then(|| self.globals.get(&format!("{}::{name}", self.owner)))
                .flatten()
        }) {
            if !evidence.is_empty() {
                return Err("Rust backend: global binding evidence is unsupported".into());
            }
            Ok(format!("get_global({index})"))
        } else if self.functions.contains(name) {
            let args = self.evidence(evidence, scope)?;
            Ok(format!("{}({args})", id(name)))
        } else if self.constructors.contains_key(name) {
            if !evidence.is_empty() {
                return Err("Rust backend: constructor evidence unsupported".into());
            }
            Ok(format!("{}()", id(name)))
        } else if comparisons::is_comparison(name) {
            self.comparison_reference(name, evidence, scope)
        } else if equality::is_equality(name) {
            self.equality_reference(name, evidence, scope)
        } else if operators::primitive_reference(name, evidence).is_some()
            || floats::float_binary(evidence, name)
            || dictionary_arithmetic(evidence, name).is_some()
        {
            let method = match name {
                "+" => "add",
                "-" => "sub",
                "*" => "mul",
                "/" => "div",
                "%" => "rem",
                "**" => "pow",
                _ => unreachable!(),
            };
            let dictionary = self.evidence(evidence, scope)?;
            Ok(format!(
                "({dictionary}).remove(0).field({})",
                quoted(method)
            ))
        } else if let Some(arity) = lists::list_operation_arity(name) {
            if !evidence.is_empty() {
                return Err("Rust backend: List operation with unsupported evidence".into());
            }
            self.capabilities.insert("list".into());
            let names: Vec<_> = (0..arity).map(|i| format!("\0list_argument_{i}")).collect();
            let arguments = names
                .iter()
                .map(|n| format!("{}.clone()", id(n)))
                .collect::<Vec<_>>()
                .join(",");
            let mut body = format!("native_list_operation({}, vec![{arguments}])", quoted(name));
            for i in (0..arity).rev() {
                body = Self::closure(&names[i], &body, &names[..i].iter().cloned().collect());
            }
            Ok(body)
        } else if let Some(value) = characters::character_reference(name) {
            if !evidence.is_empty() {
                return Err("Rust backend: Char operation with unsupported evidence".into());
            }
            Ok(value)
        } else if let Some(arity) = floats::float_operation_arity(name) {
            if !evidence.is_empty() {
                return Err("Rust backend: Float operation with unsupported evidence".into());
            }
            self.capabilities.insert("float".into());
            let names: Vec<_> = (0..arity)
                .map(|i| format!("\0float_argument_{i}"))
                .collect();
            let arguments = names
                .iter()
                .map(|n| format!("{}.clone()", id(n)))
                .collect::<Vec<_>>()
                .join(",");
            let mut body = format!(
                "native_float_operation({}, vec![{arguments}])",
                quoted(name)
            );
            for i in (0..arity).rev() {
                body = Self::closure(&names[i], &body, &names[..i].iter().cloned().collect());
            }
            Ok(body)
        } else if name == "std/console::printValue" && evidence.len() == 1 {
            self.capabilities.insert("console".into());
            self.capabilities.insert("effect-sync".into());
            let dictionaries = self.evidence(evidence, scope)?;
            Ok(format!("V::fun(vec![({dictionaries}).remove(0)], |c, value| native_operation(\"console.print\", vec![c[0].field(\"show\").apply(value)]))"))
        } else if let Some(arity) = operation_arity(name) {
            if !evidence.is_empty() {
                return Err("Rust backend: native operation with unsupported evidence".into());
            }
            self.require_operation(name);
            let names: Vec<_> = (0..arity)
                .map(|i| format!("\0native_argument_{i}"))
                .collect();
            let args = names
                .iter()
                .map(|name| format!("{}.clone()", id(name)))
                .collect::<Vec<_>>()
                .join(",");
            let mut body = format!("native_operation({}, vec![{args}])", quoted(name));
            for i in (0..arity).rev() {
                body = Self::closure(&names[i], &body, &names[..i].iter().cloned().collect());
            }
            Ok(body)
        } else if let Some(reference) = self.foreign_reference(name) {
            reference
        } else {
            Err(format!("Rust backend: unsupported reference {name}").into())
        }
    }

    fn expr(&mut self, expr: &CoreExpr, scope: &Scope) -> Result<String> {
        let value = self.expr_inner(expr, scope).or_else(|mut error| {
            if error.origin.is_none() {
                error.origin = Some(core_expr_origin(expr).clone());
            }
            if error.module.is_none() {
                error.module = Some(self.owner.to_owned());
            }
            if let Some(diagnostics) = &mut self.diagnostics {
                diagnostics.push(error);
                // Diagnostic checks discard this placeholder after collecting source errors.
                Ok("V::Unit".into())
            } else {
                Err(error)
            }
        })?;
        Ok(self.located_expr(expr, value, scope))
    }

    fn expr_inner(&mut self, expr: &CoreExpr, scope: &Scope) -> Result<String> {
        // Operator chains must not retain the other expression forms' stack frame.
        match expr {
            CoreExpr::Binary { .. } => self.binary_expression(expr, scope),
            _ => self.non_binary_expression(expr, scope),
        }
    }

    fn non_binary_expression(&mut self, expr: &CoreExpr, scope: &Scope) -> Result<String> {
        Ok(match expr {
            CoreExpr::Unit { .. } => "V::Unit".into(),
            CoreExpr::Integer { value, .. } => {
                let value = value
                    .parse::<i64>()
                    .map_err(|_| "Rust backend: invalid integer")?;
                format!("checked_int({value}_i64)")
            }
            CoreExpr::Float64 { value, .. } => {
                self.capabilities.insert("float".into());
                floats::float_literal(value)?
            }
            CoreExpr::String { value, .. } => format!("V::text({})", quoted(value)),
            CoreExpr::Char { value, .. } => characters::character_literal(value)?,
            CoreExpr::Boolean { value, .. } => format!("V::Bool({value})"),
            CoreExpr::Variable { .. } => self.variable(expr, scope)?,
            CoreExpr::EffectOperation {
                operation,
                arguments,
                success,
                ..
            } => {
                if let Some(value) = self.log_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.time_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.clock_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.prelude_effect_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.test_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.benchmark_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.effect_control_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.die_operation(expr, scope)? {
                    return Ok(value);
                }
                let Some(arity) = operation_arity(operation) else {
                    return Err(format!(
                        "Rust backend: unsupported native Effect operation {operation}"
                    )
                    .into());
                };
                if arguments.len() != arity {
                    return Err(format!("Rust backend: native operation arity {operation}").into());
                }
                if matches!(operation.as_str(), "effect.succeed" | "std/effect::succeed")
                    && matches!(arguments.as_slice(), [CoreExpr::Unit { .. }])
                    && self.local_canonical_type(success, scope)?
                        != (CoreType::Named {
                            name: "std/prelude::Unit".into(),
                            arguments: vec![],
                        })
                {
                    return Err(
                        "Rust backend: literal Unit success requires its canonical result type"
                            .into(),
                    );
                }
                self.require_operation(operation);
                format!(
                    "native_operation({}, vec![{}])",
                    quoted(operation),
                    self.expressions(arguments, scope)?
                )
            }
            CoreExpr::EffectInvoke {
                callee,
                arguments,
                evidence,
                ..
            } => {
                if let Some(value) = self.log_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.writer_transformer_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.state_transformer_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.maybe_transformer_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.reader_transformer_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.time_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.stream_operation_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.clock_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.prelude_effect_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.die_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.test_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.benchmark_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.effect_control_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.concurrency_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.from_either_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.filesystem_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.child_process_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.process_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.http_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.random_call(expr, scope)? {
                    return Ok(value);
                }
                if let Some(value) = self.entropy_call(expr, scope)? {
                    return Ok(value);
                }
                self.record_sqlite_usage(callee);
                self.record_postgres_usage(callee);
                if let Some(callable) = scope.callables.get(callee) {
                    self.validate_local_arguments(callable, arguments, evidence, scope)?;
                }
                let function = self.reference(callee, evidence, scope)?;
                let temporary = self.fresh();
                let mut value = format!("{{ let mut {temporary} = {function};");
                for arg in arguments {
                    value.push_str(&format!(
                        "{temporary} = {temporary}.apply({});",
                        self.expr(arg, scope)?
                    ));
                }
                value.push_str(&format!("{temporary} }}"));
                value
            }
            CoreExpr::Template { parts, .. } => {
                let mut pieces = Vec::new();
                for part in parts {
                    let piece = match part {
                        CoreTemplatePart::Text { value, .. } => {
                            if value.is_empty() {
                                continue;
                            }
                            format!("V::text({})", quoted(value))
                        }
                        CoreTemplatePart::Interpolation {
                            value, evidence, ..
                        } => {
                            let selected = evidence.as_ref().ok_or(
                                "Rust backend: interpolation requires checked Show evidence",
                            )?;
                            let rendered = self.expr(value, scope)?;
                            if is_string_show(selected) {
                                rendered
                            } else {
                                let dictionary =
                                    self.evidence(std::slice::from_ref(selected), scope)?;
                                format!(
                                    "({dictionary}).remove(0).field(\"show\").apply({rendered})"
                                )
                            }
                        }
                    };
                    pieces.push(piece);
                }
                match pieces.len() {
                    0 => "V::text(\"\")".into(),
                    1 => pieces.pop().unwrap(),
                    2 => {
                        let right = pieces.pop().unwrap();
                        let left = pieces.pop().unwrap();
                        format!("binary(\"+\", {left}, {right})")
                    }
                    _ => format!("native_text_concat_parts(&[{}])", pieces.join(", ")),
                }
            }
            CoreExpr::Call { .. } => self.call(expr, scope)?,
            CoreExpr::Lambda {
                parameter, body, ..
            } => self.function(std::slice::from_ref(parameter), body, scope, "")?,
            CoreExpr::Tuple { elements, .. } => format!(
                "V::Tuple(Shared::new(vec![{}]))",
                self.expressions(elements, scope)?
            ),
            CoreExpr::Array { elements, .. } => format!(
                "V::Array(Shared::new(vec![{}]))",
                self.expressions(elements, scope)?
            ),
            CoreExpr::List {
                elements, type_ref, ..
            } => {
                if lists::list_element(type_ref).is_none() {
                    return Err("Rust backend: List literal requires canonical List type".into());
                }
                self.capabilities.insert("list".into());
                format!(
                    "V::list_from_values(vec![{}])",
                    self.expressions(elements, scope)?
                )
            }
            CoreExpr::FieldAccess {
                receiver, field, ..
            } => format!("({}).field({})", self.expr(receiver, scope)?, quoted(field)),
            CoreExpr::OptionalFieldAccess {
                receiver, field, ..
            } => format!(
                "({}).optional_field({})",
                self.expr(receiver, scope)?,
                quoted(field)
            ),
            CoreExpr::Record { items, origin, .. } => self.record(items, origin, scope)?,
            CoreExpr::Unary {
                operator,
                operand,
                type_ref,
                ..
            } if operator == "!" => self.boolean_not(operand, type_ref, scope)?,
            CoreExpr::Unary {
                operator, operand, ..
            } if operator == "-" => {
                let operand = self.expr(operand, scope)?;
                match self
                    .source_location(core_expr_origin(expr))
                    .filter(|_| !self.program_wasm_library)
                {
                    Some(source) => format!("negate_at({operand}, Some({source}))"),
                    None => format!("negate({operand})"),
                }
            }
            CoreExpr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => format!(
                "if ({}).boolean() {{ {} }} else {{ {} }}",
                self.expr(condition, scope)?,
                self.expr(then_branch, scope)?,
                self.expr(else_branch, scope)?
            ),
            CoreExpr::Decision {
                scrutinee,
                scrutinee_type,
                branches,
                ..
            } => {
                let temporary = self.fresh();
                let label = self.fresh();
                let (scrutinee, view) =
                    self.decision_scrutinee(scrutinee, scrutinee_type, branches, scope)?;
                let mut value = format!("{{ let {temporary} = {scrutinee}; '{label}: {{");
                for branch in branches {
                    if view {
                        value.push_str(&self.maybe_view_branch(
                            branch,
                            &temporary,
                            scope,
                            |backend, value, inner| {
                                Ok(format!("break '{label} {};", backend.expr(value, inner)?))
                            },
                        )?);
                        continue;
                    }
                    let plan = seseragi_lowering::core_list_prefix_plan(
                        scrutinee_type,
                        branch,
                        scope.bound_type_names(),
                    );
                    let prefix = plan.as_ref().map(|plan| {
                        let prefix = self.fresh();
                        let branch_label = self.fresh();
                        value.push_str(&Self::prefix_checks(
                            plan,
                            &temporary,
                            &prefix,
                            &branch_label,
                        ));
                        prefix
                    });
                    let prefix = prefix.as_deref();
                    let conditions = branch
                        .tests
                        .iter()
                        .skip(usize::from(plan.is_some()))
                        .map(|test| self.test(test, &temporary, prefix))
                        .collect::<Result<Vec<_>>>()?;
                    value.push_str(&format!(
                        "if {} {{",
                        if conditions.is_empty() {
                            "true".into()
                        } else {
                            conditions.join(" && ")
                        }
                    ));
                    let mut inner = scope.clone();
                    for binding in &branch.bindings {
                        value.push_str(&format!(
                            "let {} = {};",
                            id(&binding.name),
                            Self::project_prefix(&temporary, &binding.path, prefix)?
                        ));
                        inner.insert(binding.name.clone());
                    }
                    let guard = branch
                        .guard
                        .as_ref()
                        .map(|g| self.expr(g, &inner))
                        .transpose()?
                        .map(|g| format!("({g}).boolean()"))
                        .unwrap_or_else(|| "true".into());
                    value.push_str(&format!(
                        "if {guard} {{ break '{label} {}; }} }}",
                        self.expr(&branch.value, &inner)?
                    ));
                    if plan.is_some() {
                        value.push('}');
                    }
                }
                value.push_str("panic!(\"Rust backend: unmatched checked decision\"); } }");
                value
            }
            CoreExpr::Sequence {
                statements, result, ..
            } => self.sequence(statements, result, scope)?,
            CoreExpr::ArrayComprehension {
                element,
                clauses,
                type_ref,
                ..
            } => self.comprehension(element, clauses, type_ref, false, scope)?,
            CoreExpr::ListComprehension {
                element,
                clauses,
                type_ref,
                ..
            } => self.comprehension(element, clauses, type_ref, true, scope)?,
            CoreExpr::MonadDo {
                statements,
                result,
                evidence,
                type_ref,
                ..
            } => self.monad_do(statements, result, evidence, type_ref, scope)?,
            _ => {
                return Err(format!(
                    "Rust backend: unsupported {} expression",
                    match expr {
                        CoreExpr::Float64 { .. } => "Float",
                        CoreExpr::Char { .. } => "Char",
                        CoreExpr::List { .. } => "List",
                        CoreExpr::Template { .. } => "template",
                        CoreExpr::Unary { .. } => "unary operator",
                        CoreExpr::EffectOperation { .. } | CoreExpr::EffectInvoke { .. } =>
                            "Effect",
                        CoreExpr::MonadDo { .. } => "monad do",
                        _ => "CoreIr",
                    }
                )
                .into())
            }
        })
    }

    fn record(
        &mut self,
        items: &[CoreRecordValueItem],
        origin: &seseragi_lowering::SourceSpan,
        scope: &Scope,
    ) -> Result<String> {
        let ordered = self
            .html_ordered_records
            .contains(&html_flow::origin(origin));
        let record = self.fresh();
        if !ordered {
            let fields = items
                .iter()
                .map(|item| match item {
                    CoreRecordValueItem::Field { name, value, .. } => Some((name, value)),
                    CoreRecordValueItem::Spread { .. } => None,
                })
                .collect::<Option<Vec<_>>>();
            if let Some(fields) = fields {
                return self.literal_record(&record, fields, scope);
            }
        }
        let builder = if ordered {
            "NativeStyleRecord"
        } else {
            "Fields"
        };
        let mut output = format!("{{ let mut {record} = {builder}::new();");
        for item in items {
            match item {
                CoreRecordValueItem::Field { name, value, .. } => output.push_str(&format!(
                    "{record}.insert({}.into(), {});",
                    quoted(name),
                    self.expr(value, scope)?
                )),
                CoreRecordValueItem::Spread { value, visible, .. } => {
                    // The value may hold fields that its type does not show.
                    let visible = match visible {
                        Some(CoreType::Record { fields, .. }) if fields.is_empty() => {
                            ".filter(|_| false)".to_owned()
                        }
                        Some(CoreType::Record { fields, .. }) => format!(
                            ".filter(|(key, _)| matches!(&***key, {}))",
                            fields
                                .iter()
                                .map(|field| quoted(&field.name))
                                .collect::<Vec<_>>()
                                .join(" | ")
                        ),
                        _ => String::new(),
                    };
                    let spread = self.fresh();
                    let value = self.expr(value, scope)?;
                    if ordered {
                        output.push_str(&format!("{{ let {spread} = {value}; {record}.extend({spread}.style_fields().into_iter(){visible}.map(|(key, value)| (key.clone(), value.clone()))); }}"));
                    } else {
                        output.push_str(&format!("{{ let {spread} = {value}; let V::Record({spread}) = {spread} else {{ panic!(\"Rust ABI: expected record\") }}; {record}.extend({spread}.get().iter(){visible}.map(|(key, value)| (key.clone(), value.clone()))); }}"));
                    }
                }
            }
        }
        let variant = if ordered { "HtmlStyleRecord" } else { "Record" };
        output.push_str(&format!("V::{variant}(Shared::new({record})) }}"));
        Ok(output)
    }

    /// Evaluates the fields in source order, then fills the record in name
    /// order, so each field appends instead of shifting the ones after it.
    fn literal_record(
        &mut self,
        record: &str,
        fields: Vec<(&String, &CoreExpr)>,
        scope: &Scope,
    ) -> Result<String> {
        let mut output = String::from("{ ");
        let mut named = Vec::with_capacity(fields.len());
        for (name, value) in fields {
            let temporary = self.fresh();
            output.push_str(&format!("let {temporary} = {};", self.expr(value, scope)?));
            named.push((name, temporary));
        }
        // A stable sort keeps a repeated name in source order: the last wins.
        named.sort_by(|(left, _), (right, _)| left.cmp(right));
        output.push_str(&format!(
            "let mut {record} = Fields::with_capacity({});",
            named.len()
        ));
        for (name, temporary) in named {
            output.push_str(&format!(
                "{record}.insert({}.into(), {temporary});",
                quoted(name)
            ));
        }
        output.push_str(&format!("V::Record(Shared::new({record})) }}"));
        Ok(output)
    }

    fn require_operation(&mut self, name: &str) {
        self.capabilities.insert("effect-sync".into());
        if name.starts_with("std/ref::") {
            self.capabilities.insert("ref".into());
        }
        if environment::is_environment_operation(name) {
            self.capabilities.insert("effect-environment".into());
        }
        if name.starts_with("console.")
            || name.starts_with("std/console::")
            || matches!(name, "std/prelude::print" | "std/prelude::println")
        {
            self.capabilities.insert("console".into());
        }
    }

    fn sequence(
        &mut self,
        statements: &[CoreStatement],
        result: &CoreExpr,
        scope: &Scope,
    ) -> Result<String> {
        let Some((statement, rest)) = statements.split_first() else {
            return self.expr(result, scope);
        };
        if let Some((declarations, inner, count)) =
            self.recursive_local_prefix(statements, scope)?
        {
            return Ok(format!(
                "{{ {declarations} {} }}",
                self.sequence(&statements[count..], result, &inner)?
            ));
        }
        match statement {
            CoreStatement::PureLet {
                name,
                value,
                type_parameters,
                ..
            } => {
                let value = self.pure_let_value(value, type_parameters, scope)?;
                let mut inner = scope.clone();
                inner.insert(name.clone());
                Ok(format!(
                    "{{ let {} = {value}; {} }}",
                    id(name),
                    self.sequence(rest, result, &inner)?
                ))
            }
            CoreStatement::LocalFunction {
                initializer_in_outer_scope,
                name,
                constraints,
                type_parameters,
                parameters,
                body,
                rec_group,
                origin,
                ..
            } if rec_group.is_none() => {
                let mut callable = LocalCallable::new(
                    type_parameters.iter().map(|p| (p.name.clone(), p.arity)),
                    constraints,
                    parameters,
                );
                callable.result_type = local::method_argument_type(body);
                if !initializer_in_outer_scope {
                    callable.self_name = Some(name.clone());
                }
                if *initializer_in_outer_scope && parameters.is_empty() {
                    callable.method_value = local::method_argument_type(body)
                        .filter(|ty| matches!(ty, CoreType::Function { .. }));
                }
                let value = self
                    .local_function(&callable, body, scope)
                    .map_err(|error| crate::project::at(&error.message, origin, self.owner))?;
                let mut inner = scope.clone();
                inner.insert_callable(name.clone(), callable);
                Ok(format!(
                    "{{ let {} = {value}; {} }}",
                    id(name),
                    self.sequence(rest, result, &inner)?
                ))
            }
            CoreStatement::Bind { name, value, .. } => {
                self.effect_step(name, value, rest, result, scope)
            }
            CoreStatement::Effect { value, .. } => {
                let unused = self.fresh();
                self.effect_step(&unused, value, rest, result, scope)
            }
            _ => Err("Rust backend: recursive local function is unsupported".into()),
        }
    }

    fn effect_step(
        &mut self,
        name: &str,
        value: &CoreExpr,
        rest: &[CoreStatement],
        result: &CoreExpr,
        scope: &Scope,
    ) -> Result<String> {
        self.capabilities.insert("effect-sync".into());
        let source = self.expr(value, scope)?;
        let mut inner = scope.clone();
        inner.insert(name.into());
        let body = self.sequence(rest, result, &inner)?;
        let tail = CoreExpr::Sequence {
            statements: rest.to_vec(),
            result: Box::new(result.clone()),
            origin: core_expr_origin(result).clone(),
        };
        let mut captures = scope.clone();
        if let Some(mut free) = core_free_variables(&tail) {
            free.names.remove(name);
            for index in free.evidence_parameters {
                free.names.insert(format!("\0dictionary_{index}"));
            }
            captures.retain_free(&free.names);
        }
        let next = Self::closure(name, &body, &captures);
        let temporary = self.fresh();
        Ok(format!(
            "{{ let {temporary} = {source}; V::bind({temporary}, {next}) }}"
        ))
    }

    fn expressions(&mut self, values: &[CoreExpr], scope: &Scope) -> Result<String> {
        Ok(values
            .iter()
            .map(|v| self.expr(v, scope))
            .collect::<Result<Vec<_>>>()?
            .join(","))
    }

    /// The scrutinee of a Decision. An Array index that the branches read only
    /// as a `Maybe` tag, a `Just` payload or the whole value stays an
    /// `Option<V>`, so the match builds no intermediate `Just`.
    pub(super) fn decision_scrutinee(
        &mut self,
        scrutinee: &CoreExpr,
        scrutinee_type: &CoreType,
        branches: &[CoreDecisionBranch],
        scope: &Scope,
    ) -> Result<(String, bool)> {
        if let CoreExpr::Call { callee, .. } = scrutinee {
            if callee == "builtin::array-index"
                && !scope.contains(callee)
                && branches
                    .iter()
                    .all(|branch| Self::maybe_view_reads(scrutinee_type, branch, scope))
            {
                if let Ok(value) = self.array_index_option(scrutinee, scope) {
                    // The whole `Maybe` is built at most once, by the first
                    // branch that binds it.
                    return Ok((format!("({value}, std::cell::OnceCell::<V>::new())"), true));
                }
            }
        }
        Ok((self.expr(scrutinee, scope)?, false))
    }

    fn maybe_view_reads(
        scrutinee_type: &CoreType,
        branch: &CoreDecisionBranch,
        scope: &Scope,
    ) -> bool {
        let payload = |path: &[CoreDecisionProjection]| {
            matches!(path.first(), Some(CoreDecisionProjection::AdtPayload))
        };
        seseragi_lowering::core_list_prefix_plan(scrutinee_type, branch, scope.bound_type_names())
            .is_none()
            && branch.tests.iter().all(|test| match test {
                CoreDecisionTest::Constructor {
                    path, constructor, ..
                } if path.is_empty() => {
                    matches!(
                        constructor.as_str(),
                        "std/prelude::Just" | "std/prelude::Nothing"
                    )
                }
                test => decision_test_path(test).is_some_and(|path| payload(path)),
            })
            && branch
                .bindings
                .iter()
                .all(|binding| binding.path.is_empty() || payload(&binding.path))
    }

    /// One branch of a Decision whose scrutinee `root` holds the element as
    /// an `Option<V>` and the whole `Maybe` once a branch has needed it.
    pub(super) fn maybe_view_branch(
        &mut self,
        branch: &CoreDecisionBranch,
        root: &str,
        scope: &Scope,
        value: impl FnOnce(&mut Self, &CoreExpr, &Scope) -> Result<String>,
    ) -> Result<String> {
        let whole = format!("{root}.1");
        let root = &format!("{root}.0");
        let conditions = branch
            .tests
            .iter()
            .map(|test| match test {
                CoreDecisionTest::Constructor {
                    path, constructor, ..
                } if path.is_empty() => Ok(if constructor == "std/prelude::Just" {
                    format!("{root}.is_some()")
                } else {
                    format!("{root}.is_none()")
                }),
                test => {
                    let mut payload = test.clone();
                    let path = decision_test_path_mut(&mut payload)
                        .ok_or("Rust backend: unsupported decision test")?;
                    path.remove(0);
                    Ok(format!(
                        "{root}.as_ref().is_some_and(|payload| {})",
                        self.test(&payload, "payload", None)?
                    ))
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let mut body = format!(
            "if {} {{",
            if conditions.is_empty() {
                "true".into()
            } else {
                conditions.join(" && ")
            }
        );
        let mut inner = scope.clone();
        for binding in &branch.bindings {
            let projected = match binding.path.split_first() {
                None => format!("{whole}.get_or_init(|| native_maybe({root}.clone())).clone()"),
                Some((_, rest)) => Self::project(
                    &format!("({root}.as_ref().expect(\"Rust ABI: Just payload\"))"),
                    rest,
                )?,
            };
            body.push_str(&format!("let {} = {projected};", id(&binding.name)));
            inner.insert(binding.name.clone());
        }
        let guard = branch
            .guard
            .as_ref()
            .map(|g| self.expr(g, &inner))
            .transpose()?
            .map(|g| format!("({g}).boolean()"))
            .unwrap_or_else(|| "true".into());
        body.push_str(&format!(
            "if {guard} {{ {} }} }}",
            value(self, &branch.value, &inner)?
        ));
        Ok(body)
    }

    fn project(root: &str, path: &[CoreDecisionProjection]) -> Result<String> {
        let mut value = format!("{root}.clone()");
        for projection in path {
            value = match projection {
                CoreDecisionProjection::AdtPayload => format!("({value}).payload()"),
                CoreDecisionProjection::TupleElement { index }
                | CoreDecisionProjection::ArrayElement { index } => {
                    format!("({value}).index({index})")
                }
                CoreDecisionProjection::RecordField { name } => {
                    format!("({value}).field({})", quoted(name))
                }
                CoreDecisionProjection::OptionalRecordField { name } => {
                    format!("({value}).optional_field({})", quoted(name))
                }
                CoreDecisionProjection::ListElement { index } => {
                    format!("({value}).list_element({index})")
                }
                CoreDecisionProjection::ListRest { start } => {
                    format!("({value}).list_rest({start})")
                }
                CoreDecisionProjection::ArrayRest { start } => {
                    format!("({value}).array_rest({start})")
                }
            };
        }
        Ok(value)
    }

    fn prefix_checks(
        plan: &seseragi_lowering::CoreListPrefixPlan,
        root: &str,
        prefix: &str,
        label: &str,
    ) -> String {
        let mut body = format!("'{label}: {{ let {prefix}_0 = &{root};");
        for index in 0..plan.length {
            body.push_str(&format!(
                "let Some({prefix}_cell{index}) = {prefix}_{index}.list_cell() else {{ break '{label}; }}; let {prefix}_{} = &{prefix}_cell{index}.tail;",
                index+1
            ));
        }
        if !plan.minimum {
            body.push_str(&format!(
                "if {prefix}_{}.list_cell().is_some() {{ break '{label}; }}",
                plan.length
            ));
        }
        body
    }

    fn project_prefix(
        root: &str,
        path: &[CoreDecisionProjection],
        prefix: Option<&str>,
    ) -> Result<String> {
        if let Some(prefix) = prefix {
            match path.first() {
                Some(CoreDecisionProjection::ListElement { index }) => {
                    return Self::project(&format!("{prefix}_cell{index}.head"), &path[1..]);
                }
                Some(CoreDecisionProjection::ListRest { start }) => {
                    return Self::project(&format!("{prefix}_{start}"), &path[1..]);
                }
                _ => {}
            }
        }
        Self::project(root, path)
    }

    fn test(&self, test: &CoreDecisionTest, root: &str, prefix: Option<&str>) -> Result<String> {
        let project = |path: &[CoreDecisionProjection]| Self::project_prefix(root, path, prefix);
        Ok(match test {
            CoreDecisionTest::Constructor {
                path, constructor, ..
            } => format!("({}).tagged({})", project(path)?, quoted(constructor)),
            CoreDecisionTest::Integer { path, value, .. } => format!(
                "matches!({}, V::Int(n) if n == {}_i64)",
                project(path)?,
                value
                    .parse::<i64>()
                    .map_err(|_| "Rust backend: invalid decision integer")?
            ),
            CoreDecisionTest::Boolean { path, value, .. } => {
                format!("matches!({}, V::Bool(n) if n == {value})", project(path)?)
            }
            CoreDecisionTest::String { path, value, .. } => format!(
                "native_textual_literal_matches(&({}), {})",
                project(path)?,
                quoted(value)
            ),
            CoreDecisionTest::ListLength {
                path,
                length,
                minimum,
                ..
            } => format!(
                "({}).list_length_matches({length}, {minimum})",
                project(path)?
            ),
            CoreDecisionTest::ArrayLength {
                path,
                length,
                minimum,
                ..
            } => format!(
                "({}).array_length_matches({length}, {minimum})",
                project(path)?
            ),
            _ => return Err("Rust backend: unsupported decision test".into()),
        })
    }
}

fn is_string_show(selected: &CoreCallEvidence) -> bool {
    let CoreInstanceEvidence::Standard {
        identity,
        type_arguments,
        evidence_arguments,
    } = &selected.evidence
    else {
        return false;
    };
    matches!(
        identity.as_str(),
        "std/string::Show" | "std/prelude::Show" | "Show<std/prelude::String>"
    ) && evidence_arguments.is_empty()
        && matches!(
            type_arguments.as_slice(),
            [CoreType::Named { name, arguments }]
                if (name == "String" || name == "std/prelude::String") && arguments.is_empty()
        )
}

fn dictionary_arithmetic<'a>(evidence: &[CoreCallEvidence], operator: &'a str) -> Option<&'a str> {
    let (name, method) = match operator {
        "+" => ("Add", "add"),
        "-" => ("Sub", "sub"),
        "*" => ("Mul", "mul"),
        "/" => ("Div", "div"),
        "%" => ("Rem", "rem"),
        "**" => ("Pow", "pow"),
        _ => return None,
    };
    let [selected] = evidence else { return None };
    (selected.constraint.name == name
        && selected.constraint.arguments.len() == 3
        && selected
            .constraint
            .trait_identity
            .as_deref()
            .is_none_or(|id| id == format!("std/prelude::{name}"))
        && matches!(
            selected.evidence,
            CoreInstanceEvidence::Parameter { .. }
                | CoreInstanceEvidence::Local { .. }
                | CoreInstanceEvidence::Imported { .. }
        ))
    .then_some(method)
}
fn operation_arity(name: &str) -> Option<usize> {
    Some(match name {
        "std/effect::succeed"
        | "effect.succeed"
        | "std/effect::fail"
        | "effect.fail"
        | "std/effect::defer"
        | "std/effect::scoped"
        | "std/effect::service"
        | "std/ref::make"
        | "std/ref::get"
        | "std/prelude::println"
        | "console.println"
        | "std/prelude::print"
        | "console.print"
        | "std/console::print"
        | "std/console::println"
        | "std/console::error"
        | "std/console::errorLine"
        | "std/console::flush" => 1,
        "std/effect::acquireRelease"
        | "std/effect::ensuring"
        | "std/effect::onCancel"
        | "std/effect::recover"
        | "std/effect::flatMap"
        | "std/effect::provide"
        | "std/effect::provideSome"
        | "std/effect::mapError"
        | "effect.mapError"
        | "std/ref::set"
        | "std/ref::update"
        | "std/ref::modify" => 2,
        "std/effect::bracket" => 3,
        _ => return None,
    })
}

fn decision_test_path(test: &CoreDecisionTest) -> Option<&[CoreDecisionProjection]> {
    match test {
        CoreDecisionTest::Integer { path, .. }
        | CoreDecisionTest::String { path, .. }
        | CoreDecisionTest::Boolean { path, .. }
        | CoreDecisionTest::Constructor { path, .. }
        | CoreDecisionTest::ArrayLength { path, .. }
        | CoreDecisionTest::ListLength { path, .. } => Some(path),
        _ => None,
    }
}

fn decision_test_path_mut(test: &mut CoreDecisionTest) -> Option<&mut Vec<CoreDecisionProjection>> {
    match test {
        CoreDecisionTest::Integer { path, .. }
        | CoreDecisionTest::String { path, .. }
        | CoreDecisionTest::Boolean { path, .. }
        | CoreDecisionTest::Constructor { path, .. }
        | CoreDecisionTest::ArrayLength { path, .. }
        | CoreDecisionTest::ListLength { path, .. } => Some(path),
        _ => None,
    }
}
