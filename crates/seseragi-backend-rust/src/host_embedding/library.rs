//! The public functions of a package built as a library (spec 7.12, 7.14):
//! one wrapper module and one declaration file for each exported module.

use super::dictionary::{
    all_methods, reached, Dictionaries, Dictionary, DictionaryUse, TraitSetting,
};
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
    dictionaries: Vec<Dictionary>,
}

#[derive(Clone, Debug)]
struct LibraryModule {
    /// The logical identity, for diagnostics.
    module: String,
    functions: Vec<LibraryFunction>,
}

/// A function with the dictionaries that come before its arguments.
#[derive(Clone, Debug)]
struct LibraryFunction {
    function: HostFunction,
    dictionaries: Vec<DictionaryUse>,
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
/// `constraint` gives the source of the n-th trait constraint of a function,
/// by module and function name, because the Core IR does not keep it.
pub fn library(
    modules: &[&CoreModule],
    exported: &[&str],
    constraint: &dyn Fn(&str, &str, usize) -> Option<crate::SourceSpan>,
    settings: &[TraitSetting],
) -> Result<Library, RustBackendError> {
    let mut dictionaries = Dictionaries::new(settings);
    dictionaries.check(modules)?;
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
                    exported_function(
                        &mut reader,
                        &mut dictionaries,
                        constraint,
                        name,
                        owner,
                        function,
                    )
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
        dictionaries: dictionaries.used,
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
    dictionaries: &mut Dictionaries<'_>,
    constraint: &dyn Fn(&str, &str, usize) -> Option<crate::SourceSpan>,
    name: &str,
    module: &CoreModule,
    function: &CoreFunction,
) -> Result<LibraryFunction, RustBackendError> {
    let declared = function
        .symbol
        .strip_prefix(&module.module)
        .and_then(|name| name.strip_prefix("::"))
        .unwrap_or(&function.symbol);
    let uses = function
        .constraints
        .iter()
        .enumerate()
        .map(|(index, needed)| {
            dictionaries
                .constraint(reader, needed, &function.type_parameters)
                .map_err(|reason| {
                    let origin = constraint(&module.module, declared, index);
                    unsupported(
                        module,
                        origin.as_ref().unwrap_or(&function.origin),
                        name,
                        &reason,
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let function = reader.function(
        module,
        &HostExportSelection {
            name: name.to_owned(),
            function: declared.to_owned(),
            binding: None,
        },
        true,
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
    Ok(LibraryFunction {
        function,
        dictionaries: uses,
    })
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
        // One numbering of the types for all files.
        let all = self.interface(&self.modules);
        let declared = all.declared_types();
        let mut writer = Writer::new(&declared, &[]);
        writer.short_arrays = true;
        writer.dictionaries = self
            .dictionaries
            .iter()
            .map(|dictionary| dictionary.name.clone())
            .collect();
        for dictionary in &self.dictionaries {
            if writer
                .names
                .values()
                .any(|(name, _)| *name == dictionary.name)
            {
                return Err(coded(
                    SELECTION_ERROR,
                    format!(
                        "[tool.typescript-abi.traits] the name {} is also a type of the package",
                        quoted(&dictionary.name)
                    ),
                ));
            }
        }
        let mut functions = Vec::new();
        let mut dictionary_types = BTreeMap::new();
        for module in &self.modules {
            let mut output = String::new();
            for exported in &module.functions {
                let function = &exported.function;
                let error = |reason: String| {
                    declaration_error(&module.module, &function.origin, &function.name, &reason)
                };
                for dictionary in exported
                    .dictionaries
                    .iter()
                    .flat_map(|used| self.with_parents(&used.identity))
                {
                    if !dictionary_types.contains_key(&dictionary.name) {
                        let written = writer.dictionary(dictionary, &self.dictionaries).map_err(
                            |reason| error(format!("in `{}`, {reason}", dictionary.name)),
                        )?;
                        dictionary_types.insert(dictionary.name.clone(), written);
                    }
                }
                output.push_str(
                    &writer
                        .library_function(function, &exported.dictionaries, &self.dictionaries)
                        .map_err(error)?,
                );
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
        types.extend(dictionary_types.values().map(String::as_str));
        let shared = self.modules.len() > 1 && !types.is_empty();
        let mut names = writer.exported_types();
        names.extend(dictionary_types.into_keys());
        names.sort();
        let modules = self
            .modules
            .iter()
            .zip(functions)
            .map(|(module, functions)| {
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
                    javascript: self.javascript(module, erased_newtypes)?,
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

impl Library {
    /// The functions of `modules`, and the methods of the dictionaries they
    /// take, so that the types of both are declared.
    fn interface(&self, modules: &[LibraryModule]) -> HostInterface {
        let exported = modules.iter().flat_map(|module| &module.functions);
        let mut functions = Vec::new();
        let mut seen = BTreeSet::new();
        for exported in exported {
            functions.push(exported.function.clone());
            for used in &exported.dictionaries {
                for dictionary in self.with_parents(&used.identity) {
                    if seen.insert(&dictionary.identity) {
                        functions.extend(reached(dictionary, &exported.function.origin));
                    }
                }
            }
        }
        HostInterface {
            schema: 1,
            kind: "library",
            module: String::new(),
            functions,
            types: self.types.clone(),
        }
    }

    /// A dictionary and its parents. A parent comes before its children.
    fn with_parents(&self, identity: &str) -> Vec<&Dictionary> {
        let mut found = Vec::new();
        self.collect_parents(identity, &mut found);
        found
    }

    fn collect_parents<'a>(&'a self, identity: &str, found: &mut Vec<&'a Dictionary>) {
        if found.iter().any(|known| known.identity == identity) {
            return;
        }
        if let Some(dictionary) = self.dictionaries.iter().find(|d| d.identity == identity) {
            for parent in &dictionary.parents {
                self.collect_parents(&parent.identity, found);
            }
            found.push(dictionary);
        }
    }

    /// The identity, the type name and the method names of the settings that
    /// the exported functions use.
    pub fn trait_records(&self) -> Vec<(String, String, BTreeMap<String, String>)> {
        self.dictionaries
            .iter()
            .map(|dictionary| {
                (
                    dictionary.identity.clone(),
                    dictionary.name.clone(),
                    dictionary
                        .methods
                        .iter()
                        .map(|method| (method.method.clone(), method.name.clone()))
                        .collect(),
                )
            })
            .collect()
    }

    fn javascript(
        &self,
        module: &LibraryModule,
        erased_newtypes: bool,
    ) -> Result<String, RustBackendError> {
        let interface = self.interface(std::slice::from_ref(module));
        let types = interface.declared_types();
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
        for (index, exported) in module.functions.iter().enumerate() {
            let function = &exported.function;
            let scope = shape_scope(&function.type_parameters);
            let parameters = function
                .parameters
                .iter()
                .map(|parameter| match &parameter.ty {
                    // Checked by `callbacks`.
                    HostType::Function { .. } => Ok(primitive("parameter")),
                    ty => shapes.shape(ty, &scope),
                })
                .collect::<Result<Vec<_>, _>>()?
                .join(", ");
            let mut callbacks = String::new();
            for (index, parameter) in function.parameters.iter().enumerate() {
                if !matches!(parameter.ty, HostType::Function { .. }) {
                    continue;
                }
                let (parameters, success) = uncurried(&parameter.ty);
                callbacks.push_str(&format!(
                    "    {{ index: {index}, parameters: [{}], success: {} }},\n",
                    parameters
                        .into_iter()
                        .map(|ty| shapes.shape(ty, &scope))
                        .collect::<Result<Vec<_>, _>>()?
                        .join(", "),
                    shapes.shape(success, &scope)?,
                ));
            }
            if !callbacks.is_empty() {
                callbacks = format!("  callbacks: [\n{callbacks}  ],\n");
            }
            let names = (0..function.parameters.len())
                .map(|index| format!("input{index}"))
                .collect::<Vec<_>>();
            let applied = if names.is_empty() {
                "(undefined)".to_owned()
            } else {
                names.iter().map(|name| format!("({name})")).collect()
            };
            let evidence = (0..exported.dictionaries.len())
                .map(|index| format!("dictionary{index}"))
                .collect::<Vec<_>>();
            let applied = evidence
                .iter()
                .fold(applied, |applied, name| format!("{applied}({name})"));
            let mut dictionaries = String::new();
            for used in &exported.dictionaries {
                let methods = all_methods(&self.dictionaries, &used.identity)
                    .into_iter()
                    .map(|(owner, method)| {
                        let scope = shape_scope(&owner.type_parameters);
                        Ok(format!(
                            "{{ method: {}, name: {}, parameters: [{}], success: {} }}",
                            quoted(&method.method),
                            quoted(&method.name),
                            method
                                .parameters
                                .iter()
                                .map(|ty| shapes.shape(ty, &scope))
                                .collect::<Result<Vec<_>, _>>()?
                                .join(", "),
                            shapes.shape(&method.success, &scope)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, RustBackendError>>()?;
                dictionaries.push_str(&format!("    {{ methods: [{}] }},\n", methods.join(", ")));
            }
            if !dictionaries.is_empty() {
                dictionaries = format!("  dictionaries: [\n{dictionaries}  ],\n");
            }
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
                "const export{index} = {wrapper}({{\n  name: {},\n{dictionaries}{callbacks}  parameters: [{parameters}],\n{failure}  success: {},\n  call: ({}) => application[{}]{applied},\n}})\n",
                quoted(&function.name),
                shapes.shape(&function.success, &scope)?,
                names
                    .iter()
                    .chain(&evidence)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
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

/// The parameters of a function value, side by side, and its result. A
/// function that takes only `Unit` has none.
fn uncurried(ty: &HostType) -> (Vec<&HostType>, &HostType) {
    let mut parameters = Vec::new();
    let mut result = ty;
    while let HostType::Function {
        parameter,
        result: next,
    } = result
    {
        parameters.push(parameter.as_ref());
        result = next;
    }
    if matches!(parameters.as_slice(), [HostType::Named { name, .. }] if name == "std/prelude::Unit")
    {
        parameters.clear();
    }
    (parameters, result)
}

fn is_never(ty: &HostType) -> bool {
    matches!(ty, HostType::Named { name, .. } if name == "std/prelude::Never")
}

impl Writer<'_> {
    fn library_function(
        &mut self,
        function: &HostFunction,
        uses: &[DictionaryUse],
        dictionaries: &[Dictionary],
    ) -> Result<String, String> {
        let scope = self.scope(&function.type_parameters)?;
        if let Some(parameter) = function.type_parameters.iter().find(|parameter| {
            !function
                .parameters
                .iter()
                .any(|argument| match &argument.ty {
                    // TypeScript types the parameters of `x => ...` from the
                    // type arguments, so it cannot find those in them.
                    ty @ HostType::Function { .. } => mentions(uncurried(ty).1, &parameter.name),
                    ty => mentions(ty, &parameter.name),
                })
                && !uses
                    .iter()
                    .any(|used| used.arguments.contains(&parameter.name))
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
                let ty = if matches!(parameter.ty, HostType::Function { .. }) {
                    let (parameters, success) = uncurried(&parameter.ty);
                    let parameters = parameters
                        .into_iter()
                        .enumerate()
                        .map(|(index, ty)| Ok(format!("argument{index}: {}", self.ty(ty, &scope)?)))
                        .collect::<Result<Vec<_>, String>>()?
                        .join(", ");
                    format!("({parameters}) => {}", self.ty(success, &scope)?)
                } else {
                    self.ty(&parameter.ty, &scope)?
                };
                Ok(format!("{name}: {ty}"))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut taken = parameters
            .iter()
            .filter_map(|parameter| parameter.split_once(':'))
            .map(|(name, _)| name.to_owned())
            .collect::<BTreeSet<_>>();
        let parameters = uses
            .iter()
            .map(|used| {
                let dictionary = dictionaries
                    .iter()
                    .find(|known| known.identity == used.identity)
                    .ok_or_else(|| "its dictionary is missing".to_owned())?;
                // `std/prelude::Eq`, or `<module>::trait(Size)` in a package.
                let trait_name = used
                    .identity
                    .rsplit([':', '('])
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(')');
                let mut characters = trait_name.chars();
                let name = characters
                    .next()
                    .map(|first| first.to_lowercase().chain(characters).collect::<String>())
                    .filter(|name| seseragi_lowering::typescript_export_name(name) == *name)
                    .unwrap_or_else(|| "dictionary".to_owned());
                Ok(format!(
                    "{}: {}<{}>",
                    unique(&name, &mut taken),
                    dictionary.name,
                    used.arguments
                        .iter()
                        .map(|argument| scope[argument].as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })
            .chain(parameters.iter().cloned().map(Ok))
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
