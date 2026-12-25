//! Reads of a top-level value that can run before the value is initialized.
//!
//! The semantic check stops the reads it can prove. A function kept in a data
//! value, such as `box.f` of `let box = Box { f: \x -> x + later }`, can still
//! run earlier. The host's `const` rules do not find such a read: a bundler
//! writes `var`, or inlines the value. The generated code checks it instead.
use crate::{
    CoreBinding, CoreComprehensionClause, CoreExpr, CoreInstanceImplementation, CoreModule,
    CoreMonadDoStatement, CoreParameter, CorePattern, CoreStatement, CoreTemplatePart,
};
use std::collections::{BTreeMap, BTreeSet};

/// The reads that must check, by source position and spelling.
pub(super) type InitializationReads = BTreeSet<(usize, String)>;

/// Instance methods have no symbol of their own and share this one.
const INSTANCES: &str = "";

pub(super) fn initialization_reads(module: &CoreModule) -> InitializationReads {
    let mut checked = InitializationReads::new();
    if module.bindings.iter().all(is_inert) {
        return checked;
    }
    let positions = module
        .bindings
        .iter()
        .enumerate()
        .map(|(index, binding)| (binding.symbol.as_str(), index))
        .collect::<BTreeMap<_, _>>();
    let mut reads = BTreeMap::<&str, Vec<Read>>::new();
    for binding in &module.bindings {
        reads.insert(&binding.symbol, module_reads(&[], &binding.value));
    }
    for function in &module.functions {
        reads.insert(
            &function.symbol,
            module_reads(&function.parameters, &function.body),
        );
    }
    let methods = module
        .instances
        .iter()
        .filter_map(|instance| match &instance.implementation {
            CoreInstanceImplementation::UserDefined { methods } => Some(methods),
            _ => None,
        })
        .flatten()
        .flat_map(|method| module_reads(&method.parameters, &method.body))
        .collect();
    reads.insert(INSTANCES, methods);

    // Initializers run in order, so the first one that reaches a declaration
    // decides which values that declaration can find uninitialized.
    let mut visited = BTreeSet::new();
    for (index, binding) in module.bindings.iter().enumerate() {
        if is_inert(binding) {
            continue;
        }
        // Evidence is not followed: any initializer may select an instance.
        let mut pending = vec![binding.symbol.clone(), INSTANCES.to_owned()];
        while let Some(owner) = pending.pop() {
            let Some(names) = reads.get(owner.as_str()) else {
                continue;
            };
            if !visited.insert(owner) {
                continue;
            }
            for (start, name) in names {
                // Core spells a value of its own module with or without the
                // module name.
                let symbol = if reads.contains_key(name.as_str()) {
                    name.clone()
                } else {
                    format!("{}::{name}", module.module)
                };
                if positions
                    .get(symbol.as_str())
                    .is_some_and(|target| *target >= index)
                {
                    checked.insert((*start, name.clone()));
                }
                pending.push(symbol);
            }
        }
    }
    checked
}

type Read = (usize, String);

/// The names that `body` reads from outside itself.
fn module_reads(parameters: &[CoreParameter], body: &CoreExpr) -> Vec<Read> {
    let mut reader = Reader::default();
    reader.with_parameters(parameters, |reader| reader.expression(body));
    reader.reads
}

#[derive(Default)]
struct Reader {
    scope: Vec<String>,
    reads: Vec<Read>,
}

impl Reader {
    fn scoped(&mut self, visit: impl FnOnce(&mut Self)) {
        let depth = self.scope.len();
        visit(self);
        self.scope.truncate(depth);
    }

    fn with_parameters(&mut self, parameters: &[CoreParameter], visit: impl FnOnce(&mut Self)) {
        self.scoped(|reader| {
            let names = parameters.iter().map(|parameter| parameter.id.clone());
            reader.scope.extend(names);
            visit(reader);
        });
    }

    fn read(&mut self, name: &str, start: usize) {
        if !self.scope.iter().any(|local| local == name) {
            self.reads.push((start, name.to_owned()));
        }
    }

    fn all<'a>(&mut self, expressions: impl IntoIterator<Item = &'a CoreExpr>) {
        for expression in expressions {
            self.expression(expression);
        }
    }

    fn expression(&mut self, expression: &CoreExpr) {
        match expression {
            CoreExpr::Variable { name, origin, .. } => self.read(name, origin.start),
            CoreExpr::Call {
                callee,
                arguments,
                origin,
                ..
            }
            | CoreExpr::EffectInvoke {
                callee,
                arguments,
                origin,
                ..
            } => {
                self.read(callee, origin.start);
                self.all(arguments);
            }
            CoreExpr::Lambda {
                parameter, body, ..
            } => self.with_parameters(std::slice::from_ref(parameter), |reader| {
                reader.expression(body)
            }),
            CoreExpr::Tuple { elements, .. }
            | CoreExpr::Array { elements, .. }
            | CoreExpr::List { elements, .. } => self.all(elements),
            CoreExpr::FieldAccess { receiver, .. }
            | CoreExpr::OptionalFieldAccess { receiver, .. } => self.expression(receiver),
            CoreExpr::Record { items, .. } => self.all(items.iter().map(|item| item.value())),
            CoreExpr::Template { parts, .. } => {
                self.all(parts.iter().filter_map(|part| match part {
                    CoreTemplatePart::Interpolation { value, .. } => Some(value),
                    _ => None,
                }))
            }
            CoreExpr::ArrayComprehension {
                element, clauses, ..
            }
            | CoreExpr::ListComprehension {
                element, clauses, ..
            } => self.scoped(|reader| {
                for clause in clauses {
                    match clause {
                        CoreComprehensionClause::Generator {
                            pattern, source, ..
                        } => {
                            reader.expression(source);
                            reader.bind(pattern);
                        }
                        CoreComprehensionClause::Guard { condition, .. } => {
                            reader.expression(condition)
                        }
                    }
                }
                reader.expression(element);
            }),
            CoreExpr::Binary { left, right, .. } => {
                self.expression(left);
                self.expression(right);
            }
            CoreExpr::Unary { operand, .. } => self.expression(operand),
            CoreExpr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition);
                self.expression(then_branch);
                self.expression(else_branch);
            }
            CoreExpr::Decision {
                scrutinee,
                branches,
                ..
            } => {
                self.expression(scrutinee);
                for branch in branches {
                    self.scoped(|reader| {
                        let names = branch.bindings.iter().map(|binding| binding.name.clone());
                        reader.scope.extend(names);
                        reader.all(&branch.guard);
                        reader.expression(&branch.value);
                    });
                }
            }
            CoreExpr::EffectOperation { arguments, .. } => self.all(arguments),
            CoreExpr::Sequence {
                statements, result, ..
            } => self.scoped(|reader| {
                for statement in statements {
                    reader.enter_group(statement, statements);
                    reader.statement(statement);
                }
                reader.expression(result);
            }),
            CoreExpr::MonadDo {
                statements, result, ..
            } => self.scoped(|reader| {
                for statement in statements {
                    match statement {
                        CoreMonadDoStatement::Expression { value } => reader.expression(value),
                        CoreMonadDoStatement::PureLet { name, value, .. }
                        | CoreMonadDoStatement::Bind { name, value, .. } => {
                            reader.expression(value);
                            reader.scope.push(name.clone());
                        }
                    }
                }
                reader.expression(result);
            }),
            CoreExpr::Unit { .. }
            | CoreExpr::Integer { .. }
            | CoreExpr::Float64 { .. }
            | CoreExpr::String { .. }
            | CoreExpr::Char { .. }
            | CoreExpr::Boolean { .. } => {}
        }
    }

    /// The functions of a `rec` group see each other before their declaration.
    fn enter_group(&mut self, first: &CoreStatement, statements: &[CoreStatement]) {
        let CoreStatement::LocalFunction {
            rec_group: Some(entered),
            ..
        } = first
        else {
            return;
        };
        for statement in statements {
            if let CoreStatement::LocalFunction {
                rec_group: Some(group),
                name,
                ..
            } = statement
            {
                if group == entered {
                    self.scope.push(name.clone());
                }
            }
        }
    }

    fn statement(&mut self, statement: &CoreStatement) {
        match statement {
            CoreStatement::Effect { value, .. } => self.expression(value),
            CoreStatement::PureLet { name, value, .. }
            | CoreStatement::Bind { name, value, .. } => {
                self.expression(value);
                self.scope.push(name.clone());
            }
            CoreStatement::LocalFunction {
                name,
                parameters,
                body,
                initializer_in_outer_scope,
                ..
            } => {
                if !*initializer_in_outer_scope {
                    self.scope.push(name.clone());
                }
                self.with_parameters(parameters, |reader| reader.expression(body));
                if *initializer_in_outer_scope {
                    self.scope.push(name.clone());
                }
            }
        }
    }

    fn bind(&mut self, pattern: &CorePattern) {
        match pattern {
            CorePattern::Binding { name, .. } => self.scope.push(name.clone()),
            CorePattern::Constructor { argument, .. } => {
                if let Some(argument) = argument {
                    self.bind(argument);
                }
            }
            CorePattern::Tuple { elements, .. } => {
                for element in elements {
                    self.bind(element);
                }
            }
            CorePattern::Array { elements, rest, .. }
            | CorePattern::List { elements, rest, .. } => {
                for element in elements {
                    self.bind(element);
                }
                if let Some(rest) = rest {
                    self.bind(rest);
                }
            }
            CorePattern::Record { fields, .. } => {
                for field in fields {
                    self.bind(&field.pattern);
                }
            }
            CorePattern::Integer { .. }
            | CorePattern::Char { .. }
            | CorePattern::String { .. }
            | CorePattern::Boolean { .. }
            | CorePattern::Wildcard { .. }
            | CorePattern::Invalid { .. } => {}
        }
    }
}

/// An initializer that calls nothing cannot run a function too early.
fn is_inert(binding: &CoreBinding) -> bool {
    fn inert(value: &CoreExpr) -> bool {
        match value {
            CoreExpr::Lambda { .. }
            | CoreExpr::Unit { .. }
            | CoreExpr::Integer { .. }
            | CoreExpr::Float64 { .. }
            | CoreExpr::Char { .. }
            | CoreExpr::String { .. }
            | CoreExpr::Boolean { .. }
            | CoreExpr::Variable { .. } => true,
            CoreExpr::Tuple { elements, .. }
            | CoreExpr::Array { elements, .. }
            | CoreExpr::List { elements, .. } => elements.iter().all(inert),
            CoreExpr::Record { items, .. } => items.iter().all(|item| inert(item.value())),
            _ => false,
        }
    }
    inert(&binding.value)
}
