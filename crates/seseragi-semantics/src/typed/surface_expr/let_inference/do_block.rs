//! The types that the statements of a do block give the values it binds.
//!
//! Binds share monomorphic variables with later statements. An expression the
//! solver cannot type is skipped, so the others still count. The ordinary
//! checker decides afterwards: it types each value again at the solved type.
use super::*;
use seseragi_syntax::{SurfaceComprehensionClause, SurfaceDoItem, SurfaceMatchArm};

/// The solved type of each bound value. Expressions that the solver cannot
/// type are skipped, so a variable that is left may still have a use.
pub(crate) struct InferredBindings {
    actions: Vec<Option<TypedType>>,
}

impl InferredBindings {
    /// The type of the bound value at `index`, when it is fully known. The
    /// services and the failure of an Effect default as spec 2.12 says.
    pub(crate) fn action(&self, index: usize) -> Option<TypedType> {
        let mut action = self.actions[index].clone()?;
        if let Some([environment, failure, _]) = effect_arguments_mut(&mut action) {
            if variable(environment).is_some() {
                *environment = TypedType::Record {
                    closed: true,
                    fields: Vec::new(),
                };
            }
            if variable(failure).is_some() {
                *failure = named("Never");
            }
        }
        is_known(&action).then_some(action)
    }

    /// The type that the pattern of the bind at `index` receives. A part that
    /// nothing fixes is a hole.
    pub(crate) fn payload(&self, index: usize) -> Option<TypedType> {
        payload(self.actions[index].as_ref()?).map(|payload| variables_as_holes(&payload))
    }
}

/// Infers the types of the values that a do block binds from its statements
/// and its final expression.
///
/// `expected_payload` is what the block must produce. It may only decide a
/// value that its own expression leaves open, such as `succeed Nothing`. A
/// call such as `queue.unbounded ()` whose type arguments only the expected
/// type would fix is ambiguous (spec 2.12), so the caller leaves it out there.
pub(crate) fn infer_do_bindings(
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    expected_payload: Option<&TypedType>,
    context: &PureExpressionContext<'_>,
) -> InferredBindings {
    let mut inference = Inference {
        prefix: items.first().map_or(0, |item| match item {
            SurfaceDoItem::Bind { span, .. }
            | SurfaceDoItem::Let { span, .. }
            | SurfaceDoItem::Expression { span, .. } => span.start,
        }),
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: true,
    };
    let mut environment = inference_environment(context);
    let (actions, result) = inference.do_block(items, result, &mut environment);
    if let Some(expected) = expected_payload {
        // A final expression of another type is the checker's error.
        if let Some(payload) = result.and_then(|result| payload(&inference.resolve(&result))) {
            inference.relate(&payload, expected);
        }
    }
    let _ = inference.solve_outputs();
    InferredBindings {
        actions: actions
            .into_iter()
            .map(|action| action.map(|action| inference.resolve(&action)))
            .collect(),
    }
}

impl Inference<'_, '_> {
    /// Records that two types belong together. Types that do not are the
    /// checker's error to report.
    fn relate(&mut self, left: &TypedType, right: &TypedType) {
        let _ = self.unify(left, right);
    }

    /// The services and the failure of an Effect or Stream widen, so only the
    /// success types have to agree. Outside of a do block every part does.
    pub(super) fn unify_effects(
        &mut self,
        left: &TypedType,
        right: &TypedType,
    ) -> Option<Option<()>> {
        if !self.skips_unknown {
            return None;
        }
        let (mut left, mut right) = (left.clone(), right.clone());
        let [left_environment, left_failure, left] = effect_arguments_mut(&mut left)?;
        let [right_environment, right_failure, right] = effect_arguments_mut(&mut right)?;
        let _ = self.unify(left_environment, right_environment);
        let _ = self.unify(left_failure, right_failure);
        Some(self.unify(left, right))
    }

    /// The types of the bound values, by statement, and of the final
    /// expression.
    fn do_block(
        &mut self,
        items: &[SurfaceDoItem],
        result: Option<&SurfaceExpr>,
        environment: &mut BTreeMap<SymbolId, Scheme>,
    ) -> (Vec<Option<TypedType>>, Option<TypedType>) {
        let mut actions = Vec::new();
        for item in items {
            actions.push(match item {
                SurfaceDoItem::Bind { pattern, value, .. } => {
                    let action = self.expression(value, environment);
                    let input = action
                        .as_ref()
                        .and_then(|action| payload(&self.resolve(action)))
                        .unwrap_or_else(|| self.fresh());
                    self.bind_pattern(pattern, &input, environment);
                    action
                }
                SurfaceDoItem::Let {
                    pattern,
                    type_ref,
                    value,
                    ..
                } => {
                    self.do_let(pattern, type_ref.as_ref(), value, environment);
                    None
                }
                SurfaceDoItem::Expression { value, .. } => {
                    self.expression(value, environment);
                    None
                }
            });
        }
        let result = result.and_then(|result| self.expression(result, environment));
        (actions, result)
    }

    fn do_let(
        &mut self,
        pattern: &SurfacePattern,
        annotation: Option<&seseragi_syntax::TypeRef>,
        value: &SurfaceExpr,
        environment: &mut BTreeMap<SymbolId, Scheme>,
    ) {
        let context = self.context;
        let before = self.obligations.len();
        let Some(inferred) = self.expression(value, environment) else {
            return;
        };
        let mut constraints = self.obligations.split_off(before);
        if let Some(annotation) = annotation {
            let annotation = context.semantic_value_from_type_ref(annotation);
            self.relate(&inferred, &context.evidence_type(&annotation));
        }
        let value_type = self.resolve(&inferred);
        let mut ungrouped = value;
        while let SurfaceExpr::Grouped { value, .. } = ungrouped {
            ungrouped = value;
        }
        let generalizable_alias = matches!(
            ungrouped,
            SurfaceExpr::Name {
                type_arguments: None,
                span,
                ..
            } if context
                .target(*span)
                .and_then(|target| environment.get(&target))
                .is_some_and(|scheme| {
                    !scheme.quantified.is_empty() || !scheme.constraints.is_empty()
                })
        );
        let (mut quantified, mut scheme_constraints) = (BTreeSet::new(), Vec::new());
        if annotation.is_none()
            && (context.infer_let(value).is_some()
                || matches!(ungrouped, SurfaceExpr::Lambda { .. })
                || generalizable_alias)
        {
            quantified = self.generalize(&value_type, environment);
            for (constraint, _) in &constraints {
                for argument in &constraint.arguments {
                    quantified.extend(self.generalize(argument, environment));
                }
            }
            for (constraint, identity) in constraints.drain(..) {
                let depends_on_quantified = constraint.arguments.iter().any(|argument| {
                    variables(&self.resolve(argument))
                        .iter()
                        .any(|variable| quantified.contains(variable))
                });
                if depends_on_quantified {
                    scheme_constraints.push((constraint, identity));
                } else {
                    self.obligations.push((constraint, identity));
                }
            }
        } else {
            self.obligations.extend(constraints);
        }
        let mut locals = environment.clone();
        self.bind_pattern(pattern, &value_type, &mut locals);
        for (symbol, mut scheme) in locals {
            if !environment.contains_key(&symbol) {
                scheme.quantified = quantified.clone();
                scheme.constraints = scheme_constraints.clone();
                environment.insert(symbol, scheme);
            }
        }
    }

    /// Adds the names of `pattern` to `environment`, and relates the pattern
    /// to the type of the value it receives.
    fn bind_pattern(
        &mut self,
        pattern: &SurfacePattern,
        input: &TypedType,
        environment: &mut BTreeMap<SymbolId, Scheme>,
    ) {
        match pattern {
            SurfacePattern::Wildcard { .. } => {}
            SurfacePattern::Name { name_span, .. } => {
                let Some(symbol) = self.context.binding_symbol(*name_span) else {
                    return;
                };
                environment.insert(symbol, monomorphic(input.clone()));
            }
            SurfacePattern::Integer { .. } => self.bind_literal("Int", input),
            SurfacePattern::Char { .. } => self.bind_literal("Char", input),
            SurfacePattern::String { .. } => self.bind_literal("String", input),
            SurfacePattern::Boolean { .. } => self.bind_literal("Bool", input),
            SurfacePattern::Tuple { elements, .. } => {
                let parts = elements.iter().map(|_| self.fresh()).collect::<Vec<_>>();
                self.relate(
                    input,
                    &TypedType::Tuple {
                        elements: parts.clone(),
                    },
                );
                for (element, part) in elements.iter().zip(&parts) {
                    self.bind_pattern(element, part, environment);
                }
            }
            SurfacePattern::Array { elements, rest, .. }
            | SurfacePattern::List { elements, rest, .. } => {
                let name = if matches!(pattern, SurfacePattern::Array { .. }) {
                    "Array"
                } else {
                    "List"
                };
                let element = self.fresh();
                let collection = self.collection(name, element.clone());
                self.relate(input, &collection);
                for pattern in elements {
                    self.bind_pattern(pattern, &element, environment);
                }
                if let Some(rest) = rest {
                    self.bind_pattern(rest, &collection, environment);
                }
            }
            SurfacePattern::Constructor {
                name_span,
                argument,
                ..
            } if self.context.target(*name_span).is_some_and(|target| {
                self.context.semantic_types().constructor(target).is_some()
            }) =>
            {
                let signature = self
                    .context
                    .target(*name_span)
                    .and_then(|target| self.context.callable_value(target));
                let constructor = signature.map(|signature| self.signature(&signature, None));
                match (constructor, argument.as_deref()) {
                    (Some(TypedType::Function { parameter, result }), Some(argument)) => {
                        self.relate(input, &result);
                        self.bind_pattern(argument, &parameter, environment);
                    }
                    (Some(constructor), None) => self.relate(input, &constructor),
                    _ => {}
                }
            }
            _ => {
                let input = self
                    .context
                    .semantic_value_from_typed_type(&self.resolve(input));
                let analysis = super::super::pattern::type_pattern(pattern, &input, self.context);
                for (symbol, value) in analysis.locals {
                    let value = self.context.evidence_type(&value);
                    environment.insert(symbol, monomorphic(value));
                }
            }
        }
    }

    fn bind_literal(&mut self, primitive: &str, input: &TypedType) {
        let literal = self.context.resolution.owned_primitive(named(primitive));
        self.relate(input, &literal);
    }

    /// An expression in a statement. It may hold statements of its own, which
    /// a `let` scheme does not read.
    pub(super) fn statement_expression(
        &mut self,
        expression: &SurfaceExpr,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<TypedType> {
        match expression {
            SurfaceExpr::Match {
                scrutinee, arms, ..
            } => {
                let scrutinee = self.expression(scrutinee, environment)?;
                let result = self.fresh();
                for SurfaceMatchArm {
                    pattern,
                    guard,
                    body,
                    ..
                } in arms
                {
                    let mut locals = environment.clone();
                    let input = self.resolve(&scrutinee);
                    self.bind_pattern(pattern, &input, &mut locals);
                    if let Some(guard) = guard {
                        self.condition(guard, &locals);
                    }
                    let body = self.expression(body, &locals)?;
                    self.relate(&result, &body);
                }
                Some(self.resolve(&result))
            }
            SurfaceExpr::Do { items, result, .. } => {
                let (_, result) = self.do_block(items, result.as_deref(), &mut environment.clone());
                let mut result = self.resolve(&result?);
                // The block may need more services, and fail in more ways,
                // than its final expression.
                if let Some([environment, failure, _]) = effect_arguments_mut(&mut result) {
                    *environment = self.fresh();
                    *failure = self.fresh();
                }
                Some(result)
            }
            SurfaceExpr::EffectfulFor {
                pattern,
                source,
                body,
                ..
            } => {
                let mut locals = environment.clone();
                self.generator(pattern, source, &mut locals);
                let body = self.expression(body, &locals)?;
                let mut body = self.resolve(&body);
                if let Some([environment, failure, _]) = effect_arguments_mut(&mut body) {
                    *environment = self.fresh();
                    *failure = self.fresh();
                }
                Some(body)
            }
            SurfaceExpr::ArrayComprehension {
                element, clauses, ..
            }
            | SurfaceExpr::ListComprehension {
                element, clauses, ..
            } => {
                let mut locals = environment.clone();
                for clause in clauses {
                    match clause {
                        SurfaceComprehensionClause::Generator {
                            pattern, source, ..
                        } => self.generator(pattern, source, &mut locals),
                        SurfaceComprehensionClause::Guard { condition, .. } => {
                            self.condition(condition, &locals)
                        }
                    }
                }
                let name = if matches!(expression, SurfaceExpr::ArrayComprehension { .. }) {
                    "Array"
                } else {
                    "List"
                };
                let element = self.expression(element, &locals)?;
                let element = self.resolve(&element);
                Some(self.collection(name, element))
            }
            SurfaceExpr::Template { parts, .. } => {
                for part in parts {
                    if let seseragi_syntax::SurfaceTemplatePart::Interpolation { value, .. } = part
                    {
                        self.expression(value, environment)?;
                    }
                }
                Some(self.context.resolution.owned_primitive(named("String")))
            }
            SurfaceExpr::Prefix {
                operator, operand, ..
            } if operator == "-" => self.expression(operand, environment),
            SurfaceExpr::Prefix {
                operator, operand, ..
            } if operator == "!" => {
                self.condition(operand, environment);
                Some(self.context.resolution.owned_primitive(named("Bool")))
            }
            SurfaceExpr::Binary {
                operator,
                left,
                right,
                ..
            } if matches!(operator.as_str(), ":" | "??" | "&&" | "||") => {
                let left = self.expression(left, environment)?;
                let right = self.expression(right, environment)?;
                match operator.as_str() {
                    ":" => {
                        let list = self.collection("List", left);
                        self.relate(&right, &list);
                    }
                    "??" => {
                        let maybe = super::super::fallback::maybe_type(
                            self.context.semantic_value_from_typed_type(&right),
                            self.context,
                        );
                        let maybe = self.context.evidence_type(&maybe);
                        self.relate(&left, &maybe);
                    }
                    _ => {
                        self.bind_literal("Bool", &left);
                        self.bind_literal("Bool", &right);
                    }
                }
                Some(self.resolve(&right))
            }
            SurfaceExpr::Binary {
                operator,
                left,
                right,
                ..
            } if matches!(operator.as_str(), ".." | "..=") => {
                let integer = self.context.resolution.owned_primitive(named("Int"));
                for bound in [left, right] {
                    let bound = self.expression(bound, environment)?;
                    self.relate(&bound, &integer);
                }
                Some(TypedType::Named {
                    name: "Range".to_owned(),
                    arguments: vec![integer],
                })
            }
            SurfaceExpr::Struct {
                name_span,
                type_arguments: None,
                items,
                ..
            } => self.struct_literal(*name_span, items, environment),
            SurfaceExpr::Member {
                receiver,
                field,
                span,
                type_arguments: None,
                ..
            } if self.context.target(*span).is_none() => {
                let receiver = self.expression(receiver, environment)?;
                let receiver = self.resolve(&receiver);
                let SemanticTypeKey::Struct { owner, arguments } =
                    self.context.semantic_value_from_typed_type(&receiver).key
                else {
                    return self.typed_expression(expression, environment);
                };
                let fields = self
                    .context
                    .semantic_types()
                    .instantiate_struct_fields(owner, &arguments)?;
                let field = fields.into_iter().find(|item| item.name == *field)?;
                Some(self.context.evidence_type(&field.type_ref))
            }
            SurfaceExpr::Block { items, result, .. } => {
                let mut environment = environment.clone();
                for item in items {
                    let SurfaceBlockItem::Let {
                        pattern,
                        type_ref,
                        value,
                        ..
                    } = item
                    else {
                        return None;
                    };
                    self.do_let(pattern, type_ref.as_ref(), value, &mut environment);
                }
                self.expression(result, &environment)
            }
            _ => self.typed_expression(expression, environment),
        }
    }

    fn condition(&mut self, condition: &SurfaceExpr, environment: &BTreeMap<SymbolId, Scheme>) {
        if let Some(condition) = self.expression(condition, environment) {
            self.bind_literal("Bool", &condition);
        }
    }

    fn generator(
        &mut self,
        pattern: &SurfacePattern,
        source: &SurfaceExpr,
        environment: &mut BTreeMap<SymbolId, Scheme>,
    ) {
        let source = self.expression(source, environment);
        let element = source.and_then(|source| {
            let source = self.resolve(&source);
            let (element, _) = self.context.select_iterable_evidence(source).ok()?;
            Some(element)
        });
        let element = element.unwrap_or_else(|| self.fresh());
        self.bind_pattern(pattern, &element, environment);
    }

    fn struct_literal(
        &mut self,
        name_span: seseragi_syntax::ByteSpan,
        items: &[SurfaceRecordItem],
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<TypedType> {
        let context = self.context;
        let owner = context.type_target(name_span)?;
        let declared = context.semantic_types().struct_type(owner)?;
        let arguments = declared
            .type_parameters
            .iter()
            .map(|_| context.semantic_value_from_typed_type(&self.fresh()))
            .collect::<Vec<_>>();
        let fields = context
            .semantic_types()
            .instantiate_struct_fields(owner, &arguments)?;
        let value = context.evidence_type(&SemanticValueType {
            type_ref: TypedType::Named {
                name: declared.name.clone(),
                arguments: arguments
                    .iter()
                    .map(|argument| argument.type_ref.clone())
                    .collect(),
            },
            key: SemanticTypeKey::Struct { owner, arguments },
        });
        for item in items {
            match item {
                SurfaceRecordItem::Field {
                    name, value: field, ..
                } => {
                    let field = self.expression(field, environment)?;
                    let declared = fields.iter().find(|field| field.name == *name)?;
                    self.relate(&field, &context.evidence_type(&declared.type_ref));
                }
                SurfaceRecordItem::Spread { value: spread, .. } => {
                    let spread = self.expression(spread, environment)?;
                    self.relate(&spread, &value);
                }
            }
        }
        Some(self.resolve(&value))
    }
}

fn monomorphic(value: TypedType) -> Scheme {
    Scheme {
        value,
        quantified: BTreeSet::new(),
        constraints: Vec::new(),
    }
}

/// The services, failure and success of an Effect or Stream.
fn effect_arguments_mut(value: &mut TypedType) -> Option<&mut [TypedType; 3]> {
    let arguments = match value {
        TypedType::Named { name, arguments } if name == "Effect" => arguments,
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if matches!(
            canonical.as_str(),
            "std/prelude::Effect" | "std/stream::Stream"
        ) =>
        {
            arguments
        }
        _ => return None,
    };
    arguments.as_mut_slice().try_into().ok()
}

/// What running an action of any monad produces.
fn payload(action: &TypedType) -> Option<TypedType> {
    match action {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            arguments.last().cloned()
        }
        _ => None,
    }
}

fn is_known(value: &TypedType) -> bool {
    variables(value).is_empty() && !typed_type_contains_hole(value)
}

fn variables_as_holes(value: &TypedType) -> TypedType {
    if variable(value).is_some() {
        return TypedType::Hole;
    }
    map_children(value, variables_as_holes)
}
