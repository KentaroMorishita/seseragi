//! Conversion rules of spec chapter 8 that the converter once ignored or
//! applied differently.

use seseragi_dts::{
    convert_entry, ConversionDiagnostic, ConversionInput, ConversionResult, DiagnosticSeverity,
    HostMetadata,
};

const TASK: &str =
    "schema = 1\n[entries.api]\ndeclaration = 'api.d.ts'\nspecifier = './api.js'\noutput = 'api'\n";

fn convert(source: &str, settings: &str, previous: Option<&str>) -> ConversionResult {
    convert_entry(&ConversionInput {
        settings,
        entry: "api",
        declaration: source,
        host: HostMetadata {
            manifest: "{}",
            resolved_package: None,
        },
        previous_metadata: previous,
    })
    .unwrap()
}

fn source_of(result: &ConversionResult) -> &str {
    &result
        .generated
        .as_ref()
        .unwrap_or_else(|| panic!("{:?}", result.diagnostics))
        .source
}

fn report_of(result: &ConversionResult) -> serde_json::Value {
    serde_json::from_str(&result.generated.as_ref().unwrap().report).unwrap()
}

fn errors(result: &ConversionResult) -> Vec<&ConversionDiagnostic> {
    result
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
        .collect()
}

#[test]
fn void_is_unit_only_as_a_function_or_callback_result() {
    let result = convert(
        "export declare function c(x: void, y: void | null): void;\n\
         export declare function p(f: () => void): Promise<void>;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("task fn c x: Js.Undefined -> y: Js.NullOr<Js.Undefined> -> Unit"),
        "{source}"
    );
    assert!(
        source.contains("task fn p f: Js.Callback<Unit, Unit> -> Unit"),
        "{source}"
    );
}

#[test]
fn a_readonly_tuple_becomes_a_seseragi_tuple() {
    let result = convert(
        "export declare function t(pair: readonly [string, number]): void;\n",
        TASK,
        None,
    );
    assert!(
        source_of(&result).contains("task fn t pair: (String, Float) -> Unit"),
        "{}",
        source_of(&result)
    );
}

#[test]
fn a_mutable_tuple_needs_an_adapter_or_an_approved_fallback() {
    let source = "export declare function t(pair: [string, number]): void;\n\
         export declare function r(): readonly [string, [number, boolean]];\n";
    let result = convert(source, TASK, None);
    let messages = result
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "SES-F0101")
        .map(|diagnostic| {
            (
                diagnostic.symbol.clone().unwrap_or_default(),
                diagnostic.message.clone(),
            )
        })
        .collect::<Vec<_>>();
    for symbol in ["t", "r"] {
        assert!(
            messages.iter().any(|(owner, message)| owner == symbol
                && message.starts_with("a mutable tuple is not converted")
                && message.contains("approve `type = \"Js.Unknown\"`")),
            "{symbol}: {messages:?}"
        );
    }

    let settings =
        format!("{TASK}[entries.api.symbols.\"t\".parameters.\"pair\"]\ntype = 'Js.Unknown'\n");
    let result = convert(
        "export declare function t(pair: [string, number]): void;\n",
        &settings,
        None,
    );
    assert!(source_of(&result).contains("task fn t pair: Js.Unknown -> Unit"));

    // A named mutable tuple keeps its host identity.
    let result = convert(
        "export type Pair = [string, number];\nexport declare function n(pair: Pair): void;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("opaque type Pair"), "{source}");
    assert!(source.contains("task fn n pair: Pair -> Unit"), "{source}");
}

#[test]
fn a_pure_load_module_still_needs_a_pure_mode_per_function() {
    let settings =
        format!("{TASK}evaluation = 'pure'\n[entries.api.symbols.\"approved\"]\nmode = 'pure'\n");
    let result = convert(
        "export declare function plain(): string;\nexport declare function approved(): string;\n",
        &settings,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("task fn plain -> String"), "{source}");
    assert!(source.contains("pure fn approved -> String"), "{source}");
}

#[test]
fn exports_without_a_generated_binding_are_reported() {
    let result = convert(
        "export declare const v: string;\n\
         export declare let w: number;\n\
         export declare class Counter {\n\
           constructor(start: number);\n\
           private secret: string;\n\
           protected hidden(): void;\n\
           increment(by: number): number;\n\
           static create(): Counter;\n\
         }\n\
         export declare enum Color { Red, Green = 3 }\n\
         export declare namespace util { const k: string; function trim(s: string): string; }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("opaque type Counter"), "{source}");
    assert!(source.contains("opaque type Color"), "{source}");
    assert!(
        source.contains("task fn trim s: String -> String"),
        "{source}"
    );
    let report = report_of(&result);
    let unsupported = report["unsupported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        unsupported,
        [
            "./api.js::Color.Green::value",
            "./api.js::Color.Red::value",
            "./api.js::Counter.create::value",
            "./api.js::util.k::value",
            "./api.js::v::value",
            "./api.js::w::value",
        ]
    );
    assert!(
        source.contains("task constructor fn newCounter start: Float -> Counter = \"Counter\""),
        "{source}"
    );
    assert!(
        source.contains("task method fn increment self: Counter -> by: Float -> Float"),
        "{source}"
    );
    assert!(!source.contains("secret"), "{source}");
    assert!(!source.contains("hidden"), "{source}");
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), unsupported.len());
    assert!(warnings
        .iter()
        .all(|warning| warning["code"] == "SES-F0104"));
    assert!(errors(&result).is_empty());
}

#[test]
fn values_exported_through_an_export_list_are_reported_under_their_public_name() {
    let result = convert(
        "declare const v: string;\ndeclare const hidden: string;\ndeclare function f(): void;\n\
         export { v as visible, f };\n",
        TASK,
        None,
    );
    assert_eq!(
        report_of(&result)["unsupported"],
        serde_json::json!(["./api.js::visible::value"])
    );
}

#[test]
fn include_limits_the_reported_exports() {
    let settings = format!("{TASK}include = ['f']\n");
    let result = convert(
        "export declare const v: string;\nexport declare function f(): void;\n",
        &settings,
        None,
    );
    assert_eq!(report_of(&result)["unsupported"], serde_json::json!([]));
}

#[test]
fn settings_that_do_not_fit_the_declaration_are_errors() {
    let declaration = "export declare function f(a: number, g: (x: number) => void): number;\n\
                       export declare function p(a: string): number;\n\
                       export declare function p(a: Uint8Array): number;\n\
                       export interface C { readonly a: string }\n";
    let selected = "[entries.api.symbols.\"p\".overloads.\"pText\"]\nsignature = 0\n";
    let callback = "lifetime = 'during-call'\ninvocation = 'sync'\nconcurrency = 'serialized'\n";
    for (setting, expected) in [
        (
            "[entries.api.symbols.\"f\".parameters.\"b\"]\ntype = 'Int'\n".to_owned(),
            "`f` has no parameter `b` for its `parameters` setting",
        ),
        (
            format!("[entries.api.symbols.\"f\".callbacks.\"b\"]\n{callback}"),
            "`f` has no parameter `b` for its `callbacks` setting",
        ),
        (
            format!("[entries.api.symbols.\"f\".callbacks.\"a\"]\n{callback}"),
            "parameter `a` of `f` is not a function",
        ),
        (
            "[entries.api.symbols.\"f\".overloads.\"x\"]\nsignature = 0\n".to_owned(),
            "`f` is not overloaded",
        ),
        (
            "[entries.api.symbols.\"p\".overloads.\"pAgain\"]\nsignature = 0\n".to_owned(),
            "overload selections `pAgain` and `pText` both use signature 0",
        ),
        (
            "[entries.api.symbols.\"p\"]\nlocal = 'q'\n".to_owned(),
            "`local` does not apply to overloaded `p`",
        ),
        (
            "[entries.api.symbols.\"C\"]\nresult = { type = 'Int' }\n".to_owned(),
            "`result` setting does not apply to `C`, which is a type",
        ),
        (
            "[entries.api.symbols.\"f\".union]\ndiscriminator = 'type'\n".to_owned(),
            "`union` setting does not apply to `f`, which is a function",
        ),
    ] {
        let settings = format!("{TASK}{selected}{setting}");
        let result = convert(declaration, &settings, None);
        assert!(result.generated.is_none(), "{setting}");
        assert!(
            errors(&result)
                .iter()
                .any(|error| error.code == "SES-F0102" && error.message.contains(expected)),
            "{setting}: {:?}",
            result.diagnostics
        );
    }
    let fitting =
        format!("{TASK}{selected}[entries.api.symbols.\"f\".callbacks.\"g\"]\n{callback}");
    assert!(errors(&convert(declaration, &fitting, None)).is_empty());
}

#[test]
fn js_unknown_is_an_approved_fallback_with_a_warning() {
    let settings =
        format!("{TASK}[entries.api.symbols.\"v\".parameters.\"x\"]\ntype = 'Js.Unknown'\n");
    let result = convert(
        "export declare function v(x: string | number): void;\n",
        &settings,
        None,
    );
    assert!(source_of(&result).contains("task fn v x: Js.Unknown -> Unit"));
    let warnings = report_of(&result)["warnings"].clone();
    assert_eq!(warnings[0]["code"], "SES-F0101");
    assert_eq!(warnings[0]["symbol"], "v");
}

#[test]
fn unsupported_types_name_the_fallback_for_their_symbol() {
    let result = convert(
        "export declare function d(x: any): void;\nexport declare function u(x: string | number): void;\n",
        TASK,
        None,
    );
    let messages = errors(&result)
        .iter()
        .map(|error| (error.symbol.clone().unwrap(), error.message.clone()))
        .collect::<Vec<_>>();
    assert!(messages
        .iter()
        .any(|(symbol, message)| symbol == "d"
            && message.contains("set `unsafe_any = true` for `d`")));
    assert!(messages
        .iter()
        .any(|(symbol, message)| symbol == "u"
            && message.contains("approve `type = \"Js.Unknown\"`")));
}

#[test]
fn configured_local_names_rename_types_and_namespaces() {
    let settings = format!(
        "{TASK}[entries.api.symbols.\"C\"]\nlocal = 'Renamed'\n[entries.api.symbols.\"util\"]\nlocal = 'tools'\n"
    );
    let result = convert(
        "export interface C { readonly a: string }\n\
         export declare function use(c: C): void;\n\
         export declare namespace util { interface D {} function trim(d: D): string; }\n",
        &settings,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("opaque type Renamed\n"), "{source}");
    assert!(
        source.contains("task fn use c: Renamed -> Unit"),
        "{source}"
    );
    assert!(source.contains("namespace tools = \"util\" {"), "{source}");
    assert!(
        source.contains("task fn trim d: tools.D -> String"),
        "{source}"
    );
    let invalid = format!("{TASK}[entries.api.symbols.\"C\"]\nlocal = 'lower'\n");
    let result = convert(
        "export interface C { readonly a: string }\n",
        &invalid,
        None,
    );
    assert!(errors(&result).iter().any(|error| error
        .message
        .contains("`lower` is not a valid type identifier")));
}

#[test]
fn regeneration_warns_about_changed_and_removed_bindings() {
    let first = convert(
        "export declare function keep(): string;\n\
         export declare function change(id: bigint): string;\n\
         export declare function drop(): void;\n",
        TASK,
        None,
    );
    let previous = first.generated.unwrap().metadata;
    let second = convert(
        "export declare function keep(): string;\nexport declare function change(id: string): string;\n",
        TASK,
        Some(&previous),
    );
    let warnings = second
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "SES-F0103")
        .map(|diagnostic| diagnostic.symbol.clone().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(warnings, ["change", "drop"]);
    let report = report_of(&second);
    assert_eq!(
        report["changed"],
        serde_json::json!(["./api.js::change::value"])
    );
    assert_eq!(
        report["removed"],
        serde_json::json!(["./api.js::drop::value"])
    );
    assert_eq!(report["warnings"].as_array().unwrap().len(), 2);
}

#[test]
fn configured_local_names_must_not_collide() {
    let declaration = "export declare class C { private constructor(); }\n\
                       export declare class D { private constructor(); }\n\
                       export declare namespace m { function f(): void; }\n\
                       export declare namespace n { function g(): void; }\n\
                       export declare function tools(): void;\n";
    for setting in [
        "[entries.api.symbols.\"C\"]\nlocal = 'Same'\n[entries.api.symbols.\"D\"]\nlocal = 'Same'\n",
        "[entries.api.symbols.\"C\"]\nlocal = 'D'\n",
        "[entries.api.symbols.\"m\"]\nlocal = 'n'\n",
        "[entries.api.symbols.\"m\"]\nlocal = 'tools'\n",
        "[entries.api.symbols.\"tools\"]\nlocal = 'n'\n",
    ] {
        let result = convert(declaration, &format!("{TASK}{setting}"), None);
        assert!(result.generated.is_none(), "{setting}");
        assert!(
            errors(&result)
                .iter()
                .any(|error| error.code == "SES-F0104" && error.message.contains("collides with")),
            "{setting}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn class_members_generate_foreign_constructor_method_and_property_bindings() {
    let result = convert(
        "export declare class Client {\n\
           constructor(url: string);\n\
           readonly name: string;\n\
           tag?: string;\n\
           private secret: string;\n\
           protected hidden(): void;\n\
           query(sql: string): Promise<string>;\n\
           static create(): Client;\n\
         }\n\
         export declare class Box<T> {\n\
           constructor(value: T);\n\
           readonly value: T;\n\
           get(): T;\n\
         }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("opaque type Client"), "{source}");
    assert!(
        source.contains("task constructor fn newClient url: String -> Client = \"Client\""),
        "{source}"
    );
    assert!(
        source.contains("task property fn name self: Client -> String"),
        "{source}"
    );
    assert!(
        source.contains("task property fn tag self: Client -> Js.UndefinedOr<String>"),
        "{source}"
    );
    assert!(
        source.contains("task method fn query self: Client -> sql: String -> String"),
        "{source}"
    );
    assert!(!source.contains("secret"), "{source}");
    assert!(!source.contains("hidden"), "{source}");
    assert!(source.contains("opaque type Box<A>"), "{source}");
    assert!(
        source.contains("task constructor fn newBox<A> value: A -> Box<A> = \"Box\""),
        "{source}"
    );
    assert!(
        source.contains("task property fn value<A> self: Box<A> -> A"),
        "{source}"
    );
    assert!(
        source.contains("task method fn get<A> self: Box<A> -> A"),
        "{source}"
    );
    let report = report_of(&result);
    assert_eq!(
        report["unsupported"],
        serde_json::json!(["./api.js::Client.create::value"])
    );
    assert!(errors(&result).is_empty());
}

#[test]
fn class_member_collisions_use_a_stable_fallback_name_with_a_warning() {
    let result = convert(
        "export declare function close(): void;\n\
         export declare class Stream {\n\
           close(): void;\n\
         }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("task fn close -> Unit"), "{source}");
    assert!(
        source.contains("task method fn close__")
            && source.contains("self: Stream -> Unit = \"close\""),
        "{source}"
    );
    let report = report_of(&result);
    let warnings = report["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|warning| {
            warning["code"] == "SES-F0104" && warning["symbol"] == "Stream.close"
        }),
        "{warnings:?}"
    );
    assert!(errors(&result).is_empty());
}

#[test]
fn discriminated_union_opt_in_generates_adt_decoder_and_encoder() {
    let settings = format!(
        "{TASK}\
         [entries.api.symbols.\"Event\".union]\n\
         discriminator = 'type'\n\
         [entries.api.symbols.\"Event\".union.variants]\n\
         'user-created' = 'UserCreated'\n"
    );
    let result = convert(
        "export type Event =\n\
           | { readonly type: 'user-created'; readonly user_id: string; readonly label?: string }\n\
           | { readonly type: 'ping' };\n",
        &settings,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("import * as json from \"std/json\""),
        "{source}"
    );
    assert!(
        source.contains("import * as map from \"std/map\""),
        "{source}"
    );
    assert!(
        source.contains(
            "pub type Event =\n  | UserCreated { label: Maybe<String>, userId: String }\n  | Ping"
        ),
        "{source}"
    );
    assert!(
        source.contains("pub fn decodeEvent value: json.Json -> Either<json.DecodeError, Event>"),
        "{source}"
    );
    assert!(
        source.contains("json.optionalField \"label\" decodeJson"),
        "{source}"
    );
    assert!(
        source.contains("json.field \"user_id\" decodeJson"),
        "{source}"
    );
    assert!(source.contains("json.UnknownJsonTag other"), "{source}");
    assert!(
        source.contains("pub fn encodeEvent value: Event -> json.Json"),
        "{source}"
    );
    assert!(
        source.contains("map.insert \"type\" (json.JsonString \"user-created\") (map.empty ())"),
        "{source}"
    );
    assert!(
        source.contains("map.insert \"user_id\" (encodeJson userId)"),
        "{source}"
    );
    assert!(
        source.contains("UserCreated ({ label: label, userId: userId })"),
        "{source}"
    );
    assert!(
        source.contains("UserCreated ({ label, userId })"),
        "{source}"
    );
    assert!(source.contains("let __dtsMap0 ="), "{source}");
    assert!(!source.contains("Just fieldValue"), "{source}");
    assert!(!source.contains("opaque type Event"), "{source}");
    let metadata: serde_json::Value =
        serde_json::from_str(&result.generated.as_ref().unwrap().metadata).unwrap();
    let rules = metadata["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["rule"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        rules,
        [
            "discriminated-union-adt",
            "discriminated-union-decoder",
            "discriminated-union-encoder"
        ]
    );
    assert!(errors(&result).is_empty());
}

#[test]
fn discriminated_union_rejects_invalid_shapes_and_overrides() {
    let settings = format!("{TASK}[entries.api.symbols.\"Bad\".union]\ndiscriminator = 'type'\n");
    for (declaration, expected) in [
        (
            "export type Bad = { readonly kind: 'a' } | { readonly type: 'b' };\n",
            "missing discriminator field `type`",
        ),
        (
            "export type Bad = { readonly type: 'a'; id: string } | { readonly type: 'b' };\n",
            "must be readonly",
        ),
        (
            "export type Bad = { readonly type: 'a'; readonly id: string } | { readonly type: 'a' };\n",
            "duplicate discriminator value `a`",
        ),
    ] {
        let result = convert(declaration, &settings, None);
        assert!(result.generated.is_none(), "{declaration}");
        assert!(
            errors(&result)
                .iter()
                .any(|error| error.code == "SES-F0102" && error.message.contains(expected)),
            "{declaration}: {:?}",
            result.diagnostics
        );
    }

    let unused_override =
        format!("{settings}[entries.api.symbols.\"Bad\".union.variants]\nmissing = 'Missing'\n");
    let result = convert(
        "export type Bad = { readonly type: 'ok' } | { readonly type: 'err' };\n",
        &unused_override,
        None,
    );
    assert!(result.generated.is_none());
    assert!(
        errors(&result)
            .iter()
            .any(|error| error.code == "SES-F0102" && error.message.contains("does not match")),
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn discriminated_union_multiple_optional_fields_encode_linearly_without_name_collision() {
    let settings =
        format!("{TASK}[entries.api.symbols.\"Payload\".union]\ndiscriminator = 'type'\n");
    let result = convert(
        "export type Payload =\n\
           | { readonly type: 'a'; readonly f1?: string; readonly f2?: string; readonly f3?: string; readonly f4?: string; readonly fieldValue?: string; readonly __dtsMap0?: string; readonly __dtsVal1?: string }\n\
           | { readonly type: 'b' };\n",
        &settings,
        None,
    );
    assert!(errors(&result).is_empty(), "{:?}", result.diagnostics);
    let source = source_of(&result);
    assert_eq!(
        source.matches("map.insert \"type\"").count(),
        2,
        "encoder must emit discriminator insertion once per variant (linear size): {source}"
    );
    assert!(!source.contains("Just fieldValue"), "{source}");
    assert!(source.contains("let __dtsMap0 ="), "{source}");
    assert!(source.contains("let __dtsMap7 ="), "{source}");
}

const WATCHER: &str =
    "export declare class Subscription { private constructor(); unsubscribe(): void }\n\
    export declare function watch(listener: (event: string) => void): () => void;\n\
    export declare function subscribe(listener: (event: string) => void): Subscription;\n\
    export declare function open(listener: (event: string) => void): number;\n\
    export declare function close(id: number): void;\n\
    export declare function closeText(id: string): void;\n\
    export declare function visit(step: (event: string) => void): Promise<void>;\n";

fn callback(symbol: &str, parameter: &str, lifetime: &str, release: &str) -> String {
    let release = if release.is_empty() {
        String::new()
    } else {
        format!("release = '{release}'\n")
    };
    format!(
        "[entries.api.symbols.\"{symbol}\".callbacks.\"{parameter}\"]\nlifetime = '{lifetime}'\ninvocation = 'sync'\nconcurrency = 'serialized'\n{release}"
    )
}

#[test]
fn callback_lifetimes_are_written_with_their_release_tasks() {
    let settings = format!(
        "{TASK}{}{}{}{}",
        callback("open", "listener", "retained", "function:close"),
        callback("subscribe", "listener", "retained", "method:unsubscribe"),
        callback("visit", "step", "until-settled", ""),
        callback("watch", "listener", "retained", "return-disposer"),
    );
    let declaration = WATCHER.replace("watch(listener:", "watch(listener?:");
    let result = convert(&declaration, &settings, None);
    let source = source_of(&result);
    let flat = source.split_whitespace().collect::<Vec<_>>().join(" ");
    for expected in [
        "opaque type WatchRegistration",
        "task fn watch listener: retained (String -> Unit) -> WatchRegistration",
        "task fn releaseWatch registration: WatchRegistration -> Unit = release watch",
        "= release subscribe method \"unsubscribe\"",
        "= release open function \"close\"",
        "task fn visit step: until-settled (String -> Unit) -> Unit",
    ] {
        assert!(flat.contains(expected), "{expected}\n{source}");
    }
}

#[test]
fn a_release_setting_must_fit_the_registering_function() {
    for (declaration, settings, expected) in [
        (
            WATCHER,
            callback("open", "listener", "retained", "return-disposer"),
            "requires a function without parameters as the only result",
        ),
        (
            "export interface Subscription { readonly unsubscribe: () => void }\n\
             export declare function subscribe(listener: (event: string) => void): Subscription;\n",
            callback("subscribe", "listener", "retained", "method:close"),
            "has no method `close`",
        ),
        (
            "export interface Subscription { unsubscribe(): void }\n\
             export declare function subscribe(listener: (event: string) => void): Subscription;\n",
            callback("subscribe", "listener", "retained", "method:unsubscribe"),
            "the members of the result type are not resolved",
        ),
        (
            WATCHER,
            callback("open", "listener", "retained", "function:closeText"),
            "export `closeText` does not take the result",
        ),
        (
            WATCHER,
            format!(
                "[entries.api.symbols.\"open\".parameters.\"listener\"]\ntype = 'Js.Unknown'\n{}",
                callback("open", "listener", "retained", "function:close")
            ),
            "cannot have both a `parameters` type",
        ),
        (
            WATCHER,
            callback("open", "listener", "retained", "off"),
            "unknown `release` setting `off`",
        ),
        (
            "export interface WatchRegistration { readonly a: string }\n\
             export declare function watch(listener: (event: string) => void): () => void;\n",
            callback("watch", "listener", "retained", "return-disposer"),
            "collides with `WatchRegistration`",
        ),
    ] {
        let result = convert(declaration, &format!("{TASK}{settings}"), None);
        assert!(result.generated.is_none(), "{settings}");
        assert!(
            errors(&result)
                .iter()
                .any(|error| error.message.contains(expected)),
            "{settings}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn a_kept_promise_callback_returns_a_promise_to_the_host() {
    let declaration =
        "export declare function each(step: (event: string) => Promise<number>): Promise<void>;\n";
    for (lifetime, expected) in [
        ("during-call", "each step: (String -> Float) -> Unit"),
        (
            "until-settled",
            "each step: until-settled (String -> Js.Promise<Float>) -> Unit",
        ),
    ] {
        let settings = callback("each", "step", lifetime, "").replace("'sync'", "'promise'");
        let result = convert(declaration, &format!("{TASK}{settings}"), None);
        let source = source_of(&result);
        let flat = source.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains(expected), "{lifetime}\n{source}");
    }
}

#[test]
fn a_registration_in_a_namespace_is_written_with_its_path() {
    let declaration = "export declare namespace events {\n  function watch(listener: (event: string) => void): () => void;\n}\n";
    let settings = callback("events.watch", "listener", "retained", "return-disposer");
    let result = convert(declaration, &format!("{TASK}{settings}"), None);
    let source = source_of(&result);
    let flat = source.split_whitespace().collect::<Vec<_>>().join(" ");
    for expected in [
        "opaque type WatchRegistration",
        "-> events.WatchRegistration",
        "releaseWatch registration: events.WatchRegistration -> Unit = release watch",
    ] {
        assert!(flat.contains(expected), "{expected}\n{source}");
    }
}

#[test]
fn a_release_function_belongs_to_the_namespace_of_its_registration() {
    let declaration = "export declare function open(listener: (event: string) => void): number;\n\
        export declare function close(id: number): void;\n\
        export declare namespace events {\n\
        \x20 function open(listener: (event: string) => void): number;\n\
        \x20 function close(id: number): void;\n}\n";
    let settings = callback(
        "events.open",
        "listener",
        "retained",
        "function:events.close",
    );
    let result = convert(declaration, &format!("{TASK}{settings}"), None);
    let source = source_of(&result);
    assert!(
        source.contains("release open function \"close\""),
        "{source}"
    );
    for (symbol, release) in [
        ("events.open", "function:close"),
        ("open", "function:events.close"),
    ] {
        let settings = callback(symbol, "listener", "retained", release);
        let result = convert(declaration, &format!("{TASK}{settings}"), None);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|item| item.code == "SES-F0102"
                    && item
                        .message
                        .contains("must name a function of the namespace")),
            "{symbol} {release}: {:?}",
            result.diagnostics
        );
    }
}

fn warnings(result: &ConversionResult) -> Vec<&str> {
    result
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "SES-F0104")
        .inspect(|diagnostic| assert_eq!(diagnostic.severity, DiagnosticSeverity::Warning))
        .map(|diagnostic| diagnostic.message.as_str())
        .collect()
}

#[test]
fn a_rest_parameter_takes_an_array_after_optional_parameters() {
    let result = convert(
        "export declare function log(message?: string, ...rest: string[]): void;\n\
         export declare function all(...r: readonly number[]): void;\n\
         export declare class C { constructor(...x: string[]); m(...y: string[]): void; }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    for expected in [
        "task fn log message: Js.UndefinedOr<String> -> ...rest: Array<String> -> Unit",
        "task fn all ...r: Array<Float> -> Unit",
        "task constructor fn newC ...x: Array<String> -> C",
        "task method fn m self: C -> ...y: Array<String> -> Unit",
    ] {
        assert!(source.contains(expected), "{source}");
    }

    let tuple = convert(
        "export declare function t(...r: readonly [string, number]): void;\n",
        TASK,
        None,
    );
    assert!(tuple.generated.is_none());
    assert_eq!(errors(&tuple)[0].code, "SES-F0101");
}

#[test]
fn a_parameter_name_that_seseragi_rejects_is_replaced_without_a_warning() {
    let result = convert(
        "export declare function f(type: string, fn: string, $el: string, _: string, Value: string): void;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("task fn f type: String -> fn__"),
        "{source}"
    );
    assert!(source.contains("-> el: String -> tsValue__"), "{source}");
    assert!(source.contains("-> value: String"), "{source}");
    assert_eq!(result.diagnostics, []);
}

#[test]
fn names_that_collide_or_cannot_be_written_get_a_reported_fallback() {
    let result = convert(
        "export declare function dup_name(x: string): string;\n\
         export declare function dupName(x: string): string;\n\
         export interface foo_bar { x: number }\n\
         export interface FooBar { y: number }\n\
         export declare function use(x: foo_bar, y: FooBar): void;\n\
         export declare namespace user_data { interface T { a: number } }\n\
         export declare namespace userData { function b(x: user_data.T): void }\n\
         export declare function 日本(x: string): string;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    let metadata: serde_json::Value =
        serde_json::from_str(&result.generated.as_ref().unwrap().metadata).unwrap();
    let local = |path: &str| {
        metadata["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .find(|symbol| symbol["publicPath"] == path)
            .unwrap()["localName"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(local("dupName"), "dupName");
    assert_eq!(local("FooBar"), "FooBar");
    assert_eq!(local("userData"), "userData");
    let (function, ty, namespace) = (local("dup_name"), local("foo_bar"), local("user_data"));
    assert!(function.starts_with("dupName__"), "{function}");
    assert!(ty.starts_with("FooBar__"), "{ty}");
    assert!(namespace.starts_with("userData__"), "{namespace}");
    assert!(local("日本").starts_with("tsValue__"));
    assert!(
        source.contains(&format!("task fn use x: {ty} -> y: FooBar -> Unit")),
        "{source}"
    );
    assert!(
        source.contains(&format!("task fn b x: {namespace}.T -> Unit")),
        "{source}"
    );
    assert_eq!(warnings(&result).len(), 4, "{:?}", result.diagnostics);
}

#[test]
fn a_nested_namespace_without_export_is_converted() {
    let result = convert(
        "export declare namespace M {\n\
           function a(): void;\n\
           namespace deep { function z(): void }\n\
         }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("namespace deep {"), "{source}");
    assert!(source.contains("task fn z -> Unit"), "{source}");
}

#[test]
fn a_callback_keeps_its_promise_and_its_optional_parameters() {
    let result = convert(
        "export declare function each(cb: (x: string) => Promise<string>): void;\n\
         export declare function some(cb: (x?: string) => void): void;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("each cb: Js.Callback<String, Js.Promise<String>> -> Unit"),
        "{source}"
    );
    assert!(
        source.contains("some cb: Js.Callback<Js.UndefinedOr<String>, Unit> -> Unit"),
        "{source}"
    );
}

#[test]
fn the_parameters_of_one_function_have_different_names() {
    let result = convert(
        "export declare function f($el: string, el: string): void;\n\
         export declare function g($rest: string, ...rest: string[]): void;\n\
         export declare function h(True: string, self: string): void;\n\
         export declare class C { constructor($a: string, a: string); m(self: string): void; }\n\
         export declare function k(X: string, x: string): void;\n\
         export declare function l(URL: string, 名前: string, Ω: string): void;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    for expected in [
        "fn f el__",
        "-> el: String -> Unit",
        "fn g rest__",
        "-> ...rest: Array<String> -> Unit",
        "fn h true__",
        "-> self: String -> Unit",
        "fn newC a__",
        "-> a: String -> C",
        "fn m self: C -> self__",
        "fn k x__",
        "-> x: String -> Unit",
        "fn l url: String -> 名前: String -> tsValue__",
    ] {
        assert!(source.contains(expected), "{expected}: {source}");
    }
}

#[test]
fn a_callback_with_a_rest_parameter_needs_an_adapter() {
    let result = convert(
        "export declare function f(cb: (...values: string[]) => void): void;\n",
        TASK,
        None,
    );
    assert!(result.generated.is_none());
    assert_eq!(errors(&result)[0].code, "SES-F0101");
}

#[test]
fn declarations_of_different_kinds_with_one_name_are_all_converted() {
    let result = convert(
        "export declare namespace Foo { function bar(): void; interface T { a: 1 } }\n\
         export declare class Foo { m(): void }\n\
         export declare function q(x: Foo.T, y: Foo): void;\n\
         export interface Make { a: string }\n\
         export declare function Make(x: string): Make;\n\
         export declare namespace Make { function again(x: Make): Make }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    for expected in [
        "  opaque type Foo\n",
        "  task method fn m self: Foo -> Unit\n",
        "  namespace foo = \"Foo\" {\n",
        "    opaque type T\n",
        "    task fn bar -> Unit\n",
        "  task fn q x: foo.T -> y: Foo -> Unit\n",
        "  opaque type Make\n",
        "  task fn make x: String -> Make = \"Make\"\n",
        "  namespace make = \"Make\" {\n",
        "    task fn again x: Make -> Make\n",
    ] {
        assert!(source.contains(expected), "{expected}: {source}");
    }
    assert_eq!(result.diagnostics, []);
}

#[test]
fn settings_name_a_merged_declaration_with_its_kind() {
    let declaration = "export interface Make { a: string }\n\
         export declare function Make(x: string): Make;\n\
         export declare namespace Make { function again(): Make; interface T { b: 1 } }\n\
         export declare function use(x: Make.T): void;\n";
    let symbols = |settings: &str| format!("{TASK}{settings}");
    let result = convert(
        declaration,
        &symbols(
            "[entries.api.symbols.'Make']\nlocal = 'create'\n\
             [entries.api.symbols.'Make#type']\nlocal = 'Made'\n\
             [entries.api.symbols.'Make#namespace']\nlocal = 'makes'\n",
        ),
        None,
    );
    let source = source_of(&result);
    for expected in [
        "opaque type Made\n",
        "task fn create x: String -> Made = \"Make\"\n",
        "namespace makes = \"Make\" {\n",
        "task fn use x: makes.T -> Unit\n",
    ] {
        assert!(source.contains(expected), "{expected}: {source}");
    }

    let only = convert(
        declaration,
        &TASK.replace("output = 'api'", "output = 'api'\ninclude = ['Make.T']"),
        None,
    );
    let source = source_of(&only);
    assert!(source.contains("opaque type T"), "{source}");
    assert!(!source.contains("fn make"), "{source}");

    let unknown = convert(
        "export declare function f(): void;\n",
        &symbols("[entries.api.symbols.'f#namespace']\nlocal = 'g'\n"),
        None,
    );
    assert_eq!(errors(&unknown)[0].code, "SES-F0104");
}

#[test]
fn a_class_keeps_its_members_next_to_an_interface_in_any_order() {
    let class = "export declare class C { m(): void }\n";
    for interface in [
        "export interface C { extra(x: string): void }\n",
        "export interface C { size: number }\n",
    ] {
        for declaration in [format!("{class}{interface}"), format!("{interface}{class}")] {
            let result = convert(&declaration, TASK, None);
            let source = source_of(&result);
            assert!(
                source.contains("task method fn m self: C -> Unit"),
                "{declaration}{source}"
            );
        }
    }
}

#[test]
fn a_class_in_a_namespace_is_named_by_its_path() {
    let result = convert(
        "export declare namespace N { class K { constructor(a: string); m(): void } }\n\
         declare function impl(x: string): impl.R;\n\
         declare namespace impl { interface R { q: 1 } }\n\
         export { impl as made };\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    for expected in [
        "task constructor fn newK a: String -> n.K = \"K\"",
        "task method fn m self: n.K -> Unit",
        "task fn made x: String -> made.R",
    ] {
        assert!(source.contains(expected), "{expected}: {source}");
    }
}

#[test]
fn a_sync_callback_during_the_call_keeps_its_promise() {
    let settings = format!(
        "{TASK}[entries.api.symbols.each.callbacks.cb]\n\
         lifetime = 'during-call'\ninvocation = 'sync'\nconcurrency = 'serialized'\n"
    );
    let result = convert(
        "export declare function each(cb: (x: string) => Promise<string>): void;\n",
        &settings,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("each cb: (String -> Js.Promise<String>) -> Unit"),
        "{source}"
    );
}

#[test]
fn an_approved_callback_without_parameters_needs_an_adapter() {
    let settings = format!(
        "{TASK}[entries.api.symbols.on.callbacks.cb]\n\
         lifetime = 'retained'\ninvocation = 'sync'\nconcurrency = 'serialized'\n\
         release = 'return-disposer'\n"
    );
    let declaration = "export declare function on(cb: () => void): () => void;\n";
    let result = convert(declaration, &settings, None);
    assert!(result.generated.is_none());
    let error = errors(&result)[0];
    assert_eq!(error.code, "SES-F0102");
    assert!(
        error.message.contains("callback(undefined)"),
        "{}",
        error.message
    );
}

#[test]
fn a_function_does_not_take_or_give_a_generated_adt() {
    let settings = format!("{TASK}[entries.api.symbols.Ev.union]\ndiscriminator = 'type'\n");
    let union = "export type Ev = { readonly type: 'created'; readonly id: string } | { readonly type: 'deleted' };\n";
    for function in [
        "export declare function mk(): Ev;\n",
        "export declare function put(e: Ev): void;\n",
        "export declare function many(): readonly Ev[];\n",
    ] {
        let result = convert(&format!("{union}{function}"), &settings, None);
        assert!(result.generated.is_none(), "{function}");
        assert_eq!(errors(&result)[0].code, "SES-F0101", "{function}");
    }
    let approved = convert(
        &format!("{union}export declare function mk(): Ev;\n"),
        &format!("{settings}[entries.api.symbols.mk.result]\ntype = 'Js.Unknown'\n"),
        None,
    );
    assert!(source_of(&approved).contains("task fn mk -> Js.Unknown"));
}

#[test]
fn a_union_field_without_a_json_codec_stops_the_conversion() {
    let settings = format!("{TASK}[entries.api.symbols.Ev.union]\ndiscriminator = 'type'\n");
    let source = |field: &str| {
        format!("export type Ev = {{ readonly type: 'a'; readonly value: {field} }} | {{ readonly type: 'b' }};\n")
    };
    for (field, missing) in [
        ("number", "`Float`"),
        ("readonly number[]", "`Float`"),
        ("string | null", "`Js.NullOr`"),
        ("unknown", "`Js.Unknown`"),
    ] {
        let result = convert(&source(field), &settings, None);
        assert!(result.generated.is_none(), "{field}");
        let error = errors(&result)[0];
        assert_eq!(error.code, "SES-F0101", "{field}");
        assert!(error.message.contains(missing), "{}", error.message);
    }
    // Js.Unknown has no codec either, so the message does not suggest it.
    for field in ["string | boolean", "any"] {
        let result = convert(&source(field), &settings, None);
        let error = errors(&result)[0];
        assert_eq!(error.code, "SES-F0101", "{field}");
        assert!(
            error.message.contains("remove the `union` setting")
                && !error.message.contains("Js.Unknown"),
            "{}",
            error.message
        );
    }
    for field in ["string", "readonly string[]", "readonly [string, boolean]"] {
        source_of(&convert(&source(field), &settings, None));
    }
}

#[test]
fn only_a_promise_that_a_task_returns_is_awaited() {
    let result = convert(
        "export declare function take(p: Promise<string>, q?: Promise<void>): void;\n\
         export declare function each(cb: (p: Promise<string>) => void): void;\n\
         export declare function both(): readonly [Promise<string>, string];\n\
         export declare function all(): Promise<string>[];\n\
         export declare function maybe(): Promise<string> | undefined;\n\
         export declare function nested(): Promise<Promise<string>>;\n\
         export declare class C { readonly ready: Promise<string>; send(p: Promise<string>): Promise<string> }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    for binding in [
        "fn take p: Js.Promise<String> -> q: Js.UndefinedOr<Js.Promise<Unit>> -> Unit",
        "fn each cb: Js.Callback<Js.Promise<String>, Unit> -> Unit",
        "fn both -> (Js.Promise<String>, String)",
        "fn all -> Js.MutableArray<Js.Promise<String>>",
        "fn maybe -> Js.UndefinedOr<String>",
        "fn nested -> String",
        "property fn ready self: C -> String",
        "method fn send self: C -> p: Js.Promise<String> -> String",
    ] {
        assert!(source.contains(binding), "{binding}\n{source}");
    }
}

#[test]
fn a_tuple_without_two_elements_is_an_error() {
    for tuple in ["readonly []", "readonly [string]"] {
        let result = convert(
            &format!("export declare function f(a: {tuple}): void;\n"),
            TASK,
            None,
        );
        assert!(result.generated.is_none());
        let errors = errors(&result);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].code, "SES-F0101");
        assert!(errors[0].message.contains("at least two elements"));
    }
}

#[test]
fn a_type_parameter_never_hides_a_generated_type() {
    let result = convert(
        "export interface A { readonly x: string }\n\
         export declare function f<T, U>(a: A, b: T, c: U): T;\n\
         export declare class Box<T> { put(a: A, b: T): void }\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("fn f<B, C> a: A -> b: B -> c: C -> B"),
        "{source}"
    );
    assert!(source.contains("opaque type Box<B>"), "{source}");
    assert!(
        source.contains("fn put<B> self: Box<B> -> a: A -> b: B -> Unit"),
        "{source}"
    );
}

#[test]
fn a_declared_type_is_kept_apart_from_the_standard_type_of_its_name() {
    let result = convert(
        "export interface String { readonly x: string }\n\
         export interface Array<T> { readonly x: T }\n\
         export interface Promise<T> { readonly x: T }\n\
         export interface Uint8Array { readonly x: string }\n\
         export declare function f(a: string, b: String, c: Array<string>, d: Uint8Array): Promise<string>;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    let line = source
        .split("task fn f ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(line.starts_with("a: String -> b: String__"), "{source}");
    assert!(line.contains("-> c: Array__"), "{source}");
    assert!(
        line.contains("-> d: Uint8Array -> Promise<String>"),
        "{source}"
    );
    assert!(source.contains("opaque type String__"), "{source}");

    let settings = format!("{TASK}[entries.api.symbols.\"S\"]\nlocal = \"String\"\n");
    let result = convert(
        "export interface S { readonly x: string }\n",
        &settings,
        None,
    );
    assert_eq!(errors(&result).len(), 1, "{:?}", result.diagnostics);
}

#[test]
fn a_dotted_namespace_is_nested() {
    let result = convert(
        "export declare namespace A.B { function f(): void }\n\
         export declare module M { function g(): void }\n",
        TASK,
        None,
    );
    let source = source_of(&result)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        source.contains("namespace a = \"A\" { namespace b = \"B\" { task fn f -> Unit } }"),
        "{source}"
    );
    assert!(
        source.contains("namespace m = \"M\" { task fn g -> Unit }"),
        "{source}"
    );
}

#[test]
fn exports_from_outside_the_file_are_reported() {
    for (declaration, path) in [
        ("export * from \"./other\";", "export * from \"./other\""),
        (
            "export { g } from './other';",
            "export { g } from './other'",
        ),
        ("declare function f(): void;\nexport = f;", "export = f"),
        ("declare const x: string;\nexport default x;", "default"),
        (
            "declare module \"x\" { export function f(): void }",
            "module \"x\"",
        ),
    ] {
        let result = convert(declaration, TASK, None);
        assert!(errors(&result).is_empty(), "{:?}", result.diagnostics);
        let warnings = result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.symbol.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(warnings, [Some(path)], "{declaration}");
        let unsupported = report_of(&result)["unsupported"].to_string();
        assert!(!unsupported.eq("[]"), "{declaration}: {unsupported}");
    }
}

fn union_settings(name: &str) -> String {
    format!("[entries.api.symbols.\"{name}\".union]\ndiscriminator = \"type\"\n")
}

#[test]
fn a_union_never_hides_what_its_decoder_uses() {
    let result = convert(
        "export type E = { readonly type: \"left\"; readonly v: string } | { readonly type: \"right\" } | { readonly type: \"just\" };\n",
        &format!("{TASK}{}", union_settings("E")),
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("| Left__"), "{source}");
    assert!(source.contains("| Right__"), "{source}");
    assert!(source.contains("| Just\n"), "{source}");

    let result = convert(
        "export type E = { readonly type: \"just\"; readonly v?: string } | { readonly type: \"b\" };\n",
        &format!("{TASK}{}", union_settings("E")),
        None,
    );
    assert!(source_of(&result).contains("| Just__"));

    let result = convert(
        "export type E = { readonly type: 1 } | { readonly type: 2 };\n",
        &format!("{TASK}{}", union_settings("E")),
        None,
    );
    assert!(source_of(&result).contains("| TsType1__"));
}

#[test]
fn two_unions_do_not_share_a_variant_name() {
    let result = convert(
        "export type E = { readonly type: \"a\" } | { readonly type: \"b\" };\n\
         export type F = { readonly type: \"a\" } | { readonly type: \"c\" };\n",
        &format!("{TASK}{}{}", union_settings("E"), union_settings("F")),
        None,
    );
    let source = source_of(&result);
    assert_eq!(source.matches("| A\n").count(), 1, "{source}");
    assert_eq!(source.matches("| A__").count(), 1, "{source}");
}

#[test]
fn a_codec_name_that_is_taken_is_an_error() {
    for (declaration, union) in [
        (
            "export type Json = { readonly type: \"a\" } | { readonly type: \"b\" };\n",
            "Json",
        ),
        (
            "export type E = { readonly type: \"a\" } | { readonly type: \"b\" };\n\
             export declare function decodeE(a: string): void;\n",
            "E",
        ),
    ] {
        let result = convert(
            declaration,
            &format!("{TASK}{}", union_settings(union)),
            None,
        );
        let errors = errors(&result);
        assert!(!errors.is_empty(), "{declaration}");
        assert!(
            errors.iter().all(|error| error.code == "SES-F0104"),
            "{errors:?}"
        );
    }
}

fn converted(source: &str) -> String {
    source_of(&convert(source, TASK, None)).to_owned()
}

fn assert_lines(source: &str, lines: &[&str]) {
    for line in lines {
        assert!(source.contains(line), "missing `{line}` in\n{source}");
    }
}

#[test]
fn an_alias_is_converted_as_the_type_it_stands_for() {
    let source = converted(
        "export type Url = string;\n\
         export type Again = Url;\n\
         export type Reply = Promise<string>;\n\
         export type Names = readonly string[];\n\
         export type Pair = readonly [Url, number];\n\
         export type Handler = (event: Url) => void;\n\
         export type Maybe = Url | null;\n\
         export declare class Client { close(): void; }\n\
         export type Handle = Client;\n\
         export declare function a(x: Url, y: Again): Reply;\n\
         export declare function b(x: Names, y: Pair, z: Maybe): Handle;\n\
         export declare function c(x: Reply, on: Handler): void;\n",
    );
    assert_lines(
        &source,
        &[
            // A Task awaits the Promise that a function returns, and only that.
            "task fn a x: String -> y: String -> String\n",
            "task fn b x: Array<String> -> y: (String, Float) -> z: Js.NullOr<String> -> Client\n",
            "task fn c x: Js.Promise<String> -> on: Js.Callback<String, Unit> -> Unit\n",
        ],
    );
    assert_eq!(source.matches("opaque type").count(), 1, "{source}");
}

#[test]
fn a_generic_alias_takes_its_arguments() {
    let source = converted(
        "export type Reply<T> = Promise<T>;\n\
         export type List<T> = readonly T[];\n\
         export type Same<T> = T;\n\
         export type Swap<A, B> = readonly [B, A];\n\
         export type Text<T = string> = List<T>;\n\
         export declare function a(x: List<List<string>>): Reply<List<number>>;\n\
         export declare function b<T, U>(x: Swap<T, U>, y: Same<U>): T;\n\
         export declare function c(x: Text, y: Text<number>): void;\n",
    );
    assert_lines(
        &source,
        &[
            "task fn a x: Array<Array<String>> -> Array<Float>\n",
            "task fn b<A, B> x: (B, A) -> y: B -> A\n",
            "task fn c x: Array<String> -> y: Array<Float> -> Unit\n",
        ],
    );
    assert!(!source.contains("opaque type"), "{source}");
}

#[test]
fn an_alias_without_a_type_to_write_keeps_an_opaque_type() {
    let source = converted(
        "export type Mode = \"on\" | \"off\";\n\
         export type Shape = { name: string };\n\
         export type Any = any;\n\
         export type Id = string | number;\n\
         export type Loop = readonly Loop[];\n\
         export type Left = readonly Right[];\n\
         export type Right = readonly Left[];\n\
         export type Modes = readonly Mode[];\n\
         export declare enum Level { Low, High }\n\
         export type Levels = readonly Level[];\n\
         export declare function a(m: Mode, s: Shape, x: Any, i: Id): Loop;\n\
         export declare function b(x: Left, y: Modes): Levels;\n",
    );
    for name in [
        "Mode", "Shape", "Any", "Id", "Loop", "Left", "Right", "Level",
    ] {
        assert_lines(&source, &[&format!("opaque type {name}\n")]);
    }
    assert_lines(
        &source,
        &[
            "task fn a m: Mode -> s: Shape -> x: Any -> i: Id -> Loop\n",
            "task fn b x: Left -> y: Array<Mode> -> Array<Level>\n",
        ],
    );
}

#[test]
fn an_alias_may_go_through_a_type_that_names_it() {
    let source = converted(
        "export type Listener = (node: Node2) => void;\n\
         export interface Node2 { listen(on: Listener): void; }\n\
         export declare function a(on: Listener): Node2;\n",
    );
    assert_lines(
        &source,
        &[
            "opaque type Node2\n",
            "task fn a on: Js.Callback<Node2, Unit> -> Node2\n",
        ],
    );
}

#[test]
fn settings_for_an_alias_keep_its_type() {
    let settings = format!("{TASK}[entries.api.symbols.\"Url\"]\nlocal = 'Address'\n");
    let result = convert(
        "export type Url = string;\nexport declare function a(x: Url): void;\n",
        &settings,
        None,
    );
    assert_lines(
        source_of(&result),
        &["opaque type Address\n", "task fn a x: Address -> Unit\n"],
    );
}

#[test]
fn a_written_out_alias_stays_in_the_report() {
    let result = convert("export type Url = string;\n", TASK, None);
    let report = report_of(&result).to_string();

    assert!(errors(&result).is_empty());
    assert!(report.contains("written-out-type-alias"), "{report}");
}

#[test]
fn an_alias_that_grows_without_bound_keeps_an_opaque_type() {
    let mut declaration = "export type T0<T> = readonly [T, T];\n".to_owned();
    for index in 1..40 {
        declaration.push_str(&format!(
            "export type T{index}<T> = T{}<readonly [T, T]>;\n",
            index - 1
        ));
    }
    declaration.push_str("export declare function a(x: T39<string>): void;\n");
    let source = converted(&declaration);

    assert_lines(&source, &["task fn a x: "]);
    assert!(source.contains("opaque type"), "{source}");
}

#[test]
fn an_alias_of_a_generic_function_has_no_type_parameters() {
    let source = converted(
        "export type Same = <T>(x: T) => T;\n\
         export declare function a(x: Same): Same;\n",
    );
    assert_lines(
        &source,
        &["opaque type Same\n", "task fn a x: Same -> Same\n"],
    );
}

#[test]
fn a_named_type_that_can_be_null_keeps_its_name() {
    let result = convert(
        "export interface User { name: string }\n\
         export declare class Cat { meow(): string }\n\
         export type Same = User;\n\
         export declare function a(): User | null;\n\
         export declare function b(x: User | undefined): Cat | null;\n\
         export declare function c(): User | null | undefined;\n\
         export declare function d(): Promise<User | null>;\n\
         export declare function e(): readonly (User | null)[];\n\
         export declare function f(): User | Same | null;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    for expected in [
        "task fn a -> Js.NullOr<User>",
        "task fn b x: Js.UndefinedOr<User> -> Js.NullOr<Cat>",
        "task fn c -> Js.UndefinedOr<Js.NullOr<User>>",
        "task fn d -> Js.NullOr<User>",
        "task fn e -> Array<Js.NullOr<User>>",
        "task fn f -> Js.NullOr<User>",
    ] {
        assert!(source.contains(expected), "{expected}\n{source}");
    }
}

#[test]
fn readonly_belongs_to_the_array_and_not_to_the_union() {
    let result = convert(
        "export declare function a(): readonly string[] | null;\n\
         export declare function b(x: readonly number[] | undefined): readonly [string, number] | null;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(
        source.contains("task fn a -> Js.NullOr<Array<String>>"),
        "{source}"
    );
    assert!(
        source.contains("task fn b x: Js.UndefinedOr<Array<Float>> -> Js.NullOr<(String, Float)>"),
        "{source}"
    );
    let refused = convert(
        "export declare function a(): readonly (string[] | null);\n",
        TASK,
        None,
    );
    assert!(!errors(&refused).is_empty());
}

#[test]
fn a_byte_array_may_name_the_buffer_below_it() {
    let result = convert(
        "export declare function a(s: string): Uint8Array<ArrayBuffer>;\n\
         export declare function b(x: Uint8Array<ArrayBufferLike>): Promise<Uint8Array<ArrayBuffer> | null>;\n",
        TASK,
        None,
    );
    let source = source_of(&result);
    assert!(source.contains("task fn a s: String -> Bytes"), "{source}");
    assert!(
        source.contains("task fn b x: Bytes -> Js.NullOr<Bytes>"),
        "{source}"
    );

    for buffer in ["SharedArrayBuffer", "Other"] {
        let refused = convert(
            &format!("export declare function a(x: Uint8Array<{buffer}>): void;\n"),
            TASK,
            None,
        );
        assert!(!errors(&refused).is_empty(), "{buffer}");
    }

    let own = convert(
        "export interface Uint8Array<T> { v: T }\n\
         export declare function a(x: Uint8Array<string>): void;\n",
        TASK,
        None,
    );
    assert!(
        source_of(&own).contains("task fn a x: Uint8Array<String> -> Unit"),
        "{}",
        source_of(&own)
    );
}
