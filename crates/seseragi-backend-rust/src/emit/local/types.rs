use super::*;

/// A type argument with a written `_` in its last slots, after at least one
/// written argument, is a partly applied constructor: `Effect<R, E, _>` in
/// `MaybeT<Effect<R, E, _>, A>` is `Effect<R, E>`. Only argument positions
/// are read this way, and a type with only holes, such as `Array<_>`, keeps
/// them.
pub(in crate::emit) fn partly_applied(argument: &CoreType) -> CoreType {
    let strip = |arguments: &[CoreType]| {
        let holes = arguments
            .iter()
            .rev()
            .take_while(|argument| matches!(argument, CoreType::Hole))
            .count();
        let written = if holes == arguments.len() {
            arguments.len()
        } else {
            arguments.len() - holes
        };
        arguments[..written].to_vec()
    };
    match argument {
        CoreType::Named { name, arguments } => CoreType::Named {
            name: name.clone(),
            arguments: strip(arguments),
        },
        CoreType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => CoreType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: strip(arguments),
        },
        other => other.clone(),
    }
}

/// The constructor an instance head names: `Either<E, _>` is `Either<E>` and
/// `Box<_>` is `Box`. The head always stands for a constructor, so unlike
/// `partly_applied` no hole stays when the arguments are only holes.
pub(in crate::emit) fn instance_constructor(head: &CoreType) -> CoreType {
    let mut constructor = head.clone();
    if let CoreType::Named { arguments, .. } | CoreType::ExternalNamed { arguments, .. } =
        &mut constructor
    {
        while matches!(arguments.last(), Some(CoreType::Hole)) {
            arguments.pop();
        }
    }
    constructor
}

/// The type given to a parameter that takes `arity` arguments. A parameter such
/// as `F<_>` is given a constructor, so its trailing holes are arguments it
/// still takes. Any other parameter is given a whole type, where a hole is a
/// type that nothing decided.
pub(in crate::emit) fn parameter_type(arity: u32, actual: &CoreType) -> CoreType {
    if arity > 0 {
        instance_constructor(actual)
    } else {
        actual.clone()
    }
}

/// Writes a partly applied constructor the same way in a declared constraint
/// and in the selected one: a trailing argument that each side leaves out or
/// writes as `_` goes. A hole against a written argument is a type that nothing
/// decided, as in `Array<_>`, and stays. So does one given to a type variable
/// that stands for a whole type.
pub(in crate::emit) fn aligned_constructors(
    declared: &CoreType,
    selected: &CoreType,
    variables: &BTreeMap<String, u32>,
) -> (CoreType, CoreType) {
    let (mut declared, mut selected) = (declared.clone(), selected.clone());
    if matches!(&declared, CoreType::Named { name, .. } if variables.get(name) == Some(&0)) {
        return (declared, selected);
    }
    if let (
        CoreType::Named {
            arguments: left, ..
        }
        | CoreType::ExternalNamed {
            arguments: left, ..
        },
        CoreType::Named {
            arguments: right, ..
        }
        | CoreType::ExternalNamed {
            arguments: right, ..
        },
    ) = (&mut declared, &mut selected)
    {
        let open = |arguments: &[CoreType], index: usize| {
            arguments
                .get(index)
                .is_none_or(|argument| matches!(argument, CoreType::Hole))
        };
        let mut written = left.len().max(right.len());
        while written > 0 && open(left, written - 1) && open(right, written - 1) {
            written -= 1;
        }
        left.truncate(written);
        right.truncate(written);
    }
    (declared, selected)
}

fn nominal_parts(ty: &CoreType) -> Option<(CoreType, Vec<CoreType>)> {
    match ty {
        CoreType::Named { name, arguments } => Some((
            CoreType::Named {
                name: name.clone(),
                arguments: vec![],
            },
            arguments.iter().map(partly_applied).collect(),
        )),
        CoreType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => Some((
            CoreType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: vec![],
            },
            arguments.iter().map(partly_applied).collect(),
        )),
        _ => None,
    }
}

pub(in crate::emit) fn argument_type(expr: &CoreExpr) -> Option<CoreType> {
    let primitive = match expr {
        CoreExpr::Unit { .. } => "Unit",
        CoreExpr::Integer { .. } => "Int",
        CoreExpr::Float64 { .. } => "Float",
        CoreExpr::Boolean { .. } => "Bool",
        CoreExpr::String { .. } | CoreExpr::Template { .. } => "String",
        CoreExpr::Char { .. } => "Char",
        CoreExpr::Variable { type_ref, .. }
        | CoreExpr::Call { type_ref, .. }
        | CoreExpr::Lambda { type_ref, .. }
        | CoreExpr::Tuple { type_ref, .. }
        | CoreExpr::Array { type_ref, .. }
        | CoreExpr::List { type_ref, .. }
        | CoreExpr::Record { type_ref, .. }
        | CoreExpr::FieldAccess { type_ref, .. }
        | CoreExpr::OptionalFieldAccess { type_ref, .. }
        | CoreExpr::ArrayComprehension { type_ref, .. }
        | CoreExpr::ListComprehension { type_ref, .. }
        | CoreExpr::If { type_ref, .. }
        | CoreExpr::Decision { type_ref, .. }
        | CoreExpr::Unary { type_ref, .. }
        | CoreExpr::Binary { type_ref, .. }
        | CoreExpr::MonadDo { type_ref, .. } => return Some(type_ref.clone()),
        CoreExpr::Sequence {
            statements, result, ..
        } => return effect_block_type(statements, result).or_else(|| argument_type(result)),
        CoreExpr::EffectOperation {
            requirements,
            failure,
            success,
            ..
        }
        | CoreExpr::EffectInvoke {
            requirements,
            failure,
            success,
            ..
        } => {
            return Some(CoreType::ExternalNamed {
                name: "Effect".into(),
                canonical: "std/prelude::Effect".into(),
                arguments: vec![requirements.clone(), failure.clone(), success.clone()],
            })
        }
    };
    Some(CoreType::ExternalNamed {
        name: primitive.into(),
        canonical: format!("std/prelude::{primitive}"),
        arguments: vec![],
    })
}

// Types recorded in Core may still use the prelude's short names, such as
// `Effect` and `Never`; canonicalization resolves them later.
fn is_prelude(ty: &CoreType, short: &str) -> bool {
    match ty {
        CoreType::Named { name, .. } => {
            name == short || name.strip_prefix("std/prelude::") == Some(short)
        }
        CoreType::ExternalNamed { canonical, .. } => {
            canonical.strip_prefix("std/prelude::") == Some(short)
        }
        _ => false,
    }
}

/// The requirements, failure and success of an `Effect` type.
fn effect_parts(ty: &CoreType) -> Option<&[CoreType]> {
    match ty {
        CoreType::Named { arguments, .. } | CoreType::ExternalNamed { arguments, .. }
            if is_prelude(ty, "Effect") && arguments.len() == 3 =>
        {
            Some(arguments)
        }
        _ => None,
    }
}

fn is_never_failure(ty: &CoreType) -> bool {
    is_prelude(ty, "Never")
}

/// The rows of several requirements, merged as the checker merges them:
/// closed records become one record with the fields of all of them, and any
/// other row, such as a type variable, stays as its own operand.
fn merged_requirements(rows: Vec<CoreType>) -> CoreType {
    // Rows that are all the same stay as written.
    if rows.windows(2).all(|pair| pair[0] == pair[1]) {
        if let Some(row) = rows.first() {
            return row.clone();
        }
    }
    let mut fields = std::collections::BTreeMap::new();
    let mut other: Vec<CoreType> = Vec::new();
    let mut records = false;
    for row in rows {
        let operands = match row {
            CoreType::RequirementMerge { operands } => operands,
            row => vec![row],
        };
        for operand in operands {
            match operand {
                CoreType::Record {
                    closed: true,
                    fields: row,
                } => {
                    records = true;
                    for field in row {
                        fields.entry(field.name.clone()).or_insert(field);
                    }
                }
                operand => {
                    if !other.contains(&operand) {
                        other.push(operand);
                    }
                }
            }
        }
    }
    if records || other.is_empty() {
        other.push(CoreType::Record {
            closed: true,
            fields: fields.into_values().collect(),
        });
    }
    if other.len() == 1 {
        other.pop().unwrap()
    } else {
        CoreType::RequirementMerge { operands: other }
    }
}

/// The type of an Effect `do` block. Its requirements are those of every
/// statement and of the result, its failure is the one failure that is not
/// `Never`, and its success is the result's. Only the result's type would
/// leave out what the earlier statements need and how they fail.
fn effect_block_type(statements: &[CoreStatement], result: &CoreExpr) -> Option<CoreType> {
    let actions = statements
        .iter()
        .filter_map(|statement| match statement {
            CoreStatement::Effect { value, .. } | CoreStatement::Bind { value, .. } => Some(value),
            _ => None,
        })
        .collect::<Vec<_>>();
    if actions.is_empty() {
        return None;
    }
    let result_type = argument_type(result)?;
    let success = effect_parts(&result_type)?[2].clone();
    let mut requirements = Vec::new();
    let mut failure = None;
    for action in actions.into_iter().chain([result]) {
        let ty = argument_type(action)?;
        let parts = effect_parts(&ty)?;
        requirements.push(parts[0].clone());
        if failure.is_none() && !is_never_failure(&parts[1]) {
            failure = Some(parts[1].clone());
        }
    }
    let never = CoreType::Named {
        name: "Never".into(),
        arguments: vec![],
    };
    Some(CoreType::ExternalNamed {
        name: "Effect".into(),
        canonical: "std/prelude::Effect".into(),
        arguments: vec![
            merged_requirements(requirements),
            failure.unwrap_or(never),
            success,
        ],
    })
}

impl Backend<'_> {
    /// The type checker leaves a type that nothing constrains, such as the
    /// element of `[]` or of `maps.empty ()`, as a hole or as the callee's own
    /// type parameter name, which names no type here. No value of that type
    /// exists, so an operation whose result does not depend on it may use any
    /// type; it uses `Unit`. Only type arguments are grounded, such as the
    /// element of `Array<_>`: a hole in place of a whole parameter or result
    /// stays and is rejected. Trailing holes after a written argument also
    /// stay: they mark a partly applied constructor, as `partly_applied` reads
    /// them.
    pub(in crate::emit) fn ground_unconstrained(&self, ty: &CoreType, scope: &Scope) -> CoreType {
        self.ground_unconstrained_in(ty, scope, false)
    }

    /// Grounds `ty` as a type argument, as the payload of `Maybe<A>` is: a
    /// bare type name that names no type becomes `Unit` too.
    pub(in crate::emit) fn ground_unconstrained_in_argument(
        &self,
        ty: &CoreType,
        scope: &Scope,
    ) -> CoreType {
        self.ground_unconstrained_in(ty, scope, true)
    }

    /// The canonical form of a type that a dictionary is selected for, such as
    /// the base Monad of a transformer. It grounds what nothing fixes and
    /// reads a written `_` in the same way as the type arguments of a value,
    /// so that `Either<_>` in the constraint and in the value are equal.
    pub(in crate::emit) fn canonical_dictionary_argument(
        &self,
        ty: &CoreType,
        scope: &Scope,
    ) -> Result<CoreType> {
        let ty = partly_applied(&self.ground_unconstrained_in_argument(ty, scope));
        self.local_canonical_type(&ty, scope)
    }

    fn ground_unconstrained_in(&self, ty: &CoreType, scope: &Scope, argument: bool) -> CoreType {
        let unit = || CoreType::Named {
            name: "std/prelude::Unit".into(),
            arguments: vec![],
        };
        let ground = |arguments: &[CoreType]| {
            let holes = arguments
                .iter()
                .rev()
                .take_while(|argument| matches!(argument, CoreType::Hole))
                .count();
            let written = if holes == arguments.len() {
                arguments.len()
            } else {
                arguments.len() - holes
            };
            arguments
                .iter()
                .enumerate()
                .map(|(index, argument)| {
                    if index < written {
                        self.ground_unconstrained_in(argument, scope, true)
                    } else {
                        argument.clone()
                    }
                })
                .collect()
        };
        let recur = |ty: &CoreType| self.ground_unconstrained_in(ty, scope, argument);
        match ty {
            CoreType::Hole if argument => unit(),
            CoreType::Named { name, arguments }
                if argument && arguments.is_empty() && self.names_no_type(name, scope) =>
            {
                unit()
            }
            CoreType::Named { name, arguments } => CoreType::Named {
                name: name.clone(),
                arguments: ground(arguments),
            },
            CoreType::ExternalNamed {
                name,
                canonical,
                arguments,
            } => CoreType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: ground(arguments),
            },
            CoreType::Function { parameter, result } => CoreType::Function {
                parameter: Box::new(recur(parameter)),
                result: Box::new(recur(result)),
            },
            CoreType::Tuple { elements } => CoreType::Tuple {
                elements: elements.iter().map(recur).collect(),
            },
            CoreType::Record { closed, fields } => CoreType::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| seseragi_lowering::CoreRecordField {
                        type_ref: recur(&field.type_ref),
                        ..field.clone()
                    })
                    .collect(),
            },
            other => other.clone(),
        }
    }

    /// Whether an unqualified type name resolves to nothing: not a type
    /// parameter in scope, a prelude or imported type, nor a type this module
    /// declares.
    fn names_no_type(&self, name: &str, scope: &Scope) -> bool {
        if scope.type_parameter_arity(name).is_some() {
            return false;
        }
        let ty = CoreType::Named {
            name: name.into(),
            arguments: vec![],
        };
        let Ok(CoreType::Named {
            name: canonical, ..
        }) = self.local_canonical_type(&ty, scope)
        else {
            return false;
        };
        canonical == format!("{}::{name}", self.owner)
            && !self
                .type_names
                .contains_key(&(self.owner.to_owned(), name.to_owned()))
            && !self.module.adts.iter().any(|ty| ty.symbol == canonical)
            && !self.module.structs.iter().any(|ty| ty.symbol == canonical)
            && !self.module.aliases.iter().any(|ty| ty.symbol == canonical)
    }

    pub(in crate::emit) fn local_canonical_type(
        &self,
        ty: &CoreType,
        scope: &Scope,
    ) -> Result<CoreType> {
        let parameters = scope
            .type_parameters
            .iter()
            .map(|(name, (_, identity))| (name.clone(), identity.clone()))
            .collect();
        display::canonical_type(ty, self.owner, &parameters, self.type_names, false)
            .ok_or_else(|| "Rust backend: unproven local callable type".into())
    }

    pub(in crate::emit) fn local_constructor_arity(
        &self,
        ty: &CoreType,
        scope: &Scope,
    ) -> Option<usize> {
        if matches!(ty, CoreType::TypeFunction { .. }) {
            return self.declared_method_type_kind(ty, scope);
        }
        if let CoreType::Named { name, arguments } = ty {
            if arguments.is_empty() {
                if let Some(arity) = scope.type_parameter_arity(name) {
                    return Some(arity as usize);
                }
            }
        }
        self.declared_method_constructor_slots(ty, scope)
            .map(|slots| slots.len())
    }

    pub(in crate::emit) fn match_local_type(
        &self,
        template: &CoreType,
        actual: &CoreType,
        variables: &BTreeMap<String, u32>,
        bindings: &mut BTreeMap<String, CoreType>,
        scope: &Scope,
    ) -> Result<()> {
        if let CoreType::Named { name, arguments } = template {
            if let Some(arity) = variables.get(name) {
                if let Some(bound @ CoreType::TypeFunction { .. }) = bindings.get(name) {
                    let applied =
                        seseragi_syntax::type_functions::apply_type_function(bound, arguments)
                            .ok_or("Rust backend: unproven type-function application")?;
                    return self.match_local_type(&applied, actual, variables, bindings, scope);
                }
                if arguments.is_empty() && matches!(actual, CoreType::TypeFunction { .. }) {
                    if self.declared_method_type_kind(actual, scope) != Some(*arity as usize) {
                        return Err("Rust backend: type-function binder kind mismatch".into());
                    }
                    let actual = actual
                        .normalized_type_function()
                        .ok_or("Rust backend: unproven closed type function")?;
                    if bindings.get(name).is_some_and(|bound| bound != &actual) {
                        return Err("Rust backend: local callable type parameter mismatch".into());
                    }
                    bindings.insert(name.clone(), actual);
                    return Ok(());
                }
                let actual = if *arity == 0 && arguments.is_empty() {
                    self.local_canonical_type(actual, scope)?
                } else {
                    if arguments.len() > *arity as usize {
                        return Err(
                            "Rust backend: local constructor application arity mismatch".into()
                        );
                    }
                    let (mut constructor, actual_arguments) = nominal_parts(actual)
                        .ok_or("Rust backend: unproven local constructor parameter")?;
                    let prefix = actual_arguments
                        .len()
                        .checked_sub(arguments.len())
                        .ok_or("Rust backend: local constructor argument arity mismatch")?;
                    let kind = self
                        .local_constructor_arity(&constructor, scope)
                        .ok_or("Rust backend: unproven local constructor identity or kind")?;
                    if kind.checked_sub(prefix) != Some(*arity as usize) {
                        return Err("Rust backend: local constructor kind mismatch".into());
                    }
                    for (template, actual) in arguments.iter().zip(&actual_arguments[prefix..]) {
                        self.match_local_type(template, actual, variables, bindings, scope)?;
                    }
                    match &mut constructor {
                        CoreType::Named { arguments, .. }
                        | CoreType::ExternalNamed { arguments, .. } => {
                            *arguments = actual_arguments[..prefix].to_vec()
                        }
                        _ => unreachable!(),
                    }
                    self.local_canonical_type(&constructor, scope)?
                };
                let widened = match bindings.get(name) {
                    Some(bound) => widened_binding(bound, &actual)
                        .ok_or("Rust backend: local callable type parameter mismatch")?,
                    None => actual,
                };
                bindings.insert(name.clone(), widened);
                return Ok(());
            }
        }
        if let (Some((left, left_args)), Some((right, right_args))) =
            (nominal_parts(template), nominal_parts(actual))
        {
            if self.local_canonical_type(&left, scope)?
                == self.local_canonical_type(&right, scope)?
                && left_args.len() == right_args.len()
            {
                let widens = has_services(&self.local_canonical_type(&left, scope)?);
                for (index, (left, right)) in left_args.iter().zip(&right_args).enumerate() {
                    if widens && index == 0 {
                        self.match_services(left, right, variables, bindings, scope)?;
                    } else {
                        self.match_local_type(left, right, variables, bindings, scope)?;
                    }
                }
                return Ok(());
            }
        } else {
            let children = match (template, actual) {
                (CoreType::Tuple { elements: left }, CoreType::Tuple { elements: right })
                    if left.len() == right.len() =>
                {
                    Some((left.clone(), right.clone()))
                }
                (
                    CoreType::Function {
                        parameter: lp,
                        result: lr,
                    },
                    CoreType::Function {
                        parameter: rp,
                        result: rr,
                    },
                ) => Some((
                    vec![*lp.clone(), *lr.clone()],
                    vec![*rp.clone(), *rr.clone()],
                )),
                (
                    CoreType::Record {
                        closed: left_closed,
                        fields: left,
                    },
                    CoreType::Record {
                        closed: right_closed,
                        fields: right,
                    },
                ) if left_closed == right_closed && left.len() == right.len() => {
                    let mut left = left.iter().collect::<Vec<_>>();
                    let mut right = right.iter().collect::<Vec<_>>();
                    left.sort_by(|l, r| l.name.cmp(&r.name));
                    right.sort_by(|l, r| l.name.cmp(&r.name));
                    if !left
                        .iter()
                        .zip(&right)
                        .all(|(l, r)| l.name == r.name && l.optional == r.optional)
                    {
                        return Err("Rust backend: local callable constraint type mismatch".into());
                    }
                    Some((
                        left.iter().map(|field| field.type_ref.clone()).collect(),
                        right.iter().map(|field| field.type_ref.clone()).collect(),
                    ))
                }
                (
                    CoreType::RequirementMerge { operands: left },
                    CoreType::RequirementMerge { operands: right },
                ) if left.len() == right.len() => Some((left.clone(), right.clone())),
                _ => None,
            };
            if let Some((left, right)) = children {
                for (left, right) in left.iter().zip(&right) {
                    self.match_local_type(left, right, variables, bindings, scope)?;
                }
                return Ok(());
            }
            if self.local_canonical_type(template, scope)?
                == self.local_canonical_type(actual, scope)?
            {
                return Ok(());
            }
        }
        Err("Rust backend: local callable constraint type mismatch".into())
    }

    /// Matches the services of an `Effect` or a `Stream`. A type parameter
    /// there takes the services of all its uses, as the checker widens them.
    fn match_services(
        &self,
        template: &CoreType,
        actual: &CoreType,
        variables: &BTreeMap<String, u32>,
        bindings: &mut BTreeMap<String, CoreType>,
        scope: &Scope,
    ) -> Result<()> {
        if let CoreType::Named { name, arguments } = template {
            if arguments.is_empty() && variables.get(name) == Some(&0) {
                if let Some(bound) = bindings.get(name) {
                    let actual = self.local_canonical_type(actual, scope)?;
                    let widened = widened_services(bound, &actual)
                        .ok_or("Rust backend: local callable type parameter mismatch")?;
                    bindings.insert(name.clone(), widened);
                    return Ok(());
                }
            }
        }
        self.match_local_type(template, actual, variables, bindings, scope)
    }
}

/// Whether the first type argument of a canonical constructor names services.
fn has_services(constructor: &CoreType) -> bool {
    matches!(constructor, CoreType::Named { name, .. }
        if matches!(name.as_str(), "std/prelude::Effect" | "std/stream::Stream"))
}

/// The type that two canonical uses of one type parameter share. `Never` has
/// no values, so a use that never fails (or never returns) takes the other
/// use's type. `Effect` and `Stream`, whole or still missing their success
/// type, also take the services of both uses and the failure that is not
/// `Never`. Values carry no types at run time, so nothing is converted.
pub(in crate::emit) fn widened_binding(bound: &CoreType, actual: &CoreType) -> Option<CoreType> {
    if bound == actual || is_never(actual) {
        return Some(bound.clone());
    }
    if is_never(bound) {
        return Some(actual.clone());
    }
    let (
        CoreType::Named {
            name,
            arguments: left,
        },
        CoreType::Named {
            name: other,
            arguments: right,
        },
    ) = (bound, actual)
    else {
        return None;
    };
    if name != other || !has_services(bound) || left.len() != right.len() {
        return None;
    }
    let (
        [left_services, left_failure, left_rest @ ..],
        [right_services, right_failure, right_rest @ ..],
    ) = (left.as_slice(), right.as_slice())
    else {
        return None;
    };
    let failure = widened_failure(left_failure, right_failure)?;
    if left_rest != right_rest {
        return None;
    }
    let mut arguments = vec![
        widened_services(left_services, right_services)?,
        failure.clone(),
    ];
    arguments.extend_from_slice(left_rest);
    Some(CoreType::Named {
        name: name.clone(),
        arguments,
    })
}

/// The failure of two Effects used together, where `Never` allows the other.
pub(in crate::emit) fn widened_failure<'a>(
    left: &'a CoreType,
    right: &'a CoreType,
) -> Option<&'a CoreType> {
    if left == right || is_never(right) {
        Some(left)
    } else {
        is_never(left).then_some(right)
    }
}

/// The services that either of two requirements names. A service in both must
/// have the same type.
fn widened_services(left: &CoreType, right: &CoreType) -> Option<CoreType> {
    fn services(row: &CoreType) -> Vec<&seseragi_lowering::CoreRecordField> {
        match row {
            CoreType::Record { fields, .. } => fields.iter().collect(),
            CoreType::RequirementMerge { operands } => operands.iter().flat_map(services).collect(),
            _ => Vec::new(),
        }
    }
    let is_empty = |row: &CoreType| matches!(row, CoreType::Record { closed: true, fields } if fields.is_empty());
    if left == right || is_empty(right) {
        return Some(left.clone());
    }
    if is_empty(left) {
        return Some(right.clone());
    }
    let known = services(left);
    let conflict = services(right).into_iter().any(|field| {
        known
            .iter()
            .any(|known| known.name == field.name && *known != field)
    });
    (!conflict).then(|| merged_requirements(vec![left.clone(), right.clone()]))
}

fn is_never(ty: &CoreType) -> bool {
    matches!(ty, CoreType::Named { name, arguments } if name == "std/prelude::Never" && arguments.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, arguments: Vec<CoreType>) -> CoreType {
        CoreType::Named {
            name: format!("std/{name}"),
            arguments,
        }
    }

    fn prelude(name: &str) -> CoreType {
        named(&format!("prelude::{name}"), vec![])
    }

    fn services(fields: &[(&str, &str)]) -> CoreType {
        CoreType::Record {
            closed: true,
            fields: fields
                .iter()
                .map(|(name, ty)| seseragi_lowering::CoreRecordField {
                    name: (*name).into(),
                    optional: false,
                    type_ref: prelude(ty),
                })
                .collect(),
        }
    }

    fn effect(requirement: CoreType, rest: &[&str]) -> CoreType {
        let mut arguments = vec![requirement];
        arguments.extend(rest.iter().map(|name| prelude(name)));
        named("prelude::Effect", arguments)
    }

    fn widen_both_ways(left: &CoreType, right: &CoreType) -> Option<CoreType> {
        let widened = widened_binding(left, right);
        assert_eq!(widened, widened_binding(right, left));
        widened
    }

    #[test]
    fn effects_widen_never_failures_and_join_services() {
        let console = services(&[("console", "Console")]);
        let stdin = services(&[("stdin", "Stdin")]);
        assert_eq!(
            widen_both_ways(
                &effect(services(&[]), &["String"]),
                &effect(console.clone(), &["Never"]),
            ),
            Some(effect(console.clone(), &["String"]))
        );
        assert_eq!(
            widen_both_ways(
                &effect(console, &["Never", "Int"]),
                &effect(stdin, &["Never", "Int"]),
            ),
            Some(effect(
                services(&[("console", "Console"), ("stdin", "Stdin")]),
                &["Never", "Int"]
            ))
        );
        // A requirement that is a type parameter already covers no services.
        let row = named("prelude::R", vec![]);
        assert_eq!(
            widen_both_ways(
                &effect(services(&[]), &["Never"]),
                &effect(row.clone(), &["String"]),
            ),
            Some(effect(row, &["String"]))
        );
    }

    #[test]
    fn other_differences_do_not_widen() {
        let empty = || services(&[]);
        for (left, right) in [
            // Two failures, neither of which is `Never`.
            (effect(empty(), &["String"]), effect(empty(), &["Int"])),
            // The success type is invariant.
            (
                effect(empty(), &["Never", "Int"]),
                effect(empty(), &["Never", "String"]),
            ),
            // One service name with two types.
            (
                effect(services(&[("io", "Console")]), &["Never"]),
                effect(services(&[("io", "Stdin")]), &["Never"]),
            ),
            // Every other constructor is invariant.
            (
                named("prelude::Either", vec![prelude("Never")]),
                named("prelude::Either", vec![prelude("String")]),
            ),
        ] {
            assert_eq!(widen_both_ways(&left, &right), None);
        }
    }
}
