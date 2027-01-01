//! Coherence unifies checked heads, independently of dictionary selection.
//! Constraints do not make overlapping heads disjoint: there is no instance
//! priority, and later instances can satisfy a currently missing constraint.
use super::{
    aliases, interface,
    model::{ContractType, TypeIdentity},
    resolution,
};
use crate::{ResolvedDependencyInstance, ResolvedModule, SymbolNamespace, TypedInstance};
use seseragi_syntax::{InterfaceType, SurfaceDecl, TypeParameter};
use std::collections::{BTreeMap, HashMap};

pub(crate) struct CoherenceHead {
    arguments: Vec<ContractType>,
    parameters: Vec<TypeParameter>,
}

pub(crate) fn local_head(
    resolved: &ResolvedModule,
    instance: &TypedInstance,
) -> Option<CoherenceHead> {
    let declaration = resolved.declarations_at(instance.origin).next()?;
    let arguments = if let SurfaceDecl::Instance {
        arguments,
        type_parameters,
        span,
        ..
    } = declaration
    {
        let symbols = resolution::declaration_type_parameters(resolved, *span, type_parameters)?;
        let binder_arities = type_parameters
            .iter()
            .map(|parameter| parameter.arity)
            .collect::<Vec<_>>();
        let binders = symbols
            .into_iter()
            .enumerate()
            .map(|(index, symbol)| (symbol, index as u32))
            .collect();
        arguments
            .iter()
            .map(|argument| {
                let argument =
                    resolution::contract_type(resolved, argument, &binders, &BTreeMap::new())?;
                aliases::normalize_coherence_type(resolved, argument, &binder_arities)
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        // Derived instances have exactly the declaration's nominal head and
        // parameters. Never infer its owner from a display name or payload.
        let name_span = match declaration {
            SurfaceDecl::Type { name_span, .. }
            | SurfaceDecl::Newtype { name_span, .. }
            | SurfaceDecl::Struct { name_span, .. } => *name_span,
            _ => return None,
        };
        let owner = resolved
            .symbols_at(name_span)
            .find(|symbol| symbol.namespace == SymbolNamespace::Type)?
            .canonical
            .clone()?;
        let constructor = ContractType::Named(TypeIdentity::Canonical(owner));
        vec![super::model::apply_arguments(
            constructor,
            (0..instance.type_parameters.len())
                .map(|index| ContractType::Binder(index as u32))
                .collect(),
        )?]
    };
    Some(CoherenceHead {
        arguments,
        parameters: instance.type_parameters.clone(),
    })
}

pub(crate) fn dependency_head(instance: &ResolvedDependencyInstance) -> Option<CoherenceHead> {
    let InterfaceType::Apply { arguments, .. } = &instance.head else {
        return None;
    };
    let binders = instance
        .type_parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| (parameter.name.clone(), index as u32))
        .collect();
    let arguments = arguments
        .iter()
        .map(|argument| interface::contract_type(argument, &binders, &BTreeMap::new(), &[]))
        .collect::<Option<_>>()?;
    Some(CoherenceHead {
        arguments,
        parameters: instance.type_parameters.clone(),
    })
}

/// A failed first-order unification is not a proof of higher-order disjointness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HeadRelation {
    Overlap,
    Disjoint,
    Unproved,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SoleNominal(TypeIdentity);

impl SoleNominal {
    pub(crate) fn canonical(&self) -> Option<&str> {
        match &self.0 {
            TypeIdentity::Canonical(canonical) => Some(canonical),
            TypeIdentity::Symbol(_) => None,
        }
    }
}

/// The type of a head that is one nominal type without arguments. It is the
/// `sole_nominal` of the head, read without building the head.
pub(crate) fn plain_nominal(instance: &ResolvedDependencyInstance) -> Option<&str> {
    let InterfaceType::Apply { arguments, .. } = &instance.head else {
        return None;
    };
    match arguments.as_slice() {
        [InterfaceType::ExternalNamed {
            canonical,
            arguments,
            ..
        }] if arguments.is_empty() => Some(canonical),
        _ => None,
    }
}

/// The positions of the heads of one trait that were seen so far, in their
/// order. Two heads that each have a sole nominal type, and not the same one,
/// are disjoint, so they are never compared.
#[derive(Default)]
pub(crate) struct SeenHeads {
    nominal: HashMap<SoleNominal, Vec<usize>>,
    other: Vec<usize>,
    all: Vec<usize>,
}

impl SeenHeads {
    pub(crate) fn comparable(&self, nominal: Option<&SoleNominal>) -> Vec<usize> {
        let Some(nominal) = nominal else {
            return self.all.clone();
        };
        let mut comparable = self.other.clone();
        comparable.extend(self.nominal.get(nominal).into_iter().flatten());
        comparable.sort_unstable();
        comparable
    }

    pub(crate) fn add(&mut self, nominal: Option<SoleNominal>, index: usize) {
        self.all.push(index);
        match nominal {
            Some(nominal) => self.nominal.entry(nominal).or_default().push(index),
            None => self.other.push(index),
        }
    }
}

impl CoherenceHead {
    /// The nominal type whose arguments alone tell this head from the others of
    /// the trait. Heads with different ones are `Disjoint`: no substitution
    /// turns one of the types into the other.
    pub(crate) fn sole_nominal(&self, trait_identity: &str) -> Option<SoleNominal> {
        let [argument] = self.arguments.as_slice() else {
            return None;
        };
        if crate::prelude::determining_instance_arguments(trait_identity)
            .is_some_and(|count| count != 1)
        {
            return None;
        }
        let mut head = term(argument, &self.parameters, false)?;
        while let Term::Apply(constructor, _) = head {
            head = *constructor;
        }
        match head {
            Term::Named(identity) => Some(SoleNominal(identity)),
            _ => None,
        }
    }

    pub(crate) fn relation(&self, other: &Self, trait_identity: &str) -> HeadRelation {
        if self.arguments.len() != other.arguments.len() {
            return HeadRelation::Unproved;
        }
        let count = crate::prelude::determining_instance_arguments(trait_identity)
            .unwrap_or(self.arguments.len());
        if count > self.arguments.len() {
            return HeadRelation::Unproved;
        }
        let pairs = self
            .arguments
            .iter()
            .zip(&other.arguments)
            .take(count)
            .map(|(left, right)| {
                Some((
                    term(left, &self.parameters, false)?,
                    term(right, &other.parameters, true)?,
                ))
            })
            .collect::<Option<Vec<_>>>();
        let Some(pairs) = pairs else {
            return HeadRelation::Unproved;
        };
        let mut substitutions = BTreeMap::new();
        if pairs
            .iter()
            .all(|(left, right)| unify(left.clone(), right.clone(), &mut substitutions))
        {
            return HeadRelation::Overlap;
        }
        // Rigid nominal owners remain distinct even under a non-eta section.
        // Relaxing that section must not discard an already available proof.
        if pairs.iter().any(|(left, right)| {
            matches!((rigid_root(left), rigid_root(right)), (Some(left), Some(right)) if left != right)
        }) {
            return HeadRelation::Disjoint;
        }
        // Forget each applied higher-kinded variable and non-eta section.
        // This is a superset of the possible heads, never an overlap witness.
        // Only failure even in that relaxation proves rigid disjointness.
        let mut substitutions = BTreeMap::new();
        if pairs
            .into_iter()
            .all(|(left, right)| unify(relax(left), relax(right), &mut substitutions))
        {
            HeadRelation::Unproved
        } else {
            HeadRelation::Disjoint
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Term {
    Variable {
        side: bool,
        index: u32,
        arity: u32,
    },
    Named(TypeIdentity),
    // Slots belong to the nearest Section; they are not instance variables,
    // wildcard types, or method binders, and never leave this private proof.
    Slot(u32),
    Section {
        arity: u32,
        body: Box<Term>,
    },
    // Used only by the conservative disjointness relaxation.
    Unknown,
    Apply(Box<Term>, Box<Term>),
    Function(Box<Term>, Box<Term>),
    Record {
        closed: bool,
        fields: Vec<(String, bool, Term)>,
    },
    Tuple(Vec<Term>),
    RequirementMerge(Vec<Term>),
}
type Variable = (bool, u32);
type Substitutions = BTreeMap<Variable, Term>;

fn term(type_ref: &ContractType, parameters: &[TypeParameter], side: bool) -> Option<Term> {
    term_scoped(type_ref, parameters, side, None)
}

fn term_scoped(
    type_ref: &ContractType,
    parameters: &[TypeParameter],
    side: bool,
    scope: Option<&[u32]>,
) -> Option<Term> {
    Some(match type_ref {
        ContractType::TypeFunction {
            parameter_kinds,
            body,
        } => {
            if scope.is_some() || parameter_kinds.iter().any(|kind| *kind != 0) {
                return None;
            }
            eta_section(
                parameter_kinds.len() as u32,
                term_scoped(body, parameters, side, Some(parameter_kinds))?,
            )
        }
        ContractType::TypeFunctionParameter { depth, index } => {
            if *depth != 0 || *index as usize >= scope?.len() {
                return None;
            }
            Term::Slot(*index)
        }

        ContractType::Binder(index) => Term::Variable {
            side,
            index: *index,
            arity: parameters.get(*index as usize)?.arity,
        },
        ContractType::Named(identity) => Term::Named(identity.clone()),
        ContractType::Apply {
            constructor,
            arguments,
        } => {
            let mut slots = 0;
            let body = arguments.iter().try_fold(
                term_scoped(constructor, parameters, side, scope)?,
                |constructor, argument| {
                    let argument = if matches!(argument, ContractType::Hole) {
                        let slot = Term::Slot(slots);
                        slots += 1;
                        slot
                    } else {
                        term_scoped(argument, parameters, side, scope)?
                    };
                    Some(Term::Apply(Box::new(constructor), Box::new(argument)))
                },
            )?;
            eta_section(slots, body)
        }
        ContractType::Function { parameter, result } => Term::Function(
            Box::new(term_scoped(parameter, parameters, side, scope)?),
            Box::new(term_scoped(result, parameters, side, scope)?),
        ),
        ContractType::Record { closed, fields } => Term::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|(name, optional, field)| {
                    Some((
                        name.clone(),
                        *optional,
                        term_scoped(field, parameters, side, scope)?,
                    ))
                })
                .collect::<Option<_>>()?,
        },
        ContractType::Tuple(elements) => Term::Tuple(
            elements
                .iter()
                .map(|element| term_scoped(element, parameters, side, scope))
                .collect::<Option<_>>()?,
        ),
        ContractType::RequirementMerge(operands) => Term::RequirementMerge(
            operands
                .iter()
                .map(|operand| term_scoped(operand, parameters, side, scope))
                .collect::<Option<_>>()?,
        ),
        // A hole or an unscoped parameter is not a wildcard in a checked head.
        ContractType::Hole | ContractType::Parameter(_) | ContractType::AliasSlot { .. } => {
            return None
        }
    })
}

#[derive(Eq, PartialEq)]
enum RigidRoot<'a> {
    Nominal(&'a TypeIdentity),
    Function,
    Record,
    Tuple,
}

fn rigid_root(value: &Term) -> Option<RigidRoot<'_>> {
    match value {
        Term::Named(identity) => Some(RigidRoot::Nominal(identity)),
        Term::Apply(constructor, _) => rigid_root(constructor),
        Term::Section { body, .. } => rigid_root(body),
        // These outer constructors cannot become one another through slot
        // substitution. Equal structural roots still use the conservative
        // section relaxation; this does not infer a higher-order inverse.
        Term::Function(..) => Some(RigidRoot::Function),
        Term::Record { .. } => Some(RigidRoot::Record),
        Term::Tuple(_) => Some(RigidRoot::Tuple),
        _ => None,
    }
}

fn contains_slot(value: &Term, slot: u32) -> bool {
    match value {
        Term::Slot(index) => *index == slot,
        Term::Apply(left, right) | Term::Function(left, right) => {
            contains_slot(left, slot) || contains_slot(right, slot)
        }
        Term::Tuple(elements) | Term::RequirementMerge(elements) => {
            elements.iter().any(|value| contains_slot(value, slot))
        }
        Term::Record { fields, .. } => fields
            .iter()
            .any(|(_, _, value)| contains_slot(value, slot)),
        // Nested sections bind their own slots.
        Term::Section { .. } | Term::Variable { .. } | Term::Named(_) | Term::Unknown => false,
    }
}

fn eta_section(mut arity: u32, mut body: Term) -> Term {
    while arity > 0 {
        let Term::Apply(ref constructor, ref argument) = body else {
            break;
        };
        if **argument != Term::Slot(arity - 1) || contains_slot(constructor, arity - 1) {
            break;
        }
        body = *constructor.clone();
        arity -= 1;
    }
    if arity == 0 {
        body
    } else {
        Term::Section {
            arity,
            body: Box::new(body),
        }
    }
}

fn applied_variable(value: &Term) -> bool {
    match value {
        Term::Variable { arity, .. } => *arity > 0,
        Term::Apply(constructor, _) => applied_variable(constructor),
        _ => false,
    }
}

fn relax(value: Term) -> Term {
    match value {
        Term::Apply(ref constructor, _) if applied_variable(constructor) => Term::Unknown,
        Term::RequirementMerge(_) => Term::Unknown,
        Term::Section { arity, body } => {
            let body = relax(*body);
            if matches!(body, Term::Unknown) {
                Term::Unknown
            } else {
                Term::Section {
                    arity,
                    body: Box::new(body),
                }
            }
        }
        Term::Apply(constructor, argument) => {
            Term::Apply(Box::new(relax(*constructor)), Box::new(relax(*argument)))
        }
        Term::Function(parameter, result) => {
            Term::Function(Box::new(relax(*parameter)), Box::new(relax(*result)))
        }
        Term::Tuple(elements) => Term::Tuple(elements.into_iter().map(relax).collect()),
        Term::Record { closed, fields } => Term::Record {
            closed,
            fields: fields
                .into_iter()
                .map(|(name, optional, field)| (name, optional, relax(field)))
                .collect(),
        },
        leaf => leaf,
    }
}

fn contains_any_slot(value: &Term, substitutions: &Substitutions) -> bool {
    match dereference(value.clone(), substitutions) {
        Term::Slot(_) => true,
        Term::Apply(left, right) | Term::Function(left, right) => {
            contains_any_slot(&left, substitutions) || contains_any_slot(&right, substitutions)
        }
        Term::Record { fields, .. } => fields
            .iter()
            .any(|(_, _, field)| contains_any_slot(field, substitutions)),
        Term::Tuple(elements) | Term::RequirementMerge(elements) => elements
            .iter()
            .any(|element| contains_any_slot(element, substitutions)),
        // Nested sections bind their own slots; outer instance variables never
        // share a slot scope with them.
        Term::Section { .. } | Term::Variable { .. } | Term::Named(_) | Term::Unknown => false,
    }
}

fn contains_unknown(value: &Term) -> bool {
    match value {
        Term::Unknown => true,
        Term::Apply(left, right) | Term::Function(left, right) => {
            contains_unknown(left) || contains_unknown(right)
        }
        Term::Record { fields, .. } => fields.iter().any(|(_, _, field)| contains_unknown(field)),
        Term::Tuple(elements) | Term::RequirementMerge(elements) => {
            elements.iter().any(contains_unknown)
        }
        Term::Section { body, .. } => contains_unknown(body),
        Term::Variable { .. } | Term::Named(_) | Term::Slot(_) => false,
    }
}

fn dereference(mut value: Term, substitutions: &Substitutions) -> Term {
    while let Term::Variable { side, index, .. } = value {
        let Some(replacement) = substitutions.get(&(side, index)) else {
            break;
        };
        value = replacement.clone();
    }
    value
}

fn occurs(variable: Variable, value: &Term, substitutions: &Substitutions) -> bool {
    match dereference(value.clone(), substitutions) {
        Term::Variable { side, index, .. } => variable == (side, index),
        Term::Apply(left, right) | Term::Function(left, right) => {
            occurs(variable, &left, substitutions) || occurs(variable, &right, substitutions)
        }
        Term::Record { fields, .. } => fields
            .iter()
            .any(|(_, _, field)| occurs(variable, field, substitutions)),
        Term::Tuple(elements) | Term::RequirementMerge(elements) => elements
            .iter()
            .any(|element| occurs(variable, element, substitutions)),
        Term::Section { body, .. } => occurs(variable, &body, substitutions),
        Term::Named(_) | Term::Slot(_) | Term::Unknown => false,
    }
}

fn known_arity(value: &Term, substitutions: &Substitutions) -> Option<u32> {
    match dereference(value.clone(), substitutions) {
        Term::Variable { arity, .. } => Some(arity),
        Term::Apply(constructor, _) => known_arity(&constructor, substitutions)?.checked_sub(1),
        // An eta-reduced section keeps only its remaining slots; add the body's
        // residual arity when known, or stay unknown for rigid nominal heads.
        Term::Section { arity, body } => known_arity(&body, substitutions)?.checked_add(arity),
        Term::Unknown => None,
        Term::Named(_) => None, // rigid constructors are kind-checked by the source contract
        _ => Some(0),
    }
}

fn unify(left: Term, right: Term, substitutions: &mut Substitutions) -> bool {
    let left = dereference(left, substitutions);
    let right = dereference(right, substitutions);
    if matches!(left, Term::Unknown) || matches!(right, Term::Unknown) {
        return true;
    }
    if left == right {
        return true;
    }
    if let Term::Variable { side, index, arity } = &left {
        if known_arity(&right, substitutions).is_some_and(|actual| actual != *arity)
            || occurs((*side, *index), &right, substitutions)
            || contains_any_slot(&right, substitutions)
        {
            return false;
        }
        substitutions.insert((*side, *index), right);
        return true;
    }
    if matches!(right, Term::Variable { .. }) {
        return unify(right, left, substitutions);
    }
    match (left, right) {
        (Term::Named(left), Term::Named(right)) => left == right,
        (
            Term::Section {
                arity: la,
                body: lb,
            },
            Term::Section {
                arity: ra,
                body: rb,
            },
        ) => {
            if la == ra {
                unify(*lb, *rb, substitutions)
            } else {
                // Relaxed sections with an applied HKT variable can change
                // their eta-reduced arity under instantiation (e.g. SwapLast).
                contains_unknown(&lb) || contains_unknown(&rb)
            }
        }
        // A surviving concrete section is non-eta and cannot equal a rigid
        // nominal head; only a relaxed body with an applied HKT variable may
        // still reduce to one.
        (Term::Section { body, .. }, Term::Named(_) | Term::Apply(..))
        | (Term::Named(_) | Term::Apply(..), Term::Section { body, .. }) => contains_unknown(&body),
        (Term::Apply(lc, la), Term::Apply(rc, ra))
        | (Term::Function(lc, la), Term::Function(rc, ra)) => {
            unify(*lc, *rc, substitutions) && unify(*la, *ra, substitutions)
        }
        (Term::Tuple(left), Term::Tuple(right))
        | (Term::RequirementMerge(left), Term::RequirementMerge(right)) => {
            unify_all(left, right, substitutions)
        }
        (
            Term::Record {
                closed: lc,
                fields: left,
            },
            Term::Record {
                closed: rc,
                fields: right,
            },
        ) => {
            lc == rc
                && left.len() == right.len()
                && left
                    .into_iter()
                    .zip(right)
                    .all(|((ln, lo, lt), (rn, ro, rt))| {
                        ln == rn && lo == ro && unify(lt, rt, substitutions)
                    })
        }
        _ => false,
    }
}
fn unify_all(left: Vec<Term>, right: Vec<Term>, substitutions: &mut Substitutions) -> bool {
    left.len() == right.len()
        && left
            .into_iter()
            .zip(right)
            .all(|(left, right)| unify(left, right, substitutions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structural_section_roots_are_disjoint_without_inverting_their_slots() {
        let slot = ContractType::TypeFunctionParameter { depth: 0, index: 0 };
        let int = ContractType::Named(TypeIdentity::Canonical("std/prelude::Int".into()));
        let section = |body| {
            head(
                ContractType::TypeFunction {
                    parameter_kinds: vec![0],
                    body: Box::new(body),
                },
                vec![],
            )
        };
        let function = section(ContractType::Function {
            parameter: Box::new(int.clone()),
            result: Box::new(slot.clone()),
        });
        let record = section(ContractType::Record {
            closed: true,
            fields: vec![("value".into(), false, slot.clone())],
        });
        let tuple = section(ContractType::Tuple(vec![slot.clone(), int.clone()]));
        for (left, right) in [(&function, &record), (&record, &tuple), (&tuple, &function)] {
            assert_eq!(
                left.relation(right, "fixture/types::Tag"),
                HeadRelation::Disjoint
            );
            assert_eq!(
                right.relation(left, "fixture/types::Tag"),
                HeadRelation::Disjoint
            );
        }
        assert_eq!(
            function.relation(&function, "fixture/types::Tag"),
            HeadRelation::Overlap
        );
        let inverse = section(ContractType::Function {
            parameter: Box::new(slot),
            result: Box::new(int),
        });
        assert_eq!(
            function.relation(&inverse, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
        assert_eq!(
            inverse.relation(&function, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
    }

    #[test]
    fn type_function_equivalence_distinguishes_disjoint_overlapping_and_unproved_sections() {
        let slot0 = ContractType::TypeFunctionParameter { depth: 0, index: 0 };
        let slot1 = ContractType::TypeFunctionParameter { depth: 0, index: 1 };
        let int = nominal("std/prelude::Int");
        let boolean = nominal("std/prelude::Bool");
        let pair = |left, right| ContractType::Apply {
            constructor: Box::new(nominal("fixture/types::Pair")),
            arguments: vec![left, right],
        };
        let lambda = |arity, body, parameters| {
            head(
                ContractType::TypeFunction {
                    parameter_kinds: vec![0; arity],
                    body: Box::new(body),
                },
                parameters,
            )
        };
        let flip = lambda(2, pair(slot1.clone(), slot0.clone()), vec![]);
        let flip_copy = lambda(2, pair(slot1.clone(), slot0.clone()), vec![]);
        let pair_head = head(nominal("fixture/types::Pair"), vec![]);
        assert_eq!(
            flip.relation(&flip_copy, "fixture/types::Tag"),
            HeadRelation::Overlap
        );
        assert_eq!(
            flip.relation(&pair_head, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
        assert_eq!(
            pair_head.relation(&flip, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );

        let left_int = lambda(1, pair(slot0.clone(), int.clone()), vec![]);
        let left_bool = lambda(1, pair(slot0.clone(), boolean.clone()), vec![]);
        let right_int = lambda(1, pair(int.clone(), slot0.clone()), vec![]);
        let repeated = lambda(1, pair(slot0.clone(), slot0.clone()), vec![]);
        let generic_right = lambda(
            1,
            pair(slot0.clone(), ContractType::Binder(0)),
            vec![TypeParameter::value("X")],
        );
        assert_eq!(
            left_int.relation(&left_bool, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
        assert_eq!(
            left_int.relation(&right_int, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
        assert_eq!(
            left_int.relation(&repeated, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
        assert_eq!(
            generic_right.relation(&left_int, "fixture/types::Tag"),
            HeadRelation::Overlap
        );
        assert_eq!(
            left_int.relation(&generic_right, "fixture/types::Tag"),
            HeadRelation::Overlap
        );
        // Outer variable X cannot capture the section-bound slot A.
        assert_eq!(
            generic_right.relation(&repeated, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );
        assert_eq!(
            repeated.relation(&generic_right, "fixture/types::Tag"),
            HeadRelation::Disjoint
        );

        // An applied HKT variable inside a section still stays conservative.
        let applied_hkt = lambda(
            1,
            boxed(ContractType::Apply {
                constructor: Box::new(ContractType::Binder(0)),
                arguments: vec![slot0],
            }),
            vec![TypeParameter::constructor("F", 1)],
        );
        let box_head = head(nominal("fixture/types::Box"), vec![]);
        assert_eq!(
            applied_hkt.relation(&box_head, "fixture/types::Tag"),
            HeadRelation::Unproved
        );
        assert_eq!(
            box_head.relation(&applied_hkt, "fixture/types::Tag"),
            HeadRelation::Unproved
        );
    }

    fn nominal(name: &str) -> ContractType {
        ContractType::Named(TypeIdentity::Canonical(name.into()))
    }

    fn boxed(value: ContractType) -> ContractType {
        ContractType::Apply {
            constructor: Box::new(nominal("fixture/types::Box")),
            arguments: vec![value],
        }
    }

    #[test]
    fn collection_dependencies_compare_the_determining_head_and_canonical_trait() {
        let generic = CoherenceHead {
            arguments: vec![boxed(ContractType::Binder(0)), nominal("std/prelude::Int")],
            parameters: vec![TypeParameter::value("A")],
        };
        let concrete = CoherenceHead {
            arguments: vec![
                boxed(nominal("std/prelude::Bool")),
                nominal("std/prelude::String"),
            ],
            parameters: vec![],
        };
        for trait_identity in ["std/prelude::Iterable", "std/prelude::Reducible"] {
            assert_eq!(
                generic.relation(&concrete, trait_identity),
                HeadRelation::Overlap
            );
            assert_eq!(
                concrete.relation(&generic, trait_identity),
                HeadRelation::Overlap
            );
        }
        // A user trait with the same name has no built-in dependency.
        for trait_identity in ["fixture/custom::Iterable", "fixture/custom::Reducible"] {
            assert_eq!(
                generic.relation(&concrete, trait_identity),
                HeadRelation::Disjoint
            );
        }
    }

    #[test]
    fn constructor_kinds_and_unrepresented_holes_are_not_wildcards() {
        let value = CoherenceHead {
            arguments: vec![ContractType::Binder(0)],
            parameters: vec![TypeParameter::value("A")],
        };
        let constructor = CoherenceHead {
            arguments: vec![ContractType::Binder(0)],
            parameters: vec![TypeParameter::constructor("F", 1)],
        };
        assert_eq!(
            value.relation(&constructor, "fixture/trait::Tag"),
            HeadRelation::Disjoint
        );
        let hole = CoherenceHead {
            arguments: vec![ContractType::Hole],
            parameters: vec![],
        };
        assert_eq!(
            value.relation(&hole, "fixture/trait::Tag"),
            HeadRelation::Unproved
        );
    }
    fn head(argument: ContractType, parameters: Vec<TypeParameter>) -> CoherenceHead {
        CoherenceHead {
            arguments: vec![argument],
            parameters,
        }
    }

    #[test]
    fn sections_keep_slot_order_multiplicity_and_erasure_separate_from_binders() {
        let pair = Term::Named(TypeIdentity::Canonical("fixture/types::Pair".into()));
        let apply = |left, right| Term::Apply(Box::new(left), Box::new(right));
        let repeated = eta_section(1, apply(apply(pair.clone(), Term::Slot(0)), Term::Slot(0)));
        let reversed = eta_section(2, apply(apply(pair.clone(), Term::Slot(1)), Term::Slot(0)));
        let erased = eta_section(1, pair.clone());
        assert!(matches!(repeated, Term::Section { arity: 1, .. }));
        assert!(matches!(reversed, Term::Section { arity: 2, .. }));
        assert!(matches!(erased, Term::Section { arity: 1, .. }));
        assert_ne!(repeated, reversed);
        assert_ne!(repeated, erased);
        assert_eq!(
            eta_section(2, apply(apply(pair.clone(), Term::Slot(0)), Term::Slot(1))),
            pair
        );
        assert!(!unify(
            repeated.clone(),
            Term::Slot(0),
            &mut BTreeMap::new()
        ));
        assert!(!unify(
            relax(repeated),
            relax(reversed),
            &mut BTreeMap::new()
        ));
    }

    #[test]
    fn applied_constructors_need_a_disjointness_proof_and_keep_rigid_owners() {
        let generic = head(
            boxed(ContractType::Apply {
                constructor: Box::new(ContractType::Binder(0)),
                arguments: vec![nominal("std/prelude::Bool")],
            }),
            vec![TypeParameter::constructor("F", 1)],
        );
        let nonprefix = head(
            boxed(ContractType::Apply {
                constructor: Box::new(nominal("fixture/types::Pair")),
                arguments: vec![nominal("std/prelude::Bool"), nominal("std/prelude::Int")],
            }),
            vec![],
        );
        let erased = head(boxed(nominal("std/prelude::Int")), vec![]);
        let same_prefix = head(
            boxed(ContractType::Apply {
                constructor: Box::new(nominal("fixture/types::Other")),
                arguments: vec![nominal("std/prelude::Bool")],
            }),
            vec![],
        );
        for other in [nonprefix, erased] {
            assert_eq!(
                generic.relation(&other, "fixture/trait::Tag"),
                HeadRelation::Unproved
            );
            assert_eq!(
                other.relation(&generic, "fixture/trait::Tag"),
                HeadRelation::Unproved
            );
        }
        assert_eq!(
            generic.relation(&same_prefix, "fixture/trait::Tag"),
            HeadRelation::Overlap
        );
        let unrelated = head(nominal("different/module::Box"), vec![]);
        assert_eq!(
            generic.relation(&unrelated, "fixture/trait::Tag"),
            HeadRelation::Disjoint
        );
        // A disjoint non-determining result cannot override a standard FD.
        let left = CoherenceHead {
            arguments: vec![generic.arguments[0].clone(), nominal("std/prelude::Int")],
            parameters: generic.parameters,
        };
        let right = CoherenceHead {
            arguments: vec![
                boxed(nominal("std/prelude::Int")),
                nominal("std/prelude::Bool"),
            ],
            parameters: vec![],
        };
        assert_eq!(
            left.relation(&right, "std/prelude::Iterable"),
            HeadRelation::Unproved
        );
        assert_eq!(
            left.relation(&right, "fixture/custom::Iterable"),
            HeadRelation::Disjoint
        );
    }
    #[test]
    fn concrete_constructor_witnesses_are_never_reported_disjoint() {
        fn apply(constructor: ContractType, arguments: Vec<ContractType>) -> ContractType {
            super::super::model::apply_arguments(constructor, arguments).unwrap()
        }
        let pair = |left, right| apply(nominal("fixture/types::Pair"), vec![left, right]);
        let generic = head(
            pair(
                apply(ContractType::Binder(0), vec![nominal("std/prelude::Bool")]),
                apply(ContractType::Binder(0), vec![nominal("std/prelude::Int")]),
            ),
            vec![TypeParameter::constructor("F", 1)],
        );
        for shape in 0..7 {
            let instantiate = |argument: ContractType| match shape {
                0 => argument,
                1 => nominal("std/prelude::Int"),
                2 => boxed(argument),
                3 => pair(argument, nominal("std/prelude::Int")),
                4 => pair(nominal("std/prelude::Bool"), argument),
                5 => pair(argument.clone(), argument),
                _ => boxed(pair(nominal("std/prelude::Bool"), argument)),
            };
            let concrete = head(
                pair(
                    instantiate(nominal("std/prelude::Bool")),
                    instantiate(nominal("std/prelude::Int")),
                ),
                vec![],
            );
            assert_ne!(
                generic.relation(&concrete, "fixture/trait::Tag"),
                HeadRelation::Disjoint,
                "constructor witness {shape}"
            );
            assert_ne!(
                concrete.relation(&generic, "fixture/trait::Tag"),
                HeadRelation::Disjoint,
                "reverse constructor witness {shape}"
            );
        }
    }
}
