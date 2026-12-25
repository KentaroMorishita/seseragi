use super::*;

fn arity(name: &str) -> Option<usize> {
    match name {
        "std/effect::Continue" | "std/effect::Break" | "std/effect::ScheduleStop" => Some(0),
        "std/effect::attempt"
        | "std/effect::ScheduleContinue"
        | "std/effect::NegativeRecurrences"
        | "std/effect::schedule"
        | "std/effect::recurs"
        | "std/effect::whileInput"
        | "std/effect::NonPositiveParallelism"
        | "std/effect::parallelism"
        | "std/effect::unboundedParallelism"
        | "std/effect::parallel" => Some(1),
        "std/effect::spaced" | "std/effect::retry" | "std/effect::repeat" => Some(2),
        "std/effect::fromMaybe"
        | "std/effect::forEachUntil"
        | "std/effect::race"
        | "std/effect::timeout" => Some(2),
        "std/effect::timeoutFail"
        | "std/effect::forEachParallel"
        | "std/effect::traverseParallel" => Some(3),
        _ => None,
    }
}
fn named(name: &str, arguments: Vec<CoreType>) -> CoreType {
    CoreType::Named {
        name: name.into(),
        arguments,
    }
}
fn function(parameters: &[CoreType], result: CoreType) -> CoreType {
    parameters
        .iter()
        .rev()
        .fold(result, |result, parameter| CoreType::Function {
            parameter: Box::new(parameter.clone()),
            result: Box::new(result),
        })
}
/// Effect control operations that run Fibers and keep their state in Refs,
/// which need the tracked heap.
fn uses_fibers(name: &str) -> bool {
    matches!(
        name,
        "std/effect::parallel" | "std/effect::forEachParallel" | "std/effect::traverseParallel"
    )
}

/// Effect control operations that wait on the native Clock.
fn uses_clock(name: &str) -> bool {
    matches!(
        name,
        "std/effect::timeout"
            | "std/effect::timeoutFail"
            | "std/effect::retry"
            | "std/effect::repeat"
    )
}

/// `requirements & { clock: Clock }`, merged as the checker merges rows.
pub(super) fn with_clock(requirements: &CoreType) -> Result<CoreType> {
    let mut operands = match requirements {
        CoreType::RequirementMerge { operands } => operands.clone(),
        other => vec![other.clone()],
    };
    operands.push(CoreType::Record {
        closed: true,
        fields: vec![seseragi_lowering::CoreRecordField {
            name: "clock".into(),
            optional: false,
            type_ref: named("std/clock::Clock", vec![]),
        }],
    });
    let mut fields = BTreeMap::new();
    let mut other = Vec::new();
    for operand in operands {
        match operand {
            CoreType::Record {
                closed: true,
                fields: row,
            } => {
                for field in row {
                    if fields
                        .insert(field.name.clone(), field.clone())
                        .is_some_and(|previous| previous != field)
                    {
                        return Err("Rust backend: conflicting Clock requirement".into());
                    }
                }
            }
            operand => other.push(operand),
        }
    }
    let row = CoreType::Record {
        closed: true,
        fields: fields.into_values().collect(),
    };
    Ok(if other.is_empty() {
        row
    } else {
        other.push(row);
        CoreType::RequirementMerge { operands: other }
    })
}

/// Whether an operation that produces `actual` can stand where the checker
/// wrote `expected`. An Effect may be used where more services or a failure
/// are allowed, and a requirement row lists its fields in any order.
pub(super) fn fits_result(actual: &CoreType, expected: &CoreType) -> bool {
    let actual = records_in_name_order(actual);
    let expected = records_in_name_order(expected);
    local::widened_binding(&expected, &actual)
        .is_some_and(|widened| records_in_name_order(&widened) == expected)
}

/// The failure on the left of the `Either` that `attempt` succeeds with.
fn attempted_failure(result: &CoreType) -> Option<&CoreType> {
    let CoreType::Named { arguments, .. } = result else {
        return None;
    };
    match arguments.get(2)? {
        CoreType::Named { name, arguments } if name == "std/prelude::Either" => arguments.first(),
        _ => None,
    }
}

/// `ty` with every record's fields in name order.
pub(super) fn records_in_name_order(ty: &CoreType) -> CoreType {
    match ty {
        CoreType::Record { closed, fields } => {
            let mut fields = fields
                .iter()
                .map(|field| seseragi_lowering::CoreRecordField {
                    type_ref: records_in_name_order(&field.type_ref),
                    ..field.clone()
                })
                .collect::<Vec<_>>();
            fields.sort_by(|left, right| left.name.cmp(&right.name));
            CoreType::Record {
                closed: *closed,
                fields,
            }
        }
        CoreType::Named { name, arguments } => CoreType::Named {
            name: name.clone(),
            arguments: arguments.iter().map(records_in_name_order).collect(),
        },
        CoreType::Tuple { elements } => CoreType::Tuple {
            elements: elements.iter().map(records_in_name_order).collect(),
        },
        CoreType::Function { parameter, result } => CoreType::Function {
            parameter: Box::new(records_in_name_order(parameter)),
            result: Box::new(records_in_name_order(result)),
        },
        CoreType::RequirementMerge { operands } => CoreType::RequirementMerge {
            operands: operands.iter().map(records_in_name_order).collect(),
        },
        other => other.clone(),
    }
}

fn effect_arguments(ty: &CoreType) -> Result<&[CoreType]> {
    match ty {
        CoreType::Named { name, arguments }
            if name == "std/prelude::Effect" && arguments.len() == 3 =>
        {
            Ok(arguments)
        }
        _ => Err("Rust backend: Effect control requires canonical Effect".into()),
    }
}

impl Backend<'_> {
    /// `fail (Right 1)` can fail with any `Either<E, Int>`. No value has the
    /// type `E`, so `Never` stands for it.
    pub(super) fn close_open_types(&self, ty: &CoreType, scope: &Scope) -> CoreType {
        let close = |ty: &CoreType| self.close_open_types(ty, scope);
        match ty {
            CoreType::Named { name, arguments }
                if arguments.is_empty()
                    && !name.contains("::")
                    && self.declared_method_type_kind(ty, scope).is_none() =>
            {
                named("std/prelude::Never", vec![])
            }
            CoreType::Named { name, arguments } => CoreType::Named {
                name: name.clone(),
                arguments: arguments.iter().map(close).collect(),
            },
            CoreType::ExternalNamed {
                name,
                canonical,
                arguments,
            } => CoreType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: arguments.iter().map(close).collect(),
            },
            CoreType::Function { parameter, result } => CoreType::Function {
                parameter: Box::new(close(parameter)),
                result: Box::new(close(result)),
            },
            CoreType::Tuple { elements } => CoreType::Tuple {
                elements: elements.iter().map(close).collect(),
            },
            CoreType::Record { closed, fields } => CoreType::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| seseragi_lowering::CoreRecordField {
                        type_ref: close(&field.type_ref),
                        ..field.clone()
                    })
                    .collect(),
            },
            other => other.clone(),
        }
    }

    /// A reference that is not applied keeps the declaration's requirement
    /// row, such as `R & { clock: Clock }`. Each operand of that merge must
    /// itself be a value-kind row; the merge then stands for a closed record.
    fn without_requirement_merges(&self, ty: &CoreType, scope: &Scope) -> Option<CoreType> {
        Some(match ty {
            CoreType::RequirementMerge { operands } => {
                for operand in operands {
                    let operand = self.without_requirement_merges(operand, scope)?;
                    if self.declared_method_type_kind(&operand, scope) != Some(0) {
                        return None;
                    }
                }
                CoreType::Record {
                    closed: true,
                    fields: vec![],
                }
            }
            CoreType::Named { name, arguments } => CoreType::Named {
                name: name.clone(),
                arguments: arguments
                    .iter()
                    .map(|argument| self.without_requirement_merges(argument, scope))
                    .collect::<Option<_>>()?,
            },
            CoreType::ExternalNamed {
                name,
                canonical,
                arguments,
            } => CoreType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: arguments
                    .iter()
                    .map(|argument| self.without_requirement_merges(argument, scope))
                    .collect::<Option<_>>()?,
            },
            CoreType::Function { parameter, result } => CoreType::Function {
                parameter: Box::new(self.without_requirement_merges(parameter, scope)?),
                result: Box::new(self.without_requirement_merges(result, scope)?),
            },
            CoreType::Tuple { elements } => CoreType::Tuple {
                elements: elements
                    .iter()
                    .map(|element| self.without_requirement_merges(element, scope))
                    .collect::<Option<_>>()?,
            },
            CoreType::Record { closed, fields } => CoreType::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| {
                        Some(seseragi_lowering::CoreRecordField {
                            type_ref: self.without_requirement_merges(&field.type_ref, scope)?,
                            ..field.clone()
                        })
                    })
                    .collect::<Option<_>>()?,
            },
            other => other.clone(),
        })
    }

    fn effect_control_type(
        &self,
        name: &str,
        arguments: &[CoreExpr],
        result: &CoreType,
        evidence: &[CoreCallEvidence],
        scope: &Scope,
    ) -> Result<usize> {
        if self.program_wasm_library {
            return Err(
                "program WASM: native Effect control requires a target-specific ABI proof".into(),
            );
        }
        let arity = arity(name).expect("known Effect control");
        if scope.has_unproven_type_scope() || arguments.len() > arity {
            return Err("Rust backend: unproven Effect control source application".into());
        }
        let supplied = arguments
            .iter()
            .map(|argument| {
                local::method_argument_type(argument)
                    .ok_or_else(|| "Rust backend: missing Effect control argument type".into())
            })
            .collect::<Result<Vec<_>>>()?;
        let full = self.close_open_types(&function(&supplied, result.clone()), scope);
        if self
            .without_requirement_merges(&full, scope)
            .is_none_or(|full| self.declared_method_type_kind(&full, scope) != Some(0))
        {
            return Err("Rust backend: Effect control requires value-kind source/result".into());
        }
        let full = self.local_canonical_type(&full, scope)?;
        let mut output = &full;
        let mut parameters = Vec::new();
        for _ in 0..arity {
            let CoreType::Function { parameter, result } = output else {
                return Err("Rust backend: missing Effect control source arity".into());
            };
            parameters.push(parameter.as_ref().clone());
            output = result;
        }
        let control = named("std/effect::LoopControl", vec![]);
        let expected = match name {
            "std/effect::Continue" | "std/effect::Break" => control,
            "std/effect::attempt" => {
                let slots = effect_arguments(&parameters[0])?;
                // An Effect that cannot fail gives any type on the left.
                let failure = attempted_failure(output)
                    .filter(|expected| {
                        local::widened_failure(&slots[1], expected) == Some(*expected)
                    })
                    .unwrap_or(&slots[1])
                    .clone();
                named(
                    "std/prelude::Effect",
                    vec![
                        slots[0].clone(),
                        named("std/prelude::Never", vec![]),
                        named("std/prelude::Either", vec![failure, slots[2].clone()]),
                    ],
                )
            }
            "std/effect::fromMaybe" => {
                let CoreType::Named { name, arguments } = &parameters[1] else {
                    return Err("Rust backend: fromMaybe requires canonical Maybe".into());
                };
                if name != "std/prelude::Maybe" || arguments.len() != 1 {
                    return Err(
                        "Rust backend: fromMaybe canonical Maybe owner/arity mismatch".into(),
                    );
                }
                // It uses no service, so its environment can be any.
                named(
                    "std/prelude::Effect",
                    vec![
                        effect_arguments(output)?[0].clone(),
                        parameters[0].clone(),
                        arguments[0].clone(),
                    ],
                )
            }
            "std/effect::forEachUntil" => {
                let [selected] = evidence else {
                    return Err("Rust backend: forEachUntil requires selected Iterable".into());
                };
                self.validate_iterable_evidence(selected, scope)?;
                let CoreType::Function { parameter, result } = &parameters[0] else {
                    return Err("Rust backend: forEachUntil requires an action".into());
                };
                let slots = effect_arguments(result)?;
                if self.local_canonical_type(&selected.constraint.arguments[0], scope)?
                    != parameters[1]
                    || self.local_canonical_type(&selected.constraint.arguments[1], scope)?
                        != **parameter
                    || slots[2] != control
                {
                    return Err(
                        "Rust backend: forEachUntil source, element or LoopControl mismatch".into(),
                    );
                }
                named(
                    "std/prelude::Effect",
                    vec![
                        slots[0].clone(),
                        slots[1].clone(),
                        named("std/prelude::Unit", vec![]),
                    ],
                )
            }
            "std/effect::timeout" | "std/effect::timeoutFail" => {
                let offset = usize::from(name == "std/effect::timeoutFail");
                let slots = effect_arguments(&parameters[offset + 1])?;
                // The checker widens a `Never` failure to the other's type.
                let failure = if offset == 0 {
                    Some(slots[1].clone())
                } else {
                    local::widened_failure(&slots[1], &parameters[0]).cloned()
                };
                let Some(failure) =
                    failure.filter(|_| parameters[offset] == named("std/time::Duration", vec![]))
                else {
                    return Err("Rust backend: timeout Duration or error type mismatch".into());
                };
                named(
                    "std/prelude::Effect",
                    vec![
                        with_clock(&slots[0])?,
                        failure,
                        if offset == 0 {
                            named("std/prelude::Maybe", vec![slots[2].clone()])
                        } else {
                            slots[2].clone()
                        },
                    ],
                )
            }
            "std/effect::ScheduleStop" => named("std/effect::ScheduleDecision", vec![]),
            "std/effect::ScheduleContinue" => {
                if parameters[0] != named("std/time::Duration", vec![]) {
                    return Err("Rust backend: ScheduleContinue requires a Duration".into());
                }
                named("std/effect::ScheduleDecision", vec![])
            }
            "std/effect::NegativeRecurrences" => {
                if parameters[0] != named("std/prelude::Int", vec![]) {
                    return Err("Rust backend: NegativeRecurrences requires an Int".into());
                }
                named("std/effect::ScheduleError", vec![])
            }
            "std/effect::schedule" | "std/effect::whileInput" => {
                let input = match (&parameters[0], name) {
                    (CoreType::Function { parameter, result }, "std/effect::schedule")
                        if **parameter == named("std/prelude::Int", vec![]) =>
                    {
                        match result.as_ref() {
                            CoreType::Function { parameter, result }
                                if **result == named("std/effect::ScheduleDecision", vec![]) =>
                            {
                                parameter.as_ref().clone()
                            }
                            _ => return Err("Rust backend: schedule requires a decision".into()),
                        }
                    }
                    (CoreType::Function { parameter, result }, "std/effect::whileInput")
                        if **result == named("std/prelude::Bool", vec![]) =>
                    {
                        parameter.as_ref().clone()
                    }
                    _ => return Err("Rust backend: unproven Schedule constructor".into()),
                };
                named("std/effect::Schedule", vec![input])
            }
            "std/effect::recurs" | "std/effect::spaced" => {
                if parameters[0] != named("std/prelude::Int", vec![])
                    || (name == "std/effect::spaced"
                        && parameters[1] != named("std/time::Duration", vec![]))
                {
                    return Err("Rust backend: Schedule count or delay mismatch".into());
                }
                // The input type comes only from the result.
                match output {
                    CoreType::Named { name, arguments }
                        if name == "std/prelude::Either"
                            && arguments.len() == 2
                            && arguments[0] == named("std/effect::ScheduleError", vec![])
                            && matches!(&arguments[1], CoreType::Named { name, arguments }
                                if name == "std/effect::Schedule" && arguments.len() == 1) =>
                    {
                        output.clone()
                    }
                    _ => return Err("Rust backend: Schedule result mismatch".into()),
                }
            }
            "std/effect::retry" | "std/effect::repeat" => {
                let slots = effect_arguments(&parameters[1])?;
                let CoreType::Named {
                    name: schedule,
                    arguments: input,
                } = &parameters[0]
                else {
                    return Err("Rust backend: retry and repeat require a Schedule".into());
                };
                // A retried Effect that cannot fail takes any Schedule.
                let failure = match (name, input.as_slice()) {
                    _ if schedule != "std/effect::Schedule" => None,
                    ("std/effect::retry", [input]) => {
                        local::widened_failure(&slots[1], input).filter(|failure| *failure == input)
                    }
                    (_, [input]) if *input == slots[2] => Some(&slots[1]),
                    _ => None,
                }
                .ok_or("Rust backend: Schedule input does not match the Effect")?;
                named(
                    "std/prelude::Effect",
                    vec![with_clock(&slots[0])?, failure.clone(), slots[2].clone()],
                )
            }
            "std/effect::race" => {
                effect_arguments(&parameters[0])?;
                // The checker widens the services and a `Never` failure, so
                // the two types may still differ there.
                local::widened_binding(&parameters[0], &parameters[1])
                    .ok_or("Rust backend: race requires two Effects of one type")?
            }
            "std/effect::NonPositiveParallelism" => {
                if parameters[0] != named("std/prelude::Int", vec![]) {
                    return Err("Rust backend: NonPositiveParallelism requires an Int".into());
                }
                named("std/effect::ParallelismError", vec![])
            }
            "std/effect::parallelism" => {
                if parameters[0] != named("std/prelude::Int", vec![]) {
                    return Err("Rust backend: parallelism requires an Int".into());
                }
                named(
                    "std/prelude::Either",
                    vec![
                        named("std/effect::ParallelismError", vec![]),
                        named("std/effect::Parallelism", vec![]),
                    ],
                )
            }
            "std/effect::unboundedParallelism" => {
                if parameters[0] != named("std/prelude::Unit", vec![]) {
                    return Err("Rust backend: unboundedParallelism requires Unit".into());
                }
                named("std/effect::Parallelism", vec![])
            }
            "std/effect::parallel" => {
                let CoreType::Named { name, arguments } = &parameters[0] else {
                    return Err("Rust backend: parallel requires an Array of Effects".into());
                };
                if name != "std/prelude::Array" || arguments.len() != 1 {
                    return Err("Rust backend: parallel requires an Array of Effects".into());
                }
                let slots = effect_arguments(&arguments[0])?;
                named(
                    "std/prelude::Effect",
                    vec![
                        slots[0].clone(),
                        slots[1].clone(),
                        named("std/prelude::Array", vec![slots[2].clone()]),
                    ],
                )
            }
            "std/effect::forEachParallel" | "std/effect::traverseParallel" => {
                let [selected] = evidence else {
                    return Err(
                        "Rust backend: parallel traversal requires selected Reducible".into(),
                    );
                };
                self.validate_prelude_reducible(selected, scope)?;
                let CoreType::Function { parameter, result } = &parameters[1] else {
                    return Err("Rust backend: parallel traversal requires an action".into());
                };
                let slots = effect_arguments(result)?;
                if parameters[0] != named("std/effect::Parallelism", vec![])
                    || self.local_canonical_type(&selected.constraint.arguments[0], scope)?
                        != parameters[2]
                    || self.local_canonical_type(&selected.constraint.arguments[1], scope)?
                        != **parameter
                    || (name == "std/effect::forEachParallel"
                        && slots[2] != named("std/prelude::Unit", vec![]))
                {
                    return Err(
                        "Rust backend: parallel traversal Parallelism, source or element mismatch"
                            .into(),
                    );
                }
                named(
                    "std/prelude::Effect",
                    vec![
                        slots[0].clone(),
                        slots[1].clone(),
                        if name == "std/effect::forEachParallel" {
                            named("std/prelude::Unit", vec![])
                        } else {
                            named("std/prelude::Array", vec![slots[2].clone()])
                        },
                    ],
                )
            }
            _ => unreachable!(),
        };
        if !matches!(
            name,
            "std/effect::forEachUntil"
                | "std/effect::forEachParallel"
                | "std/effect::traverseParallel"
        ) && !evidence.is_empty()
        {
            return Err("Rust backend: unexpected Effect control dictionary".into());
        }
        if !fits_result(&expected, output) {
            return Err("Rust backend: Effect control canonical result mismatch".into());
        }
        Ok(arity)
    }

    fn effect_control_callable(
        &mut self,
        name: &str,
        arity: usize,
        evidence: &[CoreCallEvidence],
        scope: &Scope,
    ) -> Result<String> {
        let dictionary = "\0effect_control_dictionaries".to_owned();
        let names: Vec<_> = (0..arity)
            .map(|i| format!("\0effect_control_argument_{i}"))
            .collect();
        let args = names
            .iter()
            .map(|n| format!("{}.clone()", id(n)))
            .collect::<Vec<_>>()
            .join(",");
        let mut body = format!(
            "native_effect_control({}, native_map_dictionaries(&{}), vec![{args}])",
            quoted(name),
            id(&dictionary)
        );
        for i in (0..arity).rev() {
            let mut captures: Scope = names[..i].iter().cloned().collect();
            captures.insert(dictionary.clone());
            body = Self::closure(&names[i], &body, &captures);
        }
        let dictionaries = self.evidence(evidence, scope)?;
        Ok(format!(
            "{{ let {}=V::Tuple(Shared::new({dictionaries})); {body} }}",
            id(&dictionary)
        ))
    }

    pub(super) fn effect_control_reference(
        &mut self,
        name: &str,
        evidence: &[CoreCallEvidence],
        type_ref: &CoreType,
        origin: &seseragi_lowering::SourceSpan,
        scope: &Scope,
    ) -> Result<Option<String>> {
        if arity(name).is_none() || scope.contains(name) {
            return Ok(None);
        }
        let arity = self.effect_control_type(name, &[], type_ref, evidence, scope)?;
        if uses_clock(name) {
            self.require_clock("std/clock::sleep", origin)?;
        }
        self.capabilities.insert("effect-sync".into());
        if uses_fibers(name) {
            self.capabilities
                .extend(["fiber".into(), "deferred".into(), "ref".into()]);
        }
        Ok(Some(
            self.effect_control_callable(name, arity, evidence, scope)?,
        ))
    }

    pub(super) fn effect_control_call(
        &mut self,
        expr: &CoreExpr,
        scope: &Scope,
    ) -> Result<Option<String>> {
        let (name, arguments, result, evidence) = match expr {
            CoreExpr::Call {
                callee,
                arguments,
                type_ref,
                evidence,
                ..
            } => (callee, arguments, type_ref.clone(), evidence.as_slice()),
            CoreExpr::EffectInvoke {
                callee,
                arguments,
                requirements,
                failure,
                success,
                evidence,
                ..
            } => (
                callee,
                arguments,
                named(
                    "std/prelude::Effect",
                    vec![requirements.clone(), failure.clone(), success.clone()],
                ),
                evidence.as_slice(),
            ),
            CoreExpr::EffectOperation {
                operation,
                arguments,
                requirements,
                failure,
                success,
                ..
            } => (
                operation,
                arguments,
                named(
                    "std/prelude::Effect",
                    vec![requirements.clone(), failure.clone(), success.clone()],
                ),
                &[][..],
            ),
            _ => return Ok(None),
        };
        if arity(name).is_none() || scope.contains(name) {
            return Ok(None);
        }
        if let CoreExpr::Call {
            trait_dispatch,
            deferred_evidence_parameters,
            deferred_evidence_type_constructor_parameters,
            evidence_argument_index,
            ..
        } = expr
        {
            if trait_dispatch.is_some()
                || !deferred_evidence_type_constructor_parameters.is_empty()
                || evidence_argument_index.is_some()
            {
                return Err("Rust backend: unproven Effect control source stages".into());
            }
            if !deferred_evidence_parameters.is_empty() {
                if arguments.len() + deferred_evidence_parameters.len() != arity(name).unwrap() {
                    return Err(
                        "Rust backend: Effect control deferred source arity mismatch".into(),
                    );
                }
                let mut remaining = &result;
                for deferred in deferred_evidence_parameters {
                    let CoreType::Function { parameter, result } = remaining else {
                        return Err(
                            "Rust backend: missing Effect control deferred source stage".into()
                        );
                    };
                    if self.local_canonical_type(parameter, scope)?
                        != self.local_canonical_type(deferred, scope)?
                    {
                        return Err(
                            "Rust backend: Effect control deferred source type mismatch".into()
                        );
                    }
                    remaining = result;
                }
            }
        }
        let arity = self.effect_control_type(name, arguments, &result, evidence, scope)?;
        if uses_clock(name) {
            self.require_clock("std/clock::sleep", core_expr_origin(expr))?;
        }
        self.capabilities.insert("effect-sync".into());
        if uses_fibers(name) {
            self.capabilities
                .extend(["fiber".into(), "deferred".into(), "ref".into()]);
        }
        if arguments.len() == arity {
            self.direct_calls += 1;
            let dictionaries = self.evidence(evidence, scope)?;
            return Ok(Some(format!(
                "native_effect_control({}, {dictionaries}, vec![{}])",
                quoted(name),
                self.expressions(arguments, scope)?
            )));
        }
        let value = self.fresh();
        let callable = self.effect_control_callable(name, arity, evidence, scope)?;
        let mut body = format!("{{ let mut {value}={callable};");
        for argument in arguments {
            body.push_str(&format!(
                "{value}={value}.apply({});",
                self.expr(argument, scope)?
            ));
        }
        body.push_str(&format!("{value} }}"));
        Ok(Some(body))
    }
}
