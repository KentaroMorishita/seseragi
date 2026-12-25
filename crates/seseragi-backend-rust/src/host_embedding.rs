//! The public functions of a Host Embedding (spec 11.14), as checked types.
//!
//! [`host_interface`] reads the functions `run.exports` selects and the types
//! they refer to. [`HostInterface::to_json`] writes them as Seseragi types;
//! [`HostInterface::declarations`] maps them to TypeScript and fails for a
//! type 7.12 gives no TypeScript form.

use crate::{emit, project, RustBackendError};
use serde::Serialize;
use seseragi_lowering::{CoreModule, CoreType};
use std::collections::{BTreeMap, BTreeSet};

mod dictionary;
mod library;
mod native;
mod native_types;
pub use dictionary::TraitSetting;
pub use library::{library, Library, LibraryFile, LibraryFiles, APPLICATION, LIBRARY_TYPES};
pub use native::{emit_native_host_embedding, NativeHostEmbedding};

/// `run.exports` selects something that is not an exportable function.
const SELECTION_ERROR: &str = "SES-K0101";
/// A selected function has a type without a TypeScript form.
const DECLARATION_ERROR: &str = "SES-F0104";

/// One selected function.
#[derive(Clone, Debug)]
pub struct HostExportSelection {
    /// The name the host sees.
    pub name: String,
    /// The public function of the entry module.
    pub function: String,
    /// For `function<Type>`: the entry module binding that holds the checked
    /// application, as in [`crate::ProgramWasmInstantiation`].
    pub binding: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInterface {
    schema: u32,
    kind: &'static str,
    module: String,
    functions: Vec<HostFunction>,
    types: Vec<HostTypeDefinition>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostFunction {
    name: String,
    function: String,
    type_parameters: Vec<HostTypeParameter>,
    parameters: Vec<HostParameter>,
    effect: bool,
    environment: HostType,
    failure: HostType,
    success: HostType,
    #[serde(skip)]
    origin: crate::SourceSpan,
}

#[derive(Clone, Debug, Serialize)]
struct HostTypeParameter {
    name: String,
    arity: u32,
}

#[derive(Clone, Debug, Serialize)]
struct HostParameter {
    name: String,
    #[serde(rename = "type")]
    ty: HostType,
}

/// A Seseragi type, before any TypeScript mapping.
#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum HostType {
    Named {
        name: String,
        arguments: Vec<HostType>,
    },
    Parameter {
        name: String,
        arguments: Vec<HostType>,
    },
    Record {
        closed: bool,
        fields: Vec<HostField>,
    },
    Tuple {
        elements: Vec<HostType>,
    },
    Function {
        parameter: Box<HostType>,
        result: Box<HostType>,
    },
    RequirementMerge {
        operands: Vec<HostType>,
    },
    TypeFunction {
        parameter_arities: Vec<u32>,
        body: Box<HostType>,
    },
    TypeFunctionParameter {
        depth: u32,
        index: u32,
    },
}

#[derive(Clone, Debug, Serialize)]
struct HostField {
    name: String,
    optional: bool,
    #[serde(rename = "type")]
    ty: HostType,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostTypeDefinition {
    name: String,
    type_parameters: Vec<HostTypeParameter>,
    #[serde(flatten)]
    shape: HostShape,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum HostShape {
    Struct { fields: Vec<HostField> },
    Adt { variants: Vec<HostVariant> },
    Newtype { variants: Vec<HostVariant> },
    Opaque,
}

#[derive(Clone, Debug, Serialize)]
struct HostVariant {
    name: String,
    /// The constructor, which marks a value of the native runtime.
    #[serde(skip)]
    symbol: String,
    payload: Option<HostType>,
}

/// Reads the selected functions of `entry_module` from the checked modules.
pub fn host_interface(
    modules: &[&CoreModule],
    entry_module: &str,
    exports: &[HostExportSelection],
) -> Result<HostInterface, RustBackendError> {
    let module = modules
        .iter()
        .find(|module| module.module == entry_module)
        .ok_or_else(|| coded(SELECTION_ERROR, "the entry module is missing".into()))?;
    let mut reader = Reader {
        modules,
        definitions: BTreeMap::new(),
    };
    let functions = exports
        .iter()
        .map(|export| reader.function(module, export, false))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(HostInterface {
        schema: 1,
        kind: "host-embedding-interface",
        module: entry_module.to_owned(),
        functions,
        types: reader.definitions.into_values().flatten().collect(),
    })
}

fn coded(code: &str, message: String) -> RustBackendError {
    let mut error = RustBackendError::from(message);
    error.code = code.to_owned();
    error
}

struct Reader<'a> {
    modules: &'a [&'a CoreModule],
    /// By canonical name. `None` marks a definition that is being read, so a
    /// recursive type ends.
    definitions: BTreeMap<String, Option<HostTypeDefinition>>,
}

impl Reader<'_> {
    fn function(
        &mut self,
        module: &CoreModule,
        export: &HostExportSelection,
        // The caller gives the dictionaries of the constraints itself.
        takes_dictionaries: bool,
    ) -> Result<HostFunction, RustBackendError> {
        let symbol = format!("{}::{}", module.module, export.function);
        let error = |message: String, origin: &crate::SourceSpan| {
            let mut error = project::at(&message, origin, &module.module);
            error.code = SELECTION_ERROR.to_owned();
            error
        };
        let Some(function) = module.functions.iter().find(|f| f.symbol == symbol) else {
            let message = format!(
                "run.exports selects `{}`, which is not a function of the entry module",
                export.function
            );
            return Err(match module.bindings.iter().find(|b| b.symbol == symbol) {
                Some(binding) => error(message, &binding.origin),
                None => coded(SELECTION_ERROR, message),
            });
        };
        let error = |message: String| error(message, &function.origin);
        if function.visibility != seseragi_syntax::Visibility::Public {
            return Err(error(format!(
                "run.exports selects `{}`, which is not public",
                export.function
            )));
        }
        let unavailable = || {
            error(format!(
                "the checked type of `{}` is unavailable",
                export.function
            ))
        };
        let (ty, type_parameters) = match &export.binding {
            Some(binding) => {
                if function.type_parameters.is_empty() {
                    return Err(error(format!(
                        "run.exports gives type arguments to `{}`, which is not generic",
                        export.function
                    )));
                }
                let symbol = format!("{}::{binding}", module.module);
                let ty = module
                    .bindings
                    .iter()
                    .find(|binding| binding.symbol == symbol)
                    .and_then(|binding| emit::checked_boundary_body_type(module, &binding.value))
                    .ok_or_else(unavailable)?;
                (ty, Vec::new())
            }
            None => {
                if !takes_dictionaries && !function.constraints.is_empty() {
                    return Err(error(format!(
                        "`{0}` has a trait constraint; select type arguments, as {0}<Type>",
                        export.function
                    )));
                }
                let ty = function
                    .value_type
                    .as_ref()
                    .and_then(|ty| {
                        emit::canonical_declared_type(
                            module,
                            ty,
                            &placeholders(&function.type_parameters),
                        )
                    })
                    .ok_or_else(unavailable)?;
                (ty, host_type_parameters(&function.type_parameters))
            }
        };
        // Only the declared parameters are the host's arguments. A function
        // the declaration returns stays part of the success type.
        let mut remainder = ty;
        let mut parameters = Vec::new();
        for parameter in &function.parameters {
            let CoreType::Function {
                parameter: expected,
                result,
            } = self.expand(remainder).ok_or_else(unavailable)?
            else {
                return Err(unavailable());
            };
            parameters.push(HostParameter {
                name: parameter.id.clone(),
                ty: self.read(*expected).ok_or_else(unavailable)?,
            });
            remainder = *result;
        }
        // A function of Unit alone takes no argument from the host.
        if matches!(parameters.as_slice(), [HostParameter { ty: HostType::Named { name, .. }, .. }] if name == "std/prelude::Unit")
        {
            parameters.clear();
        }
        let result = self.expand(remainder).ok_or_else(unavailable)?;
        let (effect, [environment, failure, success]) = match result {
            CoreType::Named { name, arguments }
                if name == "std/prelude::Effect" && arguments.len() == 3 =>
            {
                let parts: [CoreType; 3] = arguments.try_into().expect("three arguments");
                (true, parts)
            }
            value => (
                false,
                [
                    CoreType::Record {
                        closed: true,
                        fields: Vec::new(),
                    },
                    CoreType::Named {
                        name: "std/prelude::Never".to_owned(),
                        arguments: Vec::new(),
                    },
                    value,
                ],
            ),
        };
        let mut read = |ty| self.read(ty).ok_or_else(unavailable);
        Ok(HostFunction {
            name: export.name.clone(),
            function: export.function.clone(),
            type_parameters,
            parameters,
            effect,
            environment: read(environment)?,
            failure: read(failure)?,
            success: read(success)?,
            origin: function.origin.clone(),
        })
    }

    /// `ty` with a type alias at its root replaced by the alias's target.
    fn expand(&self, mut ty: CoreType) -> Option<CoreType> {
        loop {
            let CoreType::Named { name, arguments } = &ty else {
                return Some(ty);
            };
            if let ("std/prelude::Task", [success]) = (name.as_str(), arguments.as_slice()) {
                return Some(CoreType::Named {
                    name: "std/prelude::Effect".to_owned(),
                    arguments: vec![
                        CoreType::Record {
                            closed: true,
                            fields: Vec::new(),
                        },
                        CoreType::Named {
                            name: "std/prelude::Never".to_owned(),
                            arguments: Vec::new(),
                        },
                        success.clone(),
                    ],
                });
            }
            let Some((owner, alias)) = self.modules.iter().find_map(|module| {
                let alias = module.aliases.iter().find(|alias| &alias.symbol == name)?;
                Some((*module, alias))
            }) else {
                return Some(ty);
            };
            if alias.type_parameters.len() != arguments.len() {
                return None;
            }
            let substitutions = alias
                .type_parameters
                .iter()
                .zip(arguments)
                .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
                .collect();
            ty = emit::canonical_declared_type(owner, &alias.target, &substitutions)?;
        }
    }

    fn read(&mut self, ty: CoreType) -> Option<HostType> {
        Some(match self.expand(ty)? {
            CoreType::Named { name, arguments } => {
                let arguments = self.read_all(arguments)?;
                match name.strip_prefix(crate::program_wasm::TYPE_PARAMETER) {
                    Some(name) => HostType::Parameter {
                        name: name.to_owned(),
                        arguments,
                    },
                    None => {
                        self.define(&name)?;
                        HostType::Named { name, arguments }
                    }
                }
            }
            CoreType::ExternalNamed {
                canonical,
                arguments,
                ..
            } => self.read(CoreType::Named {
                name: canonical,
                arguments,
            })?,
            CoreType::Record { closed, mut fields } => {
                // Records are structural, so their written order means nothing.
                fields.sort_by(|left, right| left.name.cmp(&right.name));
                HostType::Record {
                    closed,
                    fields: fields
                        .into_iter()
                        .map(|field| {
                            Some(HostField {
                                name: field.name,
                                optional: field.optional,
                                ty: self.read(field.type_ref)?,
                            })
                        })
                        .collect::<Option<_>>()?,
                }
            }
            CoreType::Tuple { elements } => HostType::Tuple {
                elements: self.read_all(elements)?,
            },
            CoreType::Function { parameter, result } => HostType::Function {
                parameter: Box::new(self.read(*parameter)?),
                result: Box::new(self.read(*result)?),
            },
            CoreType::RequirementMerge { operands } => HostType::RequirementMerge {
                operands: self.read_all(operands)?,
            },
            CoreType::TypeFunction {
                parameter_kinds,
                body,
            } => HostType::TypeFunction {
                parameter_arities: parameter_kinds,
                body: Box::new(self.read(*body)?),
            },
            CoreType::TypeFunctionParameter { depth, index } => {
                HostType::TypeFunctionParameter { depth, index }
            }
            CoreType::Hole => return None,
        })
    }

    fn read_all(&mut self, types: Vec<CoreType>) -> Option<Vec<HostType>> {
        types.into_iter().map(|ty| self.read(ty)).collect()
    }

    /// Records the definition of a type the checked modules declare. A
    /// standard library type has none here and stays a name.
    fn define(&mut self, name: &str) -> Option<()> {
        if self.definitions.contains_key(name) {
            return Some(());
        }
        let modules = self.modules;
        for owner in modules {
            let (type_parameters, shape) = if let Some(adt) =
                owner.adts.iter().find(|adt| adt.symbol == name)
            {
                self.definitions.insert(name.to_owned(), None);
                let shape = if adt.opaque {
                    HostShape::Opaque
                } else {
                    let substitutions = placeholders(&adt.type_parameters);
                    let variants = adt
                        .variants
                        .iter()
                        .map(|variant| {
                            Some(HostVariant {
                                name: variant.name.clone(),
                                symbol: variant.symbol.clone(),
                                payload: match &variant.payload {
                                    Some(payload) => {
                                        Some(self.declared(owner, payload, &substitutions)?)
                                    }
                                    None => None,
                                },
                            })
                        })
                        .collect::<Option<_>>()?;
                    if adt.newtype {
                        HostShape::Newtype { variants }
                    } else {
                        HostShape::Adt { variants }
                    }
                };
                (&adt.type_parameters, shape)
            } else if let Some(structure) = owner.structs.iter().find(|s| s.symbol == name) {
                self.definitions.insert(name.to_owned(), None);
                let shape = if structure.opaque {
                    HostShape::Opaque
                } else {
                    let substitutions = placeholders(&structure.type_parameters);
                    HostShape::Struct {
                        fields: structure
                            .fields
                            .iter()
                            .map(|field| {
                                Some(HostField {
                                    name: field.name.clone(),
                                    optional: false,
                                    ty: self.declared(owner, &field.type_ref, &substitutions)?,
                                })
                            })
                            .collect::<Option<_>>()?,
                    }
                };
                (&structure.type_parameters, shape)
            } else if let Some(type_parameters) = foreign_type(
                owner
                    .foreign_modules
                    .iter()
                    .flat_map(|module| &module.members),
                name,
            ) {
                (type_parameters, HostShape::Opaque)
            } else {
                continue;
            };
            self.definitions.insert(
                name.to_owned(),
                Some(HostTypeDefinition {
                    name: name.to_owned(),
                    type_parameters: host_type_parameters(type_parameters),
                    shape,
                }),
            );
            break;
        }
        Some(())
    }

    fn declared(
        &mut self,
        owner: &CoreModule,
        ty: &CoreType,
        substitutions: &BTreeMap<String, CoreType>,
    ) -> Option<HostType> {
        self.read(emit::canonical_declared_type(owner, ty, substitutions)?)
    }
}

/// The type parameters of the foreign opaque type `name`, if one of `members`
/// or of their namespaces declares it.
fn foreign_type<'a>(
    members: impl Iterator<Item = &'a seseragi_lowering::CoreForeignMember>,
    name: &str,
) -> Option<&'a Vec<seseragi_syntax::TypeParameter>> {
    use seseragi_lowering::CoreForeignMember::{Namespace, OpaqueType};
    let mut pending = members.collect::<Vec<_>>();
    while let Some(member) = pending.pop() {
        match member {
            OpaqueType {
                type_parameters,
                symbol,
                ..
            } if symbol == name => return Some(type_parameters),
            Namespace { members, .. } => pending.extend(members),
            _ => {}
        }
    }
    None
}

fn placeholders(parameters: &[seseragi_syntax::TypeParameter]) -> BTreeMap<String, CoreType> {
    parameters
        .iter()
        .map(|parameter| {
            (
                parameter.name.clone(),
                CoreType::Named {
                    name: format!("{}{}", crate::program_wasm::TYPE_PARAMETER, parameter.name),
                    arguments: Vec::new(),
                },
            )
        })
        .collect()
}

fn host_type_parameters(parameters: &[seseragi_syntax::TypeParameter]) -> Vec<HostTypeParameter> {
    parameters
        .iter()
        .map(|parameter| HostTypeParameter {
            name: parameter.name.clone(),
            arity: parameter.arity,
        })
        .collect()
}

/// Names a declared type must not take in any declaration file: the globals
/// that the written types refer to and the types of [`Writer::support`]. Source
/// type names start with an uppercase letter, so lowercase keywords cannot
/// collide.
const RESERVED: &[&str] = &[
    "HostDecimal",
    "HostList",
    "Promise",
    "Readonly",
    "ReadonlyArray",
    "Record",
];

/// The further names that [`RESULT_TYPES`] and the runtime interface use. The
/// list follows `runtime/ts/src/host-embedding-dts.ts`. A library writes none
/// of them, so its types may take them.
const RUNTIME_RESERVED: &[&str] = &[
    "AbortSignal",
    "Error",
    "HostD1Database",
    "HostD1Result",
    "HostD1Statement",
    "HostInvokeError",
    "HostInvokeOptions",
    "HostInvokeResult",
    "HostRuntime",
    "HostRuntimeCreateOptions",
];

const RESULT_TYPES: &str = r#"export type HostInvokeResult<Failure, Success> =
  | Readonly<{ kind: "success"; value: Success }>
  | Readonly<{ kind: "failure"; error: Failure }>
  | Readonly<{ kind: "defect"; defect: unknown }>
  | Readonly<{ kind: "cancelled" }>

export type HostInvokeOptions = Readonly<{ signal?: AbortSignal }>
"#;

const ERROR_TYPE: &str = r#"
export interface HostInvokeError extends Error {
  readonly code: "closed" | "unknown-function" | "invalid-input"
}
"#;

const NO_BINDINGS: &str = "
export type HostRuntimeCreateOptions = Readonly<{
  bindings?: Readonly<Record<string, never>>
}>
";

/// Whether the provider of a service takes a D1 database from the host. The
/// name carries the version of the package.
fn is_d1(service: &str) -> bool {
    service
        .strip_prefix("seseragi/d1@")
        .is_some_and(|rest| rest.ends_with("::lib::D1"))
}

/// The parts of Cloudflare's `D1Database` that the provider uses. They are
/// methods, not properties: TypeScript compares the parameters of properties
/// strictly, and would reject the real type.
const D1_TYPES: &str = r#"
export interface HostD1Result {
  results: unknown[]
  meta: { changes: number; last_row_id: number }
}

export interface HostD1Statement {
  bind(...values: unknown[]): HostD1Statement
  all(): Promise<HostD1Result>
}

export interface HostD1Database {
  prepare(sql: string): HostD1Statement
  batch(statements: HostD1Statement[]): Promise<HostD1Result[]>
}
"#;

/// One field of the environment that the selected functions share.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostEnvironmentField {
    pub field: String,
    /// The canonical name of the service type.
    pub service: String,
    /// The name of the first function that needs it, as the host sees it.
    pub function: String,
    pub origin: crate::SourceSpan,
}

impl HostInterface {
    /// The environment of all functions together, ordered by field name
    /// (spec 15.63).
    pub fn environment(&self) -> Result<Vec<HostEnvironmentField>, RustBackendError> {
        let mut fields = BTreeMap::<String, HostEnvironmentField>::new();
        for function in &self.functions {
            let error = |message: String| {
                let mut error = project::at(&message, &function.origin, &self.module);
                error.code = SELECTION_ERROR.to_owned();
                error
            };
            let HostType::Record {
                closed: true,
                fields: required,
            } = &function.environment
            else {
                return Err(error(format!(
                    "the environment of `{}` is not a closed record",
                    function.name
                )));
            };
            for field in required {
                let service = match &field.ty {
                    HostType::Named { name, arguments }
                        if arguments.is_empty() && !field.optional =>
                    {
                        name
                    }
                    _ => {
                        return Err(error(format!(
                            "the environment field `{}` of `{}` is not a service",
                            field.name, function.name
                        )))
                    }
                };
                match fields.get(&field.name) {
                    Some(known) if &known.service != service => {
                        return Err(error(format!(
                            "the environment field `{}` is `{}` in `{}` and `{service}` in `{}`; the functions of one Host Embedding share their environment",
                            field.name, known.service, known.function, function.name
                        )))
                    }
                    Some(_) => {}
                    None => {
                        fields.insert(
                            field.name.clone(),
                            HostEnvironmentField {
                                field: field.name.clone(),
                                service: service.clone(),
                                function: function.name.clone(),
                                origin: function.origin.clone(),
                            },
                        );
                    }
                }
            }
        }
        Ok(fields.into_values().collect())
    }

    /// The JavaScript table of the functions for `createHostRuntime`: how
    /// their values are converted and how they are called. The program's
    /// entry module is in scope as `application`, and `succeed` is the
    /// runtime's. `erased_newtypes` says that the program holds the payload
    /// of a newtype alone. Call [`Self::declarations`] first, which reports
    /// the types that have no TypeScript form.
    pub fn export_table(
        &self,
        exports: &[HostExportSelection],
        erased_newtypes: bool,
    ) -> Result<HostExportTable, RustBackendError> {
        let types = self.declared_types();
        let shapes = Shapes {
            names: types
                .iter()
                .enumerate()
                .map(|(index, ty)| (ty.name.as_str(), index))
                .collect(),
            erased_newtypes,
        };
        let mut definitions = String::new();
        for (index, ty) in types.iter().enumerate() {
            definitions.push_str(&shapes.definition(index, ty)?);
        }
        let mut functions = String::from("{\n");
        for (function, export) in self.functions.iter().zip(exports) {
            let scope = shape_scope(&function.type_parameters);
            let parameters = function
                .parameters
                .iter()
                .map(|parameter| shapes.shape(&parameter.ty, &scope))
                .collect::<Result<Vec<_>, _>>()?
                .join(", ");
            let names = (0..function.parameters.len())
                .map(|index| format!("input{index}"))
                .collect::<Vec<_>>();
            // A binding is already a generated name.
            let target = export
                .binding
                .clone()
                .unwrap_or_else(|| seseragi_lowering::typescript_export_name(&export.function));
            let applied = if names.is_empty() {
                "(undefined)".to_owned()
            } else {
                names.iter().map(|name| format!("({name})")).collect()
            };
            let call = format!("application[{}]{applied}", quoted(&target));
            let call = if function.effect {
                call
            } else {
                format!("succeed({call})")
            };
            functions.push_str(&format!(
                "    [{}]: {{\n      parameters: [{parameters}],\n      failure: {},\n      success: {},\n      call: ({}) => {call},\n    }},\n",
                quoted(&function.name),
                shapes.shape(&function.failure, &scope)?,
                shapes.shape(&function.success, &scope)?,
                names.join(", "),
            ));
        }
        functions.push_str("  }");
        Ok(HostExportTable {
            definitions,
            functions,
        })
    }

    /// The interface as JSON, with Seseragi types.
    pub fn to_json(&self) -> String {
        let mut json = serde_json::to_string_pretty(self).expect("the interface is plain data");
        json.push('\n');
        json
    }

    /// The definitions `invoke` refers to. The environment is not part of
    /// the declarations, so a type only it mentions needs no TypeScript form.
    fn declared_types(&self) -> Vec<&HostTypeDefinition> {
        let mut pending = self
            .functions
            .iter()
            .flat_map(|function| {
                function
                    .parameters
                    .iter()
                    .map(|parameter| &parameter.ty)
                    .chain([&function.failure, &function.success])
            })
            .collect::<Vec<_>>();
        let mut reached = BTreeSet::new();
        while let Some(ty) = pending.pop() {
            match ty {
                HostType::Named { name, arguments } => {
                    pending.extend(arguments);
                    if !reached.insert(name.as_str()) {
                        continue;
                    }
                    let definition = self.types.iter().find(|ty| &ty.name == name);
                    match definition.map(|definition| &definition.shape) {
                        Some(HostShape::Struct { fields }) => {
                            pending.extend(fields.iter().map(|field| &field.ty))
                        }
                        Some(HostShape::Adt { variants } | HostShape::Newtype { variants }) => {
                            pending.extend(variants.iter().filter_map(|v| v.payload.as_ref()))
                        }
                        Some(HostShape::Opaque) | None => {}
                    }
                }
                HostType::Parameter { arguments, .. } => pending.extend(arguments),
                HostType::Record { fields, .. } => {
                    pending.extend(fields.iter().map(|field| &field.ty))
                }
                HostType::Tuple { elements } => pending.extend(elements),
                HostType::Function { parameter, result } => {
                    pending.extend([parameter.as_ref(), result.as_ref()])
                }
                HostType::RequirementMerge { operands } => pending.extend(operands),
                HostType::TypeFunction { body, .. } => pending.push(body),
                HostType::TypeFunctionParameter { .. } => {}
            }
        }
        self.types
            .iter()
            .filter(|definition| reached.contains(definition.name.as_str()))
            .collect()
    }

    /// The TypeScript declarations of `create`, `invoke` and `close`.
    pub fn declarations(&self) -> Result<String, RustBackendError> {
        let declared = self.declared_types();
        let mut writer = Writer::new(&declared, RUNTIME_RESERVED);
        let mut invocations = String::new();
        for function in &self.functions {
            let line = writer.invocation(function).map_err(|reason| {
                let mut error = project::at(
                    &format!(
                        "`{}` has no TypeScript declaration: {reason}",
                        function.name
                    ),
                    &function.origin,
                    &self.module,
                );
                error.code = DECLARATION_ERROR.to_owned();
                error
            })?;
            invocations.push_str(&line);
        }
        // An unsupported definition was already reported by the function that
        // reaches it, so the remaining definitions all have a form.
        let mut types = String::new();
        for definition in declared {
            types.push_str(
                &writer
                    .definition(definition)
                    .map_err(|reason| coded(DECLARATION_ERROR, reason))?,
            );
        }
        // Without `export {}` a declaration file exports every declaration,
        // the brands included.
        let mut output = String::from(
            "// Generated by Seseragi (spec 11.14). Declarations only.\nexport {}\n\n",
        );
        output.push_str(RESULT_TYPES);
        let databases = self
            .environment()?
            .into_iter()
            .filter(|field| is_d1(&field.service))
            .map(|field| format!("    {}: HostD1Database\n", field.field))
            .collect::<String>();
        let options = if databases.is_empty() {
            output.push_str(NO_BINDINGS);
            "options?"
        } else {
            output.push_str(D1_TYPES);
            output.push_str(&format!(
                "\nexport type HostRuntimeCreateOptions = Readonly<{{\n  bindings: Readonly<{{\n{databases}  }}>\n}}>\n"
            ));
            "options"
        };
        output.push_str(ERROR_TYPE);
        output.push('\n');
        output.push_str(&writer.support());
        output.push_str(&types);
        output.push_str("export interface HostRuntime {\n");
        output.push_str(&invocations);
        output.push_str(&format!("  close(): Promise<void>\n}}\n\nexport declare function create({options}: HostRuntimeCreateOptions): Promise<HostRuntime>\n"));
        Ok(output)
    }
}

/// JavaScript source, see [`HostInterface::export_table`].
#[derive(Clone, Debug)]
pub struct HostExportTable {
    /// Statements that define the shapes of the named types.
    pub definitions: String,
    /// The object literal of the functions.
    pub functions: String,
}

/// Writes types as the `HostValueShape` of `runtime/ts/src/host-value.ts`.
/// It follows [`Writer`], which writes the TypeScript type of the same value.
struct Shapes<'a> {
    names: BTreeMap<&'a str, usize>,
    erased_newtypes: bool,
}

/// The JavaScript expression of each type parameter in scope.
type ShapeScope = BTreeMap<String, String>;

/// A generic function does not know its type arguments at run time (7.14).
fn shape_scope(parameters: &[HostTypeParameter]) -> ShapeScope {
    parameters
        .iter()
        .map(|parameter| (parameter.name.clone(), primitive("parameter")))
        .collect()
}

fn primitive(kind: &str) -> String {
    format!("{{ kind: \"{kind}\" }}")
}

fn adt(variants: &[(&str, Option<String>)]) -> String {
    let variants = variants
        .iter()
        .map(|(name, payload)| {
            format!(
                "[{}]: {}",
                quoted(name),
                payload.as_deref().unwrap_or("null")
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{ kind: \"adt\", variants: {{ {variants} }} }}")
}

impl Shapes<'_> {
    /// `const shapeN = (type arguments) => shape`. The shape is lazy, so a
    /// type can refer to itself and to a later one.
    fn definition(
        &self,
        index: usize,
        ty: &HostTypeDefinition,
    ) -> Result<String, RustBackendError> {
        let scope = ty
            .type_parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| (parameter.name.clone(), format!("type{index}")))
            .collect::<ShapeScope>();
        let parameters = (0..ty.type_parameters.len())
            .map(|index| format!("type{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let shape = match &ty.shape {
            HostShape::Opaque => opaque(&ty.name),
            HostShape::Struct { fields } => format!(
                "{{ kind: \"struct\", type: {}, fields: {} }}",
                quoted(&ty.name),
                self.fields(fields, &scope)?
            ),
            HostShape::Newtype { variants } if variants.len() == 1 => {
                let variant = &variants[0];
                format!(
                    "{{ kind: \"newtype\", tag: {}, payload: {}, erased: {} }}",
                    quoted(&variant.name),
                    match &variant.payload {
                        Some(payload) => self.shape(payload, &scope)?,
                        None => primitive("unit"),
                    },
                    self.erased_newtypes
                )
            }
            HostShape::Adt { variants } | HostShape::Newtype { variants } => adt(&variants
                .iter()
                .map(|variant| {
                    Ok((
                        variant.name.as_str(),
                        variant
                            .payload
                            .as_ref()
                            .map(|payload| self.shape(payload, &scope))
                            .transpose()?,
                    ))
                })
                .collect::<Result<Vec<_>, RustBackendError>>()?),
        };
        Ok(format!(
            "const shape{index} = ({parameters}) => ({{ kind: \"lazy\", shape: () => ({shape}) }})\n"
        ))
    }

    fn fields(&self, fields: &[HostField], scope: &ShapeScope) -> Result<String, RustBackendError> {
        let fields = fields
            .iter()
            .map(|field| {
                Ok(format!(
                    "{{ name: {}, {}shape: {} }}",
                    quoted(&field.name),
                    if field.optional {
                        "optional: true, "
                    } else {
                        ""
                    },
                    self.shape(&field.ty, scope)?
                ))
            })
            .collect::<Result<Vec<_>, RustBackendError>>()?
            .join(", ");
        Ok(format!("[{fields}]"))
    }

    fn shape(&self, ty: &HostType, scope: &ShapeScope) -> Result<String, RustBackendError> {
        let unsupported = |what: &str| {
            coded(
                DECLARATION_ERROR,
                format!("{what} has no form at the host boundary"),
            )
        };
        Ok(match ty {
            HostType::Parameter { name, .. } => scope
                .get(name)
                .cloned()
                .ok_or_else(|| unsupported("a type parameter"))?,
            HostType::Tuple { elements } => format!(
                "{{ kind: \"tuple\", elements: [{}] }}",
                elements
                    .iter()
                    .map(|element| self.shape(element, scope))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ")
            ),
            HostType::Record { fields, .. } => format!(
                "{{ kind: \"record\", fields: {} }}",
                self.fields(fields, scope)?
            ),
            HostType::Named { name, arguments } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.shape(argument, scope))
                    .collect::<Result<Vec<_>, _>>()?;
                if let Some(index) = self.names.get(name.as_str()) {
                    return Ok(format!("shape{index}({})", arguments.join(", ")));
                }
                match (name.as_str(), arguments.as_slice()) {
                    ("std/prelude::Unit", []) => primitive("unit"),
                    ("std/prelude::Never", []) => primitive("never"),
                    ("std/prelude::Bool", []) => primitive("bool"),
                    ("std/prelude::Int", []) => primitive("int"),
                    ("std/prelude::Float", []) => primitive("float"),
                    ("std/prelude::String", []) => primitive("string"),
                    ("std/prelude::Char", []) => primitive("char"),
                    ("std/big-int::BigInt", []) => primitive("bigint"),
                    ("std/decimal::Decimal", []) => opaque(name),
                    ("std/prelude::Array", [element]) => {
                        format!("{{ kind: \"array\", element: {element} }}")
                    }
                    ("std/prelude::List", [element]) => {
                        format!("{{ kind: \"list\", element: {element} }}")
                    }
                    ("std/prelude::Maybe", [value]) => {
                        adt(&[("Nothing", None), ("Just", Some(value.clone()))])
                    }
                    ("std/prelude::Either", [left, right]) => adt(&[
                        ("Left", Some(left.clone())),
                        ("Right", Some(right.clone())),
                    ]),
                    ("std/prelude::Ordering", []) => {
                        adt(&[("Less", None), ("Equal", None), ("Greater", None)])
                    }
                    ("std/prelude::ConsoleError", []) => format!(
                        "{{ kind: \"record\", fields: [{{ name: \"kind\", shape: {0} }}, {{ name: \"message\", shape: {0} }}] }}",
                        primitive("string")
                    ),
                    _ => return Err(unsupported(&format!("the type `{name}`"))),
                }
            }
            HostType::Function { .. }
            | HostType::RequirementMerge { .. }
            | HostType::TypeFunction { .. }
            | HostType::TypeFunctionParameter { .. } => return Err(unsupported("this type")),
        })
    }
}

fn opaque(name: &str) -> String {
    format!("{{ kind: \"opaque\", type: {} }}", quoted(name))
}

struct Writer<'a> {
    definitions: BTreeMap<&'a str, &'a HostTypeDefinition>,
    /// The TypeScript name and the brand constant of each definition.
    names: BTreeMap<&'a str, (String, String)>,
    /// Names that neither a definition nor a type parameter may take.
    reserved: BTreeSet<String>,
    /// Definitions already known to have a TypeScript form.
    checked: BTreeSet<&'a str>,
    uses_list: bool,
    uses_decimal: bool,
    /// Writes arrays as 7.14 does: `readonly A[]`.
    short_arrays: bool,
    /// The names of the trait dictionaries, which a type parameter must not hide.
    dictionaries: BTreeSet<String>,
}

/// TypeScript names of the type parameters in scope.
type Scope = BTreeMap<String, String>;

impl<'a> Writer<'a> {
    /// `reserved` are the names that the file uses besides [`RESERVED`].
    fn new(types: &[&'a HostTypeDefinition], reserved: &[&str]) -> Self {
        let reserved = RESERVED
            .iter()
            .chain(reserved)
            .map(|name| (*name).to_owned())
            .collect::<BTreeSet<_>>();
        let mut used = reserved.clone();
        let names = types
            .iter()
            .enumerate()
            .map(|(index, definition)| {
                let name = definition
                    .name
                    .rsplit_once("::")
                    .map_or(definition.name.as_str(), |(_, name)| name);
                (
                    definition.name.as_str(),
                    (unique(name, &mut used), format!("hostBrand{index}")),
                )
            })
            .collect();
        Self {
            definitions: types
                .iter()
                .map(|definition| (definition.name.as_str(), *definition))
                .collect(),
            names,
            reserved,
            checked: BTreeSet::new(),
            uses_list: false,
            uses_decimal: false,
            short_arrays: false,
            dictionaries: BTreeSet::new(),
        }
    }

    /// The definitions of the `Host*` types that were used.
    fn support(&self) -> String {
        let mut output = String::new();
        if self.uses_list {
            output.push_str("export type HostList<A> =\n  | Readonly<{ tag: \"Empty\" }>\n  | Readonly<{ tag: \"Cons\"; head: A; tail: HostList<A> }>\n\n");
        }
        if self.uses_decimal {
            output.push_str("declare const hostDecimalBrand: unique symbol\nexport type HostDecimal = { readonly [hostDecimalBrand]: true }\n\n");
        }
        output
    }

    fn scope(&self, parameters: &[HostTypeParameter]) -> Result<Scope, String> {
        let mut used = self
            .reserved
            .iter()
            .cloned()
            .chain(self.names.values().map(|(name, _)| name.clone()))
            .chain(self.dictionaries.iter().cloned())
            .collect();
        parameters
            .iter()
            .map(|parameter| {
                if parameter.arity != 0 {
                    return Err(format!(
                        "the type parameter `{}` takes type arguments",
                        parameter.name
                    ));
                }
                Ok((parameter.name.clone(), unique(&parameter.name, &mut used)))
            })
            .collect()
    }

    fn invocation(&mut self, function: &HostFunction) -> Result<String, String> {
        let scope = self.scope(&function.type_parameters)?;
        if let Some(parameter) = function.type_parameters.iter().find(|parameter| {
            !function
                .parameters
                .iter()
                .any(|argument| mentions(&argument.ty, &parameter.name))
        }) {
            return Err(format!(
                "TypeScript cannot infer the type parameter `{0}` from the arguments; select type arguments, as {1}<Type>",
                parameter.name, function.function
            ));
        }
        let input = function
            .parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                Ok(format!(
                    "{}: {}",
                    label(&parameter.name, index),
                    self.ty(&parameter.ty, &scope)?
                ))
            })
            .collect::<Result<Vec<_>, String>>()?
            .join(", ");
        Ok(format!(
            "  invoke{}(name: {}, input: readonly [{input}], options?: HostInvokeOptions): Promise<HostInvokeResult<{}, {}>>\n",
            generics(&function.type_parameters, &scope),
            quoted(&function.name),
            self.ty(&function.failure, &scope)?,
            self.ty(&function.success, &scope)?,
        ))
    }

    fn definition(&mut self, definition: &HostTypeDefinition) -> Result<String, String> {
        let scope = self.scope(&definition.type_parameters)?;
        let (name, brand) = self.names[definition.name.as_str()].clone();
        let head = format!(
            "export type {name}{}",
            generics(&definition.type_parameters, &scope)
        );
        // The brand carries the type arguments, so types that differ only in
        // them stay different.
        let branded = if definition.type_parameters.is_empty() {
            format!("readonly [{brand}]: true")
        } else {
            let arguments = definition
                .type_parameters
                .iter()
                .map(|parameter| scope[&parameter.name].clone())
                .collect::<Vec<_>>()
                .join(", ");
            format!("readonly [{brand}]: readonly [{arguments}]")
        };
        Ok(match &definition.shape {
            HostShape::Opaque => {
                format!("declare const {brand}: unique symbol\n{head} = {{ {branded} }}\n\n")
            }
            HostShape::Struct { fields } => {
                let mut members = self.fields(fields, &scope)?;
                members.push(branded);
                format!(
                    "declare const {brand}: unique symbol\n{head} = {{ {} }}\n\n",
                    members.join("; ")
                )
            }
            HostShape::Adt { variants } | HostShape::Newtype { variants } => {
                if variants.is_empty() {
                    return Ok(format!("{head} = never\n\n"));
                }
                let mut body = String::new();
                for variant in variants {
                    let tag = quoted(&variant.name);
                    body.push_str(&match &variant.payload {
                        Some(payload) => format!(
                            "\n  | {{ readonly tag: {tag}; readonly value: {} }}",
                            self.ty(payload, &scope)?
                        ),
                        None => format!("\n  | {{ readonly tag: {tag} }}"),
                    });
                }
                format!("{head} ={body}\n\n")
            }
        })
    }

    fn fields(&mut self, fields: &[HostField], scope: &Scope) -> Result<Vec<String>, String> {
        fields
            .iter()
            .map(|field| {
                Ok(format!(
                    "readonly {}{}: {}",
                    quoted(&field.name),
                    if field.optional { "?" } else { "" },
                    self.ty(&field.ty, scope)?
                ))
            })
            .collect()
    }

    /// The value mapping of 7.12.
    fn ty(&mut self, ty: &HostType, scope: &Scope) -> Result<String, String> {
        Ok(match ty {
            HostType::Parameter { name, arguments } if arguments.is_empty() => scope[name].clone(),
            HostType::Parameter { name, .. } => {
                return Err(format!("the type parameter `{name}` takes type arguments"))
            }
            HostType::Tuple { elements } => format!(
                "readonly [{}]",
                elements
                    .iter()
                    .map(|element| self.ty(element, scope))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ")
            ),
            HostType::Record { closed: false, .. } => {
                return Err("an open record has no fixed set of fields".to_owned())
            }
            HostType::Record { fields, .. } if fields.is_empty() => {
                "Readonly<Record<string, never>>".to_owned()
            }
            HostType::Record { fields, .. } => {
                format!("{{ {} }}", self.fields(fields, scope)?.join("; "))
            }
            HostType::Function { .. } => {
                return Err("a function value cannot cross the host boundary".to_owned())
            }
            HostType::Named { name, arguments } => return self.named(name, arguments, scope),
            HostType::RequirementMerge { .. }
            | HostType::TypeFunction { .. }
            | HostType::TypeFunctionParameter { .. } => {
                return Err("a type-level expression is not a value type".to_owned())
            }
        })
    }

    fn named(
        &mut self,
        name: &str,
        arguments: &[HostType],
        scope: &Scope,
    ) -> Result<String, String> {
        if let Some((&key, &definition)) = self.definitions.get_key_value(name) {
            // Check the definition once, before its use, so that the function
            // that reaches an unsupported type is the one reported.
            if self.checked.insert(key) {
                self.definition(definition)
                    .map_err(|reason| format!("in `{name}`, {reason}"))?;
            }
            let mut output = self.names[key].0.clone();
            if !arguments.is_empty() {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.ty(argument, scope))
                    .collect::<Result<Vec<_>, _>>()?;
                output.push_str(&format!("<{}>", arguments.join(", ")));
            }
            return Ok(output);
        }
        Ok(match (name, arguments) {
            ("std/prelude::Unit", []) => "undefined".to_owned(),
            ("std/prelude::Never", []) => "never".to_owned(),
            ("std/prelude::Bool", []) => "boolean".to_owned(),
            ("std/prelude::Int" | "std/prelude::Float", []) => "number".to_owned(),
            ("std/prelude::String" | "std/prelude::Char", []) => "string".to_owned(),
            ("std/big-int::BigInt", []) => "bigint".to_owned(),
            ("std/decimal::Decimal", []) => {
                self.uses_decimal = true;
                "HostDecimal".to_owned()
            }
            ("std/prelude::Array", [element]) if self.short_arrays => {
                let element = self.ty(element, scope)?;
                if element.starts_with("readonly ") {
                    format!("readonly ({element})[]")
                } else {
                    format!("readonly {element}[]")
                }
            }
            ("std/prelude::Array", [element]) => {
                format!("ReadonlyArray<{}>", self.ty(element, scope)?)
            }
            ("std/prelude::List", [element]) => {
                self.uses_list = true;
                format!("HostList<{}>", self.ty(element, scope)?)
            }
            ("std/prelude::Maybe", [value]) => format!(
                "(Readonly<{{ tag: \"Nothing\" }}> | Readonly<{{ tag: \"Just\"; value: {} }}>)",
                self.ty(value, scope)?
            ),
            ("std/prelude::Either", [left, right]) => format!(
                "(Readonly<{{ tag: \"Left\"; value: {} }}> | Readonly<{{ tag: \"Right\"; value: {} }}>)",
                self.ty(left, scope)?,
                self.ty(right, scope)?
            ),
            ("std/prelude::Ordering", []) => {
                "Readonly<{ tag: \"Less\" | \"Equal\" | \"Greater\" }>".to_owned()
            }
            ("std/prelude::ConsoleError", []) => {
                "Readonly<{ kind: \"console-error\"; message: string }>".to_owned()
            }
            ("std/prelude::Effect", _) => {
                return Err("an Effect can only be the result of the function".to_owned())
            }
            _ => return Err(format!("the type `{name}` has no TypeScript form")),
        })
    }
}

fn mentions(ty: &HostType, parameter: &str) -> bool {
    match ty {
        HostType::Parameter { name, arguments } => {
            name == parameter || arguments.iter().any(|ty| mentions(ty, parameter))
        }
        HostType::Named { arguments, .. } => arguments.iter().any(|ty| mentions(ty, parameter)),
        HostType::Tuple { elements } => elements.iter().any(|ty| mentions(ty, parameter)),
        HostType::Record { fields, .. } => fields.iter().any(|f| mentions(&f.ty, parameter)),
        HostType::Function {
            parameter: argument,
            result,
        } => mentions(argument, parameter) || mentions(result, parameter),
        HostType::RequirementMerge { operands } => {
            operands.iter().any(|ty| mentions(ty, parameter))
        }
        HostType::TypeFunction { body, .. } => mentions(body, parameter),
        HostType::TypeFunctionParameter { .. } => false,
    }
}

fn generics(parameters: &[HostTypeParameter], scope: &Scope) -> String {
    if parameters.is_empty() {
        return String::new();
    }
    let names = parameters
        .iter()
        .map(|parameter| scope[&parameter.name].as_str())
        .collect::<Vec<_>>();
    format!("<{}>", names.join(", "))
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a string is valid JSON")
}

/// `'` is the one character of a Seseragi identifier TypeScript rejects.
fn identifier(name: &str) -> String {
    name.replace('\'', "_")
}

/// The first free name among `name`, `name_2`, `name_3` and so on.
fn unique(name: &str, used: &mut BTreeSet<String>) -> String {
    let base = identifier(name);
    let mut candidate = base.clone();
    let mut next = 2;
    while !used.insert(candidate.clone()) {
        candidate = format!("{base}_{next}");
        next += 1;
    }
    candidate
}

/// A tuple label. It only documents the argument; the position decides.
fn label(name: &str, index: usize) -> String {
    let name = identifier(name);
    if name
        .chars()
        .next()
        .is_some_and(|first| first == '_' || seseragi_syntax::unicode::is_xid_start(first))
        && name.chars().all(seseragi_syntax::unicode::is_xid_continue)
    {
        name
    } else {
        format!("argument{index}")
    }
}
