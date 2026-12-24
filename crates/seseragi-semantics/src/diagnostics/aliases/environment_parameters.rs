use super::{type_ref_span, walk_module_types, TypeAnnotationVisitor};
use crate::{ResolvedModule, SymbolId, SymbolKind, SymbolNamespace};
use seseragi_syntax::{
    ByteSpan, InterfaceExport, InterfaceType, SurfaceBlockItem, SurfaceConstraint, SurfaceDecl,
    SurfaceImplMember, SurfaceParameter, SurfaceRequirement, TypeParameter, TypeRef,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Whether the first type argument of this type is an environment.
pub(super) fn takes_environment(canonical: &str) -> bool {
    matches!(
        canonical,
        "std/prelude::Effect"
            | "std/stream::Stream"
            | "std/http::Body"
            | "std/http/multipart::Multipart"
    )
}

/// The type parameters that each declaration uses as the environment of an
/// `Effect` or a `Stream`, on its own, in `R & S`, or as the argument of
/// another declaration that does.
pub(crate) struct EnvironmentParameters {
    declarations: Vec<Declaration>,
    /// The index in `declarations` of each local symbol, by where it is named.
    named_at: BTreeMap<(usize, usize), usize>,
    imported: BTreeMap<SymbolId, BTreeSet<usize>>,
}

struct Declaration {
    /// The namespace and the name of a top-level declaration, or the whole
    /// symbol of a method.
    exported_as: Option<(&'static str, String)>,
    environments: BTreeSet<usize>,
    /// A parameter that is the argument at an index of a local declaration.
    passed_on: Vec<(usize, (usize, usize), usize)>,
}

impl EnvironmentParameters {
    pub(crate) fn collect(resolved: &ResolvedModule) -> Self {
        let mut collector = Collector::new(resolved);
        for declaration in &resolved.declarations {
            collector.declaration(declaration);
        }
        walk_module_types(&resolved.declarations, &mut collector);
        let mut parameters = collector.parameters;
        parameters.close();
        parameters
    }

    /// The indexes of the type parameters of `symbol` that are environments.
    pub(super) fn of(&self, resolved: &ResolvedModule, symbol: SymbolId) -> &BTreeSet<usize> {
        static NONE: BTreeSet<usize> = BTreeSet::new();
        if let Some(imported) = self.imported.get(&symbol) {
            return imported;
        }
        resolved
            .symbols
            .get(symbol.0 as usize)
            .and_then(|symbol| self.named_at.get(&(symbol.origin.start, symbol.origin.end)))
            .map_or(&NONE, |index| &self.declarations[*index].environments)
    }

    /// The same for the method `symbol`.
    pub(super) fn of_method(&self, resolved: &ResolvedModule, symbol: &str) -> BTreeSet<usize> {
        let local = self.declarations.iter().find(|declaration| {
            declaration
                .exported_as
                .as_ref()
                .is_some_and(|(namespace, name)| *namespace == "method" && name == symbol)
        });
        if let Some(local) = local {
            return local.environments.clone();
        }
        resolved
            .imports
            .iter()
            .find(|import| import.export.namespace == "method" && import.export.symbol == symbol)
            .and_then(|import| self.imported.get(&import.symbol))
            .cloned()
            .unwrap_or_default()
    }

    /// Records the parameters in the exports that `module` declares.
    pub(crate) fn describe(&self, module: &str, exports: &mut [InterfaceExport]) {
        let described = self
            .declarations
            .iter()
            .filter(|declaration| !declaration.environments.is_empty())
            .filter_map(|declaration| {
                let (namespace, name) = declaration.exported_as.as_ref()?;
                let symbol = match *namespace {
                    "method" => name.clone(),
                    _ => format!("{module}::{name}"),
                };
                Some(((*namespace, symbol), &declaration.environments))
            })
            .collect::<BTreeMap<_, _>>();
        for export in exports {
            // A constructor has the type parameters of its type.
            let key = match &export.constructor_of {
                Some(owner) => ("type", owner.clone()),
                None if export.namespace == "type" => ("type", export.symbol.clone()),
                None => ("value", export.symbol.clone()),
            };
            if let Some(environments) = described.get(&key) {
                export.environment_parameters = environments.iter().copied().collect();
            }
            for method in &mut export.methods {
                let symbol = format!("{}::{}", export.symbol, method.name);
                if let Some(environments) = described.get(&("method", symbol)) {
                    method.environment_parameters = environments.iter().copied().collect();
                }
            }
        }
    }

    /// Follows the parameters passed on to other declarations until nothing
    /// changes, so a type that contains itself ends too.
    fn close(&mut self) {
        loop {
            let mut found = Vec::new();
            for (index, declaration) in self.declarations.iter().enumerate() {
                for (parameter, target, argument) in &declaration.passed_on {
                    let Some(target) = self.named_at.get(target) else {
                        continue;
                    };
                    if !declaration.environments.contains(parameter)
                        && self.declarations[*target].environments.contains(argument)
                    {
                        found.push((index, *parameter));
                    }
                }
            }
            if found.is_empty() {
                return;
            }
            for (index, parameter) in found {
                self.declarations[index].environments.insert(parameter);
            }
        }
    }
}

struct Collector<'a> {
    resolved: &'a ResolvedModule,
    /// What each type name in the source refers to.
    type_targets: BTreeMap<(usize, usize), SymbolId>,
    /// The parameters and the target of each local alias, by where it is named.
    aliases: BTreeMap<(usize, usize), (&'a [TypeParameter], &'a TypeRef)>,
    merged_by_alias: RefCell<BTreeMap<SymbolId, BTreeSet<usize>>>,
    parameters: EnvironmentParameters,
}

impl<'a> Collector<'a> {
    fn new(resolved: &'a ResolvedModule) -> Self {
        Self {
            resolved,
            type_targets: resolved
                .references
                .iter()
                .filter(|reference| reference.namespace == SymbolNamespace::Type)
                .filter_map(|reference| {
                    let origin = (reference.origin.start, reference.origin.end);
                    Some((origin, reference.target?))
                })
                .collect(),
            aliases: resolved
                .declarations
                .iter()
                .filter_map(|declaration| match declaration {
                    SurfaceDecl::Alias {
                        name_span,
                        type_parameters,
                        target,
                        ..
                    } => Some((
                        (name_span.start, name_span.end),
                        (type_parameters.as_slice(), target),
                    )),
                    _ => None,
                })
                .collect(),
            merged_by_alias: RefCell::default(),
            parameters: EnvironmentParameters {
                declarations: Vec::new(),
                named_at: BTreeMap::new(),
                imported: resolved
                    .imports
                    .iter()
                    .map(|import| (import.symbol, exported_environments(&import.export)))
                    .filter(|(_, environments)| !environments.is_empty())
                    .collect(),
            },
        }
    }

    fn declaration(&mut self, declaration: &SurfaceDecl) {
        match declaration {
            SurfaceDecl::Fn {
                name,
                name_span,
                type_parameters,
                parameters,
                return_type,
                constraints,
                ..
            } => self.add(
                Some(("value", name)),
                &[*name_span],
                type_parameters,
                signature_types(parameters, Some(return_type), constraints),
            ),
            SurfaceDecl::EffectFn {
                name,
                name_span,
                type_parameters,
                parameters,
                return_type,
                requirements,
                failure,
                constraints,
                ..
            } => self.add(
                Some(("value", name)),
                &[*name_span],
                type_parameters,
                signature_types(parameters, return_type.as_ref(), constraints)
                    .into_iter()
                    .chain(failure)
                    .chain(requirement_types(requirements))
                    .collect(),
            ),
            SurfaceDecl::Struct {
                name,
                name_span,
                type_parameters,
                fields,
                ..
            } => self.add(
                Some(("type", name)),
                &[*name_span],
                type_parameters,
                fields.iter().map(|field| &field.type_ref).collect(),
            ),
            SurfaceDecl::Newtype {
                name,
                name_span,
                type_parameters,
                representation: member,
                ..
            }
            | SurfaceDecl::Alias {
                name,
                name_span,
                type_parameters,
                target: member,
                ..
            } => self.add(
                Some(("type", name)),
                &[*name_span],
                type_parameters,
                vec![member],
            ),
            SurfaceDecl::Type {
                name,
                name_span,
                type_parameters,
                variants,
                ..
            } => {
                let names = [*name_span]
                    .into_iter()
                    .chain(variants.iter().map(|variant| variant.name_span))
                    .collect::<Vec<_>>();
                self.add(
                    Some(("type", name)),
                    &names,
                    type_parameters,
                    variants
                        .iter()
                        .filter_map(|variant| variant.payload.as_ref())
                        .collect(),
                );
            }
            SurfaceDecl::Impl {
                type_parameters,
                target,
                constraints,
                members,
                ..
            } => self.methods(type_parameters, target, constraints, members),
            _ => {}
        }
    }

    /// A method has the type parameters of its `impl` before its own.
    fn methods(
        &mut self,
        type_parameters: &[TypeParameter],
        target: &TypeRef,
        constraints: &[SurfaceConstraint],
        members: &[SurfaceImplMember],
    ) {
        let owner = self
            .type_targets
            .get(&(type_ref_span(target).start, type_ref_span(target).end))
            .and_then(|owner| self.resolved.symbols.get(owner.0 as usize))
            .and_then(|symbol| symbol.canonical.clone());
        let Some(owner) = owner else {
            return;
        };
        for member in members {
            let SurfaceImplMember::Method { method, .. } = member else {
                continue;
            };
            let parameters = [type_parameters, &method.type_parameters].concat();
            let mut types = signature_types(
                &method.parameters,
                Some(&method.return_type),
                &method.constraints,
            );
            types.extend(
                constraints
                    .iter()
                    .flat_map(|constraint| &constraint.arguments),
            );
            types.push(target);
            let symbol = format!("{owner}::{}", method.name);
            self.add(Some(("method", &symbol)), &[], &parameters, types);
        }
    }

    fn add(
        &mut self,
        exported_as: Option<(&'static str, &String)>,
        names: &[ByteSpan],
        parameters: &[TypeParameter],
        types: Vec<&TypeRef>,
    ) {
        if parameters.is_empty() {
            return;
        }
        let mut declaration = Declaration {
            exported_as: exported_as.map(|(namespace, name)| (namespace, name.clone())),
            environments: BTreeSet::new(),
            passed_on: Vec::new(),
        };
        for type_ref in types {
            self.scan(type_ref, parameters, &mut declaration);
        }
        let index = self.parameters.declarations.len();
        self.parameters.declarations.push(declaration);
        for name in names {
            self.parameters
                .named_at
                .insert((name.start, name.end), index);
        }
    }

    fn scan(
        &self,
        type_ref: &TypeRef,
        parameters: &[TypeParameter],
        declaration: &mut Declaration,
    ) {
        match type_ref {
            TypeRef::Named {
                arguments, span, ..
            } => {
                let target = self.type_targets.get(&(span.start, span.end)).copied();
                let symbol = target.and_then(|id| self.resolved.symbols.get(id.0 as usize));
                for (index, argument) in arguments.iter().enumerate() {
                    if let (Some(target), Some(symbol)) = (target, symbol) {
                        let mut passed = Vec::new();
                        self.passed_parameters(argument, parameters, &mut passed);
                        let environment = index == 0
                            && symbol.canonical.as_deref().is_some_and(takes_environment)
                            || self
                                .parameters
                                .imported
                                .get(&target)
                                .is_some_and(|imported| imported.contains(&index));
                        if environment {
                            declaration.environments.extend(passed);
                        } else {
                            let origin = (symbol.origin.start, symbol.origin.end);
                            declaration.passed_on.extend(
                                passed
                                    .into_iter()
                                    .map(|parameter| (parameter, origin, index)),
                            );
                        }
                    }
                    self.scan(argument, parameters, declaration);
                }
            }
            TypeRef::Record { fields, .. } => {
                for field in fields {
                    self.scan(&field.type_ref, parameters, declaration);
                }
            }
            TypeRef::Tuple { elements, .. } => {
                for element in elements {
                    self.scan(element, parameters, declaration);
                }
            }
            TypeRef::Function {
                parameter, result, ..
            } => {
                self.scan(parameter, parameters, declaration);
                self.scan(result, parameters, declaration);
            }
            TypeRef::RequirementMerge { operands, .. } => {
                for operand in operands {
                    self.scan(operand, parameters, declaration);
                }
            }
            TypeRef::Hole { .. } => {}
        }
    }

    /// The type parameters that the alias `target` stands for: `R` of
    /// `alias Same<R> = R`.
    fn merged_parameters(&self, target: SymbolId) -> BTreeSet<usize> {
        if let Some(merged) = self.merged_by_alias.borrow().get(&target) {
            return merged.clone();
        }
        // An alias that contains itself is an error of its own, and ends here.
        self.merged_by_alias
            .borrow_mut()
            .insert(target, BTreeSet::new());
        let mut merged = BTreeSet::new();
        let origin = self
            .resolved
            .symbols
            .get(target.0 as usize)
            .map(|symbol| (symbol.origin.start, symbol.origin.end));
        if let Some(import) = self
            .resolved
            .imports
            .iter()
            .find(|import| import.symbol == target)
        {
            if import.export.declaration_kind.as_deref() == Some("alias") {
                if let Some(representation) = &import.export.representation {
                    merged_interface_parameters(
                        representation,
                        &import.export.scheme.type_parameters,
                        &mut merged,
                    );
                }
            }
        } else if let Some((parameters, target)) =
            origin.and_then(|origin| self.aliases.get(&origin))
        {
            let mut passed = Vec::new();
            self.passed_parameters(target, parameters, &mut passed);
            merged.extend(passed);
        }
        self.merged_by_alias
            .borrow_mut()
            .insert(target, merged.clone());
        merged
    }

    /// The parameters that `argument` is, on its own, in `R & S`, or through an
    /// alias.
    fn passed_parameters(
        &self,
        argument: &TypeRef,
        parameters: &[TypeParameter],
        passed: &mut Vec<usize>,
    ) {
        match argument {
            TypeRef::Named {
                name,
                arguments,
                span,
            } if arguments.is_empty() => {
                let is_parameter = self
                    .type_targets
                    .get(&(span.start, span.end))
                    .and_then(|target| self.resolved.symbols.get(target.0 as usize))
                    .is_some_and(|symbol| symbol.kind == SymbolKind::TypeParameter);
                if is_parameter {
                    passed.extend(parameters.iter().position(|p| p.name == *name));
                }
            }
            TypeRef::RequirementMerge { operands, .. } => {
                for operand in operands {
                    self.passed_parameters(operand, parameters, passed);
                }
            }
            TypeRef::Named {
                arguments, span, ..
            } => {
                let Some(target) = self.type_targets.get(&(span.start, span.end)) else {
                    return;
                };
                for index in self.merged_parameters(*target) {
                    if let Some(argument) = arguments.get(index) {
                        self.passed_parameters(argument, parameters, passed);
                    }
                }
            }
            _ => {}
        }
    }
}

impl TypeAnnotationVisitor for Collector<'_> {
    fn visit_block_function(&mut self, function: &SurfaceBlockItem) {
        if let SurfaceBlockItem::Function {
            name_span,
            type_parameters,
            parameters,
            return_type,
            constraints,
            effect,
            ..
        } = function
        {
            let mut types = signature_types(parameters, Some(return_type), constraints);
            if let Some(effect) = effect {
                types.extend(requirement_types(&effect.requirements));
                types.extend(&effect.failure);
            }
            self.add(None, &[*name_span], type_parameters, types);
        }
    }
}

fn signature_types<'t>(
    parameters: &'t [SurfaceParameter],
    return_type: Option<&'t TypeRef>,
    constraints: &'t [SurfaceConstraint],
) -> Vec<&'t TypeRef> {
    parameters
        .iter()
        .map(|parameter| &parameter.type_ref)
        .chain(return_type)
        .chain(
            constraints
                .iter()
                .flat_map(|constraint| &constraint.arguments),
        )
        .collect()
}

fn requirement_types(requirements: &[SurfaceRequirement]) -> impl Iterator<Item = &TypeRef> {
    requirements
        .iter()
        .flat_map(|requirement| match requirement {
            SurfaceRequirement::Shorthand { arguments, .. } => arguments.as_slice(),
            SurfaceRequirement::Field { type_ref, .. } => std::slice::from_ref(type_ref),
        })
}

/// The environments that the interface records, and the ones in the signature
/// of a standard library function, whose interface is not made from source.
fn exported_environments(export: &InterfaceExport) -> BTreeSet<usize> {
    let mut environments = export
        .environment_parameters
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    if matches!(export.namespace.as_str(), "value" | "method") && export.symbol.starts_with("std/")
    {
        scan_standard_type(
            &export.scheme.type_ref,
            &export.scheme.type_parameters,
            &mut environments,
        );
    }
    environments
}

fn scan_standard_type(
    type_ref: &InterfaceType,
    parameters: &[TypeParameter],
    environments: &mut BTreeSet<usize>,
) {
    let mut within = |types: &[InterfaceType]| {
        for type_ref in types {
            scan_standard_type(type_ref, parameters, environments);
        }
    };
    match type_ref {
        InterfaceType::Named { name, arguments }
        | InterfaceType::ExternalNamed {
            name, arguments, ..
        }
        | InterfaceType::Apply {
            constructor: name,
            arguments,
        } => {
            within(arguments);
            if matches!(name.as_str(), "Effect" | "Stream" | "Body" | "Multipart") {
                if let Some(environment) = arguments.first() {
                    merged_interface_parameters(environment, parameters, environments);
                }
            }
        }
        InterfaceType::Function { parameter, result } => {
            scan_standard_type(parameter, parameters, environments);
            scan_standard_type(result, parameters, environments);
        }
        InterfaceType::Record { fields, .. } => {
            for field in fields {
                scan_standard_type(&field.type_ref, parameters, environments);
            }
        }
        InterfaceType::Tuple { elements } => within(elements),
        InterfaceType::RequirementMerge { operands } => within(operands),
        InterfaceType::TypeFunction { body, .. } => {
            scan_standard_type(body, parameters, environments);
        }
        InterfaceType::TypeFunctionParameter { .. }
        | InterfaceType::Hole
        | InterfaceType::TypeConstructor { .. } => {}
    }
}

/// The parameters that `environment` is, on its own or in `R & S`.
fn merged_interface_parameters(
    environment: &InterfaceType,
    parameters: &[TypeParameter],
    environments: &mut BTreeSet<usize>,
) {
    match environment {
        InterfaceType::Named { name, arguments } if arguments.is_empty() => {
            environments.extend(parameters.iter().position(|p| p.name == *name));
        }
        InterfaceType::RequirementMerge { operands } => {
            for operand in operands {
                merged_interface_parameters(operand, parameters, environments);
            }
        }
        _ => {}
    }
}
