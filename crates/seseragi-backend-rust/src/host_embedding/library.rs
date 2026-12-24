//! The public functions of a package built as a library (spec 7.12, 7.14):
//! one wrapper module and one declaration file for each exported module.

use super::*;
use seseragi_lowering::{CoreForeignMember, CoreFunction};

/// The declarations several modules share. Two files that each declared a
/// type would brand it twice, and its values would not fit each other.
pub const LIBRARY_TYPES: &str = "library-types";

/// What a library build writes for the modules `[exports]` names.
#[derive(Clone, Debug)]
pub struct Library {
    modules: Vec<LibraryModule>,
    types: Vec<HostTypeDefinition>,
}

#[derive(Clone, Debug)]
struct LibraryModule {
    /// The logical identity, for diagnostics.
    module: String,
    functions: Vec<HostFunction>,
}

/// The sources for one exported module, in the order [`library`] got them.
#[derive(Clone, Debug)]
pub struct LibraryFile {
    /// Imports `application`, the compiled module, from [`APPLICATION`].
    pub javascript: String,
    pub declarations: String,
}

#[derive(Clone, Debug)]
pub struct LibraryFiles {
    pub modules: Vec<LibraryFile>,
    /// The content of [`LIBRARY_TYPES`], when the modules share one.
    pub types: Option<String>,
}

/// Stands for the path of the compiled module in the generated JavaScript.
pub const APPLICATION: &str = "seseragi:application";

/// Reads every public function of `exported` from the checked `modules`.
/// `constraint` gives the source of the first trait constraint of a function,
/// by module and function name, because the Core IR does not keep it.
pub fn library(
    modules: &[&CoreModule],
    exported: &[&str],
    constraint: &dyn Fn(&str, &str) -> Option<crate::SourceSpan>,
) -> Result<Library, RustBackendError> {
    let mut reader = Reader {
        modules,
        definitions: BTreeMap::new(),
    };
    let modules = exported
        .iter()
        .map(|name| {
            let module = modules
                .iter()
                .find(|module| module.module == *name)
                .ok_or_else(|| coded(SELECTION_ERROR, format!("the module `{name}` is missing")))?;
            let functions = public_functions(modules, module)?
                .into_iter()
                .map(|(name, owner, function)| {
                    exported_function(&mut reader, constraint, name, owner, function)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(LibraryModule {
                module: (*name).to_owned(),
                functions,
            })
        })
        .collect::<Result<Vec<_>, RustBackendError>>()?;
    Ok(Library {
        modules,
        types: reader.definitions.into_values().flatten().collect(),
    })
}

/// The public name of a function, the module that declares it and itself.
type PublicFunction<'a> = (&'a str, &'a CoreModule, &'a CoreFunction);

/// What `module` exports as a value (spec 6.7): its own functions and the ones
/// it re-exports. A value that has no wrapper stops the build, so that it is
/// not missing silently. Methods belong to a type and are left out.
fn public_functions<'a>(
    modules: &[&'a CoreModule],
    module: &'a CoreModule,
) -> Result<Vec<PublicFunction<'a>>, RustBackendError> {
    let public = seseragi_syntax::Visibility::Public;
    let prefix = format!("{}::", module.module);
    let mut functions = Vec::new();
    for function in module.functions.iter().filter(|f| f.visibility == public) {
        let Some(name) = function.symbol.strip_prefix(&prefix) else {
            continue;
        };
        if name.starts_with("operator(") {
            return Err(unsupported(
                module,
                &function.origin,
                name,
                "an operator has no name in TypeScript; make it private or export a function",
            ));
        }
        if !name.contains("::") {
            functions.push((name, module, function));
        }
    }
    for binding in module.bindings.iter().filter(|b| b.visibility == public) {
        let name = binding
            .symbol
            .strip_prefix(&prefix)
            .unwrap_or(&binding.symbol);
        return Err(unsupported(
            module,
            &binding.origin,
            name,
            "only functions are exported; make it a function that takes Unit",
        ));
    }
    for foreign in module
        .foreign_modules
        .iter()
        .filter(|foreign| foreign.visibility == public)
    {
        if let Some((name, origin)) = foreign_value(&foreign.members) {
            return Err(unsupported(
                module,
                origin,
                name,
                "it is a foreign value; call it from a public function",
            ));
        }
    }
    for import in module.module_dependencies.iter().flat_map(|d| &d.imports) {
        let Some(name) = import.reexported_as.as_deref() else {
            continue;
        };
        // Types are declared where a function uses them, and a constructor
        // is written as an object.
        let last = name.rsplit('.').next().unwrap_or(name);
        if import.namespace == "type"
            || import.namespace == "trait"
            || last.starts_with(char::is_uppercase)
        {
            continue;
        }
        let stop = |reason| Err(unsupported(module, &import.origin, name, reason));
        if name.contains('.') {
            return stop("it is re-exported with its module; re-export the function by name");
        }
        let owner = modules.iter().find_map(|owner| {
            let function = owner
                .functions
                .iter()
                .find(|function| function.symbol == import.canonical)?;
            Some((*owner, function))
        });
        match owner {
            Some((owner, function)) if import.namespace == "value" => {
                functions.push((name, owner, function));
            }
            _ => return stop("only functions of the package's modules are re-exported"),
        }
    }
    Ok(functions)
}

/// The first function or value of a foreign block. Its types need no wrapper.
fn foreign_value(members: &[CoreForeignMember]) -> Option<(&str, &crate::SourceSpan)> {
    members.iter().find_map(|member| match member {
        CoreForeignMember::Function { name, origin, .. }
        | CoreForeignMember::Value { name, origin, .. } => Some((name.as_str(), origin)),
        CoreForeignMember::Namespace { members, .. } => foreign_value(members),
        CoreForeignMember::OpaqueType { .. } => None,
    })
}

fn exported_function(
    reader: &mut Reader<'_>,
    constraint: &dyn Fn(&str, &str) -> Option<crate::SourceSpan>,
    name: &str,
    module: &CoreModule,
    function: &CoreFunction,
) -> Result<HostFunction, RustBackendError> {
    let declared = function
        .symbol
        .strip_prefix(&module.module)
        .and_then(|name| name.strip_prefix("::"))
        .unwrap_or(&function.symbol);
    if !function.constraints.is_empty() {
        let origin = constraint(&module.module, declared);
        return Err(unsupported(
            module,
            origin.as_ref().unwrap_or(&function.origin),
            name,
            "it has a trait constraint, and a TypeScript caller has no instance to pass",
        ));
    }
    let function = reader.function(
        module,
        &HostExportSelection {
            name: name.to_owned(),
            function: declared.to_owned(),
            binding: None,
        },
    )?;
    if !matches!(&function.environment, HostType::Record { closed: true, fields } if fields.is_empty())
    {
        return Err(unsupported(
            module,
            &function.origin,
            name,
            "its environment is not empty; provide the services in a public wrapper",
        ));
    }
    Ok(function)
}

fn unsupported(
    module: &CoreModule,
    origin: &crate::SourceSpan,
    name: &str,
    reason: &str,
) -> RustBackendError {
    declaration_error(&module.module, origin, name, reason)
}

fn declaration_error(
    module: &str,
    origin: &crate::SourceSpan,
    name: &str,
    reason: &str,
) -> RustBackendError {
    let mut error = project::at(
        &format!("`{name}` has no TypeScript declaration: {reason}"),
        origin,
        module,
    );
    error.code = DECLARATION_ERROR.to_owned();
    error
}

impl Library {
    /// `erased_newtypes`: see [`HostInterface::export_table`].
    pub fn files(&self, erased_newtypes: bool) -> Result<LibraryFiles, RustBackendError> {
        let interfaces = self
            .modules
            .iter()
            .map(|module| HostInterface {
                schema: 1,
                kind: "library",
                module: module.module.clone(),
                functions: module.functions.clone(),
                types: self.types.clone(),
            })
            .collect::<Vec<_>>();
        // One numbering of the types for all files.
        let all = HostInterface {
            schema: 1,
            kind: "library",
            module: String::new(),
            functions: self
                .modules
                .iter()
                .flat_map(|module| module.functions.clone())
                .collect(),
            types: self.types.clone(),
        };
        let declared = all.declared_types();
        let mut writer = Writer::new(&declared, &[]);
        writer.short_arrays = true;
        let mut functions = Vec::new();
        for module in &self.modules {
            let mut output = String::new();
            for function in &module.functions {
                output.push_str(&writer.library_function(function).map_err(|reason| {
                    declaration_error(&module.module, &function.origin, &function.name, &reason)
                })?);
            }
            functions.push(output);
        }
        let mut types = writer.support();
        for definition in all.declared_types() {
            types.push_str(
                &writer
                    .definition(definition)
                    .map_err(|reason| coded(DECLARATION_ERROR, reason))?,
            );
        }
        let shared = self.modules.len() > 1 && !types.is_empty();
        let names = writer.exported_types();
        let modules = interfaces
            .iter()
            .zip(functions)
            .map(|(interface, functions)| {
                let mut declarations = if types.is_empty() {
                    String::new()
                } else if shared {
                    let used = names
                        .iter()
                        .filter(|name| mentions_word(&functions, name))
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    if used.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "import type {{ {used} }} from \"./{LIBRARY_TYPES}.js\"\nexport type {{ {used} }}\n\n"
                        )
                    }
                } else {
                    // Without `export {}` a declaration file exports every
                    // declaration, the brands included.
                    format!("export {{}}\n\n{types}")
                };
                declarations.push_str(&functions);
                Ok(LibraryFile {
                    javascript: interface.library_javascript(erased_newtypes)?,
                    declarations,
                })
            })
            .collect::<Result<Vec<_>, RustBackendError>>()?;
        Ok(LibraryFiles {
            modules,
            types: shared.then(|| format!("export {{}}\n\n{types}")),
        })
    }
}

fn mentions_word(text: &str, word: &str) -> bool {
    text.split(|character: char| {
        character != '$' && !seseragi_syntax::unicode::is_xid_continue(character)
    })
    .any(|found| found == word)
}

impl HostInterface {
    fn library_javascript(&self, erased_newtypes: bool) -> Result<String, RustBackendError> {
        let types = self.declared_types();
        let shapes = Shapes {
            names: types
                .iter()
                .enumerate()
                .map(|(index, ty)| (ty.name.as_str(), index))
                .collect(),
            erased_newtypes,
        };
        let mut imports = BTreeSet::new();
        let mut body = String::new();
        for (index, ty) in types.iter().enumerate() {
            body.push_str(&shapes.definition(index, ty)?);
        }
        let mut exports = Vec::new();
        for (index, function) in self.functions.iter().enumerate() {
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
            let applied = if names.is_empty() {
                "(undefined)".to_owned()
            } else {
                names.iter().map(|name| format!("({name})")).collect()
            };
            let (wrapper, failure) = if !function.effect {
                ("libraryFunction", String::new())
            } else if is_never(&function.failure) {
                ("libraryEffect", "  failure: null,\n".to_owned())
            } else {
                (
                    "libraryEffect",
                    format!("  failure: {},\n", shapes.shape(&function.failure, &scope)?),
                )
            };
            imports.insert(wrapper);
            body.push_str(&format!(
                "const export{index} = {wrapper}({{\n  name: {},\n  parameters: [{parameters}],\n{failure}  success: {},\n  call: ({}) => application[{}]{applied},\n}})\n",
                quoted(&function.name),
                shapes.shape(&function.success, &scope)?,
                names.join(", "),
                quoted(&seseragi_lowering::typescript_export_name(&function.name)),
            ));
            // A local name could be one of the names above or reserved.
            exports.push(format!("export{index} as {}", export_name(&function.name)));
        }
        let mut output = String::new();
        if !imports.is_empty() {
            output.push_str(&format!(
                "import {{ {} }} from \"@seseragi/runtime/host-library\"\nimport * as application from {}\n\n",
                imports.into_iter().collect::<Vec<_>>().join(", "),
                quoted(APPLICATION),
            ));
        }
        output.push_str(&body);
        output.push_str(&format!("export {{ {} }}\n", exports.join(", ")));
        Ok(output)
    }
}

/// An apostrophe is part of a source name but not of a JavaScript one.
fn export_name(name: &str) -> String {
    if name.contains('\'') {
        quoted(name)
    } else {
        name.to_owned()
    }
}

fn is_never(ty: &HostType) -> bool {
    matches!(ty, HostType::Named { name, .. } if name == "std/prelude::Never")
}

impl Writer<'_> {
    fn library_function(&mut self, function: &HostFunction) -> Result<String, String> {
        let scope = self.scope(&function.type_parameters)?;
        if let Some(parameter) = function.type_parameters.iter().find(|parameter| {
            !function
                .parameters
                .iter()
                .any(|argument| mentions(&argument.ty, &parameter.name))
        }) {
            return Err(format!(
                "TypeScript cannot infer the type parameter `{}` from the arguments",
                parameter.name
            ));
        }
        let parameters = function
            .parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let name = label(&parameter.name, index);
                let name = if seseragi_lowering::typescript_export_name(&name) == name {
                    name
                } else {
                    format!("argument{index}")
                };
                Ok(format!("{name}: {}", self.ty(&parameter.ty, &scope)?))
            })
            .collect::<Result<Vec<_>, String>>()?
            .join(", ");
        let success = self.ty(&function.success, &scope)?;
        let result = if !function.effect {
            success
        } else if is_never(&function.failure) {
            format!("Promise<{success}>")
        } else {
            let either = HostType::Named {
                name: "std/prelude::Either".to_owned(),
                arguments: vec![function.failure.clone(), function.success.clone()],
            };
            format!("Promise<{}>", self.ty(&either, &scope)?)
        };
        let signature = format!(
            "{}({parameters}): {result};\n",
            generics(&function.type_parameters, &scope)
        );
        let name = &function.name;
        // A reserved word cannot name a declaration, only an export.
        Ok(
            if seseragi_lowering::typescript_export_name(name) == *name {
                format!("export declare function {name}{signature}")
            } else {
                let local = format!("export_{}", identifier(name));
                format!(
                    "declare function {local}{signature}export {{ {local} as {} }};\n",
                    export_name(name)
                )
            },
        )
    }

    fn exported_types(&self) -> Vec<String> {
        let mut names = self
            .names
            .values()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        if self.uses_list {
            names.push("HostList".to_owned());
        }
        if self.uses_decimal {
            names.push("HostDecimal".to_owned());
        }
        names.sort();
        names
    }
}
