use crate::config::{
    BindingsConfig, CallbackInvocation, CallbackLifetime, EntryConfig, Evaluation, SymbolConfig,
};
use crate::semantic::{interpret_with_digest, SemanticError};
use crate::unbound::UnboundKind;
use serde::{Deserialize, Serialize};
use seseragi_interop::{
    PrimitiveDomain, ProducerIdentity, ProjectionEvidence, SemanticClassification,
    SemanticCompatibilityReport, SemanticGraph, SemanticSymbol, SemanticType, SymbolKind, TypeId,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

mod aliases;
#[cfg(feature = "filesystem")]
pub(crate) mod filesystem;

const METADATA_SCHEMA: u32 = 1;
const REPORT_SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConversionDiagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub file: String,
    pub start: usize,
    pub end: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

#[derive(Debug)]
pub struct ConvertError(String);

impl ConvertError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ConvertError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ConvertError {}

/// All host metadata needed to resolve an entry, supplied by its adapter.
/// `resolved_package` is the package.json text for a dependency when the host
/// manifest is not itself the imported package. Relative imports need neither.
#[derive(Clone, Copy, Debug)]
pub struct HostMetadata<'a> {
    pub manifest: &'a str,
    pub resolved_package: Option<&'a str>,
}

/// Convert one configured entry without reading or writing files.
/// Paths in the settings remain logical package-relative paths in diagnostics
/// and metadata. Previous metadata is optional; invalid JSON is treated as a
/// first conversion, matching the filesystem adapter.
#[derive(Clone, Copy, Debug)]
pub struct ConversionInput<'a> {
    pub settings: &'a str,
    pub entry: &'a str,
    pub declaration: &'a str,
    pub host: HostMetadata<'a>,
    pub previous_metadata: Option<&'a str>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ConversionResult {
    pub generated: Option<GeneratedBinding>,
    pub diagnostics: Vec<ConversionDiagnostic>,
    pub semantic: Option<SemanticGraph>,
    pub compatibility: Option<SemanticCompatibilityReport>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProjectionResult {
    pub source: Option<String>,
    pub diagnostics: Vec<ConversionDiagnostic>,
}

/// Project a validated common graph without parsing TypeScript declarations.
/// This bridge retains the existing opaque declaration policy; canonical
/// structural/nominal/ADT reconstruction is a separate projection contract.
pub fn project_graph(
    graph: &SemanticGraph,
    settings: &str,
    id: &str,
) -> Result<ProjectionResult, ConvertError> {
    graph
        .validate()
        .map_err(|error| ConvertError::new(error.to_string()))?;
    let config = parse_bindings(settings)?;
    let entry = config.entries.get(id).ok_or_else(|| {
        ConvertError::new(format!(
            "binding entry `{id}` does not exist in binding settings"
        ))
    })?;
    if graph
        .identity
        .as_ref()
        .is_some_and(|identity| identity.settings_digest != sha256(settings))
    {
        return Err(ConvertError::new(
            "semantic graph was interpreted with different binding settings",
        ));
    }
    let rendered = render_entry(id, entry, graph, &entry.declaration);
    let failed = rendered
        .diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error);
    Ok(ProjectionResult {
        source: (!failed).then_some(rendered.source),
        diagnostics: rendered.diagnostics,
    })
}

/// Text artifacts ready to publish under `output` in a generated workspace.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GeneratedBinding {
    pub id: String,
    pub output: String,
    pub source: String,
    pub metadata: String,
    pub report: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapters: Option<seseragi_projection::SemanticAdapters>,
}

/// Parse and validate settings with the same rules as native conversion.
pub fn parse_bindings(source: &str) -> Result<BindingsConfig, ConvertError> {
    let config = parse_config(source)?;
    validate_config(&config)?;
    Ok(config)
}

pub fn convert_entry(input: &ConversionInput<'_>) -> Result<ConversionResult, ConvertError> {
    let config = parse_config(input.settings)?;
    validate_config(&config)?;
    let entry = config.entries.get(input.entry).ok_or_else(|| {
        ConvertError::new(format!(
            "binding entry `{}` does not exist in binding settings",
            input.entry
        ))
    })?;
    convert_entry_with_host(
        input.entry,
        entry,
        input.declaration,
        &sha256(input.settings),
        input.previous_metadata,
        || resolve_host_metadata(&entry.specifier, input.host),
    )
}

fn convert_entry_with_host(
    id: &str,
    entry: &EntryConfig,
    declaration: &str,
    settings_digest: &str,
    previous: Option<&str>,
    host: impl FnOnce() -> Result<HostModuleIdentity, ConvertError>,
) -> Result<ConversionResult, ConvertError> {
    let graph = match interpret_with_digest(declaration, &entry.declaration, settings_digest) {
        Ok(graph) => graph,
        Err(SemanticError::Parse {
            message,
            start,
            end,
        }) => {
            return Ok(ConversionResult {
                generated: None,
                semantic: None,
                compatibility: None,
                diagnostics: vec![diagnostic(
                    "SES-F0100",
                    DiagnosticSeverity::Error,
                    message,
                    &entry.declaration,
                    Span { start, end },
                    None,
                )],
            });
        }
        Err(error) => return Err(ConvertError::new(error.to_string())),
    };
    let mut rendered = render_entry(id, entry, &graph, &entry.declaration);
    let unsupported = report_unbound_exports(
        declaration,
        entry,
        &rendered.generated_class_members,
        &mut rendered.diagnostics,
    );
    let compatibility = projection_report(&graph, entry, &rendered, settings_digest)?;
    if rendered
        .diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error)
    {
        return Ok(ConversionResult {
            generated: None,
            diagnostics: rendered.diagnostics,
            semantic: Some(graph),
            compatibility: Some(compatibility),
        });
    }
    let previous = previous.and_then(|text| serde_json::from_str(text).ok());
    let metadata = BindingMetadata {
        schema: METADATA_SCHEMA,
        kind: "seseragi-typescript-binding".to_owned(),
        generator: GeneratorIdentity {
            name: "seseragi-dts".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        entry: id.to_owned(),
        declaration: entry.declaration.clone(),
        output: entry.output.clone(),
        specifier: entry.specifier.clone(),
        host_module: host()?,
        evaluation: evaluation_name(entry.evaluation).to_owned(),
        source_digest: Some(sha256(&rendered.source)),
        input_digest: sha256(declaration),
        settings_digest: settings_digest.to_owned(),
        symbols: rendered.symbols,
    };
    let mut diagnostics = rendered.diagnostics;
    diagnostics.extend(breaking_changes(previous.as_ref(), &metadata));
    let report = build_report(
        id,
        previous.as_ref(),
        &metadata,
        &diagnostics,
        unsupported,
        &compatibility,
    );
    Ok(ConversionResult {
        generated: Some(GeneratedBinding {
            id: id.to_owned(),
            output: entry.output.clone(),
            source: rendered.source,
            metadata: json_text(&metadata)?,
            report: json_text(&report)?,
            adapters: None,
        }),
        diagnostics,
        semantic: Some(graph),
        compatibility: Some(compatibility),
    })
}

/// Projection evidence is separate from the immutable interpreted graph. A
/// rendered raw signature never proves a canonical structural adapter or ABI.
fn projection_report(
    graph: &SemanticGraph,
    entry: &EntryConfig,
    rendered: &RenderedEntry,
    settings_digest: &str,
) -> Result<SemanticCompatibilityReport, ConvertError> {
    let included = projection_subset(graph, entry);
    let failed = rendered
        .diagnostics
        .iter()
        .any(|d| d.severity == DiagnosticSeverity::Error);
    let policy = Some(ProducerIdentity {
        name: "seseragi-binding-settings".to_owned(),
        version: format!("sha256:{settings_digest}"),
    });
    let mut evidence = Vec::new();
    for (key, symbol) in graph
        .symbols
        .iter()
        .filter(|(key, _)| !graph.private_symbols.contains(*key))
    {
        let selected = included
            .as_ref()
            .is_none_or(|set| includes(set, graph, key));
        let mut add = |classification, rule: &str, reason: String| {
            evidence.push(ProjectionEvidence {
                symbol: key.clone(),
                classification,
                rule: rule.to_owned(),
                reason,
                policy: policy.clone(),
            })
        };
        if !selected {
            add(SemanticClassification::PolicyRequired, "explicit-projection-omission", "public meaning remains in the report; this export is omitted by the explicit include policy and has no generated binding".to_owned());
            continue;
        }
        if failed {
            let diagnostics = rendered.diagnostics.iter().filter(|d| {
                d.severity == DiagnosticSeverity::Error
                    && d.symbol
                        .as_ref()
                        .is_some_and(|name| name == key || key.starts_with(&format!("{name}.")))
            });
            for diagnostic in diagnostics {
                add(
                    SemanticClassification::PolicyRequired,
                    &diagnostic.code,
                    diagnostic.message.clone(),
                );
            }
            add(SemanticClassification::PolicyRequired, "projection-not-published", "entry projection failed; atomic output was not emitted, even where candidate signatures were renderable".to_owned());
            continue;
        }
        let generated = rendered
            .symbols
            .iter()
            .filter(|generated| generated.public_path == *key)
            .collect::<Vec<_>>();
        if rendered.aliases.contains(key) {
            add(
                SemanticClassification::Normalized,
                "written-out-type-alias",
                "the alias has no type of its own; every use is converted as the type it stands for".to_owned(),
            );
            continue;
        }
        if generated.is_empty() {
            add(
                SemanticClassification::PolicyRequired,
                "missing-projection-evidence",
                "public export has no emitted projection evidence".to_owned(),
            );
            continue;
        }
        for generated in generated {
            let (classification, reason) = if generated.kind == "opaque-type" {
                (SemanticClassification::OpaquePreserved, "emitted raw opaque identity; interpreted structure is not a generated canonical structural adapter")
            } else if generated.kind == "namespace" {
                (
                    SemanticClassification::Normalized,
                    "emitted namespace paths preserve the selected foreign export organization",
                )
            } else {
                (SemanticClassification::Normalized, "emitted raw foreign callable signature; declaration/evaluation mapping does not prove runtime ABI or safe canonical structural conversion")
            };
            add(classification, &generated.rule, reason.to_owned());
        }
        if symbol.kind == SymbolKind::Callable {
            if let Some(config) = entry.symbols.get(key) {
                if config.unsafe_any
                    || !config.parameters.is_empty()
                    || config.result.is_some()
                    || config.union.is_some()
                {
                    add(SemanticClassification::PolicyRequired, "explicit-domain-override", "configured unsafe/domain/union overrides are applied input policy; they do not prove lossless source-domain compatibility or a safe structural adapter".to_owned());
                }
                if !config.callbacks.is_empty() {
                    add(SemanticClassification::SafeBoundary, "explicit-callback-contract", "configured lifetime/invocation/release policy is present; runtime ABI proof remains a separate report state".to_owned());
                }
            }
        }
    }
    SemanticCompatibilityReport::from_projection(graph, &evidence)
        .map_err(|error| ConvertError::new(format!("invalid compatibility evidence: {error}")))
}

fn resolve_host_metadata(
    specifier: &str,
    host: HostMetadata<'_>,
) -> Result<HostModuleIdentity, ConvertError> {
    if specifier.starts_with("./") || specifier.starts_with("../") {
        return Ok(HostModuleIdentity {
            specifier: specifier.to_owned(),
            exact_identity: format!("workspace:{specifier}"),
        });
    }
    let package_name = if specifier.starts_with('@') {
        specifier.split('/').take(2).collect::<Vec<_>>().join("/")
    } else {
        specifier.split('/').next().unwrap_or(specifier).to_owned()
    };
    let subpath = specifier
        .strip_prefix(&package_name)
        .unwrap_or_default()
        .trim_start_matches('/');
    let root: serde_json::Value = serde_json::from_str(host.manifest)
        .map_err(|error| ConvertError::new(format!("invalid foreign host manifest: {error}")))?;
    let manifest =
        if root.get("name").and_then(|value| value.as_str()) == Some(package_name.as_str()) {
            root
        } else {
            let source = host.resolved_package.ok_or_else(|| {
                ConvertError::new(format!(
                    "missing resolved foreign package manifest for `{package_name}`"
                ))
            })?;
            serde_json::from_str(source).map_err(|error| {
                ConvertError::new(format!(
                    "invalid resolved foreign package manifest: {error}"
                ))
            })?
        };
    host_identity(specifier, &package_name, subpath, &manifest)
}

fn host_identity(
    specifier: &str,
    package_name: &str,
    subpath: &str,
    manifest: &serde_json::Value,
) -> Result<HostModuleIdentity, ConvertError> {
    let resolved_name = manifest
        .get("name")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ConvertError::new("resolved foreign package manifest has no string name"))?;
    let version = manifest
        .get("version")
        .and_then(|value| value.as_str())
        .ok_or_else(|| {
            ConvertError::new("resolved foreign package manifest has no string version")
        })?;
    if resolved_name != package_name {
        return Err(ConvertError::new(format!(
            "foreign specifier `{specifier}` resolved package `{resolved_name}` instead of `{package_name}`"
        )));
    }
    let exact_identity = if subpath.is_empty() {
        format!("{resolved_name}@{version}")
    } else {
        format!("{resolved_name}@{version}/{subpath}")
    };
    Ok(HostModuleIdentity {
        specifier: specifier.to_owned(),
        exact_identity,
    })
}

#[derive(Clone, Debug)]
struct RenderedEntry {
    source: String,
    symbols: Vec<GeneratedSymbol>,
    diagnostics: Vec<ConversionDiagnostic>,
    generated_class_members: BTreeSet<String>,
    /// The type aliases that every use writes out (8.9).
    aliases: BTreeSet<String>,
}

fn render_entry(
    _id: &str,
    entry: &EntryConfig,
    graph: &SemanticGraph,
    file: &str,
) -> RenderedEntry {
    let declared = graph;
    let (graph, aliases) = aliases::write_out(declared, entry, file);
    let graph = &graph;
    let mut context = RenderContext::new(entry, file, graph);
    validate_symbol_settings(declared, &mut context);
    let owned = graph
        .types
        .values()
        .filter_map(|node| match node {
            SemanticType::Namespace { members } => Some(members.values()),
            _ => None,
        })
        .flatten()
        .collect::<BTreeSet<_>>();
    let roots = graph
        .symbols
        .iter()
        .filter(|(key, _)| !owned.contains(key) && !graph.private_symbols.contains(*key))
        .map(|(key, _)| (key.clone(), key.clone()))
        .collect();
    assign_fallback_names(&roots, &mut context, &[]);
    context.type_names = graph
        .symbols
        .iter()
        .filter(|(key, symbol)| {
            symbol.kind == SymbolKind::Type && !graph.private_symbols.contains(*key)
        })
        .filter_map(|(key, _)| {
            let name = binding_type_name(&context, key);
            name.rsplit('.').next().map(str::to_owned)
        })
        .collect();
    let body = render_scope(&roots, &mut context, &[], 1);
    check_codec_names(&mut context);
    let mut source = String::new();
    if context.uses_big_int {
        source.push_str("import { BigInt } from \"std/big-int\"\n\n");
    }
    if context.uses_bytes {
        source.push_str("import { Bytes } from \"std/bytes\"\n\n");
    }
    if context.uses_json {
        source.push_str("import * as json from \"std/json\"\nimport * as map from \"std/map\"\n\n");
    }
    if !body.is_empty() || context.union_items.is_empty() {
        source.push_str(&format!(
            "pub foreign \"typescript\" from {:?} {{\n",
            entry.specifier
        ));
        source.push_str(&body);
        source.push_str("}\n");
    }
    if !context.union_items.is_empty() {
        if !source.is_empty() && !body.is_empty() {
            source.push('\n');
        }
        source.push_str(&context.union_items.join("\n\n"));
        source.push('\n');
    }
    RenderedEntry {
        source,
        symbols: context.symbols,
        diagnostics: context.diagnostics,
        generated_class_members: context.generated_class_members,
        aliases,
    }
}

struct RenderContext<'a> {
    entry: &'a EntryConfig,
    file: &'a str,
    graph: &'a SemanticGraph,
    diagnostics: Vec<ConversionDiagnostic>,
    symbols: Vec<GeneratedSymbol>,
    uses_big_int: bool,
    uses_bytes: bool,
    uses_json: bool,
    union_items: Vec<String>,
    /// Whether the type is a field of a `union`. No fallback type fits there,
    /// because the generated decoder and encoder need a JSON codec.
    in_union_payload: bool,
    active_types: BTreeSet<TypeId>,
    included: Option<BTreeSet<String>>,
    generated_class_members: BTreeSet<String>,
    /// Names of 8.17 for symbols whose own spelling cannot be used, by the
    /// Seseragi namespace and the public path.
    fallback_names: BTreeMap<(NameKind, String), String>,
    /// The local names of the generated types. A type parameter never takes
    /// one, because it would hide the type.
    type_names: BTreeSet<String>,
    /// Promises that a Task awaits before Seseragi sees the value. Any other
    /// Promise crosses the boundary as it is.
    awaited: BTreeSet<TypeId>,
    /// The variants of every generated ADT, with the union and the literal
    /// that own them and whether the settings chose the name. All of them are
    /// constructors of one module.
    variant_names: BTreeMap<String, (String, String, bool)>,
}

impl<'a> RenderContext<'a> {
    fn new(entry: &'a EntryConfig, file: &'a str, graph: &'a SemanticGraph) -> Self {
        Self {
            entry,
            file,
            graph,
            diagnostics: Vec::new(),
            symbols: Vec::new(),
            uses_big_int: false,
            uses_bytes: false,
            uses_json: false,
            union_items: Vec::new(),
            in_union_payload: false,
            active_types: BTreeSet::new(),
            included: projection_subset(graph, entry),
            generated_class_members: BTreeSet::new(),
            fallback_names: BTreeMap::new(),
            type_names: BTreeSet::new(),
            awaited: BTreeSet::new(),
            variant_names: BTreeMap::new(),
        }
    }
}

/// Reports a decoder or encoder of 8.13 that shares its name with another
/// generated value, or with the standard method that its own body calls.
fn check_codec_names(context: &mut RenderContext<'_>) {
    let mut problems = Vec::new();
    for codec in &context.symbols {
        if !matches!(codec.kind.as_str(), "union-decoder" | "union-encoder") {
            continue;
        }
        let name = &codec.local_name;
        let other = if matches!(name.as_str(), "decodeJson" | "encodeJson") {
            Some(format!("the standard `{name}`"))
        } else {
            context
                .symbols
                .iter()
                .find(|other| {
                    other.local_name == *name
                        && other.identity != codec.identity
                        && !in_namespace(context.graph, &other.public_path)
                })
                .map(|other| format!("the binding of `{}`", other.public_path))
        };
        if let Some(other) = other {
            problems.push((codec.clone(), other));
        }
    }
    for (codec, other) in problems {
        context.diagnostics.push(diagnostic(
            "SES-F0104",
            DiagnosticSeverity::Error,
            format!(
                "`{}`, generated for the union `{}`, collides with {other}; set `local` to choose another name",
                codec.local_name, codec.public_path
            ),
            context.file,
            Span {
                start: codec.source.start,
                end: codec.source.end,
            },
            Some(codec.public_path.clone()),
        ));
    }
}

fn in_namespace(graph: &SemanticGraph, public_path: &str) -> bool {
    public_path.split_once('.').is_some_and(|(owner, _)| {
        [owner.to_owned(), format!("{owner}#namespace")]
            .iter()
            .any(|key| {
                graph
                    .symbols
                    .get(key)
                    .is_some_and(|symbol| symbol.kind == SymbolKind::Namespace)
            })
    })
}

/// Whether the settings choose the Seseragi names of a symbol.
fn configures_names(context: &RenderContext<'_>, key: &str) -> bool {
    context
        .entry
        .symbols
        .get(key)
        .is_some_and(|config| config.local.is_some() || !config.overloads.is_empty())
}

/// Finds the generated names of one scope, and of the namespaces in it, that
/// are no Seseragi names or that two symbols share (8.17). Of the symbols that
/// share a name, one that is spelled like it keeps it, or else the first one.
fn assign_fallback_names(
    members: &BTreeMap<String, String>,
    context: &mut RenderContext<'_>,
    namespace: &[String],
) {
    let graph = context.graph;
    let mut names = BTreeMap::<(NameKind, String), Vec<(&String, &SemanticSymbol)>>::new();
    for key in members.values() {
        if !is_included(context, key) {
            continue;
        }
        let symbol = &graph.symbols[key];
        if let SemanticType::Namespace { members } = &graph.types[&symbol.type_ref] {
            let mut nested = namespace.to_vec();
            nested.push(symbol.public_name.clone());
            assign_fallback_names(members, context, &nested);
        }
        if configures_names(context, key) {
            continue;
        }
        let kind = match symbol.kind {
            SymbolKind::Type => NameKind::Type,
            SymbolKind::Callable | SymbolKind::Namespace => NameKind::Value,
        };
        let name = generated_name_simple(&symbol.public_name, kind);
        names.entry((kind, name)).or_default().push((key, symbol));
    }
    for ((kind, name), mut symbols) in names {
        symbols.sort_by_key(|(_, symbol)| symbol.public_name != name);
        let standard = kind == NameKind::Type && standard_type(&name);
        let usable = valid_identifier(&name, kind) && !reserved(&name) && !standard;
        let kept = usable.then(|| symbols[0].1.public_name.clone());
        for (key, symbol) in symbols {
            // A function and a namespace with one name do not collide (8.18).
            if kept.as_ref() == Some(&symbol.public_name) {
                continue;
            }
            let public_path = symbol_path(namespace, &symbol.public_name);
            let fallback = fallback_name(
                &name,
                &symbol.public_name,
                kind,
                &context.entry.specifier,
                &symbol_path(namespace, &symbol.declaration_name),
                &public_path,
            );
            let reason = match &kept {
                Some(other) => format!("its name collides with `{other}`"),
                None if standard => "it hides the standard type".to_owned(),
                None => "it has no spelling that Seseragi accepts".to_owned(),
            };
            context.diagnostics.push(diagnostic(
                "SES-F0104",
                DiagnosticSeverity::Warning,
                format!(
                    "`{public_path}` was renamed to `{fallback}` because {reason}; set `local` to choose a name"
                ),
                context.file,
                symbol_span(symbol, "public-name"),
                Some(public_path.clone()),
            ));
            context.fallback_names.insert((kind, key.clone()), fallback);
        }
    }
}

/// The name of a type, function or namespace without a configured one.
fn symbol_local_name(
    context: &RenderContext<'_>,
    spelling: &str,
    kind: NameKind,
    original_path: &str,
    public_path: &str,
) -> String {
    context
        .fallback_names
        .get(&(kind, public_path.to_owned()))
        .cloned()
        .unwrap_or_else(|| {
            generated_name(
                spelling,
                kind,
                &context.entry.specifier,
                original_path,
                seseragi_interop::symbol_path(public_path),
            )
        })
}

fn is_included(context: &RenderContext<'_>, key: &str) -> bool {
    context
        .included
        .as_ref()
        .is_none_or(|included| includes(included, context.graph, key))
}

/// A namespace is also included for the sake of a member.
fn includes(included: &BTreeSet<String>, graph: &SemanticGraph, key: &str) -> bool {
    let member = format!("{}.", seseragi_interop::symbol_path(key));
    included.contains(key)
        || graph.symbols[key].kind == SymbolKind::Namespace
            && included
                .iter()
                .any(|selected| selected.starts_with(&member))
}

fn projection_subset(graph: &SemanticGraph, entry: &EntryConfig) -> Option<BTreeSet<String>> {
    let include = entry.include.as_ref()?;
    let mut selected = include.iter().cloned().collect::<BTreeSet<_>>();
    // Selecting a name includes every declaration that shares it, and the
    // exported descendants of a namespace.
    for key in graph.symbols.keys() {
        if include.iter().any(|parent| {
            key.starts_with(&format!("{parent}.")) || key.starts_with(&format!("{parent}#"))
        }) {
            selected.insert(key.clone());
        }
    }
    let mut pending = selected
        .iter()
        .filter_map(|key| graph.symbols.get(key).map(|symbol| symbol.type_ref))
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(SemanticType::Reference { symbol }) = graph.types.get(&id) {
            if !graph.private_symbols.contains(symbol)
                && graph.symbols[symbol].kind == SymbolKind::Type
            {
                selected.insert(symbol.clone());
            }
        }
        pending.extend(graph.related_types(id));
    }
    Some(selected)
}

/// The `local` name the binding settings give a type or namespace (8.17).
fn configured_local(context: &RenderContext<'_>, key: &str) -> Option<String> {
    context
        .entry
        .symbols
        .get(key)
        .and_then(|config| config.local.clone())
}

/// A configured local name never falls back to a generated one; an invalid
/// name is an Error (8.17).
fn check_configured_local(
    context: &mut RenderContext<'_>,
    key: &str,
    local: &str,
    kind: NameKind,
    symbol: &SemanticSymbol,
) -> bool {
    if configured_local(context, key).is_none()
        || (valid_identifier(local, kind)
            && !reserved(local)
            && !(kind == NameKind::Type && standard_type(local)))
    {
        return true;
    }
    let what = match kind {
        NameKind::Type => "type",
        NameKind::Value => "namespace",
    };
    context.diagnostics.push(diagnostic(
        "SES-F0104",
        DiagnosticSeverity::Error,
        format!("configured local name `{local}` is not a valid {what} identifier"),
        context.file,
        symbol_span(symbol, "public-name"),
        Some(key.to_owned()),
    ));
    false
}

/// Records `local` for `key` in one scope. A configured name never replaces
/// or shares another declaration's name: a collision with or between
/// configured names is an Error (8.17, 8.18).
fn claim_local(
    context: &mut RenderContext<'_>,
    used: &mut BTreeMap<String, (String, bool)>,
    key: &str,
    local: &str,
    configured: bool,
    span: Span,
) -> bool {
    let Some((other, other_configured)) = used.get(local).cloned() else {
        used.insert(local.to_owned(), (key.to_owned(), configured));
        return true;
    };
    // A function and a namespace with one exported name may share the local
    // name too.
    let merged =
        other != key && seseragi_interop::symbol_path(&other) == seseragi_interop::symbol_path(key);
    if merged || (!configured && !other_configured) {
        return true;
    }
    context.diagnostics.push(diagnostic(
        "SES-F0104",
        DiagnosticSeverity::Error,
        format!("local name `{local}` of `{key}` collides with `{other}`"),
        context.file,
        span,
        Some(key.to_owned()),
    ));
    false
}

/// The local names of a namespace path, outermost first.
fn namespace_locals(context: &RenderContext<'_>, segments: &[&str]) -> Vec<String> {
    let mut parts = Vec::new();
    for count in 1..=segments.len() {
        let path = segments[..count].join(".");
        let merged = format!("{path}#namespace");
        let prefix = if context.graph.symbols.contains_key(&merged) {
            merged
        } else {
            path
        };
        if let Some(local) = configured_local(context, &prefix) {
            parts.push(local);
            continue;
        }
        if let Some(owner) = context.graph.symbols.get(&prefix) {
            let parent = &segments[..count - 1];
            parts.push(symbol_local_name(
                context,
                &owner.public_name,
                NameKind::Value,
                &parent
                    .iter()
                    .copied()
                    .chain(std::iter::once(owner.declaration_name.as_str()))
                    .collect::<Vec<_>>()
                    .join("."),
                &prefix,
            ));
        }
    }
    parts
}

fn binding_type_name(context: &RenderContext<'_>, target: &str) -> String {
    let symbol = &context.graph.symbols[target];
    let segments = target.split('.').collect::<Vec<_>>();
    let mut parts = namespace_locals(context, &segments[..segments.len() - 1]);
    let original = segments[..segments.len() - 1]
        .iter()
        .copied()
        .chain(std::iter::once(symbol.declaration_name.as_str()))
        .collect::<Vec<_>>()
        .join(".");
    parts.push(configured_local(context, target).unwrap_or_else(|| {
        symbol_local_name(
            context,
            &symbol.public_name,
            NameKind::Type,
            &original,
            target,
        )
    }));
    parts.join(".")
}

#[derive(Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
}

fn symbol_span(symbol: &SemanticSymbol, rule: &str) -> Span {
    let origin = symbol
        .origins
        .iter()
        .find(|origin| origin.rule == rule)
        .or_else(|| symbol.origins.first());
    origin.map_or(Span { start: 0, end: 0 }, |origin| Span {
        start: origin.start,
        end: origin.end,
    })
}
fn type_span(graph: &SemanticGraph, id: TypeId) -> Span {
    graph
        .type_origins
        .get(&id)
        .and_then(|origins| origins.first())
        .map_or(Span { start: 0, end: 0 }, |origin| Span {
            start: origin.start,
            end: origin.end,
        })
}

struct Function {
    original_name: String,
    public_name: String,
    name_span: Span,
    span: Span,
    type_parameters: Vec<String>,
    parameters: Vec<seseragi_interop::CallParameter>,
    result: TypeId,
    generic_binder: Option<TypeId>,
    receiver: Option<TypeId>,
    deprecations: Vec<seseragi_interop::SemanticDeprecation>,
}
fn function_view(graph: &SemanticGraph, symbol: &SemanticSymbol, id: TypeId) -> Option<Function> {
    let (type_parameters, body) = match &graph.types[&id] {
        SemanticType::Generic { parameters, body } => {
            (parameters.iter().map(|p| p.name.clone()).collect(), *body)
        }
        _ => (Vec::new(), id),
    };
    let SemanticType::Callable {
        parameters,
        result,
        receiver,
    } = &graph.types[&body]
    else {
        return None;
    };
    let span = type_span(graph, body);
    // Each overload's callable origin owns its exact declaration range.
    let name_span = symbol
        .origins
        .iter()
        .filter(|origin| origin.rule == "public-name")
        .find(|origin| origin.start >= span.start && origin.end <= span.end)
        .map_or(symbol_span(symbol, "public-name"), |origin| Span {
            start: origin.start,
            end: origin.end,
        });
    Some(Function {
        original_name: symbol.declaration_name.clone(),
        public_name: symbol.public_name.clone(),
        name_span,
        span,
        type_parameters,
        parameters: parameters.clone(),
        result: *result,
        generic_binder: matches!(graph.types[&id], SemanticType::Generic { .. }).then_some(id),
        receiver: *receiver,
        deprecations: symbol
            .deprecations
            .iter()
            .filter(|notice| {
                notice.declaration.start == span.start && notice.declaration.end == span.end
            })
            .cloned()
            .collect(),
    })
}

fn render_scope(
    members: &BTreeMap<String, String>,
    context: &mut RenderContext<'_>,
    namespace: &[String],
    indent: usize,
) -> String {
    let pad = "  ".repeat(indent);
    let mut declarations = members
        .values()
        .filter(|key| is_included(context, key))
        .map(|key| (key.clone(), context.graph.symbols[key].clone()))
        .collect::<Vec<_>>();
    declarations.sort_by_key(|(_, symbol)| {
        (
            match symbol.kind {
                SymbolKind::Type => 0,
                SymbolKind::Callable => 1,
                SymbolKind::Namespace => 2,
            },
            if symbol.kind == SymbolKind::Type {
                symbol.declaration_name.clone()
            } else {
                symbol.public_name.clone()
            },
        )
    });
    let mut sections = Vec::new();
    let mut types = Vec::new();
    let mut functions = Vec::new();
    let mut namespaces = Vec::new();
    let mut classes = Vec::new();
    // Local names already used in this scope, per Seseragi namespace (8.17).
    let mut type_names = BTreeMap::new();
    let mut value_names = BTreeMap::new();
    for (public_path, symbol) in declarations {
        let original_path = symbol_path(namespace, &symbol.declaration_name);
        if symbol.kind != SymbolKind::Callable
            && symbol.deprecations.iter().any(|notice| {
                symbol
                    .deprecations
                    .first()
                    .is_some_and(|first| first.message != notice.message)
            })
        {
            context.diagnostics.push(diagnostic("SES-F0101", DiagnosticSeverity::Error,
                "merged declarations have different deprecation messages; select one explicit API migration notice",
                context.file, symbol_span(&symbol, "declaration"), Some(public_path)));
            continue;
        }
        match symbol.kind {
            SymbolKind::Type => {
                let local = configured_local(context, &public_path).unwrap_or_else(|| {
                    symbol_local_name(
                        context,
                        &symbol.public_name,
                        NameKind::Type,
                        &original_path,
                        &public_path,
                    )
                });
                if !check_configured_local(context, &public_path, &local, NameKind::Type, &symbol)
                    || !claim_local(
                        context,
                        &mut type_names,
                        &public_path,
                        &local,
                        configured_local(context, &public_path).is_some(),
                        symbol_span(&symbol, "public-name"),
                    )
                {
                    continue;
                }
                if let Some(union_config) = context
                    .entry
                    .symbols
                    .get(&public_path)
                    .and_then(|config| config.union.as_ref())
                    .cloned()
                {
                    if !namespace.is_empty() {
                        context.diagnostics.push(diagnostic(
                            "SES-F0102",
                            DiagnosticSeverity::Error,
                            format!(
                                "discriminated union `{public_path}` inside a namespace is not yet supported"
                            ),
                            context.file,
                            symbol_span(&symbol, "declaration"),
                            Some(public_path),
                        ));
                        continue;
                    }
                    render_discriminated_union(
                        &symbol,
                        &local,
                        &public_path,
                        &original_path,
                        &union_config,
                        context,
                    );
                    continue;
                }
                let parameters = match &context.graph.types[&symbol.type_ref] {
                    SemanticType::Generic { parameters, .. }
                        if !aliases::is_generic_function(context.graph, symbol.type_ref) =>
                    {
                        parameters
                            .iter()
                            .map(|p| p.name.clone())
                            .collect::<Vec<_>>()
                    }
                    _ => Vec::new(),
                };
                let generic = render_type_parameter_names(&parameters, context);
                types.push(format!(
                    "{pad}{}opaque type {local}{generic}",
                    deprecation_clause(&symbol.deprecations)
                ));
                let span = symbol_span(&symbol, "public-name");
                context.symbols.push(GeneratedSymbol {
                    identity: symbol_identity(&context.entry.specifier, &original_path, "type"),
                    public_path: public_path.clone(),
                    local_name: local.clone(),
                    host_name: symbol.public_name.clone(),
                    kind: "opaque-type".to_owned(),
                    signature: format!("opaque{generic}"),
                    source: SourceSpan {
                        file: context.file.to_owned(),
                        start: span.start,
                        end: span.end,
                    },
                    default_type_arguments: default_argument_policy(context.graph, symbol.type_ref),
                    rule: "opaque-foreign-type".to_owned(),
                    deprecations: symbol.deprecations.clone(),
                });
                let nominal_ref = match &context.graph.types[&symbol.type_ref] {
                    SemanticType::Generic { body, .. } => *body,
                    _ => symbol.type_ref,
                };
                if matches!(
                    &context.graph.types[&nominal_ref],
                    SemanticType::Nominal { .. }
                ) {
                    classes.push((
                        symbol.clone(),
                        local,
                        public_path,
                        original_path,
                        parameters,
                        nominal_ref,
                    ));
                }
            }
            SymbolKind::Callable => {
                let signatures = match &context.graph.types[&symbol.type_ref] {
                    SemanticType::Overload { signatures } => signatures.clone(),
                    _ => vec![symbol.type_ref],
                };
                let overloads = signatures
                    .iter()
                    .map(|id| function_view(context.graph, &symbol, *id))
                    .collect::<Option<Vec<_>>>();
                let Some(overloads) = overloads else {
                    context.diagnostics.push(diagnostic(
                        "SES-F0101",
                        DiagnosticSeverity::Error,
                        "nested generic callable requires an explicit semantic projection policy",
                        context.file,
                        symbol_span(&symbol, "declaration"),
                        Some(public_path),
                    ));
                    continue;
                };
                let first = context.symbols.len();
                functions.extend(render_overloads(
                    &symbol.public_name,
                    &overloads,
                    context,
                    namespace,
                    indent,
                ));
                // Functions and namespace aliases share the value namespace,
                // and the host object, of this scope.
                let configured = context
                    .entry
                    .symbols
                    .get(&public_path)
                    .is_some_and(|config| config.local.is_some() || !config.overloads.is_empty());
                let generated = context.symbols[first..]
                    .iter()
                    .map(|generated| {
                        (
                            generated.kind.clone(),
                            generated.local_name.clone(),
                            Span {
                                start: generated.source.start,
                                end: generated.source.end,
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                for (kind, local, span) in generated {
                    // A name derived for a registration never replaces a
                    // declared one, so it is claimed like a configured name.
                    let names = if kind == "registration-type" {
                        &mut type_names
                    } else {
                        &mut value_names
                    };
                    claim_local(
                        context,
                        names,
                        &public_path,
                        &local,
                        configured || kind != "function",
                        span,
                    );
                }
            }
            SymbolKind::Namespace => {
                let SemanticType::Namespace { members } = &context.graph.types[&symbol.type_ref]
                else {
                    continue;
                };
                let members = members.clone();
                let local = configured_local(context, &public_path).unwrap_or_else(|| {
                    symbol_local_name(
                        context,
                        &symbol.public_name,
                        NameKind::Value,
                        &original_path,
                        &public_path,
                    )
                });
                if !check_configured_local(context, &public_path, &local, NameKind::Value, &symbol)
                    || !claim_local(
                        context,
                        &mut value_names,
                        &public_path,
                        &local,
                        configured_local(context, &public_path).is_some(),
                        symbol_span(&symbol, "public-name"),
                    )
                {
                    continue;
                }
                let host = if local == symbol.public_name {
                    String::new()
                } else {
                    format!(" = {:?}", symbol.public_name)
                };
                let mut nested = namespace.to_vec();
                nested.push(symbol.public_name.clone());
                let body = render_scope(&members, context, &nested, indent + 1);
                namespaces.push(format!(
                    "{pad}{}namespace {local}{host} {{\n{body}{pad}}}",
                    deprecation_clause(&symbol.deprecations)
                ));
                let span = symbol_span(&symbol, "public-name");
                context.symbols.push(GeneratedSymbol {
                    identity: symbol_identity(
                        &context.entry.specifier,
                        &original_path,
                        "namespace",
                    ),
                    public_path,
                    local_name: local,
                    host_name: symbol.public_name,
                    kind: "namespace".to_owned(),
                    signature: "namespace".to_owned(),
                    source: SourceSpan {
                        file: context.file.to_owned(),
                        start: span.start,
                        end: span.end,
                    },
                    default_type_arguments: None,
                    rule: "merged-namespace".to_owned(),
                    deprecations: symbol.deprecations.clone(),
                });
            }
        }
    }
    for (symbol, local, public_path, original_path, parameters, nominal_ref) in classes {
        functions.extend(render_class_members(
            &symbol,
            &local,
            &public_path,
            &original_path,
            &parameters,
            nominal_ref,
            &mut value_names,
            context,
            indent,
        ));
    }
    for lines in [types, functions] {
        if !lines.is_empty() {
            sections.push(lines.join("\n"));
        }
    }
    if !namespaces.is_empty() {
        sections.push(namespaces.join("\n\n"));
    }
    if sections.is_empty() {
        String::new()
    } else {
        format!("{}\n", sections.join("\n\n"))
    }
}

fn claim_class_member_name(
    preferred: &str,
    host_name: &str,
    public_path: &str,
    original_path: &str,
    span: Span,
    used: &mut BTreeMap<String, (String, bool)>,
    context: &mut RenderContext<'_>,
) -> String {
    let candidate = generated_name(
        preferred,
        NameKind::Value,
        &context.entry.specifier,
        original_path,
        public_path,
    );
    if !used.contains_key(&candidate) {
        used.insert(candidate.clone(), (public_path.to_owned(), false));
        return candidate;
    }
    let identity = symbol_identity(&context.entry.specifier, original_path, "value");
    let mut hasher = Sha256::new();
    hasher.update(identity.as_bytes());
    hasher.update([0]);
    hasher.update(public_path.as_bytes());
    hasher.update([0]);
    hasher.update(host_name.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    let stem = candidate.split("__").next().unwrap_or("tsValue");
    let fallback = format!("{stem}__{}", &hash[..8]);
    context.diagnostics.push(diagnostic(
        "SES-F0104",
        DiagnosticSeverity::Warning,
        format!(
            "class member `{public_path}` collided with `{}` and was renamed to `{fallback}`",
            used[&candidate].0
        ),
        context.file,
        span,
        Some(public_path.to_owned()),
    ));
    used.insert(fallback.clone(), (public_path.to_owned(), false));
    fallback
}

/// Generates 7.10 foreign bindings for a class's public constructor, methods
/// and properties (8.10). Members that cannot be rendered safely (for example,
/// static members, overloaded constructors, accessors, inherited classes, or
/// unsupported parameter/return types) are skipped without failing the entry,
/// leaving them reported as `SES-F0104` by `report_unbound_exports`.
#[allow(clippy::too_many_arguments)]
fn render_class_members(
    symbol: &SemanticSymbol,
    local: &str,
    public_path: &str,
    original_path: &str,
    class_type_parameters: &[String],
    nominal_ref: TypeId,
    value_names: &mut BTreeMap<String, (String, bool)>,
    context: &mut RenderContext<'_>,
    indent: usize,
) -> Vec<String> {
    let SemanticType::Nominal {
        instance,
        constructors,
        constructible,
        ..
    } = &context.graph.types[&nominal_ref]
    else {
        return Vec::new();
    };
    let instance = *instance;
    let constructors = constructors.clone();
    let constructible = *constructible;
    let pad = "  ".repeat(indent);
    let class_type_names = canonical_type_parameters(class_type_parameters, context);
    let class_generic = render_type_parameter_names(&class_type_names, context);
    let receiver_type = format!("{}{class_generic}", binding_type_name(context, public_path));
    let class_type_map = class_type_parameters
        .iter()
        .cloned()
        .zip(class_type_names.iter().cloned())
        .collect::<BTreeMap<_, _>>();
    let default_symbol_config = SymbolConfig::default();
    let mut lines = Vec::new();

    if constructible && constructors.len() == 1 {
        let ctor_ref = constructors[0];
        let ctor_public_path =
            format!("{}.constructor", seseragi_interop::symbol_path(public_path));
        let ctor_original_path = format!("{original_path}.constructor");
        let ctor_span = type_span(context.graph, ctor_ref);
        if let SemanticType::Callable { parameters, .. } = context.graph.types[&ctor_ref].clone() {
            let saved_diagnostics = context.diagnostics.len();
            let saved_big_int = context.uses_big_int;
            let saved_bytes = context.uses_bytes;
            let mut rendered_params = Vec::new();
            let mut ok = true;
            let names = parameter_names(
                &parameters,
                &[],
                ParameterStyle::Generated,
                context,
                &ctor_original_path,
                &ctor_public_path,
            );
            for (parameter, param_name) in parameters.iter().zip(names) {
                if let Some(rendered) = render_type(
                    parameter.type_ref,
                    &class_type_map,
                    &default_symbol_config,
                    None,
                    context,
                    &ctor_public_path,
                )
                .and_then(|rendered| {
                    if parameter.rest {
                        rest_type(rendered, parameter.type_ref, context, &ctor_public_path)
                    } else {
                        Some(rendered)
                    }
                }) {
                    let rendered = if parameter.optional {
                        format!("Js.UndefinedOr<{rendered}>")
                    } else {
                        rendered
                    };
                    let prefix = if parameter.rest { "..." } else { "" };
                    rendered_params.push(format!("{prefix}{param_name}: {rendered}"));
                } else {
                    ok = false;
                    break;
                }
            }
            let has_errors = context.diagnostics[saved_diagnostics..]
                .iter()
                .any(|d| d.severity == DiagnosticSeverity::Error);
            if ok && !has_errors {
                let preferred = format!("new{}", upper_first(local));
                let ctor_local = claim_class_member_name(
                    &preferred,
                    &symbol.public_name,
                    &ctor_public_path,
                    &ctor_original_path,
                    ctor_span,
                    value_names,
                    context,
                );
                let mut signature = format!("task constructor fn {ctor_local}{class_generic}");
                if !rendered_params.is_empty() {
                    signature.push(' ');
                    signature.push_str(&rendered_params.join(" -> "));
                    signature.push_str(" -> ");
                } else {
                    signature.push_str(" -> ");
                }
                signature.push_str(&receiver_type);
                signature.push_str(&format!(" = {:?}", symbol.public_name));
                lines.push(wrap_signature(&pad, &signature));
                context.symbols.push(GeneratedSymbol {
                    identity: symbol_identity(
                        &context.entry.specifier,
                        &ctor_original_path,
                        "value",
                    ),
                    public_path: ctor_public_path.clone(),
                    local_name: ctor_local,
                    host_name: symbol.public_name.clone(),
                    kind: "constructor".to_owned(),
                    signature,
                    source: SourceSpan {
                        file: context.file.to_owned(),
                        start: ctor_span.start,
                        end: ctor_span.end,
                    },
                    rule: "class-constructor".to_owned(),
                    deprecations: Vec::new(),
                    default_type_arguments: None,
                });
                context.generated_class_members.insert(ctor_public_path);
            } else {
                context.diagnostics.truncate(saved_diagnostics);
                context.uses_big_int = saved_big_int;
                context.uses_bytes = saved_bytes;
            }
        }
    }

    let SemanticType::Shape { fields, .. } = context.graph.types[&instance].clone() else {
        return lines;
    };
    for (member_name, field) in fields {
        let member_public_path = format!(
            "{}.{member_name}",
            seseragi_interop::symbol_path(public_path)
        );
        let member_original_path = format!("{original_path}.{member_name}");
        let member_span = type_span(context.graph, field.type_ref);
        let (method_generics, callable_ref) = match &context.graph.types[&field.type_ref] {
            SemanticType::Generic { parameters, body } => {
                if parameters
                    .iter()
                    .any(|p| p.constraint.is_some() || p.default.is_some())
                {
                    continue;
                }
                (
                    parameters
                        .iter()
                        .map(|p| p.name.clone())
                        .collect::<Vec<_>>(),
                    *body,
                )
            }
            _ => (Vec::new(), field.type_ref),
        };
        let saved_diagnostics = context.diagnostics.len();
        let saved_big_int = context.uses_big_int;
        let saved_bytes = context.uses_bytes;
        if let SemanticType::Callable {
            parameters, result, ..
        } = context.graph.types[&callable_ref].clone()
        {
            let mut all_type_params = class_type_parameters.to_vec();
            for name in &method_generics {
                if !all_type_params.contains(name) {
                    all_type_params.push(name.clone());
                }
            }
            let all_type_names = canonical_type_parameters(&all_type_params, context);
            let method_generic = render_type_parameter_names(&all_type_names, context);
            let method_type_map = all_type_params
                .iter()
                .cloned()
                .zip(all_type_names.iter().cloned())
                .collect::<BTreeMap<_, _>>();
            let mut rendered_params = vec![format!("self: {receiver_type}")];
            let mut ok = true;
            let names = parameter_names(
                &parameters,
                &["self"],
                ParameterStyle::Generated,
                context,
                &member_original_path,
                &member_public_path,
            );
            for (parameter, param_name) in parameters.iter().zip(names) {
                if let Some(rendered) = render_type(
                    parameter.type_ref,
                    &method_type_map,
                    &default_symbol_config,
                    None,
                    context,
                    &member_public_path,
                )
                .and_then(|rendered| {
                    if parameter.rest {
                        rest_type(rendered, parameter.type_ref, context, &member_public_path)
                    } else {
                        Some(rendered)
                    }
                }) {
                    let rendered = if parameter.optional {
                        format!("Js.UndefinedOr<{rendered}>")
                    } else {
                        rendered
                    };
                    let prefix = if parameter.rest { "..." } else { "" };
                    rendered_params.push(format!("{prefix}{param_name}: {rendered}"));
                } else {
                    ok = false;
                    break;
                }
            }
            let result_ref = promise_inner(context.graph, result).unwrap_or(result);
            await_result(context, result_ref);
            let rendered_result = if ok {
                render_result(
                    result_ref,
                    &method_type_map,
                    &default_symbol_config,
                    None,
                    context,
                    &member_public_path,
                )
            } else {
                None
            };
            let has_errors = context.diagnostics[saved_diagnostics..]
                .iter()
                .any(|d| d.severity == DiagnosticSeverity::Error);
            if let (true, Some(rendered_result), false) = (ok, rendered_result, has_errors) {
                let member_local = claim_class_member_name(
                    &member_name,
                    &member_name,
                    &member_public_path,
                    &member_original_path,
                    member_span,
                    value_names,
                    context,
                );
                let mut signature = format!(
                    "task method fn {member_local}{method_generic} {} -> {rendered_result}",
                    rendered_params.join(" -> ")
                );
                if member_local != member_name {
                    signature.push_str(&format!(" = {:?}", member_name));
                }
                lines.push(wrap_signature(&pad, &signature));
                context.symbols.push(GeneratedSymbol {
                    identity: symbol_identity(
                        &context.entry.specifier,
                        &member_original_path,
                        "value",
                    ),
                    public_path: member_public_path.clone(),
                    local_name: member_local,
                    host_name: member_name,
                    kind: "method".to_owned(),
                    signature,
                    source: SourceSpan {
                        file: context.file.to_owned(),
                        start: member_span.start,
                        end: member_span.end,
                    },
                    rule: "class-method".to_owned(),
                    deprecations: Vec::new(),
                    default_type_arguments: None,
                });
                context.generated_class_members.insert(member_public_path);
            } else {
                context.diagnostics.truncate(saved_diagnostics);
                context.uses_big_int = saved_big_int;
                context.uses_bytes = saved_bytes;
            }
        } else {
            await_result(context, field.type_ref);
            let rendered_type = render_type(
                field.type_ref,
                &class_type_map,
                &default_symbol_config,
                None,
                context,
                &member_public_path,
            );
            let has_errors = context.diagnostics[saved_diagnostics..]
                .iter()
                .any(|d| d.severity == DiagnosticSeverity::Error);
            if let (Some(rendered_type), false) = (rendered_type, has_errors) {
                let rendered_type = if field.optional {
                    format!("Js.UndefinedOr<{rendered_type}>")
                } else {
                    rendered_type
                };
                let member_local = claim_class_member_name(
                    &member_name,
                    &member_name,
                    &member_public_path,
                    &member_original_path,
                    member_span,
                    value_names,
                    context,
                );
                let mut signature = format!(
                    "task property fn {member_local}{class_generic} self: {receiver_type} -> {rendered_type}"
                );
                if member_local != member_name {
                    signature.push_str(&format!(" = {:?}", member_name));
                }
                lines.push(wrap_signature(&pad, &signature));
                context.symbols.push(GeneratedSymbol {
                    identity: symbol_identity(
                        &context.entry.specifier,
                        &member_original_path,
                        "value",
                    ),
                    public_path: member_public_path.clone(),
                    local_name: member_local,
                    host_name: member_name,
                    kind: "property".to_owned(),
                    signature,
                    source: SourceSpan {
                        file: context.file.to_owned(),
                        start: member_span.start,
                        end: member_span.end,
                    },
                    rule: "class-property".to_owned(),
                    deprecations: Vec::new(),
                    default_type_arguments: None,
                });
                context.generated_class_members.insert(member_public_path);
            } else {
                context.diagnostics.truncate(saved_diagnostics);
                context.uses_big_int = saved_big_int;
                context.uses_bytes = saved_bytes;
            }
        }
    }
    lines
}

fn render_discriminated_union(
    symbol: &SemanticSymbol,
    local: &str,
    public_path: &str,
    original_path: &str,
    union_config: &crate::config::UnionConfig,
    context: &mut RenderContext<'_>,
) {
    use seseragi_interop::LiteralValue;

    let span = symbol_span(symbol, "declaration");
    if union_config.discriminator.is_empty() {
        context.diagnostics.push(diagnostic(
            "SES-F0102",
            DiagnosticSeverity::Error,
            format!("discriminated union `{public_path}` requires a non-empty discriminator field"),
            context.file,
            span,
            Some(public_path.to_owned()),
        ));
        return;
    }
    let SemanticType::Union { members } = &context.graph.types[&symbol.type_ref] else {
        context.diagnostics.push(diagnostic(
            "SES-F0102",
            DiagnosticSeverity::Error,
            format!("`union` setting requires `{public_path}` to be a union type"),
            context.file,
            span,
            Some(public_path.to_owned()),
        ));
        return;
    };
    let members = members.clone();
    if members.is_empty() {
        context.diagnostics.push(diagnostic(
            "SES-F0102",
            DiagnosticSeverity::Error,
            format!("discriminated union `{public_path}` must have at least one member"),
            context.file,
            span,
            Some(public_path.to_owned()),
        ));
        return;
    }

    #[derive(Clone, Copy, Eq, PartialEq)]
    enum DiscKind {
        String,
        Boolean,
        Integer,
    }

    struct VariantField {
        wire_key: String,
        local_name: String,
        type_expr: String,
        optional: bool,
    }

    struct VariantSpec {
        literal: LiteralValue,
        variant_name: String,
        fields: Vec<VariantField>,
    }

    let default_symbol_config = SymbolConfig::default();
    let empty_type_map = BTreeMap::new();
    let mut disc_kind: Option<DiscKind> = None;
    let mut seen_disc_values = BTreeSet::new();
    let mut used_variant_overrides = BTreeSet::new();
    // The decoder and the encoder use these constructors of the prelude.
    let has_optional = members.iter().any(|member| {
        matches!(&context.graph.types[member], SemanticType::Shape { fields, .. }
            if fields.values().any(|field| field.optional))
    });
    let hides_constructor = |name: &str| match name {
        "True" | "False" | "Left" | "Right" => true,
        "Just" | "Nothing" => has_optional,
        _ => false,
    };
    let mut variants = Vec::new();
    let mut ok = true;

    for member_id in members {
        let SemanticType::Shape { fields, .. } = context.graph.types[&member_id].clone() else {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!("discriminated union `{public_path}` member must be an object shape"),
                context.file,
                type_span(context.graph, member_id),
                Some(public_path.to_owned()),
            ));
            ok = false;
            continue;
        };
        let Some(disc_field) = fields.get(&union_config.discriminator) else {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!(
                    "discriminated union `{public_path}` member is missing discriminator field `{}`",
                    union_config.discriminator
                ),
                context.file,
                type_span(context.graph, member_id),
                Some(public_path.to_owned()),
            ));
            ok = false;
            continue;
        };
        let SemanticType::Literal { value: literal } =
            context.graph.types[&disc_field.type_ref].clone()
        else {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!(
                    "discriminator field `{}` of `{public_path}` must have a literal type",
                    union_config.discriminator
                ),
                context.file,
                type_span(context.graph, disc_field.type_ref),
                Some(public_path.to_owned()),
            ));
            ok = false;
            continue;
        };
        let (kind, literal_key) = match &literal {
            LiteralValue::String(s) => (DiscKind::String, s.clone()),
            LiteralValue::Boolean(b) => (DiscKind::Boolean, b.to_string()),
            LiteralValue::Integer(n) => (DiscKind::Integer, n.to_string()),
        };
        if let Some(expected) = disc_kind {
            if expected != kind {
                context.diagnostics.push(diagnostic(
                    "SES-F0102",
                    DiagnosticSeverity::Error,
                    format!(
                        "discriminator field `{}` of `{public_path}` mixes literal kinds",
                        union_config.discriminator
                    ),
                    context.file,
                    type_span(context.graph, disc_field.type_ref),
                    Some(public_path.to_owned()),
                ));
                ok = false;
                continue;
            }
        } else {
            disc_kind = Some(kind);
        }
        if !seen_disc_values.insert(literal_key.clone()) {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!(
                    "discriminated union `{public_path}` has duplicate discriminator value `{literal_key}`"
                ),
                context.file,
                type_span(context.graph, disc_field.type_ref),
                Some(public_path.to_owned()),
            ));
            ok = false;
            continue;
        }

        let variant_public_path = format!("{public_path}.{literal_key}");
        let variant_original_path = format!("{original_path}.{literal_key}");
        let (mut variant_name, configured) = if let Some(explicit) =
            union_config.variants.get(&literal_key)
        {
            used_variant_overrides.insert(literal_key.clone());
            if !valid_identifier(explicit, NameKind::Type)
                || reserved(explicit)
                || hides_constructor(explicit)
            {
                context.diagnostics.push(diagnostic(
                        "SES-F0104",
                        DiagnosticSeverity::Error,
                        format!(
                            "configured variant name `{explicit}` for `{literal_key}` is not a valid type identifier"
                        ),
                        context.file,
                        span,
                        Some(public_path.to_owned()),
                    ));
                ok = false;
                continue;
            }
            (explicit.clone(), true)
        } else {
            let candidate = generated_name(
                &literal_key,
                NameKind::Type,
                &context.entry.specifier,
                &variant_original_path,
                &variant_public_path,
            );
            let safe = if hides_constructor(&candidate) {
                let identity =
                    symbol_identity(&context.entry.specifier, &variant_original_path, "type");
                let mut hasher = Sha256::new();
                hasher.update(identity.as_bytes());
                hasher.update([0]);
                hasher.update(variant_public_path.as_bytes());
                hasher.update([0]);
                hasher.update(literal_key.as_bytes());
                let hash = format!("{:x}", hasher.finalize());
                format!("{candidate}__{}", &hash[..8])
            } else {
                candidate
            };
            (safe, false)
        };

        if let Some((owner, other, other_configured)) =
            context.variant_names.get(&variant_name).cloned()
        {
            let other = if owner == public_path {
                other
            } else {
                format!("{owner}.{other}")
            };
            if configured || other_configured {
                context.diagnostics.push(diagnostic(
                    "SES-F0104",
                    DiagnosticSeverity::Error,
                    format!(
                        "variant name `{variant_name}` for `{literal_key}` collides with `{other}`"
                    ),
                    context.file,
                    span,
                    Some(public_path.to_owned()),
                ));
                ok = false;
                continue;
            }
            let identity =
                symbol_identity(&context.entry.specifier, &variant_original_path, "type");
            let mut hasher = Sha256::new();
            hasher.update(identity.as_bytes());
            hasher.update([0]);
            hasher.update(variant_public_path.as_bytes());
            hasher.update([0]);
            hasher.update(literal_key.as_bytes());
            let hash = format!("{:x}", hasher.finalize());
            let stem = variant_name.split("__").next().unwrap_or("TsType");
            let fallback = format!("{stem}__{}", &hash[..8]);
            context.diagnostics.push(diagnostic(
                "SES-F0104",
                DiagnosticSeverity::Warning,
                format!(
                    "variant `{literal_key}` of `{public_path}` collided with `{other}` and was renamed to `{fallback}`"
                ),
                context.file,
                span,
                Some(public_path.to_owned()),
            ));
            variant_name = fallback;
        }
        context.variant_names.insert(
            variant_name.clone(),
            (public_path.to_owned(), literal_key.clone(), configured),
        );

        let mut payload_fields = Vec::new();
        let mut seen_field_names = BTreeSet::new();
        for (wire_key, field) in fields {
            if wire_key == union_config.discriminator {
                continue;
            }
            if !field.readonly {
                context.diagnostics.push(diagnostic(
                    "SES-F0102",
                    DiagnosticSeverity::Error,
                    format!(
                        "field `{wire_key}` in discriminated union `{public_path}` variant `{literal_key}` must be readonly"
                    ),
                    context.file,
                    type_span(context.graph, field.type_ref),
                    Some(public_path.to_owned()),
                ));
                ok = false;
                continue;
            }
            context.in_union_payload = true;
            let rendered_type = render_type(
                field.type_ref,
                &empty_type_map,
                &default_symbol_config,
                None,
                context,
                public_path,
            );
            context.in_union_payload = false;
            let Some(rendered_type) = rendered_type else {
                ok = false;
                continue;
            };
            if let Some(gap) = type_without_json_codec(&rendered_type) {
                context.diagnostics.push(diagnostic(
                    "SES-F0101",
                    DiagnosticSeverity::Error,
                    format!(
                        "field `{wire_key}` in discriminated union `{public_path}` variant `{literal_key}` is `{rendered_type}`, and `{gap}` has no JSON decoder and encoder; {UNION_PAYLOAD_FALLBACK}"
                    ),
                    context.file,
                    type_span(context.graph, field.type_ref),
                    Some(public_path.to_owned()),
                ));
                ok = false;
                continue;
            }
            let type_expr = if field.optional {
                format!("Maybe<{rendered_type}>")
            } else {
                rendered_type
            };
            let local_name = generated_name(
                &wire_key,
                NameKind::Value,
                &context.entry.specifier,
                &format!("{variant_original_path}.{wire_key}"),
                &format!("{variant_public_path}.{wire_key}"),
            );
            if !seen_field_names.insert(local_name.clone()) {
                context.diagnostics.push(diagnostic(
                    "SES-F0104",
                    DiagnosticSeverity::Error,
                    format!(
                        "field `{wire_key}` in `{public_path}` variant `{literal_key}` collides with another field named `{local_name}`"
                    ),
                    context.file,
                    type_span(context.graph, field.type_ref),
                    Some(public_path.to_owned()),
                ));
                ok = false;
                continue;
            }
            payload_fields.push(VariantField {
                wire_key,
                local_name,
                type_expr,
                optional: field.optional,
            });
        }
        variants.push(VariantSpec {
            literal,
            variant_name,
            fields: payload_fields,
        });
    }

    for key in union_config.variants.keys() {
        if !used_variant_overrides.contains(key) {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!(
                    "union variant override `{key}` does not match any discriminator value of `{public_path}`"
                ),
                context.file,
                span,
                Some(public_path.to_owned()),
            ));
            ok = false;
        }
    }

    let Some(disc_kind) = disc_kind else {
        return;
    };
    if !ok {
        return;
    }

    // 1. ADT definition
    let mut adt = format!(
        "{}pub type {local} =",
        deprecation_clause(&symbol.deprecations)
    );
    for variant in &variants {
        if variant.fields.is_empty() {
            adt.push_str(&format!("\n  | {}", variant.variant_name));
        } else {
            let fields_str = variant
                .fields
                .iter()
                .map(|f| format!("{}: {}", f.local_name, f.type_expr))
                .collect::<Vec<_>>()
                .join(", ");
            adt.push_str(&format!(
                "\n  | {} {{ {fields_str} }}",
                variant.variant_name
            ));
        }
    }

    // 2. Decoder function
    let disc_key = &union_config.discriminator;
    let disc_type = match disc_kind {
        DiscKind::String => "String",
        DiscKind::Boolean => "Bool",
        DiscKind::Integer => "Int",
    };
    let decoder_name = format!("decode{local}");
    let mut decoder = format!(
        "pub fn {decoder_name} value: json.Json -> Either<json.DecodeError, {local}> =\n  json.flatMap (\\tag: {disc_type} -> match tag {{"
    );
    for variant in &variants {
        let pat = match &variant.literal {
            LiteralValue::String(s) => format!("{s:?}"),
            LiteralValue::Boolean(true) => "True".to_owned(),
            LiteralValue::Boolean(false) => "False".to_owned(),
            LiteralValue::Integer(n) => n.to_string(),
        };
        if variant.fields.is_empty() {
            decoder.push_str(&format!(
                "\n    {pat} -> \\_: json.Json -> Right {}",
                variant.variant_name
            ));
        } else {
            let ctor = {
                let args = variant
                    .fields
                    .iter()
                    .map(|f| format!("{}: {}", f.local_name, f.local_name))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{} ({{ {args} }})", variant.variant_name)
            };
            let mut expr = format!("Right ({ctor})");
            // Build nested flatMap/map from last field to first.
            let mut first = true;
            for field in variant.fields.iter().rev() {
                let field_decoder = if field.optional {
                    format!("(json.optionalField {:?} decodeJson)", field.wire_key)
                } else {
                    format!("(json.field {:?} decodeJson)", field.wire_key)
                };
                if first {
                    expr = format!(
                        "json.map (\\{}: {} -> {ctor}) {field_decoder}",
                        field.local_name, field.type_expr
                    );
                    first = false;
                } else {
                    expr = format!(
                        "json.flatMap (\\{}: {} -> {expr}) {field_decoder}",
                        field.local_name, field.type_expr
                    );
                }
            }
            decoder.push_str(&format!("\n    {pat} -> {expr}"));
        }
    }
    match disc_kind {
        DiscKind::String => decoder.push_str(&format!(
            "\n    other -> \\_: json.Json -> Left (json.DecodeError {{ path: [json.JsonField {disc_key:?}], kind: json.UnknownJsonTag other }})"
        )),
        DiscKind::Integer => decoder.push_str(&format!(
            "\n    other -> \\_: json.Json -> Left (json.DecodeError {{ path: [json.JsonField {disc_key:?}], kind: json.UnknownJsonTag (show other) }})"
        )),
        DiscKind::Boolean => {}
    }
    decoder.push_str(&format!(
        "\n  }}) (json.field {disc_key:?} decodeJson) value"
    ));

    // 3. Encoder function
    let encoder_name = format!("encode{local}");
    let mut encoder = format!("pub fn {encoder_name} value: {local} -> json.Json = match value {{");
    for variant in &variants {
        let pat = if variant.fields.is_empty() {
            variant.variant_name.clone()
        } else {
            let names = variant
                .fields
                .iter()
                .map(|f| f.local_name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!("{} ({{ {names} }})", variant.variant_name)
        };
        let disc_val = match &variant.literal {
            LiteralValue::String(s) => format!("json.JsonString {s:?}"),
            LiteralValue::Boolean(true) => "json.JsonBool True".to_owned(),
            LiteralValue::Boolean(false) => "json.JsonBool False".to_owned(),
            LiteralValue::Integer(n) => format!("encodeJson {n}"),
        };
        let has_optional = variant.fields.iter().any(|field| field.optional);
        if has_optional {
            let used_names: BTreeSet<&str> = variant
                .fields
                .iter()
                .map(|field| field.local_name.as_str())
                .collect();
            let fresh = |prefix: &str, index: usize| -> String {
                let mut candidate = format!("{prefix}{index}");
                while used_names.contains(candidate.as_str()) {
                    candidate.push('_');
                }
                candidate
            };
            let mut acc = fresh("__dtsMap", 0);
            let mut body = vec![format!(
                "    let {acc} = map.insert {disc_key:?} ({disc_val}) (map.empty ())"
            )];
            for (index, field) in variant.fields.iter().enumerate() {
                let next = fresh("__dtsMap", index + 1);
                if field.optional {
                    let val_name = fresh("__dtsVal", index + 1);
                    body.push(format!(
                        "    let {next} = match {} {{ Nothing -> {acc}; Just {val_name} -> map.insert {:?} (encodeJson {val_name}) {acc} }}",
                        field.local_name, field.wire_key
                    ));
                } else {
                    body.push(format!(
                        "    let {next} = map.insert {:?} (encodeJson {}) {acc}",
                        field.wire_key, field.local_name
                    ));
                }
                acc = next;
            }
            body.push(format!("    json.JsonObject {acc}"));
            encoder.push_str(&format!("\n  {pat} -> {{\n{}\n  }}", body.join("\n")));
        } else {
            let mut map_expr = format!("map.insert {disc_key:?} ({disc_val}) (map.empty ())");
            for field in &variant.fields {
                map_expr = format!(
                    "map.insert {:?} (encodeJson {}) ({map_expr})",
                    field.wire_key, field.local_name
                );
            }
            encoder.push_str(&format!("\n  {pat} -> json.JsonObject ({map_expr})"));
        }
    }
    encoder.push_str("\n}");

    context.uses_json = true;
    context.union_items.push(adt);
    context.union_items.push(decoder);
    context.union_items.push(encoder);

    let variant_summary = variants
        .iter()
        .map(|v| v.variant_name.as_str())
        .collect::<Vec<_>>()
        .join("|");
    context.symbols.push(GeneratedSymbol {
        identity: symbol_identity(&context.entry.specifier, original_path, "type"),
        public_path: public_path.to_owned(),
        local_name: local.to_owned(),
        host_name: symbol.public_name.clone(),
        kind: "discriminated-union".to_owned(),
        signature: format!("union({disc_key}):{variant_summary}"),
        source: SourceSpan {
            file: context.file.to_owned(),
            start: span.start,
            end: span.end,
        },
        rule: "discriminated-union-adt".to_owned(),
        deprecations: symbol.deprecations.clone(),
        default_type_arguments: None,
    });
    context.symbols.push(GeneratedSymbol {
        identity: symbol_identity(
            &context.entry.specifier,
            &format!("{original_path}.{decoder_name}"),
            "value",
        ),
        public_path: public_path.to_owned(),
        local_name: decoder_name.clone(),
        host_name: symbol.public_name.clone(),
        kind: "union-decoder".to_owned(),
        signature: format!(
            "fn {decoder_name} value: json.Json -> Either<json.DecodeError, {local}>"
        ),
        source: SourceSpan {
            file: context.file.to_owned(),
            start: span.start,
            end: span.end,
        },
        rule: "discriminated-union-decoder".to_owned(),
        deprecations: Vec::new(),
        default_type_arguments: None,
    });
    context.symbols.push(GeneratedSymbol {
        identity: symbol_identity(
            &context.entry.specifier,
            &format!("{original_path}.{encoder_name}"),
            "value",
        ),
        public_path: public_path.to_owned(),
        local_name: encoder_name.clone(),
        host_name: symbol.public_name.clone(),
        kind: "union-encoder".to_owned(),
        signature: format!("fn {encoder_name} value: {local} -> json.Json"),
        source: SourceSpan {
            file: context.file.to_owned(),
            start: span.start,
            end: span.end,
        },
        rule: "discriminated-union-encoder".to_owned(),
        deprecations: Vec::new(),
        default_type_arguments: None,
    });
}

fn render_overloads(
    public_name: &str,
    overloads: &[Function],
    context: &mut RenderContext<'_>,
    namespace: &[String],
    indent: usize,
) -> Vec<String> {
    let config = context
        .entry
        .symbols
        .get(&symbol_path(namespace, public_name));
    if let Some(config) = config {
        let signatures = if overloads.len() > 1 {
            config
                .overloads
                .values()
                .filter_map(|selection| overloads.get(selection.signature))
                .collect::<Vec<_>>()
        } else {
            overloads.iter().collect()
        };
        if !validate_function_settings(
            &symbol_path(namespace, public_name),
            config,
            overloads.len() > 1,
            &signatures,
            context,
        ) {
            return Vec::new();
        }
    }
    if overloads.len() > 1 {
        let Some(config) = config else {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!(
                    "overloaded export `{}` requires explicit signature selection",
                    symbol_path(namespace, public_name)
                ),
                context.file,
                overloads[0].name_span,
                Some(symbol_path(namespace, public_name)),
            ));
            return Vec::new();
        };
        if config.overloads.is_empty() {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!("overloaded export `{public_name}` has no configured local bindings"),
                context.file,
                overloads[0].name_span,
                Some(symbol_path(namespace, public_name)),
            ));
            return Vec::new();
        }
        return config
            .overloads
            .iter()
            .filter_map(|(local, selection)| {
                let Some(function) = overloads.get(selection.signature) else {
                    context.diagnostics.push(diagnostic(
                        "SES-F0102",
                        DiagnosticSeverity::Error,
                        format!(
                            "overload selection `{local}` uses missing signature {}",
                            selection.signature
                        ),
                        context.file,
                        overloads[0].name_span,
                        Some(symbol_path(namespace, public_name)),
                    ));
                    return None;
                };
                render_function(function, Some(local), config, context, namespace, indent)
            })
            .collect();
    }
    let function = &overloads[0];
    render_function(
        function,
        config.and_then(|config| config.local.as_deref()),
        config.unwrap_or(&SymbolConfig::default()),
        context,
        namespace,
        indent,
    )
    .into_iter()
    .collect()
}

fn render_function(
    function: &Function,
    configured_local: Option<&str>,
    config: &SymbolConfig,
    context: &mut RenderContext<'_>,
    namespace: &[String],
    indent: usize,
) -> Option<String> {
    let public_path = symbol_path(namespace, &function.public_name);
    if function.receiver.is_some() {
        context.diagnostics.push(diagnostic(
            "SES-F0102",
            DiagnosticSeverity::Error,
            "contextual receiver requires an explicit bound-method ABI adapter",
            context.file,
            function.span,
            Some(public_path),
        ));
        return None;
    }
    let specialized = explicit_specialization(function, config, context.graph);
    if !specialized && function.generic_binder.is_some_and(|binder| matches!(&context.graph.types[&binder], SemanticType::Generic { parameters, .. } if parameters.iter().any(|parameter| parameter.constraint.is_some()))) {
        context.diagnostics.push(diagnostic("SES-F0102", DiagnosticSeverity::Error,
            "generic constraints require a semantic projection policy; emitting unconstrained parameters would erase their meaning",
            context.file, function.span, Some(public_path)));
        return None;
    }
    let local = configured_local.map(str::to_owned).unwrap_or_else(|| {
        symbol_local_name(
            context,
            &function.public_name,
            NameKind::Value,
            &symbol_path(namespace, &function.original_name),
            &public_path,
        )
    });
    if !valid_identifier(&local, NameKind::Value) || reserved(&local) {
        context.diagnostics.push(diagnostic(
            "SES-F0104",
            DiagnosticSeverity::Error,
            format!("configured local name `{local}` is not a valid value identifier"),
            context.file,
            function.name_span,
            Some(public_path),
        ));
        return None;
    }
    // A pure-load module (`evaluation = "pure"`) is only the precondition for
    // a pure function; each symbol still needs its own `mode = "pure"` (8.7).
    let mode = config.mode.unwrap_or(Evaluation::Task);
    if mode == Evaluation::Pure && context.entry.evaluation != Evaluation::Pure {
        context.diagnostics.push(diagnostic(
            "SES-F0104",
            DiagnosticSeverity::Error,
            "a task-load module cannot approve a pure function",
            context.file,
            function.name_span,
            Some(public_path),
        ));
        return None;
    }
    let type_names = if specialized {
        vec![]
    } else {
        canonical_type_parameters(&function.type_parameters, context)
    };
    let type_map = function
        .type_parameters
        .iter()
        .cloned()
        .zip(type_names.iter().cloned())
        .collect::<BTreeMap<_, _>>();
    let returns_promise = is_promise(context.graph, function.result);
    let mut parameters = Vec::new();
    let names = parameter_names(
        &function.parameters,
        &[],
        ParameterStyle::Declared,
        context,
        &public_path,
        &public_path,
    );
    for (parameter, name) in function.parameters.iter().zip(names) {
        if let SemanticType::Callable { result, .. } = &context.graph.types[&parameter.type_ref] {
            if let Some(callback) = config.callbacks.get(&parameter.name) {
                if callback.lifetime == CallbackLifetime::Retained && callback.release.is_none() {
                    context.diagnostics.push(diagnostic(
                        "SES-F0102",
                        DiagnosticSeverity::Error,
                        format!(
                            "retained callback `{}` requires an explicit release contract",
                            parameter.name
                        ),
                        context.file,
                        parameter
                            .origins
                            .first()
                            .map_or(Span { start: 0, end: 0 }, |o| Span {
                                start: o.start,
                                end: o.end,
                            }),
                        Some(public_path.clone()),
                    ));
                    return None;
                }
                if callback.lifetime == CallbackLifetime::UntilSettled && !returns_promise {
                    context.diagnostics.push(diagnostic(
                        "SES-F0102",
                        DiagnosticSeverity::Error,
                        format!(
                            "until-settled callback `{}` requires a Promise result",
                            parameter.name
                        ),
                        context.file,
                        parameter
                            .origins
                            .first()
                            .map_or(Span { start: 0, end: 0 }, |o| Span {
                                start: o.start,
                                end: o.end,
                            }),
                        Some(public_path.clone()),
                    ));
                    return None;
                }
                if callback.invocation == CallbackInvocation::Promise
                    && !is_promise(context.graph, *result)
                {
                    context.diagnostics.push(diagnostic(
                        "SES-F0102",
                        DiagnosticSeverity::Error,
                        format!(
                            "promise callback `{}` must return PromiseLike",
                            parameter.name
                        ),
                        context.file,
                        parameter
                            .origins
                            .first()
                            .map_or(Span { start: 0, end: 0 }, |o| Span {
                                start: o.start,
                                end: o.end,
                            }),
                        Some(public_path.clone()),
                    ));
                    return None;
                }
            }
        }
        let override_type = config.parameters.get(&parameter.name);
        let kept_callback = config
            .callbacks
            .get(&parameter.name)
            .is_some_and(|callback| callback.lifetime != CallbackLifetime::DuringCall);
        if kept_callback && override_type.is_some() {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!(
                    "parameter `{}` cannot have both a `parameters` type and a kept callback's `callbacks` setting",
                    parameter.name
                ),
                context.file,
                function.span,
                Some(public_path),
            ));
            return None;
        }
        let mut rendered = if let Some(override_type) = override_type {
            validate_override(
                &override_type.type_name,
                type_span(context.graph, parameter.type_ref),
                context,
                &public_path,
            )?
        } else {
            render_type(
                parameter.type_ref,
                &type_map,
                config,
                Some(&parameter.name),
                context,
                &public_path,
            )?
        };
        if parameter.rest {
            rendered = rest_type(rendered, parameter.type_ref, context, &public_path)?;
        }
        // A kept callback is always passed: its lifetime needs a function type.
        if parameter.optional
            && !kept_callback
            && !override_type.is_some_and(|policy| policy.required)
        {
            rendered = format!("Js.UndefinedOr<{rendered}>");
        }
        let rest = if parameter.rest { "..." } else { "" };
        let lifetime = config
            .callbacks
            .get(&parameter.name)
            .map_or("", |callback| match callback.lifetime {
                CallbackLifetime::DuringCall => "",
                CallbackLifetime::UntilSettled => "until-settled ",
                CallbackLifetime::Retained => "retained ",
            });
        parameters.push(format!("{rest}{name}: {lifetime}{rendered}"));
    }
    let result_ref = promise_inner(context.graph, function.result).unwrap_or(function.result);
    await_result(context, result_ref);
    let result = if let Some(override_type) = &config.result {
        if override_type.required {
            context.diagnostics.push(diagnostic(
                "SES-F0104",
                DiagnosticSeverity::Error,
                "required is only a parameter input policy",
                context.file,
                function.span,
                Some(public_path),
            ));
            return None;
        }
        validate_override(
            &override_type.type_name,
            type_span(context.graph, result_ref),
            context,
            &public_path,
        )?
    } else {
        render_result(result_ref, &type_map, config, None, context, &public_path)?
    };
    let mode = if returns_promise {
        Evaluation::Task
    } else {
        mode
    };
    let registration = render_registration(
        function,
        &local,
        mode,
        config,
        context,
        namespace,
        &public_path,
    )?;
    let result = registration
        .as_ref()
        .map_or(result, |registration| registration.type_ref.clone());
    let generics = if type_names.is_empty() {
        String::new()
    } else {
        format!("<{}>", type_names.join(", "))
    };
    let mut signature = format!("{} fn {local}{generics}", evaluation_name(mode));
    if !parameters.is_empty() {
        signature.push(' ');
        signature.push_str(&parameters.join(" -> "));
        signature.push_str(" -> ");
    } else {
        signature.push_str(" -> ");
    }
    signature.push_str(&result);
    if local != function.public_name {
        signature.push_str(&format!(" = {:?}", function.public_name));
    }
    let pad = "  ".repeat(indent);
    let line = wrap_signature(
        &pad,
        &format!("{}{signature}", deprecation_clause(&function.deprecations)),
    );
    context.symbols.push(GeneratedSymbol {
        identity: symbol_identity(
            &context.entry.specifier,
            &symbol_path(namespace, &function.original_name),
            "value",
        ),
        public_path,
        local_name: local,
        host_name: function.public_name.clone(),
        kind: "function".to_owned(),
        signature: signature.clone(),
        source: SourceSpan {
            file: context.file.to_owned(),
            start: function.span.start,
            end: function.span.end,
        },
        default_type_arguments: function
            .generic_binder
            .filter(|_| !specialized)
            .and_then(|id| default_argument_policy(context.graph, id)),
        rule: if returns_promise {
            "promise-task-function".to_owned()
        } else {
            format!("{}-function", evaluation_name(mode))
        },
        deprecations: function.deprecations.clone(),
    });
    let Some(registration) = registration else {
        return Some(line);
    };
    let identity = |suffix: &str, namespace_name: &str| {
        symbol_identity(
            &context.entry.specifier,
            &format!(
                "{}#{suffix}",
                symbol_path(namespace, &function.original_name)
            ),
            namespace_name,
        )
    };
    let source = SourceSpan {
        file: context.file.to_owned(),
        start: function.span.start,
        end: function.span.end,
    };
    let release_signature = format!(
        "task fn {} registration: {} -> Unit = release {}{}",
        registration.release_name,
        registration.type_ref,
        context.symbols.last()?.local_name,
        registration.host,
    );
    let type_symbol = GeneratedSymbol {
        identity: identity("registration", "type"),
        public_path: symbol_path(namespace, &function.public_name),
        local_name: registration.type_name.clone(),
        host_name: function.public_name.clone(),
        kind: "registration-type".to_owned(),
        signature: "opaque".to_owned(),
        source: source.clone(),
        default_type_arguments: None,
        rule: "retained-callback-registration".to_owned(),
        deprecations: vec![],
    };
    let release_symbol = GeneratedSymbol {
        identity: identity("release", "value"),
        public_path: symbol_path(namespace, &function.public_name),
        local_name: registration.release_name,
        host_name: function.public_name.clone(),
        kind: "release-task".to_owned(),
        signature: release_signature.clone(),
        source,
        default_type_arguments: None,
        rule: "retained-callback-release".to_owned(),
        deprecations: vec![],
    };
    context.symbols.push(type_symbol);
    context.symbols.push(release_symbol);
    Some(format!(
        "{pad}opaque type {}\n{line}\n{pad}{release_signature}",
        registration.type_name
    ))
}

/// The declarations that go with a `retained` callback (8.16).
struct Registration {
    type_name: String,
    /// `type_name` as the members of its namespace write it.
    type_ref: String,
    release_name: String,
    /// What follows `= release name`.
    host: String,
}

/// `Some(None)` when no callback is retained, `None` after an Error.
#[allow(clippy::option_option)]
fn render_registration(
    function: &Function,
    local: &str,
    mode: Evaluation,
    config: &SymbolConfig,
    context: &mut RenderContext<'_>,
    namespace: &[String],
    public_path: &str,
) -> Option<Option<Registration>> {
    let releases = function
        .parameters
        .iter()
        .filter_map(|parameter| config.callbacks.get(&parameter.name))
        .filter(|callback| callback.lifetime == CallbackLifetime::Retained)
        .filter_map(|callback| callback.release.as_deref())
        .collect::<BTreeSet<_>>();
    let Some(release) = releases.first().copied() else {
        return Some(None);
    };
    let result = promise_inner(context.graph, function.result).unwrap_or(function.result);
    let problem = if releases.len() > 1 {
        Some("retained callbacks of one function must share one `release` setting".to_owned())
    } else if mode == Evaluation::Pure {
        Some("a pure function cannot retain a callback; use `mode = \"task\"`".to_owned())
    } else if config.result.is_some() {
        Some(
            "`result` does not apply to a function with a retained callback; it returns the registration"
                .to_owned(),
        )
    } else {
        release_problem(context.graph, namespace, release, result)
    };
    if let Some(message) = problem {
        context.diagnostics.push(diagnostic(
            "SES-F0102",
            DiagnosticSeverity::Error,
            message,
            context.file,
            function.span,
            Some(public_path.to_owned()),
        ));
        return None;
    }
    let mut capitalized = local.to_owned();
    if let Some(first) = capitalized.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let type_name = format!("{capitalized}Registration");
    let segments = namespace.iter().map(String::as_str).collect::<Vec<_>>();
    let mut path = namespace_locals(context, &segments);
    path.push(type_name.clone());
    Some(Some(Registration {
        type_name,
        type_ref: path.join("."),
        release_name: format!("release{capitalized}"),
        host: match release.split_once(':') {
            Some((kind, name)) => {
                let name = name.rsplit('.').next().unwrap_or(name);
                format!(" {kind} {name:?}")
            }
            None => String::new(),
        },
    }))
}

/// Why `release` cannot end a registration whose host value has type `result`.
fn release_problem(
    graph: &SemanticGraph,
    namespace: &[String],
    release: &str,
    result: TypeId,
) -> Option<String> {
    let only_optional = |parameters: &[seseragi_interop::CallParameter]| {
        parameters
            .iter()
            .all(|parameter| parameter.optional || parameter.rest)
    };
    let signatures = |id: TypeId| callable_signatures(graph, id);
    if release == "return-disposer" {
        return (!signatures(result)
            .iter()
            .any(|parameters| only_optional(parameters)))
        .then(|| {
            "`release = \"return-disposer\"` requires a function without parameters as the only result"
                .to_owned()
        });
    }
    if let Some(name) = release.strip_prefix("method:") {
        if has_unknown_members(graph, result) {
            return Some(format!(
                "cannot check `release = \"{release}\"`: the members of the result type are not resolved; bind it with a hand-written adapter"
            ));
        }
        let member = member_type(graph, result, name, &mut BTreeSet::new());
        return (!member.is_some_and(|member| {
            signatures(member)
                .iter()
                .any(|parameters| only_optional(parameters))
        }))
        .then(|| {
            format!("the result has no method `{name}` that can be called without arguments")
        });
    }
    if let Some(name) = release.strip_prefix("function:") {
        // The generated `release` names a function next to the registering
        // one, so an export of another namespace cannot be written.
        let written = name.rsplit_once('.').map_or("", |(path, _)| path);
        if written != namespace.join(".") {
            return Some(format!(
                "`release = \"{release}\"` must name a function of the namespace that declares the registering function, by its full path"
            ));
        }
        let takes_result = graph
            .symbols
            .get(name)
            .filter(|symbol| symbol.kind == SymbolKind::Callable)
            .is_some_and(|symbol| {
                signatures(symbol.type_ref).iter().any(|parameters| {
                    parameters.split_first().is_some_and(|(first, rest)| {
                        graph.types[&first.type_ref] == graph.types[&result] && only_optional(rest)
                    })
                })
            });
        return (!takes_result)
            .then(|| format!("export `{name}` does not take the result as its only argument"));
    }
    Some(format!(
        "unknown `release` setting `{release}`; use `return-disposer`, `method:<name>` or `function:<export>`"
    ))
}

fn callable_signatures(
    graph: &SemanticGraph,
    id: TypeId,
) -> Vec<Vec<seseragi_interop::CallParameter>> {
    let mut pending = vec![id];
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        match &graph.types[&id] {
            SemanticType::Callable { parameters, .. } => found.push(parameters.clone()),
            SemanticType::Overload { signatures } => pending.extend(signatures),
            SemanticType::Generic { body, .. } => pending.push(*body),
            SemanticType::Reference { symbol } => {
                pending.extend(graph.symbols.get(symbol).map(|symbol| symbol.type_ref));
            }
            _ => {}
        }
    }
    found
}

/// Whether the graph does not say which members a type has, as for an
/// interface with method declarations or a type of another module.
fn has_unknown_members(graph: &SemanticGraph, mut id: TypeId) -> bool {
    let mut seen = BTreeSet::new();
    while seen.insert(id) {
        match &graph.types[&id] {
            SemanticType::Unresolved { .. } | SemanticType::Opaque { .. } => return true,
            SemanticType::Generic { body, .. } => id = *body,
            SemanticType::Apply { constructor, .. } => id = *constructor,
            SemanticType::Reference { symbol } => match graph.symbols.get(symbol) {
                Some(symbol) => id = symbol.type_ref,
                None => return true,
            },
            _ => return false,
        }
    }
    false
}

/// The type of the required member `name` of an object type.
fn member_type(
    graph: &SemanticGraph,
    id: TypeId,
    name: &str,
    seen: &mut BTreeSet<TypeId>,
) -> Option<TypeId> {
    if !seen.insert(id) {
        return None;
    }
    match &graph.types[&id] {
        SemanticType::Shape { fields, .. } => fields
            .get(name)
            .filter(|field| !field.optional)
            .map(|field| field.type_ref),
        SemanticType::Nominal { instance, .. } => member_type(graph, *instance, name, seen),
        SemanticType::Generic { body, .. } => member_type(graph, *body, name, seen),
        SemanticType::Apply { constructor, .. } => member_type(graph, *constructor, name, seen),
        SemanticType::Reference { symbol } => {
            member_type(graph, graph.symbols.get(symbol)?.type_ref, name, seen)
        }
        SemanticType::Intersection { members } => members
            .iter()
            .find_map(|member| member_type(graph, *member, name, seen)),
        _ => None,
    }
}

fn deprecation_clause(notices: &[seseragi_interop::SemanticDeprecation]) -> String {
    notices.first().map_or_else(String::new, |notice| {
        // Rust's debug string uses scalar Unicode escapes (\u{...}), like the
        // Seseragi grammar. JSON's \b/\f/\u0000 escapes are not that grammar.
        // No @since tag or host package version supplies a since clause.
        format!("deprecated {:?} ", notice.message)
    })
}

fn render_type(
    id: TypeId,
    type_parameters: &BTreeMap<String, String>,
    symbol: &SymbolConfig,
    callback_parameter: Option<&str>,
    context: &mut RenderContext<'_>,
    symbol_path: &str,
) -> Option<String> {
    if context.active_types.len() >= 256 || !context.active_types.insert(id) {
        return unsupported_type(
            id,
            "recursive or excessively deep inline type requires an explicit opaque boundary",
            context,
            symbol_path,
        );
    }
    let result = render_type_node(
        id,
        type_parameters,
        symbol,
        callback_parameter,
        context,
        symbol_path,
    );
    context.active_types.remove(&id);
    result
}

fn explicit_specialization(
    function: &Function,
    config: &SymbolConfig,
    graph: &SemanticGraph,
) -> bool {
    let Some(binder) = function.generic_binder else {
        return false;
    };
    let Some(result) = &config.result else {
        return false;
    };
    if function
        .parameters
        .iter()
        .any(|parameter| !config.parameters.contains_key(&parameter.name))
    {
        return false;
    }
    let mut bindings = BTreeMap::new();
    for (id, name) in function
        .parameters
        .iter()
        .map(|parameter| {
            (
                parameter.type_ref,
                config.parameters[&parameter.name].type_name.as_str(),
            )
        })
        .chain(std::iter::once((
            promise_inner(graph, function.result).unwrap_or(function.result),
            result.type_name.as_str(),
        )))
    {
        let node = &graph.types[&id];
        let expected = match node {
            SemanticType::Parameter {
                binder: owner,
                index,
            } if *owner == binder => {
                if let Some(previous) = bindings.insert(*index, name) {
                    if previous != name {
                        return false;
                    }
                }
                let SemanticType::Generic { parameters, .. } = &graph.types[&binder] else {
                    return false;
                };
                match parameters[*index as usize].constraint {
                    Some(id) => &graph.types[&id],
                    None => continue,
                }
            }
            other => other,
        };
        let SemanticType::Primitive { domain } = expected else {
            return false;
        };
        if !matches!(
            (domain, name),
            (PrimitiveDomain::String, "String" | "Char")
                | (PrimitiveDomain::Boolean, "Bool")
                | (PrimitiveDomain::Float64, "Float" | "Int")
                | (PrimitiveDomain::Integer, "Int")
                | (PrimitiveDomain::Binary, "Bytes")
        ) {
            return false;
        }
    }
    true
}

/// Renders a function or callback result, where `void` means `Unit` (8.4).
fn render_result(
    id: TypeId,
    type_parameters: &BTreeMap<String, String>,
    symbol: &SymbolConfig,
    callback_parameter: Option<&str>,
    context: &mut RenderContext<'_>,
    symbol_path: &str,
) -> Option<String> {
    if matches!(
        context.graph.types[&id],
        SemanticType::Primitive {
            domain: PrimitiveDomain::Unit
        }
    ) {
        return Some("Unit".to_owned());
    }
    render_type(
        id,
        type_parameters,
        symbol,
        callback_parameter,
        context,
        symbol_path,
    )
}

fn render_type_node(
    id: TypeId,
    type_parameters: &BTreeMap<String, String>,
    symbol: &SymbolConfig,
    callback_parameter: Option<&str>,
    context: &mut RenderContext<'_>,
    symbol_path: &str,
) -> Option<String> {
    // A bridge projection of the existing supported subset. Every input node
    // is interpreted by the frontend first; no TypeScript AST is visible here.
    let node = context.graph.types[&id].clone();
    match node {
        SemanticType::Primitive { domain } => match domain {
            // `void` outside a function result is the host `undefined`
            // value (8.4); `render_result` keeps a result `void` as `Unit`.
            PrimitiveDomain::Unit => Some("Js.Undefined".to_owned()),
            PrimitiveDomain::Never => Some("Never".to_owned()),
            PrimitiveDomain::Boolean => Some("Bool".to_owned()),
            PrimitiveDomain::String => Some("String".to_owned()),
            PrimitiveDomain::Float64 => Some("Float".to_owned()),
            PrimitiveDomain::Integer => Some("Int".to_owned()),
            PrimitiveDomain::BigInteger => {
                context.uses_big_int = true;
                Some("BigInt".to_owned())
            }
            PrimitiveDomain::Unknown => Some("Js.Unknown".to_owned()),
            PrimitiveDomain::Object => Some("Js.Object".to_owned()),
            PrimitiveDomain::Null => Some("Js.Null".to_owned()),
            PrimitiveDomain::Undefined => Some("Js.Undefined".to_owned()),
            PrimitiveDomain::Binary => {
                context.uses_bytes = true;
                Some("Bytes".to_owned())
            }
            PrimitiveDomain::Dynamic if symbol.unsafe_any => {
                context.diagnostics.push(diagnostic(
                    "SES-F0101",
                    DiagnosticSeverity::Warning,
                    "explicit unsafe any fallback maps to Js.Unknown",
                    context.file,
                    type_span(context.graph, id),
                    Some(symbol_path.to_owned()),
                ));
                Some("Js.Unknown".to_owned())
            }
            PrimitiveDomain::Dynamic => unsupported_type(
                id,
                "`any` requires an explicit unsafe fallback",
                context,
                symbol_path,
            ),
        },
        SemanticType::Parameter { binder, index } => {
            let SemanticType::Generic { parameters, .. } = &context.graph.types[&binder] else {
                return None;
            };
            type_parameters
                .get(&parameters[index as usize].name)
                .cloned()
        }
        SemanticType::Reference { symbol: target } => {
            if context.graph.private_symbols.contains(&target) {
                render_type(
                    context.graph.symbols[&target].type_ref,
                    type_parameters,
                    symbol,
                    callback_parameter,
                    context,
                    symbol_path,
                )
            } else if context
                .entry
                .symbols
                .get(&target)
                .is_some_and(|config| config.union.is_some())
            {
                // The decoder builds the ADT; the host never holds one (8.13).
                unsupported_type(
                    id,
                    &format!(
                        "`{target}` is generated as an ADT, which does not cross the boundary"
                    ),
                    context,
                    symbol_path,
                )
            } else {
                Some(binding_type_name(context, &target))
            }
        }
        SemanticType::Opaque {
            identity,
            arguments,
        } => {
            if !context.graph.symbols.iter().any(|(key, declaration)| {
                !context.graph.private_symbols.contains(key)
                    && declaration.kind == SymbolKind::Type
                    && (key == &identity || declaration.declaration_name == identity)
            }) {
                context.diagnostics.push(diagnostic("SES-F0110", DiagnosticSeverity::Error,
                    format!("opaque external identity `{identity}` has no declared binding or resolved runtime ABI"), context.file, type_span(context.graph, id), Some(symbol_path.to_owned())));
                return None;
            }
            let name = generated_name_simple(&identity, NameKind::Type);
            if arguments.is_empty() {
                Some(name)
            } else {
                let args = arguments
                    .into_iter()
                    .map(|arg| {
                        render_type(
                            arg,
                            type_parameters,
                            symbol,
                            callback_parameter,
                            context,
                            symbol_path,
                        )
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(format!("{name}<{}>", args.join(", ")))
            }
        }
        SemanticType::Apply {
            constructor,
            arguments,
        } => {
            let name = render_type(
                constructor,
                type_parameters,
                symbol,
                callback_parameter,
                context,
                symbol_path,
            )?;
            let args = arguments
                .into_iter()
                .map(|arg| {
                    render_type(
                        arg,
                        type_parameters,
                        symbol,
                        callback_parameter,
                        context,
                        symbol_path,
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{name}<{}>", args.join(", ")))
        }
        SemanticType::Async { value } => {
            let awaited = context.awaited.contains(&id);
            let value = promise_inner(context.graph, value).unwrap_or(value);
            render_result(
                value,
                type_parameters,
                symbol,
                callback_parameter,
                context,
                symbol_path,
            )
            .map(|value| {
                if awaited {
                    value
                } else {
                    format!("Js.Promise<{value}>")
                }
            })
        }
        SemanticType::Collection { element, mutable } => render_type(
            element,
            type_parameters,
            symbol,
            callback_parameter,
            context,
            symbol_path,
        )
        .map(|value| {
            format!(
                "{}<{value}>",
                if mutable { "Js.MutableArray" } else { "Array" }
            )
        }),
        // A Seseragi tuple is a snapshot; the host may still write to this one (8.6).
        SemanticType::Tuple { mutable: true, .. } => unsupported_type(
            id,
            "a mutable tuple is not converted to an immutable Seseragi tuple",
            context,
            symbol_path,
        ),
        SemanticType::Tuple { elements, .. } if elements.len() < 2 => unsupported_type(
            id,
            "a Seseragi tuple has at least two elements",
            context,
            symbol_path,
        ),
        SemanticType::Tuple {
            elements,
            mutable: false,
        } => elements
            .into_iter()
            .map(|id| {
                render_type(
                    id,
                    type_parameters,
                    symbol,
                    callback_parameter,
                    context,
                    symbol_path,
                )
            })
            .collect::<Option<Vec<_>>>()
            .map(|parts| format!("({})", parts.join(", "))),
        SemanticType::Union { members } => {
            let mut value = None;
            let mut null = false;
            let mut undefined = false;
            for member in members {
                match context.graph.types[&member] {
                    SemanticType::Primitive {
                        domain: PrimitiveDomain::Null,
                    } => null = true,
                    SemanticType::Primitive {
                        domain: PrimitiveDomain::Undefined,
                    } => undefined = true,
                    _ if value.is_none() => value = Some(member),
                    _ => {
                        return unsupported_type(
                            id,
                            "arbitrary unions require an explicit discriminated-union adapter",
                            context,
                            symbol_path,
                        )
                    }
                }
            }
            let Some(value) = value else {
                return unsupported_type(
                    id,
                    "nullish union has no value type",
                    context,
                    symbol_path,
                );
            };
            let mut result = render_type(
                value,
                type_parameters,
                symbol,
                callback_parameter,
                context,
                symbol_path,
            )?;
            if null {
                result = format!("Js.NullOr<{result}>");
            }
            if undefined {
                result = format!("Js.UndefinedOr<{result}>");
            }
            Some(result)
        }
        SemanticType::Callable {
            parameters,
            result,
            receiver,
        } => {
            if receiver.is_some() {
                return unsupported_type(
                    id,
                    "contextual receiver requires an explicit bound-method ABI adapter",
                    context,
                    symbol_path,
                );
            }
            if parameters.iter().any(|parameter| parameter.rest) {
                return unsupported_type(
                    id,
                    "a callback with a rest parameter has no Seseragi type, because the host passes its elements one by one",
                    context,
                    symbol_path,
                );
            }
            let callback = callback_parameter.and_then(|name| symbol.callbacks.get(name));
            if callback.is_some() && parameters.is_empty() {
                // 7.11: a call with fewer arguments than declared is a defect,
                // and every Seseragi function has a parameter.
                context.diagnostics.push(diagnostic(
                    "SES-F0102",
                    DiagnosticSeverity::Error,
                    format!(
                        "callback `{}` takes no arguments, and a Seseragi function cannot be called without one; remove its `callbacks` setting, or bind `{symbol_path}` with a hand-written adapter that calls `callback(undefined)`",
                        callback_parameter.unwrap_or_default()
                    ),
                    context.file,
                    type_span(context.graph, id),
                    Some(symbol_path.to_owned()),
                ));
                return None;
            }
            let args = parameters
                .into_iter()
                .map(|p| {
                    let rendered = render_type(
                        p.type_ref,
                        type_parameters,
                        symbol,
                        None,
                        context,
                        symbol_path,
                    )?;
                    Some(if p.optional {
                        format!("Js.UndefinedOr<{rendered}>")
                    } else {
                        rendered
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            let returns_promise = is_promise(context.graph, result);
            let result = promise_inner(context.graph, result).unwrap_or(result);
            let result =
                render_result(result, type_parameters, symbol, None, context, symbol_path)?;
            if let Some(callback) = callback {
                // A host may use the result without `await`, and a released
                // callback must reject. A sync `during-call` callback gives
                // its promise to the host as it is.
                let mut signature = if returns_promise
                    && (callback.lifetime != CallbackLifetime::DuringCall
                        || callback.invocation == CallbackInvocation::Sync)
                {
                    format!("Js.Promise<{result}>")
                } else {
                    result
                };
                for argument in args.into_iter().rev() {
                    signature = format!("{argument} -> {signature}");
                }
                Some(format!("({signature})"))
            } else {
                let args = match args.as_slice() {
                    [] => "Unit".to_owned(),
                    [one] => one.clone(),
                    _ => format!("({})", args.join(", ")),
                };
                Some(if returns_promise {
                    format!("Js.Callback<{args}, Js.Promise<{result}>>")
                } else {
                    format!("Js.Callback<{args}, {result}>")
                })
            }
        }
        SemanticType::Nullable { value } | SemanticType::Optional { value } => {
            let wrapper = if matches!(context.graph.types[&id], SemanticType::Nullable { .. }) {
                "Js.NullOr"
            } else {
                "Js.UndefinedOr"
            };
            render_type(value, type_parameters, symbol, None, context, symbol_path)
                .map(|inner| format!("{wrapper}<{inner}>"))
        }
        _ => unsupported_type(
            id,
            "unsupported TypeScript type requires an explicit adapter",
            context,
            symbol_path,
        ),
    }
}
/// The first type named in `rendered` that has no standard `JsonDecode` and
/// `JsonEncode` instance (10.9), so the generated decoder could not use it.
fn type_without_json_codec(rendered: &str) -> Option<&str> {
    if rendered.contains("->") {
        return Some("a function");
    }
    let is_name = |character: char| character.is_alphanumeric() || "_.".contains(character);
    let mut rest = rendered;
    while let Some(start) = rest.find(is_name) {
        let end = rest[start..]
            .find(|character| !is_name(character))
            .map_or(rest.len(), |length| start + length);
        let name = &rest[start..end];
        rest = &rest[end..];
        let is_field = rest.starts_with(':') || rest.starts_with("?:");
        if !is_field && !matches!(name, "String" | "Int" | "Bool" | "Unit" | "Array" | "Maybe") {
            return Some(name);
        }
    }
    None
}

/// What to do when a field of a `union` has a type that cannot be read as JSON.
const UNION_PAYLOAD_FALLBACK: &str =
    "remove the `union` setting and bind the type with a hand-written adapter";

fn unsupported_type(
    id: TypeId,
    message: &str,
    context: &mut RenderContext<'_>,
    symbol: &str,
) -> Option<String> {
    // 8.12: name the fallback the user can approve for this symbol.
    let fallback = if context.in_union_payload {
        UNION_PAYLOAD_FALLBACK.to_owned()
    } else if message.starts_with("`any`") {
        format!("set `unsafe_any = true` for `{symbol}` to map it to Js.Unknown")
    } else {
        format!(
            "approve `type = \"Js.Unknown\"` for this parameter or result of `{symbol}`, or bind it with a hand-written adapter"
        )
    };
    context.diagnostics.push(diagnostic(
        "SES-F0101",
        DiagnosticSeverity::Error,
        format!("{message}; {fallback}"),
        context.file,
        type_span(context.graph, id),
        Some(symbol.to_owned()),
    ));
    None
}

fn validate_override(
    value: &str,
    span: Span,
    context: &mut RenderContext<'_>,
    symbol_path: &str,
) -> Option<String> {
    if value == "Bytes" {
        context.uses_bytes = true;
    }
    if value == "Js.Unknown" {
        // The explicit fallback of 8.11 and 8.12: approved per symbol and
        // always reported, like `unsafe_any`.
        context.diagnostics.push(diagnostic(
            "SES-F0101",
            DiagnosticSeverity::Warning,
            "explicit Js.Unknown fallback replaces the declared type; decode the value before use",
            context.file,
            span,
            Some(symbol_path.to_owned()),
        ));
        return Some(value.to_owned());
    }
    if matches!(
        value,
        "Int" | "Char" | "Float" | "String" | "Bool" | "Bytes"
    ) {
        Some(value.to_owned())
    } else {
        context.diagnostics.push(diagnostic(
            "SES-F0104",
            DiagnosticSeverity::Error,
            format!("unsupported explicit boundary type override `{value}`"),
            context.file,
            span,
            None,
        ));
        None
    }
}

fn validate_symbol_settings(graph: &SemanticGraph, context: &mut RenderContext<'_>) {
    if let Some(include) = &context.entry.include {
        if include.is_empty() || include.iter().collect::<BTreeSet<_>>().len() != include.len() {
            context.diagnostics.push(diagnostic(
                "SES-F0104",
                DiagnosticSeverity::Error,
                "projection include must be a nonempty set of distinct exported symbols",
                context.file,
                Span { start: 0, end: 0 },
                None,
            ));
        }
        for key in include {
            if !graph.symbols.contains_key(key) || graph.private_symbols.contains(key) {
                context.diagnostics.push(diagnostic(
                    "SES-F0104",
                    DiagnosticSeverity::Error,
                    format!("projection include refers to missing or private symbol `{key}`"),
                    context.file,
                    Span { start: 0, end: 0 },
                    Some(key.clone()),
                ));
            }
        }
    }
    for (key, config) in &context.entry.symbols {
        let Some(symbol) = graph.symbols.get(key) else {
            context.diagnostics.push(diagnostic(
                "SES-F0104",
                DiagnosticSeverity::Error,
                format!("binding settings refer to unknown symbol `{key}`"),
                context.file,
                Span { start: 0, end: 0 },
                Some(key.clone()),
            ));
            continue;
        };
        // Settings that do not fit the symbol's shape are Errors (8.15),
        // never silently ignored.
        let mut misplaced = Vec::new();
        if symbol.kind != SymbolKind::Callable {
            for (present, name) in [
                (config.mode.is_some(), "mode"),
                (!config.overloads.is_empty(), "overloads"),
                (!config.callbacks.is_empty(), "callbacks"),
                (!config.parameters.is_empty(), "parameters"),
                (config.result.is_some(), "result"),
                (config.unsafe_any, "unsafe_any"),
            ] {
                if present {
                    misplaced.push(name);
                }
            }
        }
        if symbol.kind != SymbolKind::Type && config.union.is_some() {
            misplaced.push("union");
        }
        let what = match symbol.kind {
            SymbolKind::Type => "a type",
            SymbolKind::Callable => "a function",
            SymbolKind::Namespace => "a namespace",
        };
        for name in misplaced {
            context.diagnostics.push(diagnostic(
                "SES-F0102",
                DiagnosticSeverity::Error,
                format!("`{name}` setting does not apply to `{key}`, which is {what}"),
                context.file,
                symbol_span(symbol, "public-name"),
                Some(key.clone()),
            ));
        }
    }
}

/// Checks that parameter, callback and overload settings name what the
/// selected signatures declare (8.15, 8.16).
fn validate_function_settings(
    public_path: &str,
    config: &SymbolConfig,
    overloaded: bool,
    signatures: &[&Function],
    context: &mut RenderContext<'_>,
) -> bool {
    let span = signatures
        .first()
        .map_or(Span { start: 0, end: 0 }, |function| function.name_span);
    let mut problems = Vec::new();
    if overloaded && config.local.is_some() {
        problems.push(format!(
            "`local` does not apply to overloaded `{public_path}`; name each selected signature under `overloads`"
        ));
    }
    if !overloaded && !config.overloads.is_empty() {
        problems.push(format!(
            "`{public_path}` is not overloaded; remove its `overloads` settings"
        ));
    }
    let mut selected = BTreeMap::new();
    for (local, selection) in &config.overloads {
        if let Some(previous) = selected.insert(selection.signature, local) {
            problems.push(format!(
                "overload selections `{previous}` and `{local}` both use signature {}",
                selection.signature
            ));
        }
    }
    // An overloaded export without selections is reported by
    // `render_overloads`; its parameters cannot be checked yet.
    let parameter_names = if signatures.is_empty() {
        Vec::new()
    } else {
        config.parameters.keys().collect()
    };
    for name in parameter_names {
        if !signatures
            .iter()
            .any(|function| function.parameters.iter().any(|p| &p.name == name))
        {
            problems.push(format!(
                "`{public_path}` has no parameter `{name}` for its `parameters` setting"
            ));
        }
    }
    let callback_names = if signatures.is_empty() {
        Vec::new()
    } else {
        config.callbacks.keys().collect()
    };
    for name in callback_names {
        let mut found = false;
        let mut callable = false;
        for function in signatures {
            for parameter in function.parameters.iter().filter(|p| &p.name == name) {
                found = true;
                callable |= matches!(
                    context.graph.types[&parameter.type_ref],
                    SemanticType::Callable { .. }
                );
            }
        }
        if !found {
            problems.push(format!(
                "`{public_path}` has no parameter `{name}` for its `callbacks` setting"
            ));
        } else if !callable {
            problems.push(format!(
                "parameter `{name}` of `{public_path}` is not a function, so it cannot take a `callbacks` setting"
            ));
        }
    }
    let ok = problems.is_empty();
    for message in problems {
        context.diagnostics.push(diagnostic(
            "SES-F0102",
            DiagnosticSeverity::Error,
            message,
            context.file,
            span,
            Some(public_path.to_owned()),
        ));
    }
    ok
}
fn is_promise(graph: &SemanticGraph, id: TypeId) -> bool {
    matches!(graph.types[&id], SemanticType::Async { .. })
}
/// The value of a Promise. A host never sees a Promise of a Promise.
fn promise_inner(graph: &SemanticGraph, id: TypeId) -> Option<TypeId> {
    match graph.types[&id] {
        SemanticType::Async { value } => Some(promise_inner(graph, value).unwrap_or(value)),
        _ => None,
    }
}

/// Marks what a Task awaits when it returns `result`: a Promise, or a union
/// such as `Promise<T> | undefined`, which is awaited as a whole.
fn await_result(context: &mut RenderContext<'_>, result: TypeId) {
    if is_promise(context.graph, result) {
        context.awaited.insert(result);
    } else if let SemanticType::Union { members } = &context.graph.types[&result] {
        let promises = members
            .iter()
            .copied()
            .filter(|member| is_promise(context.graph, *member))
            .collect::<Vec<_>>();
        context.awaited.extend(promises);
    }
}

fn wrap_signature(pad: &str, signature: &str) -> String {
    let full = format!("{pad}{signature}");
    if full.len() <= 88 {
        return full;
    }
    let Some(split) = signature.rfind(" -> ") else {
        return full;
    };
    format!(
        "{pad}{}\n{pad}  -> {}",
        &signature[..split],
        &signature[split + 4..]
    )
}

fn default_argument_policy(graph: &SemanticGraph, id: TypeId) -> Option<String> {
    let SemanticType::Generic { parameters, .. } = &graph.types[&id] else {
        return None;
    };
    parameters
        .iter()
        .any(|parameter| parameter.default.is_some())
        .then(|| "all-parameters".to_owned())
}

fn render_type_parameter_names(parameters: &[String], context: &RenderContext<'_>) -> String {
    let names = canonical_type_parameters(parameters, context);
    if names.is_empty() {
        String::new()
    } else {
        format!("<{}>", names.join(", "))
    }
}

fn canonical_type_parameters(parameters: &[String], context: &RenderContext<'_>) -> Vec<String> {
    (0..)
        .map(|index| {
            if index < 26 {
                ((b'A' + index as u8) as char).to_string()
            } else {
                format!("A{}", index + 1)
            }
        })
        .filter(|name| !context.type_names.contains(name))
        .take(parameters.len())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum NameKind {
    Type,
    Value,
}

fn generated_name(
    spelling: &str,
    kind: NameKind,
    specifier: &str,
    original_path: &str,
    public_path: &str,
) -> String {
    let candidate = generated_name_simple(spelling, kind);
    if valid_identifier(&candidate, kind) && !reserved(&candidate) {
        return candidate;
    }
    fallback_name(
        &candidate,
        spelling,
        kind,
        specifier,
        original_path,
        public_path,
    )
}

/// `<readableStem>__<hash8>` of 8.17.
fn fallback_name(
    candidate: &str,
    spelling: &str,
    kind: NameKind,
    specifier: &str,
    original_path: &str,
    public_path: &str,
) -> String {
    let identity = symbol_identity(
        specifier,
        original_path,
        match kind {
            NameKind::Type => "type",
            NameKind::Value => "value",
        },
    );
    let mut hasher = Sha256::new();
    hasher.update(identity.as_bytes());
    hasher.update([0]);
    hasher.update(public_path.as_bytes());
    hasher.update([0]);
    hasher.update(spelling.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    // A name cannot start with a digit, so the stem of an empty name leads it.
    let prefix = match (candidate.chars().next(), kind) {
        (Some(first), _) if !first.is_ascii_digit() => "",
        (_, NameKind::Type) => "TsType",
        (_, NameKind::Value) => "tsValue",
    };
    format!("{prefix}{candidate}__{}", &hash[..8])
}

/// The host receives the elements of a rest argument and never the array, so
/// the binding takes an immutable `Array` for `T[]` too.
fn rest_type(
    rendered: String,
    id: TypeId,
    context: &mut RenderContext<'_>,
    public_path: &str,
) -> Option<String> {
    let rendered = match rendered.strip_prefix("Js.MutableArray<") {
        Some(element) => format!("Array<{element}"),
        None => rendered,
    };
    if rendered.starts_with("Array<") {
        return Some(rendered);
    }
    context.diagnostics.push(diagnostic(
        "SES-F0101",
        DiagnosticSeverity::Error,
        "a rest parameter that is not an array has no Seseragi form; bind it with a hand-written adapter",
        context.file,
        type_span(context.graph, id),
        Some(public_path.to_owned()),
    ));
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParameterStyle {
    /// Keeps every spelling that Seseragi accepts.
    Declared,
    /// Follows the naming rules of 8.17.
    Generated,
}

/// The names of the parameters of one function, all different from each other
/// and from `taken`. A parameter that keeps its spelling comes first. The host
/// does not see the names, so another one needs no warning.
fn parameter_names(
    parameters: &[seseragi_interop::CallParameter],
    taken: &[&str],
    style: ParameterStyle,
    context: &RenderContext<'_>,
    original_path: &str,
    public_path: &str,
) -> Vec<String> {
    let path = |owner: &str, spelling: &str| format!("{owner}.{spelling}");
    let mut names = parameters
        .iter()
        .map(|parameter| {
            let spelling = &parameter.name;
            if style == ParameterStyle::Declared && is_parameter_name(spelling) {
                return spelling.clone();
            }
            generated_name(
                spelling,
                NameKind::Value,
                &context.entry.specifier,
                &path(original_path, spelling),
                &path(public_path, spelling),
            )
        })
        .collect::<Vec<_>>();
    let mut order = (0..names.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| names[index] != parameters[index].name);
    let mut used = taken
        .iter()
        .map(|&name| name.to_owned())
        .collect::<BTreeSet<_>>();
    for index in order {
        if !used.insert(names[index].clone()) {
            let spelling = &parameters[index].name;
            names[index] = fallback_name(
                &names[index],
                spelling,
                NameKind::Value,
                &context.entry.specifier,
                &path(original_path, spelling),
                &path(public_path, spelling),
            );
            used.insert(names[index].clone());
        }
    }
    names
}

/// Whether a Seseragi parameter can have this name. It cannot start with an
/// uppercase letter.
fn is_parameter_name(spelling: &str) -> bool {
    let mut characters = spelling.chars();
    characters
        .next()
        .is_some_and(|first| first.is_alphabetic() && !first.is_uppercase())
        && characters.all(|character| character.is_alphanumeric() || character == '_')
        && !keyword(spelling)
}

fn generated_name_simple(spelling: &str, kind: NameKind) -> String {
    let words = split_words(spelling);
    if words.is_empty() {
        return String::new();
    }
    match kind {
        NameKind::Type => words
            .iter()
            .map(|word| upper_first(word))
            .collect::<String>(),
        NameKind::Value => {
            let mut output = words[0].to_ascii_lowercase();
            for word in &words[1..] {
                output.push_str(&upper_first(word));
            }
            output
        }
    }
}

fn split_words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for character in value.chars() {
        if matches!(character, '-' | '_' | ' ') {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            previous_lower = false;
            continue;
        }
        if !character.is_ascii_alphanumeric() {
            continue;
        }
        if character.is_ascii_uppercase() && previous_lower && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
        previous_lower = character.is_ascii_lowercase();
        current.push(character);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn upper_first(value: &str) -> String {
    let mut characters = value.chars();
    match characters.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + characters.as_str(),
        None => String::new(),
    }
}

fn valid_identifier(value: &str, kind: NameKind) -> bool {
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    let first_valid = match kind {
        NameKind::Type => first.is_ascii_uppercase(),
        NameKind::Value => first.is_ascii_lowercase(),
    };
    first_valid && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// The words that the language keeps from every name.
fn keyword(value: &str) -> bool {
    matches!(
        value,
        "True"
            | "False"
            | "do"
            | "effect"
            | "else"
            | "fails"
            | "fn"
            | "for"
            | "if"
            | "let"
            | "match"
            | "pub"
            | "rec"
            | "then"
            | "when"
            | "with"
    )
}

/// The standard types that the converter writes. A generated type with one of
/// these names would change what every other binding means.
fn standard_type(value: &str) -> bool {
    matches!(
        value,
        "Array"
            | "BigInt"
            | "Bool"
            | "Bytes"
            | "Either"
            | "Float"
            | "Int"
            | "Maybe"
            | "Never"
            | "String"
            | "Unit"
    )
}

fn reserved(value: &str) -> bool {
    matches!(
        value,
        "as" | "case"
            | "do"
            | "effect"
            | "else"
            | "fails"
            | "false"
            | "fn"
            | "for"
            | "foreign"
            | "if"
            | "import"
            | "in"
            | "let"
            | "match"
            | "module"
            | "namespace"
            | "opaque"
            | "pub"
            | "rec"
            | "struct"
            | "then"
            | "trait"
            | "true"
            | "type"
            | "when"
            | "where"
            | "with"
    )
}

fn symbol_identity(specifier: &str, original_path: &str, namespace: &str) -> String {
    format!("{specifier}::{original_path}::{namespace}")
}

fn symbol_path(namespace: &[String], name: &str) -> String {
    if namespace.is_empty() {
        name.to_owned()
    } else {
        format!("{}.{}", namespace.join("."), name)
    }
}

fn diagnostic(
    code: &str,
    severity: DiagnosticSeverity,
    message: impl Into<String>,
    file: &str,
    span: Span,
    symbol: Option<String>,
) -> ConversionDiagnostic {
    ConversionDiagnostic {
        code: code.to_owned(),
        severity,
        message: message.into(),
        file: file.to_owned(),
        start: span.start,
        end: span.end,
        symbol,
    }
}

fn parse_config(source: &str) -> Result<BindingsConfig, ConvertError> {
    toml::from_str::<BindingsConfig>(source)
        .map_err(|error| ConvertError::new(format!("invalid binding settings: {error}")))
}

fn validate_config(config: &BindingsConfig) -> Result<(), ConvertError> {
    if config.schema != 1 {
        return Err(ConvertError::new(format!(
            "unsupported binding settings schema {}; expected 1",
            config.schema
        )));
    }
    if config.entries.is_empty() {
        return Err(ConvertError::new(
            "binding settings must define at least one entry",
        ));
    }
    let mut declarations = BTreeSet::new();
    let mut specifiers = BTreeSet::new();
    let mut outputs = BTreeSet::new();
    for (id, entry) in &config.entries {
        if !valid_entry_id(id) {
            return Err(ConvertError::new(format!(
                "binding entry ID `{id}` must be ASCII lower kebab-case"
            )));
        }
        validate_relative_path("declaration", &entry.declaration)?;
        validate_relative_path("output", &entry.output)?;
        if let Some(path) = &entry.projection_policy {
            validate_relative_path("projection_policy", path)?;
        }
        if Path::new(&entry.output).extension().is_some() {
            return Err(ConvertError::new(format!(
                "binding output `{}` must be a module path without an extension",
                entry.output
            )));
        }
        if entry.specifier.is_empty() {
            return Err(ConvertError::new(format!(
                "binding entry `{id}` has an empty specifier"
            )));
        }
        if !declarations.insert(&entry.declaration) {
            return Err(ConvertError::new(format!(
                "binding declaration `{}` is used by more than one entry",
                entry.declaration
            )));
        }
        if !specifiers.insert(&entry.specifier) {
            return Err(ConvertError::new(format!(
                "binding specifier `{}` is used by more than one entry",
                entry.specifier
            )));
        }
        if !outputs.insert(&entry.output) {
            return Err(ConvertError::new(format!(
                "binding output `{}` is used by more than one entry",
                entry.output
            )));
        }
    }
    for (id, entry) in &config.entries {
        if entry.projection_policy.is_some() {
            let semantic_output = format!("{}/semantic", entry.output);
            if config
                .entries
                .iter()
                .any(|(other, candidate)| other != id && candidate.output == semantic_output)
            {
                return Err(ConvertError::new(format!(
                    "semantic output `{semantic_output}` conflicts with another binding entry"
                )));
            }
        }
    }
    Ok(())
}

fn valid_entry_id(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|value| value.is_ascii_lowercase())
        && chars.all(|value| value.is_ascii_lowercase() || value.is_ascii_digit() || value == '-')
        && !value.ends_with('-')
        && !value.contains("--")
}

fn validate_relative_path(field: &str, value: &str) -> Result<(), ConvertError> {
    if value.is_empty()
        || value.starts_with('/')
        || value.contains('\\')
        || value
            .split('/')
            .next()
            .is_some_and(|segment| segment.contains(':'))
        || value
            .split('/')
            .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
    {
        return Err(ConvertError::new(format!(
            "binding {field} `{value}` must be a package-relative normalized path"
        )));
    }
    Ok(())
}

fn evaluation_name(value: Evaluation) -> &'static str {
    match value {
        Evaluation::Pure => "pure",
        Evaluation::Task => "task",
    }
}

fn sha256(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

fn json_text(value: &impl Serialize) -> Result<String, ConvertError> {
    let mut bytes = serde_json::to_string_pretty(value)
        .map_err(|error| ConvertError::new(format!("failed to encode generated JSON: {error}")))?;
    bytes.push('\n');
    Ok(bytes)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct BindingMetadata {
    schema: u32,
    kind: String,
    generator: GeneratorIdentity,
    entry: String,
    declaration: String,
    output: String,
    specifier: String,
    host_module: HostModuleIdentity,
    evaluation: String,
    input_digest: String,
    settings_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_digest: Option<String>,
    symbols: Vec<GeneratedSymbol>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostModuleIdentity {
    specifier: String,
    exact_identity: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct GeneratorIdentity {
    name: String,
    version: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct GeneratedSymbol {
    identity: String,
    public_path: String,
    local_name: String,
    host_name: String,
    kind: String,
    signature: String,
    source: SourceSpan,
    rule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_type_arguments: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    deprecations: Vec<seseragi_interop::SemanticDeprecation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct SourceSpan {
    file: String,
    start: usize,
    end: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConversionReport {
    schema: u32,
    kind: &'static str,
    entry: String,
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
    unsupported: Vec<String>,
    warnings: Vec<ConversionDiagnostic>,
    compatibility: SemanticCompatibilityReport,
}

/// Reports exported values, class members and enum members that get no
/// generated binding (8.1, 8.10, 8.15). They are Warnings: the opaque types and
/// functions of the same entry are still generated. Returns the identities
/// for the report's `unsupported` list.
fn report_unbound_exports(
    declaration: &str,
    entry: &EntryConfig,
    generated_class_members: &BTreeSet<String>,
    diagnostics: &mut Vec<ConversionDiagnostic>,
) -> Vec<String> {
    let mut unsupported = Vec::new();
    for item in crate::unbound::unbound_exports(declaration) {
        if item.kind == UnboundKind::ClassMember && generated_class_members.contains(&item.path) {
            continue;
        }
        if let Some(include) = &entry.include {
            if !include
                .iter()
                .any(|key| item.owner == *key || item.owner.starts_with(&format!("{key}.")))
            {
                continue;
            }
        }
        let message = match item.kind {
            UnboundKind::Value => format!(
                "exported value `{}` is not generated; reading it needs a hand-written adapter",
                item.path
            ),
            UnboundKind::ClassMember => format!(
                "class member `{}` is not generated; call it through a hand-written adapter",
                item.path
            ),
            UnboundKind::EnumMember => format!(
                "enum member `{}` is not generated; read it through a hand-written adapter",
                item.path
            ),
            UnboundKind::Reexport => format!(
                "`{}` is not generated, because only declarations of this file are converted; add an entry for that file",
                item.path
            ),
            UnboundKind::ExportAssignment => format!(
                "`{}` is not generated; bind it with a hand-written adapter",
                item.path
            ),
            UnboundKind::AmbientModule => format!(
                "`{}` is not generated; move its declarations to the top level of a declaration file",
                item.path
            ),
        };
        diagnostics.push(diagnostic(
            "SES-F0104",
            DiagnosticSeverity::Warning,
            message,
            &entry.declaration,
            Span {
                start: item.span.start,
                end: item.span.end,
            },
            Some(item.path.clone()),
        ));
        unsupported.push(symbol_identity(&entry.specifier, &item.path, "value"));
    }
    unsupported.sort();
    unsupported.dedup();
    unsupported
}

/// Warns about each symbol whose generated signature changed or that was
/// removed since the previous generation (8.14).
fn breaking_changes(
    previous: Option<&BindingMetadata>,
    current: &BindingMetadata,
) -> Vec<ConversionDiagnostic> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    let after = current
        .symbols
        .iter()
        .map(|symbol| (symbol.identity.as_str(), symbol))
        .collect::<BTreeMap<_, _>>();
    let mut seen = BTreeSet::new();
    let mut output = Vec::new();
    for old in &previous.symbols {
        if !seen.insert(old.identity.as_str()) {
            continue;
        }
        match after.get(old.identity.as_str()) {
            None => output.push(diagnostic(
                "SES-F0103",
                DiagnosticSeverity::Warning,
                format!(
                    "`{}` was removed since the previous generation; code that uses `{}` no longer compiles",
                    old.public_path, old.local_name
                ),
                &current.declaration,
                Span { start: 0, end: 0 },
                Some(old.public_path.clone()),
            )),
            Some(new) if new.signature != old.signature => output.push(diagnostic(
                "SES-F0103",
                DiagnosticSeverity::Warning,
                format!(
                    "the binding of `{}` changed since the previous generation: `{}` is now `{}`",
                    new.public_path, old.signature, new.signature
                ),
                &current.declaration,
                Span {
                    start: new.source.start,
                    end: new.source.end,
                },
                Some(new.public_path.clone()),
            )),
            Some(_) => {}
        }
    }
    output
}

fn build_report(
    entry: &str,
    previous: Option<&BindingMetadata>,
    current: &BindingMetadata,
    diagnostics: &[ConversionDiagnostic],
    unsupported: Vec<String>,
    compatibility: &SemanticCompatibilityReport,
) -> ConversionReport {
    let before = previous
        .map(|metadata| {
            metadata
                .symbols
                .iter()
                .map(|symbol| {
                    (
                        symbol.identity.clone(),
                        (symbol.signature.clone(), symbol.deprecations.clone()),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let after = current
        .symbols
        .iter()
        .map(|symbol| {
            (
                symbol.identity.clone(),
                (symbol.signature.clone(), symbol.deprecations.clone()),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let added = after
        .keys()
        .filter(|identity| !before.contains_key(*identity))
        .cloned()
        .collect();
    let changed = after
        .iter()
        .filter(|(identity, signature)| before.get(*identity).is_some_and(|old| old != *signature))
        .map(|(identity, _)| identity.clone())
        .collect();
    let removed = before
        .keys()
        .filter(|identity| !after.contains_key(*identity))
        .cloned()
        .collect();
    ConversionReport {
        schema: REPORT_SCHEMA,
        kind: "seseragi-typescript-conversion-report",
        entry: entry.to_owned(),
        added,
        changed,
        removed,
        unsupported,
        compatibility: compatibility.clone(),
        warnings: diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning)
            .cloned()
            .collect(),
    }
}
