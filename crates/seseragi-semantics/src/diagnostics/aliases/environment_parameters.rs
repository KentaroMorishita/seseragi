use super::{walk_module_types, TypeAnnotationVisitor};
use crate::{ResolvedModule, SymbolId, SymbolKind, SymbolNamespace};
use seseragi_syntax::{
    ByteSpan, InterfaceExport, InterfaceType, SurfaceBlockItem, SurfaceDecl, SurfaceParameter,
    TypeParameter, TypeRef,
};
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
    /// The namespace and the name of a top-level declaration.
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

    /// Records the parameters in the exports that `module` declares.
    pub(crate) fn describe(&self, module: &str, exports: &mut [InterfaceExport]) {
        let described = self
            .declarations
            .iter()
            .filter(|declaration| !declaration.environments.is_empty())
            .filter_map(|declaration| {
                let (namespace, name) = declaration.exported_as.as_ref()?;
                Some((
                    (*namespace, format!("{module}::{name}")),
                    &declaration.environments,
                ))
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
                ..
            } => self.add(
                Some(("value", name)),
                &[*name_span],
                type_parameters,
                signature_types(parameters, Some(return_type)),
            ),
            SurfaceDecl::EffectFn {
                name,
                name_span,
                type_parameters,
                parameters,
                return_type,
                failure,
                ..
            } => self.add(
                Some(("value", name)),
                &[*name_span],
                type_parameters,
                signature_types(parameters, return_type.as_ref())
                    .into_iter()
                    .chain(failure)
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
            _ => {}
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

    /// The parameters that `argument` is, on its own or in `R & S`.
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
            ..
        } = function
        {
            self.add(
                None,
                &[*name_span],
                type_parameters,
                signature_types(parameters, Some(return_type)),
            );
        }
    }
}

fn signature_types<'t>(
    parameters: &'t [SurfaceParameter],
    return_type: Option<&'t TypeRef>,
) -> Vec<&'t TypeRef> {
    parameters
        .iter()
        .map(|parameter| &parameter.type_ref)
        .chain(return_type)
        .collect()
}

/// The environments that the interface records, and the ones in the signature
/// of a standard library function, whose interface is not made from source.
fn exported_environments(export: &InterfaceExport) -> BTreeSet<usize> {
    let mut environments = export
        .environment_parameters
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    if export.namespace == "value" && export.symbol.starts_with("std/") {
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
                    standard_environment(environment, parameters, environments);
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

fn standard_environment(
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
                standard_environment(operand, parameters, environments);
            }
        }
        _ => {}
    }
}
