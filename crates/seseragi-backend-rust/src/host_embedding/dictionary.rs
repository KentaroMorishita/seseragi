//! Trait dictionaries a TypeScript caller passes (spec 7.14): the settings of
//! `[tool.typescript-abi.traits]` and the types and shapes they give.

use super::*;
use seseragi_lowering::{CoreInstanceConstraint, CoreTraitMethodDeclaration, CoreTraitSupertraits};

/// One table of `[tool.typescript-abi.traits]`.
#[derive(Clone, Debug)]
pub struct TraitSetting {
    /// The key as the manifest writes it, for messages.
    pub key: String,
    /// The trait the key names.
    pub identity: String,
    /// The TypeScript name of the dictionary type.
    pub name: String,
    /// TypeScript names by method.
    pub methods: BTreeMap<String, String>,
}

/// The trait of a constraint, with the function's type parameters in the
/// order of the trait's.
#[derive(Clone, Debug)]
pub(super) struct DictionaryUse {
    pub identity: String,
    pub arguments: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct Dictionary {
    pub identity: String,
    pub name: String,
    pub type_parameters: Vec<HostTypeParameter>,
    pub methods: Vec<DictionaryMethod>,
    pub parents: Vec<DictionaryUse>,
}

#[derive(Clone, Debug)]
pub(super) struct DictionaryMethod {
    pub method: String,
    pub name: String,
    pub parameters: Vec<HostType>,
    pub success: HostType,
}

pub(super) struct Dictionaries<'a> {
    settings: &'a [TraitSetting],
    standard: (Vec<CoreTraitMethodDeclaration>, Vec<CoreTraitSupertraits>),
    pub used: Vec<Dictionary>,
}

/// The error of a wrong setting, which has no place in a source file.
fn setting_error(setting: &TraitSetting, message: &str) -> RustBackendError {
    coded(
        SELECTION_ERROR,
        format!(
            "[tool.typescript-abi.traits.{}] {message}",
            quoted(&setting.key)
        ),
    )
}

/// A name that TypeScript accepts for a type without quoting.
fn type_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters.next().is_some_and(|first| {
        first == '_' || first == '$' || seseragi_syntax::unicode::is_xid_start(first)
    }) && characters.all(|next| next == '$' || seseragi_syntax::unicode::is_xid_continue(next))
        && seseragi_lowering::typescript_export_name(name) == name
        && !RESERVED.contains(&name)
        && !matches!(
            name,
            "any"
                | "unknown"
                | "never"
                | "number"
                | "string"
                | "boolean"
                | "bigint"
                | "symbol"
                | "object"
                | "undefined"
                | "interface"
                | "type"
        )
}

impl<'a> Dictionaries<'a> {
    pub fn new(settings: &'a [TraitSetting]) -> Self {
        Self {
            settings,
            standard: seseragi_lowering::standard_trait_declarations(),
            used: Vec::new(),
        }
    }

    /// Checks each setting by itself, used or not, so that a misspelled one
    /// does not look unused.
    pub fn check(&self, modules: &[&CoreModule]) -> Result<(), RustBackendError> {
        for (index, setting) in self.settings.iter().enumerate() {
            if let Some(same) = self.settings[..index]
                .iter()
                .find(|other| other.identity == setting.identity)
            {
                return Err(setting_error(
                    setting,
                    &format!("names the same trait as {}", quoted(&same.key)),
                ));
            }
            if !type_name(&setting.name) {
                return Err(setting_error(
                    setting,
                    &format!(
                        "{} is not a name for a TypeScript type",
                        quoted(&setting.name)
                    ),
                ));
            }
            if self.settings[..index]
                .iter()
                .any(|other| other.name == setting.name)
            {
                return Err(setting_error(
                    setting,
                    &format!("the name {} is already used", quoted(&setting.name)),
                ));
            }
            let methods = self.methods(modules, &setting.identity);
            if let Some(unknown) = setting
                .methods
                .keys()
                .find(|name| !methods.iter().any(|method| method.method == **name))
            {
                return Err(setting_error(
                    setting,
                    &format!("the trait has no method `{unknown}`"),
                ));
            }
            if let Some(missing) = methods
                .iter()
                .find(|method| !setting.methods.contains_key(&method.method))
            {
                return Err(setting_error(
                    setting,
                    &format!("methods has no name for `{}`", missing.method),
                ));
            }
            // The settings of the parents are joined into the same object.
            let mut names = BTreeMap::new();
            for identity in self.ancestors(modules, &setting.identity) {
                let Some(owner) = self.setting(&identity) else {
                    continue;
                };
                for (method, name) in &owner.methods {
                    if let Some(other) = names.insert(name, method) {
                        return Err(setting_error(
                            setting,
                            &format!("`{other}` and `{method}` are both named {}", quoted(name)),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn setting(&self, identity: &str) -> Option<&'a TraitSetting> {
        self.settings
            .iter()
            .find(|setting| setting.identity == identity)
    }

    fn methods(&self, modules: &[&CoreModule], identity: &str) -> Vec<CoreTraitMethodDeclaration> {
        modules
            .iter()
            .flat_map(|module| &module.trait_methods)
            .chain(&self.standard.0)
            .filter(|method| method.trait_identity == identity)
            .cloned()
            .collect()
    }

    fn parents(&self, modules: &[&CoreModule], identity: &str) -> Option<CoreTraitSupertraits> {
        modules
            .iter()
            .flat_map(|module| &module.trait_supertraits)
            .chain(&self.standard.1)
            .find(|declaration| declaration.trait_identity == identity)
            .cloned()
    }

    /// The trait and everything above it, each once.
    fn ancestors(&self, modules: &[&CoreModule], identity: &str) -> Vec<String> {
        let mut found = vec![identity.to_owned()];
        let mut next = 0;
        while next < found.len() {
            for parent in self
                .parents(modules, &found[next])
                .into_iter()
                .flat_map(|declaration| declaration.supertraits)
                .filter_map(|parent| parent.trait_identity)
            {
                if !found.contains(&parent) {
                    found.push(parent);
                }
            }
            next += 1;
        }
        found
    }

    /// Reads the trait of a constraint. The error is the reason the function
    /// that has the constraint cannot be exported.
    pub fn constraint(
        &mut self,
        reader: &mut Reader<'_>,
        constraint: &CoreInstanceConstraint,
        type_parameters: &[seseragi_syntax::TypeParameter],
    ) -> Result<DictionaryUse, String> {
        let name = &constraint.name;
        let identity = constraint
            .trait_identity
            .as_deref()
            .ok_or_else(|| format!("the trait `{name}` is unknown"))?;
        let arguments = constraint
            .arguments
            .iter()
            .map(|argument| match argument {
                CoreType::Named { name, arguments }
                    if arguments.is_empty()
                        && type_parameters
                            .iter()
                            .any(|parameter| parameter.name == *name && parameter.arity == 0) =>
                {
                    Ok(name.clone())
                }
                _ => Err(format!(
                    "a constraint on `{name}` must name the function's type parameters"
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.add(reader, identity, name)?;
        Ok(DictionaryUse {
            identity: identity.to_owned(),
            arguments,
        })
    }

    fn add(&mut self, reader: &mut Reader<'_>, identity: &str, name: &str) -> Result<(), String> {
        if self.used.iter().any(|known| known.identity == identity) {
            return Ok(());
        }
        let setting = self.setting(identity).ok_or_else(|| {
            format!(
                "it needs the trait `{name}`, and [tool.typescript-abi.traits] has no setting for it"
            )
        })?;
        let mut parents = Vec::new();
        if let Some(declaration) = self.parents(reader.modules, identity) {
            for parent in declaration.supertraits {
                let parent_identity = parent
                    .trait_identity
                    .ok_or_else(|| format!("the trait `{}` is unknown", parent.name))?;
                self.add(reader, &parent_identity, &parent.name)?;
                let arguments = parent
                    .arguments
                    .iter()
                    .map(|argument| match argument {
                        CoreType::Named { name, arguments }
                            if arguments.is_empty()
                                && declaration
                                    .trait_parameters
                                    .iter()
                                    .any(|parameter| parameter.name == *name) =>
                        {
                            Ok(name.clone())
                        }
                        _ => Err(format!(
                            "the parent `{}` of `{name}` must name the trait's type parameters",
                            parent.name
                        )),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                parents.push(DictionaryUse {
                    identity: parent_identity,
                    arguments,
                });
            }
        }
        let mut type_parameters = Vec::new();
        let mut methods = Vec::new();
        for method in self.methods(reader.modules, identity) {
            type_parameters = host_type_parameters(&method.trait_parameters);
            if type_parameters.iter().any(|parameter| parameter.arity != 0) {
                return Err(format!("the trait `{name}` takes a type constructor"));
            }
            if !method.signature.type_parameters.is_empty() || !method.constraints.is_empty() {
                return Err(format!(
                    "the method `{}` of `{name}` has its own type parameters or constraints",
                    method.method
                ));
            }
            if returns_effect(&method.signature.result) {
                return Err(format!(
                    "the method `{}` of `{name}` returns an Effect",
                    method.method
                ));
            }
            methods.push(self.method(reader, setting, &method).ok_or_else(|| {
                format!(
                    "the checked type of the method `{}` of `{name}` is unavailable",
                    method.method
                )
            })?);
        }
        if type_parameters.is_empty() {
            // A trait without methods still has the parameters its parents use.
            type_parameters = self
                .parents(reader.modules, identity)
                .map(|declaration| host_type_parameters(&declaration.trait_parameters))
                .unwrap_or_default();
        }
        self.used.push(Dictionary {
            identity: identity.to_owned(),
            name: setting.name.clone(),
            type_parameters,
            methods,
            parents,
        });
        Ok(())
    }

    fn method(
        &self,
        reader: &mut Reader<'_>,
        setting: &TraitSetting,
        method: &CoreTraitMethodDeclaration,
    ) -> Option<DictionaryMethod> {
        // The type is written with the names of the module that declares it.
        let owner = reader
            .modules
            .iter()
            .find(|module| {
                module
                    .trait_methods
                    .iter()
                    .any(|own| own.trait_identity == method.trait_identity)
            })
            .map(|module| (*module).clone())
            .unwrap_or_else(|| project::empty_module("std/prelude"));
        let substitutions = placeholders(&method.trait_parameters);
        let mut read =
            |ty: &CoreType| reader.read(emit::canonical_declared_type(&owner, ty, &substitutions)?);
        let mut parameters = method
            .signature
            .parameters
            .iter()
            .map(&mut read)
            .collect::<Option<Vec<_>>>()?;
        if matches!(parameters.as_slice(), [HostType::Named { name, .. }] if name == "std/prelude::Unit")
        {
            parameters.clear();
        }
        Some(DictionaryMethod {
            method: method.method.clone(),
            name: setting.methods.get(&method.method)?.clone(),
            parameters,
            success: read(&method.signature.result)?,
        })
    }
}

fn returns_effect(ty: &CoreType) -> bool {
    match ty {
        CoreType::Named { name, .. } => name == "Effect" || name == "std/prelude::Effect",
        CoreType::ExternalNamed { canonical, .. } => canonical == "std/prelude::Effect",
        _ => false,
    }
}

/// The methods of a dictionary and of its parents, each trait once.
pub(super) fn all_methods<'a>(
    dictionaries: &'a [Dictionary],
    identity: &str,
) -> Vec<(&'a Dictionary, &'a DictionaryMethod)> {
    let mut pending = vec![identity.to_owned()];
    let mut seen = BTreeSet::new();
    let mut methods = Vec::new();
    while let Some(identity) = pending.pop() {
        if !seen.insert(identity.clone()) {
            continue;
        }
        let Some(dictionary) = dictionaries.iter().find(|d| d.identity == identity) else {
            continue;
        };
        methods.extend(dictionary.methods.iter().map(|method| (dictionary, method)));
        pending.extend(
            dictionary
                .parents
                .iter()
                .map(|parent| parent.identity.clone()),
        );
    }
    methods
}

/// Stands for a dictionary's methods where the types a function refers to
/// are collected.
pub(super) fn reached(dictionary: &Dictionary, origin: &crate::SourceSpan) -> Vec<HostFunction> {
    let nothing = HostType::Record {
        closed: true,
        fields: Vec::new(),
    };
    dictionary
        .methods
        .iter()
        .map(|method| HostFunction {
            name: method.name.clone(),
            function: method.method.clone(),
            type_parameters: dictionary.type_parameters.clone(),
            parameters: method
                .parameters
                .iter()
                .map(|ty| HostParameter {
                    name: String::new(),
                    ty: ty.clone(),
                })
                .collect(),
            effect: false,
            environment: nothing.clone(),
            failure: nothing.clone(),
            success: method.success.clone(),
            origin: origin.clone(),
        })
        .collect()
}

impl Writer<'_> {
    pub(super) fn dictionary(
        &mut self,
        dictionary: &Dictionary,
        dictionaries: &[Dictionary],
    ) -> Result<String, String> {
        let scope = self.scope(&dictionary.type_parameters)?;
        let mut parts = Vec::new();
        for parent in &dictionary.parents {
            let name = dictionaries
                .iter()
                .find(|known| known.identity == parent.identity)
                .map_or("never", |known| known.name.as_str());
            let arguments = parent
                .arguments
                .iter()
                .map(|argument| scope[argument].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            parts.push(format!("{name}<{arguments}>"));
        }
        let members = dictionary
            .methods
            .iter()
            .map(|method| {
                let parameters = method
                    .parameters
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| Ok(format!("argument{index}: {}", self.ty(ty, &scope)?)))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(", ");
                Ok(format!(
                    "readonly {}: ({parameters}) => {}",
                    if type_name(&method.name) {
                        method.name.clone()
                    } else {
                        quoted(&method.name)
                    },
                    self.ty(&method.success, &scope)?
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        if !members.is_empty() || parts.is_empty() {
            parts.push(format!("{{ {} }}", members.join("; ")));
        }
        Ok(format!(
            "export type {}{} = {}\n\n",
            dictionary.name,
            generics(&dictionary.type_parameters, &scope),
            parts.join(" & ")
        ))
    }
}
