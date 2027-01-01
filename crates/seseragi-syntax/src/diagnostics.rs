use crate::cst::parse_cst_from_tokens;
use crate::lexer::lex;
use crate::literal::decode_template_text;
use crate::surface::parse_surface_ast_from_tokens;
use crate::surface_model::SurfaceDecl;
use crate::template::{scan_template, TemplateChunk};
use crate::{decode_string_literal, LiteralDecodeError};
use crate::{CstArtifact, CstError, CstMissing, CstNode, Token, TokenKind};
use serde::Serialize;

mod expression_failures;
mod guidance;
mod mistakes;
mod surface_errors;
pub(crate) use surface_errors::written_types;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticArtifact {
    pub schema: u32,
    pub source: String,
    #[serde(rename = "positionEncoding")]
    pub position_encoding: String,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(into = "DiagnosticWire")]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub id: String,
    pub code: String,
    pub severity: DiagnosticSeverity,
    #[serde(rename = "messageKey")]
    pub message_key: String,
    pub primary: ByteRange,
    pub related: Vec<RelatedDiagnostic>,
    pub fixes: Vec<DiagnosticFix>,
    pub type_difference: Option<TypeDifference>,
    /// What type checking found, kept for `lint --explain`. It is not part of
    /// the serialized diagnostic.
    pub inference_conflict: Option<InferenceExplanation>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticWire {
    #[serde(skip_serializing_if = "Option::is_none")]
    lint: Option<LintEvidence>,
    id: String,
    code: String,
    severity: DiagnosticSeverity,
    message_key: String,
    message: String,
    primary: ByteRange,
    related: Vec<RelatedDiagnostic>,
    labels: Vec<RelatedDiagnostic>,
    notes: Vec<String>,
    helps: Vec<String>,
    fixes: Vec<DiagnosticFix>,
    expected_type: Option<String>,
    actual_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    type_difference: Option<TypeDifference>,
}

impl From<Diagnostic> for DiagnosticWire {
    fn from(diagnostic: Diagnostic) -> Self {
        let (expected_type, actual_type) = diagnostic.expected_actual_types();
        Self {
            lint: diagnostic.lint_evidence(),
            message: diagnostic.message(),
            labels: diagnostic.related.clone(),
            notes: diagnostic.notes(),
            helps: diagnostic.helps(),
            expected_type,
            actual_type,
            type_difference: diagnostic.type_difference.clone(),
            id: diagnostic.id,
            code: diagnostic.code,
            severity: diagnostic.severity,
            message_key: diagnostic.message_key,
            primary: diagnostic.primary,
            related: diagnostic.related,
            fixes: diagnostic.fixes,
        }
    }
}

/// Machine-readable authoring policy; evidence remains in `related` with UTF-8 ranges.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LintEvidence {
    pub rule_id: String,
    pub category: &'static str,
    pub confidence: &'static str,
    pub fix_safety: &'static str,
    pub non_fixable_reason: &'static str,
}

impl Diagnostic {
    pub fn lint_evidence(&self) -> Option<LintEvidence> {
        let non_fixable_reason = match self.message_key.as_str() {
            "lint.deprecated-symbol" => "A replacement can have a different contract; migration requires author intent.",
            "lint.unused-local-binding" | "lint.unused-private-declaration" => "Removing initialization or evaluation may change observable behavior.",
            "lint.unused-import" => "Removing an import may remove observable module initialization or instance availability.",
            "lint.discarded-effect" => "Executing a discarded Effect or deleting its construction requires author intent.",
            "lint.discarded-resource" => "Resource lifetime and release location require author intent.",
            "lint.constant-condition" => "Removing a branch can remove type checking evidence or comments; no automatic edit is offered.",
            "lint.readonly-signal-parameter" => "Changing a public callable type requires consumer and compatibility intent; no automatic annotation edit is offered.",
            _ => return None,
        };
        Some(LintEvidence {
            rule_id: self.code.clone(),
            category: "deterministic",
            confidence: "proven",
            fix_safety: "non-fixable",
            non_fixable_reason,
        })
    }

    pub fn message(&self) -> String {
        match self.message_key.as_str() {
            "internal.compiler-error" => "Internal compiler error".to_owned(),
            "target.unsupported-feature" => "The target cannot compile this code".to_owned(),
            "name.unresolved" => "Name could not be resolved".to_owned(),
            "name.constructor-as-struct" => "A constructor takes one value, not fields".to_owned(),
            "name.struct-as-function" => "A struct is built from its fields".to_owned(),
            "name.type-as-value" => "A type cannot be used as a value".to_owned(),
            "struct.construction-on-non-struct" => {
                "Only a struct is built as `Name { ... }`".to_owned()
            }
            "todo.placeholder" => "A `todo` placeholder is left in this module".to_owned(),
            "operator.invalid-spelling" => {
                "This symbol cannot be declared as an operator".to_owned()
            }
            "operator.reserved-spelling" => "The language reserves this operator symbol".to_owned(),
            "operator.concatenation-unknown" => "`++` is not an operator".to_owned(),
            "operator.comparison-chain" => "Comparison operators cannot be chained".to_owned(),
            "impl.unused-type-parameter" => {
                "An impl type parameter must appear in the impl target".to_owned()
            }
            "impl.trait-instance" => "A trait instance is declared with `instance`".to_owned(),
            "foreign.boundary-type-unsupported" => {
                "This type cannot cross the foreign boundary".to_owned()
            }
            "foreign.pure-result-promise" => {
                "A pure foreign function cannot return a promise".to_owned()
            }
            "foreign.task-result-promise" => {
                "A foreign task names the type inside the promise".to_owned()
            }
            "foreign.rest-parameter-not-array" => "A rest parameter takes an `Array`".to_owned(),
            "foreign.callback-lifetime-not-function" => "Only a callback has a lifetime".to_owned(),
            "foreign.callback-lifetime-requires-task" => {
                "Only a `task` may keep a callback after it returns".to_owned()
            }
            "foreign.retained-without-release" => {
                "A retained callback has no release Task".to_owned()
            }
            "foreign.registration-type" => "A registration needs its own opaque type".to_owned(),
            "foreign.release-duplicate" => "This registration has two release Tasks".to_owned(),
            "foreign.release-target" => {
                "A release Task names a function with a retained callback".to_owned()
            }
            "foreign.release-signature" => {
                "A release Task takes the registration and returns `Unit`".to_owned()
            }
            "trait.instance-derived-and-explicit" => {
                "This instance is both derived and written out".to_owned()
            }
            "newtype.cycle" => "A newtype cannot contain itself".to_owned(),
            "effect.recursive-result-required" => {
                "A recursive effect function needs a result type".to_owned()
            }
            "effect.compact-failure-conflict" => {
                "This effect function can fail with more than one error type".to_owned()
            }
            "effect.service-type-conflict" => {
                "Two actions need one service name with different types".to_owned()
            }
            "expression.type-annotation" => {
                "An expression cannot carry a type annotation".to_owned()
            }
            "module.value-expected" | "module.type-expected" | "module.trait-expected" => {
                "The module exports this name, but not as what is needed here".to_owned()
            }
            "call.arity-mismatch" => {
                "Function was called with the wrong number of arguments".to_owned()
            }
            "call.argument-type-mismatch" => {
                "Argument type does not match the parameter type".to_owned()
            }
            "call.type-arguments-unresolved" => {
                "Generic call type arguments could not be inferred".to_owned()
            }
            "call.value-type-unresolved" => {
                "Generic callable value type could not be inferred".to_owned()
            }
            "literal.invalid-escape" => {
                "Literal contains an invalid or unsupported escape sequence".to_owned()
            }
            "literal.raw-control-character" => {
                "A literal cannot contain a raw control character, such as a tab".to_owned()
            }
            "literal.unterminated" => "This literal has no closing quote".to_owned(),
            "literal.char-scalar-count" => {
                "Char literal must contain exactly one Unicode scalar value".to_owned()
            }
            "literal.int-outside-range" => {
                "Integer literal is outside the Int safe range".to_owned()
            }
            "literal.int-invalid" => "Integer literal has an invalid spelling".to_owned(),
            "function.return-type-mismatch"
            | "let.type-mismatch"
            | "if.branch-type-mismatch"
            | "match.branch-type-mismatch"
            | "struct.field-type-mismatch" => {
                "Expression type does not match the expected type".to_owned()
            }
            "instance.missing" => "A required trait instance is not available".to_owned(),
            "trait.instance-orphan" => {
                "The instance module does not own the trait or a head type".to_owned()
            }
            "deriving.trait-not-derivable" => "This trait cannot be derived".to_owned(),
            "trait.instance-structural-head" => {
                "Only the compiler provides instances for records, tuples and functions".to_owned()
            }
            "trait.instance-head-unresolved" => {
                "The expanded instance head cannot preserve its type parameters".to_owned()
            }
            "trait.instance-coherence-unproved" => {
                "The instance heads cannot yet be proved disjoint".to_owned()
            }
            "record.field-unresolved" => "This record has no such field".to_owned(),
            "record.spread-optional-field" => {
                "This spread leaves the type of a field open".to_owned()
            }
            "trait.supertrait-cycle" => "A trait cannot require itself".to_owned(),
            "struct.field-unresolved" => "This struct has no such field".to_owned(),
            "effect.do-statement-not-effect"
            | "effect.bind-value-not-effect"
            | "effect.compact-body-not-effect"
            | "effect.map-error-source-not-effect"
            | "for.body-not-effect" => "This position requires an Effect value".to_owned(),
            "effect.explicit-failure-mismatch" => {
                "Effect body failure does not match the declared failure type".to_owned()
            }
            "effect.explicit-success-mismatch" => {
                "Effect body success does not match the declared return type".to_owned()
            }
            "effect.environment-not-record" => {
                "The environment of an Effect or a Stream must be a record type".to_owned()
            }
            "effect.environment-optional-field" => {
                "An environment cannot have an optional field".to_owned()
            }
            "effect.requirement-without-field-name" => {
                "with takes a standard service or a named field".to_owned()
            }
            "effect.explicit-environment-mismatch" => {
                "Effect body requires an environment not provided by with".to_owned()
            }
            "match.non-exhaustive" => "This match does not cover every possible value".to_owned(),
            "match.coverage-limit" => {
                "Match coverage exceeded its source-complexity limit".to_owned()
            }
            "parser.expected-expression" => "Expected an expression here".to_owned(),
            "parser.template-list-open" => {
                "A template string cannot start with `[`, which is read as a List literal."
                    .to_owned()
            }
            "parser.import-after-declaration" => {
                "An import must come before every declaration".to_owned()
            }
            "parser.expected-pattern" => "Expected a pattern here".to_owned(),
            "parser.match-guard-if" => "A match guard is written with `when`".to_owned(),
            "parser.match-case" => "A match arm starts with its pattern".to_owned(),
            "parser.match-with" => "`match` takes no `with`".to_owned(),
            "parser.function-in-do" => "A `do` block cannot declare a function".to_owned(),
            "parser.declaration-in-body" => {
                "This declaration belongs at the top level of the module".to_owned()
            }
            "parser.match-arm-separator" => "Match arms are not separated with `,`".to_owned(),
            "parser.bind-with-let" => "`let` and `<-` cannot be combined".to_owned(),
            "parser.binding-without-let" => "A new name needs `let`".to_owned(),
            "parser.for-in" => "`for` takes its values with `<-`".to_owned(),
            "parser.fat-arrow" => "`=>` is not used here".to_owned(),
            "parser.lambda-parameter" => "A lambda parameter must be a name or `_`".to_owned(),
            "parser.condition-equals" => "`=` does not compare values".to_owned(),
            "parser.record-equals" => "A field is written with `:`".to_owned(),
            "record.field-separator" => "Fields are separated with `,`".to_owned(),
            "parser.if-without-then" => "This `if` needs `then`".to_owned(),
            "parser.if-without-else" => "This `if` needs `else`".to_owned(),
            "parser.bracket-not-closed" => "This bracket is not closed".to_owned(),
            "parser.bracket-without-opening" => {
                "This bracket has no matching opening bracket".to_owned()
            }
            "parser.match-or-pattern" => "A match arm takes one pattern".to_owned(),
            "parser.variant-payloads" => "A variant takes one payload type".to_owned(),
            "parser.block-sequence" => "A `{ }` block ends with one expression".to_owned(),
            "parser.module-expression-statement" => {
                "Module top level only permits declarations".to_owned()
            }
            "parser.invalid-declaration-modifiers" => {
                "Declaration modifiers are incomplete or invalid".to_owned()
            }
            "parser.invalid-declaration-name" => {
                "Declaration contains an invalid or reserved name".to_owned()
            }
            "parser.reserved-name" => "A reserved word cannot be a name".to_owned(),
            "parser.function-annotations-required" => {
                "Ordinary functions require parameter and result type annotations".to_owned()
            }
            "parser.invalid-effect-function-header" => {
                "The first line of this effect function is not complete".to_owned()
            }
            "parser.operator-self-annotation" => {
                "The `self` of an operator takes no type annotation".to_owned()
            }
            "parser.custom-operator-signature-required" => {
                "A custom operator takes two typed operands and a result type".to_owned()
            }
            "parser.operator-signature-required" => {
                "An operator takes `self`, one typed operand and a result type".to_owned()
            }
            "parser.rec-member-modifier" => {
                "A function in `rec` takes no `pub` or `deprecated`".to_owned()
            }
            "parser.trait-type-parameter-required" => "A trait needs a type parameter".to_owned(),
            "parser.empty-type-parameters" => "This type parameter list is empty".to_owned(),
            "parser.invalid-type-parameters" => {
                "This is not part of a type parameter list".to_owned()
            }
            "parser.invalid-constructor-parameter" => {
                "The arguments of a type constructor parameter are written as `_`".to_owned()
            }
            "parser.duplicate-clause" => "This clause is written twice".to_owned(),
            "parser.empty-clause" => "This clause has nothing after it".to_owned(),
            "parser.trait-method-body-forbidden" => {
                "Trait methods declare signatures without implementation bodies".to_owned()
            }
            "parser.public-let-annotation-required" => {
                "Public let declarations require a type annotation".to_owned()
            }
            "parser.invalid-import-declaration" => {
                "This is not a complete import declaration".to_owned()
            }
            "parser.operator-import-alias" => "An imported operator takes no other name".to_owned(),
            "parser.invalid-foreign-declaration" => {
                "This is not a complete foreign declaration".to_owned()
            }
            "parser.unknown-foreign-language" => {
                "A foreign declaration binds a \"typescript\" module".to_owned()
            }
            "parser.invalid-foreign-member" => {
                "This is not a complete member of a foreign declaration".to_owned()
            }
            "parser.effect-fn-member" => "A member function is written with `fn`".to_owned(),
            "parser.unexpected-member" => "This is not a member of the body around it".to_owned(),
            "parser.declaration-body-required" => "This declaration needs a body".to_owned(),
            "parser.incomplete-declaration" => "This declaration is not complete".to_owned(),
            "parser.invalid-declaration-header" => {
                "The first line of this declaration is not complete".to_owned()
            }
            "parser.invalid-type-declaration" => "This is not a valid type declaration".to_owned(),
            "parser.type-target-required" => "This declaration needs a type after `=`".to_owned(),
            "parser.type-variants-required" => "This type needs its variants".to_owned(),
            "parser.struct-fields-required" => "This struct needs its fields in braces".to_owned(),
            "parser.invalid-struct-field" => {
                "A struct field is written as a name and a type".to_owned()
            }
            "parser.invalid-type" => "This is not a valid type".to_owned(),
            "parser.struct-field-separator" => "Struct fields are separated with `,`".to_owned(),
            "parser.function-body-required" => "This function needs a body".to_owned(),
            "parser.body-equals-required" => "The body needs `=` before it".to_owned(),
            "parser.error" => "Could not parse this syntax".to_owned(),
            "parser.resource-limit" => {
                "Syntax exceeded the parser's nesting or work limit".to_owned()
            }
            "alias.arity-mismatch" => {
                "Type alias was used with the wrong number of arguments".to_owned()
            }
            "alias.kind-mismatch" => "Type alias argument has the wrong kind".to_owned(),
            "type.arity-mismatch" => {
                "Type was used with the wrong number of type arguments".to_owned()
            }
            "type.argument-kind-mismatch" => "Type argument has the wrong kind".to_owned(),
            "type.hole-in-value-type" => "`_` cannot stand for a value type".to_owned(),
            "alias.cycle" => "Type alias expands recursively into itself".to_owned(),
            "alias.private-type-exposure" => "Public type alias exposes a private type".to_owned(),
            "visibility.private-type-exposure" => {
                "Public declaration exposes a private type".to_owned()
            }
            "visibility.private-trait-exposure" => {
                "Public declaration exposes a private trait".to_owned()
            }
            "module.import-cycle" => "Modules import each other in a cycle".to_owned(),
            "package.dependency-undeclared" => {
                "Import of a package that is not a dependency".to_owned()
            }
            "package.manifest-invalid" => "Invalid package manifest".to_owned(),
            "package.fixed-hash-seed" => "Release build uses a fixed hash seed".to_owned(),
            "module.initialization-order" => {
                "Top-level initializer reads a value before it is initialized".to_owned()
            }
            "module.initialization-cycle" => {
                "Top-level initialization depends recursively on itself".to_owned()
            }
            "module.standard-unavailable" => {
                "This standard module is specified but not implemented".to_owned()
            }
            "web.html.void-children" => "Void HTML elements cannot receive children".to_owned(),
            "web.html.missing-required-prop" => {
                "This HTML tag is missing a required prop".to_owned()
            }
            "web.html.unknown-prop" => "This HTML tag has no such standard prop".to_owned(),
            "web.svg.unknown-prop" => "This SVG tag has no such prop".to_owned(),
            "web.html.event-control-without-handler" => {
                "This event control has no matching handler".to_owned()
            }
            "lint.deprecated-symbol" => self
                .related
                .first()
                .map(|related| related.message.clone())
                .unwrap_or_else(|| "Reference to a deprecated symbol".to_owned()),
            "lint.unused-local-binding" => "Local binding is never referenced".to_owned(),
            "lint.unused-import" => "Imported binding is never referenced".to_owned(),
            "lint.unused-private-declaration" => {
                "Private declaration is never referenced outside its declaration".to_owned()
            }
            "lint.discarded-effect" => {
                "Cold Effect value is discarded without execution".to_owned()
            }
            "lint.discarded-resource" => "Resource ownership handle is discarded".to_owned(),
            "lint.constant-condition" => {
                "Constant Bool condition leaves an unreachable branch".to_owned()
            }
            "lint.readonly-signal-parameter" => {
                "Public MutableSignal parameter is only used for canonical reads".to_owned()
            }
            _ => humanize_message_key(&self.message_key),
        }
    }

    pub fn labels(&self) -> &[RelatedDiagnostic] {
        &self.related
    }

    pub fn notes(&self) -> Vec<String> {
        match self.message_key.as_str() {
            "internal.compiler-error" => vec![
                "This is a bug in the compiler, not an error in your source. Please report it with the source that triggers it."
                    .to_owned(),
            ],
            "instance.missing" => vec![
                "Trait instances are selected from the current lexical and import scope."
                    .to_owned(),
            ],
            "alias.cycle" => vec![
                "Type aliases are transparent and therefore cannot define recursive types."
                    .to_owned(),
            ],
            "module.initialization-order" => vec![
                "Top-level let values are initialized once in source order.".to_owned(),
            ],
            "module.initialization-cycle" => vec![
                "Calling a function from an initializer also evaluates the values read by that call."
                    .to_owned(),
            ],
            "call.argument-type-mismatch"
            | "function.return-type-mismatch"
            | "let.type-mismatch"
            | "if.branch-type-mismatch"
            | "match.branch-type-mismatch"
            | "struct.field-type-mismatch" => vec![
                "Seseragi does not insert an implicit conversion between these types.".to_owned(),
            ],
            _ => Vec::new(),
        }
    }

    pub fn helps(&self) -> Vec<String> {
        if matches!(
            self.message_key.as_str(),
            "name.unresolved" | "module.export-unresolved" | "module.specifier-unresolved"
        ) {
            if let Some(edit) = self.fixes.first().and_then(|fix| fix.edits.first()) {
                return vec![format!("Did you mean `{}`?", edit.replacement)];
            }
        }
        let help = match self.message_key.as_str() {
            "todo.placeholder" => "Replace `todo` with the real expression; a module that still uses it does not build.",
            "module.export-unresolved" => {
                "Check the spelling against the names the module exports."
            }
            "module.value-expected" => {
                "A type is written in a signature or after the name of a `let`; an expression needs a value."
            }
            "module.type-expected" => {
                "Write the name of a type here. A trait is written after `where`, as in `where Eq<A>`."
            }
            "module.trait-expected" => {
                "Write the name of a trait here; `where` and `instance` take a trait."
            }
            "name.unresolved" => {
                "Check the spelling, or define or import the name before using it."
            }
            "literal.int-outside-range" => {
                "Use a value from -9007199254740991 through 9007199254740991, or use BigInt."
            }
            "literal.int-invalid" => {
                "Use decimal digits or a 0b, 0o, or 0x prefix; place each underscore between two digits of the same base."
            }
            "call.arity-mismatch" => {
                "Add or remove arguments so the call matches the function signature."
            }
            "call.value-type-unresolved" => {
                "Annotate the containing value with a function type, or supply explicit type arguments."
            }
            "module.standard-unavailable" => {
                "Use an available standard module or wait for this contract to be implemented."
            }
            "call.argument-type-mismatch"
            | "function.return-type-mismatch"
            | "let.type-mismatch"
            | "if.branch-type-mismatch"
            | "match.branch-type-mismatch"
            | "struct.field-type-mismatch" => {
                "Change the expression or its annotation so the two types agree."
            }
            "instance.missing" => {
                "Define or import a matching instance, or use a type with an available instance."
            }
            "alias.arity-mismatch" => {
                "Add or remove type arguments so the alias application matches its declaration."
            }
            "alias.kind-mismatch" => {
                "Pass a type or type constructor with the kind required by the alias parameter."
            }
            "type.argument-kind-mismatch" => {
                "Pass a type or type constructor with the kind required by the declared parameter."
            }
            "type.arity-mismatch" => {
                "Give every type argument the declaration requires, and write a concrete type instead of `_`; only a type constructor parameter accepts a partly applied type."
            }
            "type.hole-in-value-type" => {
                "Write the type here. `_` only declares a type constructor parameter, as in `M<_>`, or partly applies one, as in `Either<String, _>`."
            }
            "alias.cycle" => {
                "Break the expansion cycle, or use an ADT, struct, or newtype for recursive data."
            }
            "package.dependency-undeclared" => {
                "Add the package to `[dependencies]` in `seseragi.toml`, or fix the import."
            }
            "package.fixed-hash-seed" => {
                "Remove `hash_seed`, or set it to \"entropy\"."
            }
            "module.import-cycle" => {
                "Move what the modules share into another module that imports none of them."
            }
            "module.initialization-order" => {
                "Move the required value before this binding, or defer the read inside a function."
            }
            "module.initialization-cycle" => {
                "Break the eager call cycle, or write a function that refers to itself with `fn`."
            }
            "alias.private-type-exposure" => {
                "Make the exposed type public, or keep the alias private."
            }
            "visibility.private-type-exposure" => {
                "Make the type public, or keep the declaration private."
            }
            "visibility.private-trait-exposure" => {
                "Make the trait public, or keep the declaration private."
            }
            "parser.import-after-declaration" => {
                "Move the import above every declaration of the module."
            }
            "web.html.void-children" => {
                "Remove `children`, or use a non-void element that can contain content."
            }
            "web.html.missing-required-prop" => {
                "Add the required prop to this record literal."
            }
            "web.html.unknown-prop" => {
                "Use the suggested standard prop, or put a validated custom Attribute in `attributes`."
            }
            "web.svg.unknown-prop" => {
                "Use the suggested prop, or remove this field; SVG tags accept only the props they declare."
            }
            "web.html.event-control-without-handler" => {
                "Add `onClick`, or remove the unused event control prop."
            }
            "lint.deprecated-symbol" => "Review the declaration's migration notice before replacing this reference.",
            "lint.unused-import" => "Remove the binding only after checking module initialization and instance use.",
            "lint.unused-private-declaration" => "Remove the declaration only after checking initialization and entrypoint intent.",
            "lint.discarded-effect" => "Bind the Effect in do, return it, or intentionally remove its construction.",
            "lint.discarded-resource" => "Retain the ownership handle and release it at the intended lifetime boundary.",
            "lint.constant-condition" => "Keep only the selected branch if the constant condition is intentional.",
            "lint.readonly-signal-parameter" => "Consider Signal<A> after reviewing the public callable contract; this proof concerns its input reads, not other owners or API compatibility.",
            "lint.unused-local-binding" => {
                "Use the binding, or prefix its name with `_` if the non-use is intentional."
            }
            "record.spread-optional-field" => {
                "Give both records the same field type, or write the field after this spread."
            }
            "trait.supertrait-cycle" => {
                "Remove one of the `where` conditions that lead back to this trait."
            }
            "record.field-unresolved" | "struct.field-unresolved" => {
                "Check the field spelling and the type of the value being accessed."
            }
            "effect.do-statement-not-effect"
            | "effect.bind-value-not-effect"
            | "effect.compact-body-not-effect"
            | "effect.map-error-source-not-effect"
            | "for.body-not-effect" => {
                "Use an Effect-producing operation here, or bind a pure value with let."
            }
            "effect.explicit-failure-mismatch" => {
                "Use mapError to convert each operation failure to the declared failure type."
            }
            "effect.explicit-success-mismatch" => {
                "Return the declared success type, or change the effect function return type."
            }
            "effect.environment-not-record" => {
                "Write the services that the computation needs, as in `{ console: Console }`, or `{}` for none."
            }
            "effect.environment-optional-field" => {
                "Make the field required, or let an operation of the service return a Maybe."
            }
            "effect.requirement-without-field-name" => {
                "Write a standard service such as `Console`, or name the field, as in `with primary: Database`."
            }
            "effect.explicit-environment-mismatch" => {
                "Add the required environment field to with, using the operation's canonical type."
            }
            "match.non-exhaustive" => {
                "Add the missing pattern arms, or add a final _ arm when a catch-all is intended."
            }
            "match.coverage-limit" => "Simplify the patterns or split this match into smaller matches.",
            "parser.resource-limit" => "Reduce nesting or split the expression into smaller bindings.",
            "parser.expected-pattern" => "Complete the pattern at the highlighted location.",
            "parser.match-guard-if" => "Write the arm as `pattern when condition -> ...`.",
            "parser.match-case" => "Write the arm as `pattern -> ...`.",
            "parser.match-with" => "Write it as `match value { pattern -> ... }`.",
            "parser.function-in-do" => {
                "Move it to the top level. One that does not call itself can be a lambda: `let name = \\x: Int -> ...`."
            }
            "parser.declaration-in-body" => "Move it out of the body.",
            "parser.match-arm-separator" => "Put each arm on its own line, or write `;` between them.",
            "parser.bind-with-let" => {
                "Write `name <- effect` to run an effect, or `let name = value` for a value."
            }
            "parser.binding-without-let" => "Write it as `let name = value`.",
            "parser.for-in" => "Write it as `for item <- items { ... }`.",
            "parser.fat-arrow" => "Write `->` after a pattern and after the parameters of a lambda.",
            "parser.condition-equals" => "Write `==` to compare two values.",
            "record.field-separator" => "Add `,` before this field.",
            "parser.record-equals" => "Write each field as `name: value`.",
            "parser.if-without-then" => "Write it as `if condition then value else other`.",
            "parser.if-without-else" => {
                "Every `if` gives a value. Add `else`; in a `do` block, `else pure ()` does nothing."
            }
            "parser.bracket-not-closed" => "Add the bracket that closes it.",
            "parser.bracket-without-opening" => {
                "Remove it, or add the bracket that is missing before it."
            }
            "expression.type-annotation" => {
                "Write the type on a `let`, as in `let value: Maybe<Int> = Nothing`; `:` in an expression adds an element to a List."
            }
            "effect.recursive-result-required" => {
                "Write the result type after the parameters, with the services and the error that the body uses, as in `effect fn countDown n: Int -> Unit with Console fails ConsoleError = ...`."
            }
            "effect.compact-failure-conflict" => {
                "Define one error type for this function and convert each failure with mapError or recover."
            }
            "effect.service-type-conflict" => {
                "Give each service its own field name, or write the environment type of the Effect."
            }
            "impl.unused-type-parameter" => {
                "Remove the parameter, or move it to the method that uses it, as in `fn map<B> self: Box<A> -> ...`."
            }
            "trait.instance-derived-and-explicit" => {
                "Remove the trait from `deriving`, or remove the `instance`."
            }
            "foreign.pure-result-promise" => {
                "Declare it with `task fn`, and write the type inside the promise as the result."
            }
            "foreign.task-result-promise" => {
                "Write `A` in place of `Js.Promise<A>`. The task waits for the promise."
            }
            "foreign.rest-parameter-not-array" => {
                "Write the rest parameter's type as `Array<A>`, as in `...parts: Array<String>`; its elements are passed to the host function one by one."
            }
            "foreign.callback-lifetime-not-function" => {
                "Write the lifetime before a function type, as in `listener: retained (String -> Unit)`."
            }
            "foreign.callback-lifetime-requires-task" => {
                "Declare the function as `task fn`; a `pure fn` lends its callbacks only until it returns."
            }
            "foreign.retained-without-release" => {
                "Add a release Task beside it, as in `task fn releaseOn registration: OnRegistration -> Unit = release on`."
            }
            "foreign.registration-type" => {
                "Return an `opaque type` without type parameters, declared in the same block, and do not let the host pass it to the program anywhere else."
            }
            "foreign.release-duplicate" => "Remove one of them.",
            "foreign.release-target" => {
                "Name a `task` in the same block or namespace that has a `retained` callback."
            }
            "foreign.release-signature" => {
                "Write `task fn releaseOn registration: OnRegistration -> Unit = release on`, with the type that the registering function returns."
            }
            "foreign.boundary-type-unsupported" => {
                "Use a type that crosses the boundary, such as a primitive, `Array`, a record, `Js.Unknown` or an opaque type of the foreign block, and convert in Seseragi code."
            }
            "impl.trait-instance" => {
                "Write `instance` in place of `impl`, as in `instance Show<User> { ... }`; `impl` adds methods to a type of this module."
            }
            "newtype.cycle" => {
                "Wrap the recursive part in a struct or an ADT variant, which may refer to the type."
            }
            "operator.comparison-chain" => {
                "Join the comparisons with `&&`, as in `a < b && b < c`, or add parentheses."
            }
            "operator.invalid-spelling" => {
                "Use two or more of ! $ % & * + - . / : < = > ? @ ^ | ~. A symbol cannot contain `//`, start with `...`, or consist only of `<` and `>`."
            }
            "operator.reserved-spelling" => "Choose another symbol, such as `<+>`.",
            "operator.concatenation-unknown" => {
                "Join two values with `append a b`; for strings, a template such as `${a}${b}` also works."
            }
            "parser.match-or-pattern" => {
                "Write one arm for each pattern, or bind the value and test it with `when`."
            }
            "parser.variant-payloads" => {
                "Wrap the payloads in a tuple, as in `Rect (Float, Float)`, or give the variant a record."
            }
            "parser.lambda-parameter" => {
                "Name the parameter, and take it apart in the body with `match`."
            }
            "parser.block-sequence" => "Run several statements in order with `do { ... }`.",
            "parser.expected-expression" | "parser.error" => {
                "Complete the expression at the highlighted location."
            }
            "parser.template-list-open" => {
                "Embed the opening bracket, as in `${\"[\"}${tag}]`."
            }
            "parser.module-expression-statement" => {
                "Bind a pure value with let, or put the expression in a function body."
            }
            "parser.invalid-declaration-modifiers" => {
                "Use [pub] deprecated \"message\" [since \"canonical SemVer\"] before a named top-level declaration."
            }
            "parser.invalid-declaration-name" => {
                "Use a non-reserved identifier with the letter case required by this declaration."
            }
            "parser.reserved-name" => {
                "Choose another name. Section 1.9 of the specification lists the reserved words."
            }
            "parser.function-annotations-required" => {
                "Write each parameter as name: Type and end the signature with -> ResultType."
            }
            "parser.operator-self-annotation" => {
                "Write `self` alone, as in `operator + self -> other: T -> T`. Its type is the type that the impl names."
            }
            "parser.custom-operator-signature-required" => {
                "Write the operator as `operator infixl 5 <+> left: A -> right: B -> C = ...`. A standard operator such as `+` belongs in an impl."
            }
            "parser.operator-signature-required" => {
                "Write the operator as `operator + self -> other: T -> T = ...`."
            }
            "parser.rec-member-modifier" => {
                "Write the function outside `rec`. The functions of a module can call each other without it."
            }
            "parser.trait-type-parameter-required" => {
                "Name the type that instances give, as in `trait Name<A> { ... }`."
            }
            "parser.empty-type-parameters" => "Remove `<>`, or name a type parameter in it.",
            "parser.invalid-effect-function-header" => {
                "Write `effect fn name x: Type -> Result with Need fails Error = ...`. Join parameters with `->`, as in `x: Int -> y: Int`. Everything from the arrow before `Result` to the `=` can be left out."
            }
            "parser.invalid-type-parameters" => {
                "Write the names of the type parameters between `<` and `>`, separated by `,`."
            }
            "parser.invalid-constructor-parameter" => {
                "Write one `_` for each type argument, as in `F<_>` or `F<_, _>`."
            }
            "parser.duplicate-clause" => "Join both into one clause, separated by `,`.",
            "parser.empty-clause" => "Remove the clause, or complete it.",
            "parser.trait-method-body-forbidden" => {
                "Move the method implementation into an instance declaration."
            }
            "parser.public-let-annotation-required" => {
                "Add : Type before =, or make the let declaration private."
            }
            "parser.invalid-import-declaration" => {
                "Write `import { name } from \"./module\"` or `import * as module from \"./module\"`."
            }
            "parser.operator-import-alias" => {
                "Remove `as` and the name after it. To use another symbol, define a new operator in a module between them, and import that."
            }
            "parser.invalid-foreign-declaration" => {
                "Write `foreign \"typescript\" from \"./host.ts\" { ... }`."
            }
            "parser.unknown-foreign-language" => "Write `foreign \"typescript\" from ...`.",
            "parser.invalid-foreign-member" => {
                "Write `opaque type Name`, `pure value name: Type`, or `pure fn name x: Type -> Type`. `task` starts an effectful function, and `= \"name\"` gives the host name."
            }
            "parser.effect-fn-member" => {
                "Write `fn` and the effect as the result type, as in `fn run self: T -> Effect<{ console: Console }, ConsoleError, Unit> = ...`."
            }
            "parser.unexpected-member" => {
                "Write a declaration that the body takes, or remove this code."
            }
            "parser.declaration-body-required" => "Add a body in braces; it can be empty: `{ }`.",
            "parser.invalid-declaration-header" => {
                "Write it as in `trait Name<A> { ... }`, `impl Type { ... }`, or `instance Trait<Type> { ... }`."
            }
            "parser.invalid-type-declaration" => {
                "Write it as in `type Name = | First | Second Int` or `struct Name { field: Int }`."
            }
            "parser.type-target-required" => {
                "Write it as in `alias Name = Int` or `newtype Name = Int`."
            }
            "parser.type-variants-required" => "Write it as in `type Name = | First | Second Int`.",
            "parser.struct-fields-required" => "Write it as in `struct Name { field: Int }`.",
            "parser.invalid-struct-field" => "Write it as in `field: Int`.",
            "parser.invalid-type" => {
                "Write one type here. Check its brackets and the `,` between type arguments, as in `Map<String, Int>`."
            }
            "parser.struct-field-separator" => {
                "Put `,` before this field, as in `{ first: Int, second: Int }`."
            }
            "parser.function-body-required" => "Add `= expression` after the result type.",
            "parser.body-equals-required" => "Write `=` before the block, as in `= { ... }`.",
            "parser.incomplete-declaration" => {
                "Complete the declaration, as in `let name = value` or `effect fn name -> Type = body`."
            }
            "literal.unterminated" => {
                "Close the quote on the same line. A template in backquotes can hold line breaks."
            }
            "literal.raw-control-character" => {
                "Write the character as an escape, such as \\t for a tab or \\u{1B}."
            }
            "literal.invalid-escape" => {
                "Use a supported escape such as \\n, \\r, \\t, \\\\, a delimiter escape, or \\u{...}."
            }
            _ => return Vec::new(),
        };
        vec![help.to_owned()]
    }

    pub fn expected_actual_types(&self) -> (Option<String>, Option<String>) {
        if let Some(difference) = &self.type_difference {
            return (
                Some(difference.expected_type.clone()),
                Some(difference.actual_type.clone()),
            );
        }
        if self.message_key == "match.branch-type-mismatch" && self.related.len() >= 2 {
            return (
                self.related[0]
                    .message
                    .strip_prefix("first branch has type ")
                    .map(str::to_owned),
                self.related[1]
                    .message
                    .strip_prefix("this branch has type ")
                    .map(str::to_owned),
            );
        }
        let carries_type_pair = self.message_key.contains("type-mismatch")
            || self.message_key.contains("type-argument")
            || self.message_key.ends_with("-not-bool")
            || self.message_key == "range.endpoint-not-int"
            || self.message_key == "call.argument-type-mismatch";
        if !carries_type_pair {
            return (None, None);
        }
        for label in &self.related {
            for (left, separator) in [
                (" expected ", ", received "),
                ("expected ", ", received "),
                (" requires ", ", received "),
                ("declared ", ", body produces "),
                ("declared ", ", initializer produces "),
                ("declares ", ", value produces "),
                ("declares ", ", body produces "),
                ("context expects ", ", annotation declares "),
                ("context expects ", ", body produces "),
            ] {
                if let Some((expected, actual)) = split_pair(&label.message, left, separator) {
                    if expected.parse::<usize>().is_err() || actual.parse::<usize>().is_err() {
                        return (Some(expected), Some(actual));
                    }
                }
            }
        }
        (None, None)
    }
}

/// One constraint that type checking put on an expression.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InferenceConstraint {
    /// What required the type, such as `annotation` or `argument 1`.
    pub rule: String,
    pub span: crate::ByteSpan,
    /// The types that the constraint starts from, written like `type_name`.
    pub inputs: Vec<String>,
    /// The required type in source syntax. Type variables are `a`, `b`, `c` in
    /// source order, and a type that inference did not fix is `<unknown>`.
    pub type_name: String,
}

/// Why type checking could not give an expression a type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InferenceExplanation {
    Conflict(InferenceConflict),
    MissingInstance(InstanceSearch),
}

impl InferenceExplanation {
    /// The steps in order. Their IDs start with `diagnostic_id`.
    pub fn trace(&self, diagnostic_id: &str) -> Vec<InferenceTraceNode> {
        match self {
            Self::Conflict(conflict) => conflict.trace(diagnostic_id),
            Self::MissingInstance(search) => search.trace(diagnostic_id),
        }
    }
}

/// The search for a trait instance that found none.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstanceSearch {
    /// The expression that needs the instance.
    pub span: crate::ByteSpan,
    /// The required instance, such as `Add<Int, String, <unknown>>`.
    pub constraint: String,
    /// The arguments of `constraint` that select an instance.
    pub arguments: Vec<String>,
    /// The nearest candidates.
    pub candidates: Vec<InstanceCandidate>,
    /// How many more there are.
    pub omitted: usize,
}

/// A visible instance that does not meet the constraint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstanceCandidate {
    pub instance: String,
    /// Where this module declares it.
    pub declared: Option<crate::ByteSpan>,
    pub rejection: String,
}

impl InstanceSearch {
    /// The constraint and the candidates in source order, then the result.
    fn trace(&self, diagnostic_id: &str) -> Vec<InferenceTraceNode> {
        const CONSTRAINT: &str = "constraint";
        let node = |span, rule, output| InferenceTraceNode {
            id: String::new(),
            rule,
            span,
            inputs: self.arguments.clone(),
            output,
        };
        let mut nodes = vec![node(
            self.span,
            CONSTRAINT.to_owned(),
            self.constraint.clone(),
        )];
        nodes.extend(self.candidates.iter().map(|candidate| {
            node(
                candidate.declared.unwrap_or(self.span),
                format!("candidate {}", candidate.instance),
                format!("rejected, {}", candidate.rejection),
            )
        }));
        if self.omitted > 0 {
            nodes.push(node(
                self.span,
                format!("{} other candidates", self.omitted),
                "rejected".to_owned(),
            ));
        }
        nodes.sort_by_key(|node| node.span.start);
        let constraint = nodes
            .iter()
            .position(|node| node.rule == CONSTRAINT)
            .map_or(1, |index| index + 1);
        nodes.push(InferenceTraceNode {
            id: String::new(),
            rule: format!("no instance({diagnostic_id}.{constraint})"),
            span: self.span,
            inputs: vec![self.constraint.clone()],
            output: "<unknown>".to_owned(),
        });
        for (index, node) in nodes.iter_mut().enumerate() {
            node.id = format!("{diagnostic_id}.{}", index + 1);
        }
        nodes
    }
}

/// The first pair of constraints that could not both hold.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InferenceConflict {
    /// In source order.
    pub steps: Vec<InferenceConstraint>,
    /// The index of the step that gave the expected type.
    pub expected: usize,
    /// The index of the step that gave the actual type.
    pub actual: usize,
}

/// One step of an explanation (spec 12.14).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InferenceTraceNode {
    pub id: String,
    pub rule: String,
    pub span: crate::ByteSpan,
    pub inputs: Vec<String>,
    pub output: String,
}

impl InferenceTraceNode {
    /// The node as one line of text. `place` is where it is in the source.
    pub fn render(&self, place: &str) -> String {
        format!(
            "  {} {place} {}: [{}] -> {}\n",
            self.id,
            self.rule,
            self.inputs.join(", "),
            self.output,
        )
    }
}

impl InferenceConflict {
    /// The steps, then the conflict between two of them, which always names
    /// the expected type first.
    fn trace(&self, diagnostic_id: &str) -> Vec<InferenceTraceNode> {
        let id = |index: usize| format!("{diagnostic_id}.{}", index + 1);
        let mut nodes = self
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| InferenceTraceNode {
                id: id(index),
                rule: step.rule.clone(),
                span: step.span,
                inputs: step.inputs.clone(),
                output: step.type_name.clone(),
            })
            .collect::<Vec<_>>();
        let (expected, actual) = (&self.steps[self.expected], &self.steps[self.actual]);
        nodes.push(InferenceTraceNode {
            id: id(nodes.len()),
            rule: format!("conflict({}, {})", id(self.expected), id(self.actual)),
            span: actual.span,
            inputs: vec![expected.type_name.clone(), actual.type_name.clone()],
            output: "<unknown>".to_owned(),
        });
        nodes
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeDifference {
    pub expected_type: String,
    pub actual_type: String,
    pub entries: Vec<TypeDifferenceEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeDifferenceEntry {
    pub path: Vec<TypeDifferencePathSegment>,
    pub kind: TypeDifferenceKind,
    pub message: String,
    pub expected_type: Option<String>,
    pub actual_type: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeDifferencePathSegment {
    RecordField { name: String },
    FunctionParameter { index: usize },
    FunctionResult,
    TypeArgument { name: String, index: usize },
    TupleElement { index: usize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TypeDifferenceKind {
    TypeMismatch,
    MissingRecordField,
    ExtraRecordField,
    FieldOptionality,
    MissingFunctionParameter,
    ExtraFunctionParameter,
}

fn split_pair(message: &str, left: &str, separator: &str) -> Option<(String, String)> {
    let (_, tail) = message.split_once(left)?;
    let (expected, actual) = tail.split_once(separator)?;
    Some((expected.trim().to_owned(), actual.trim().to_owned()))
}

fn humanize_message_key(message_key: &str) -> String {
    let mut words = message_key
        .split(['.', '-', '_'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(first) = words.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    words
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ByteRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RelatedDiagnostic {
    /// Defining source when the related byte range belongs to another document.
    /// Absence retains the primary diagnostic's source for existing diagnostics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub message: String,
    pub primary: ByteRange,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DiagnosticFix {
    pub title: String,
    pub edits: Vec<DiagnosticEdit>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DiagnosticEdit {
    pub range: ByteRange,
    pub replacement: String,
}

pub fn parse_diagnostics(source_name: impl Into<String>, source: &str) -> DiagnosticArtifact {
    let source_name = source_name.into();
    let _scope = crate::resource::ParseScope::new();
    let tokens = lex(source_name.clone(), source);
    let pass1_unclosed = unclosed_template_count(&tokens.tokens);
    let has_list_open = tokens
        .tokens
        .iter()
        .any(|token| token.kind == TokenKind::PunctuationListLeft);
    let artifact = parse_diagnostics_from_tokens(source_name.clone(), tokens);
    if crate::resource::exceeded().is_some()
        || artifact.diagnostics.is_empty()
        || !has_list_open
        || !has_template_spill_symptom(pass1_unclosed, &artifact.diagnostics)
    {
        return artifact;
    }
    let recovered = crate::lexer::lex_recovering_bracket_templates(source_name.clone(), source);
    let has_bracket_template = recovered
        .tokens
        .iter()
        .any(|token| token.kind == TokenKind::Unknown && token.raw.starts_with("`["));
    if !has_bracket_template {
        return artifact;
    }
    let pass2_unclosed = unclosed_template_count(&recovered.tokens);
    let pass2 = parse_diagnostics_from_tokens(source_name, recovered);
    if crate::resource::exceeded().is_some() {
        return artifact;
    }
    if recovery_improves_template_spill(
        pass1_unclosed,
        &artifact.diagnostics,
        pass2_unclosed,
        &pass2.diagnostics,
    ) {
        pass2
    } else {
        artifact
    }
}

fn parse_diagnostics_from_tokens(
    source_name: String,
    tokens: crate::TokenStream,
) -> DiagnosticArtifact {
    let surface = parse_surface_ast_from_tokens(&tokens);
    if let Some(span) = crate::resource::exceeded() {
        return resource_diagnostics(source_name, span);
    }
    let literal_diagnostics = literal_diagnostics(&tokens.tokens);
    let template_diagnostics = template_literal_diagnostics(&tokens.tokens);
    if let Some(span) = crate::resource::exceeded() {
        return resource_diagnostics(source_name, span);
    }
    let source_tokens = tokens.tokens.clone();
    let cst = parse_cst_from_tokens(tokens);
    if let Some(span) = crate::resource::exceeded() {
        return resource_diagnostics(source_name, span);
    }
    let mut artifact = diagnostics_from_cst(&cst, &source_tokens);
    // Unterminated string literals are already reported with `literal.unterminated`
    // below; drop the generic CST entry for the same token span to avoid duplicates.
    artifact.diagnostics.retain(|diagnostic| {
        diagnostic.message_key != "parser.expected-expression"
            || !literal_diagnostics.iter().any(|literal| {
                literal.message_key == "literal.unterminated"
                    && literal.primary == diagnostic.primary
            })
    });
    let root_ranges = cst
        .root
        .children
        .iter()
        .filter_map(|top| byte_range_for_node(top, &source_tokens))
        .collect::<Vec<_>>();
    let declaration_gaps = take_declaration_gaps(&mut artifact, &cst.root, &source_tokens);
    append_diagnostics(&mut artifact, bracket_template_diagnostics(&source_tokens));
    let surface_declaration_diagnostics = missing_surface_declaration_diagnostics(
        &cst.root,
        &surface.declarations,
        &source_tokens,
        &artifact.diagnostics,
    );
    append_diagnostics(&mut artifact, surface_declaration_diagnostics);
    let surface_diagnostics = missing_surface_body_diagnostics(
        &surface.declarations,
        &source_tokens,
        &artifact.diagnostics,
    );
    append_diagnostics(&mut artifact, surface_diagnostics);
    let declaration_diagnostics = crate::surface::declaration_diagnostics(&source_tokens, &surface)
        .into_iter()
        .filter(|diagnostic| {
            !artifact
                .diagnostics
                .iter()
                .any(|existing| existing.primary == diagnostic.primary)
        })
        .collect::<Vec<_>>();
    let header_part_diagnostics = declaration_diagnostics
        .iter()
        .filter(|diagnostic| {
            matches!(
                diagnostic.message_key.as_str(),
                "parser.duplicate-clause"
                    | "parser.empty-clause"
                    | "parser.empty-type-parameters"
                    | "parser.invalid-type-parameters"
            )
        })
        .map(|diagnostic| diagnostic.primary.clone())
        .collect::<Vec<_>>();
    let declaration_diagnostics = declaration_diagnostics
        .into_iter()
        .filter(|diagnostic| {
            if diagnostic.message_key != "parser.invalid-type" {
                return true;
            }
            !root_ranges.iter().any(|range| {
                let inside =
                    |primary: &ByteRange| range.start <= primary.start && primary.end <= range.end;
                inside(&diagnostic.primary)
                    && header_part_diagnostics.iter().any(inside)
                    && {
                        let start =
                            source_tokens.partition_point(|token| token.start < range.start);
                        let end = source_tokens.partition_point(|token| token.start < range.end);
                        crate::declaration::declaration_prefix(&source_tokens, start, end)
                            .is_ok_and(|prefix| source_tokens[prefix.keyword].raw == "newtype")
                    }
                    && crate::surface::is_valid_type_ref(&source_tokens, diagnostic.primary.clone())
            })
        })
        .collect::<Vec<_>>();
    // The syntax tree only knows that something is missing. Where a declaration
    // check tells what, its error stands alone.
    artifact.diagnostics.retain(|diagnostic| {
        if diagnostic.message_key == "parser.invalid-type-declaration" {
            return guidance::has_variant_payloads(&source_tokens, diagnostic.primary.clone())
                || !declaration_diagnostics.iter().any(|declaration| {
                    matches!(
                        declaration.message_key.as_str(),
                        "parser.duplicate-clause"
                            | "parser.empty-clause"
                            | "parser.empty-type-parameters"
                            | "parser.invalid-type-parameters"
                    ) && diagnostic.primary.start <= declaration.primary.start
                        && declaration.primary.end <= diagnostic.primary.end
                });
        }
        diagnostic.message_key != "parser.expected-expression"
            || !root_ranges.iter().any(|range| {
                let inside =
                    |primary: ByteRange| range.start <= primary.start && primary.start <= range.end;
                inside(diagnostic.primary)
                    && declaration_diagnostics.iter().any(|declaration| {
                        explains_declaration(&declaration.message_key)
                            && inside(declaration.primary)
                    })
            })
    });
    let mut surface_error_context = artifact.diagnostics.clone();
    surface_error_context.extend(template_diagnostics.iter().cloned());
    surface_error_context.extend(declaration_diagnostics.iter().cloned());
    let nested_surface_diagnostics = surface_errors::diagnostics(
        &surface.declarations,
        &surface.foreign_modules,
        &surface_error_context,
    );
    append_diagnostics(&mut artifact, nested_surface_diagnostics);
    append_diagnostics(&mut artifact, declaration_diagnostics);
    append_diagnostics(&mut artifact, template_diagnostics);
    let literal_diagnostics = literal_diagnostics
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.code != "SES-P0203"
                || !artifact.diagnostics.iter().any(|existing| {
                    existing.message_key == "parser.invalid-declaration-name"
                        && existing.primary == diagnostic.primary
                })
        })
        .collect();
    append_diagnostics(&mut artifact, literal_diagnostics);
    let declaration_gaps = declaration_gaps
        .into_iter()
        .filter(|(range, _)| {
            !artifact.diagnostics.iter().any(|existing| {
                range.start <= existing.primary.start && existing.primary.start <= range.end
            })
        })
        .map(|(_, diagnostic)| diagnostic)
        .collect();
    append_diagnostics(&mut artifact, declaration_gaps);
    if let Some(span) = crate::resource::exceeded() {
        return resource_diagnostics(source_name, span);
    }
    guidance::guide(
        &mut artifact.diagnostics,
        &source_tokens,
        &surface.declarations,
        &root_ranges,
    );
    expression_failures::point_at(&mut artifact.diagnostics, &source_tokens);
    order_by_source_position(&mut artifact.diagnostics);
    artifact
}

fn unclosed_template_count(tokens: &[Token]) -> usize {
    tokens
        .iter()
        .filter(|token| {
            token.kind == TokenKind::LiteralTemplate
                && !crate::template::scan_template(&token.raw).closed
        })
        .count()
}

fn has_template_spill_symptom(unclosed_templates: usize, diagnostics: &[Diagnostic]) -> bool {
    unclosed_templates > 0
        || diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SES-P0201")
}

fn recovery_improves_template_spill(
    before_unclosed: usize,
    before_diagnostics: &[Diagnostic],
    after_unclosed: usize,
    after_diagnostics: &[Diagnostic],
) -> bool {
    let before_escapes = before_diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "SES-P0201")
        .count();
    let after_escapes = after_diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "SES-P0201")
        .count();
    after_unclosed < before_unclosed
        || (after_unclosed == before_unclosed && after_escapes < before_escapes)
}

/// Report diagnostics in source order, whichever check found them first, and
/// number them in that order.
pub fn order_by_source_position(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by_key(|diagnostic| diagnostic.primary.start);
    for (index, diagnostic) in diagnostics.iter_mut().enumerate() {
        diagnostic.id = format!("d{}", index + 1);
    }
}

fn resource_diagnostics(source: String, span: crate::ByteSpan) -> DiagnosticArtifact {
    DiagnosticArtifact {
        schema: 1,
        source,
        position_encoding: "utf-8".to_owned(),
        diagnostics: vec![Diagnostic {
            id: "d1".to_owned(),
            code: "SES-P0002".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "parser.resource-limit".to_owned(),
            primary: ByteRange {
                start: span.start,
                end: span.end,
            },
            related: vec![],
            fixes: vec![],
            type_difference: None,
            inference_conflict: None,
        }],
    }
}

fn bracket_template_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::Unknown && token.raw.starts_with("`["))
        .map(|token| Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-P0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "parser.template-list-open".to_owned(),
            primary: ByteRange {
                start: token.start,
                end: token.start + 2,
            },
            related: Vec::new(),
            fixes: Vec::new(),
        })
        .collect()
}

fn template_literal_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    let at = tokens
        .first()
        .map(|token| crate::ByteSpan {
            start: token.start,
            end: token.end,
        })
        .unwrap_or(crate::ByteSpan { start: 0, end: 0 });
    let Some(_frame) = crate::resource::enter(at) else {
        return vec![];
    };
    let mut diagnostics = Vec::new();
    for token in tokens
        .iter()
        .filter(|token| token.kind == TokenKind::LiteralTemplate)
    {
        for chunk in scan_template(&token.raw).chunks {
            let range = match chunk {
                TemplateChunk::Text(range) => range,
                TemplateChunk::Interpolation { expression, .. } => {
                    let mut nested = lex("template-interpolation", &token.raw[expression.clone()]);
                    let offset = token.start + expression.start;
                    for token in &mut nested.tokens {
                        token.start += offset;
                        token.end += offset;
                    }
                    diagnostics.extend(literal_diagnostics(&nested.tokens));
                    diagnostics.extend(template_literal_diagnostics(&nested.tokens));
                    continue;
                }
            };
            let Err(error) = decode_template_text(&token.raw[range.clone()]) else {
                continue;
            };
            diagnostics.push(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: "SES-P0201".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: invalid_text_key(&token.raw[range.clone()], &error).to_owned(),
                primary: ByteRange {
                    start: token.start + range.start + error.range.start,
                    end: token.start + range.start + error.range.end,
                },
                related: Vec::new(),
                fixes: Vec::new(),
            });
        }
    }
    diagnostics
}

fn string_literal_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::LiteralString && token.raw.starts_with('"'))
        .filter_map(|token| {
            let (code, key, range) = if is_unterminated(&token.raw, '"') {
                ("SES-P0001", "literal.unterminated", 0..token.raw.len())
            } else {
                let error = decode_string_literal(&token.raw).err()?;
                (
                    "SES-P0201",
                    invalid_text_key(&token.raw, &error),
                    error.range,
                )
            };
            Some(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: code.to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: key.to_owned(),
                primary: ByteRange {
                    start: token.start + range.start,
                    end: token.start + range.end,
                },
                related: Vec::new(),
                fixes: Vec::new(),
            })
        })
        .collect()
}

/// Why the text of a literal does not decode. A raw control character does not
/// show in the source, so its message names it.
fn invalid_text_key(raw: &str, error: &LiteralDecodeError) -> &'static str {
    if raw[error.range.clone()].starts_with('\\') {
        "literal.invalid-escape"
    } else {
        "literal.raw-control-character"
    }
}

/// Whether a String or Char token stops at the end of the line or the file
/// instead of at its closing quote.
pub(crate) fn is_unterminated(raw: &str, quote: char) -> bool {
    let Some(body) = raw[1..].strip_suffix(quote) else {
        return true;
    };
    let escapes = body.bytes().rev().take_while(|byte| *byte == b'\\');
    escapes.count() % 2 == 1
}

fn char_literal_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::LiteralChar)
        .filter_map(|token| {
            let (code, key, range) = if is_unterminated(&token.raw, '\'') {
                ("SES-P0001", "literal.unterminated", 0..token.raw.len())
            } else {
                match crate::decode_char_literal(&token.raw) {
                    Err(error) => (
                        "SES-P0201",
                        invalid_text_key(&token.raw, &error),
                        error.range,
                    ),
                    Ok(value) if value.chars().count() != 1 => {
                        ("SES-P0202", "literal.char-scalar-count", 0..token.raw.len())
                    }
                    Ok(_) => return None,
                }
            };
            Some(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: code.to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: key.to_owned(),
                primary: ByteRange {
                    start: token.start + range.start,
                    end: token.start + range.end,
                },
                related: Vec::new(),
                fixes: Vec::new(),
            })
        })
        .collect()
}

fn literal_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    let mut diagnostics = integer_literal_diagnostics(tokens);
    diagnostics.extend(float_literal_diagnostics(tokens));
    diagnostics.extend(string_literal_diagnostics(tokens));
    diagnostics.extend(char_literal_diagnostics(tokens));
    diagnostics
}

fn append_diagnostics(artifact: &mut DiagnosticArtifact, diagnostics: Vec<Diagnostic>) {
    let next_id = artifact.diagnostics.len() + 1;
    artifact
        .diagnostics
        .extend(
            diagnostics
                .into_iter()
                .enumerate()
                .map(|(index, mut diagnostic)| {
                    diagnostic.id = format!("d{}", next_id + index);
                    diagnostic
                }),
        );
}

fn missing_surface_declaration_diagnostics(
    root: &CstNode,
    declarations: &[SurfaceDecl],
    tokens: &[Token],
    existing: &[Diagnostic],
) -> Vec<Diagnostic> {
    let surface_type_starts = declarations
        .iter()
        .filter_map(|declaration| match declaration {
            SurfaceDecl::Type { span, .. } => Some(span.start),
            _ => None,
        })
        .collect::<Vec<_>>();

    root.children
        .iter()
        .filter(|top| top.children.iter().any(|child| child.kind == "type-decl"))
        .filter_map(|top| {
            let range = byte_range_for_node(top, tokens)?;
            if surface_type_starts.contains(&range.start)
                || existing.iter().any(|diagnostic| {
                    diagnostic.primary.start >= range.start && diagnostic.primary.start <= range.end
                })
            {
                return None;
            }
            Some(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: "SES-P0001".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "parser.invalid-type-declaration".to_owned(),
                primary: range,
                related: Vec::new(),
                fixes: Vec::new(),
            })
        })
        .collect()
}

/// Whether the error is about the form of a whole declaration.
fn explains_declaration(message_key: &str) -> bool {
    matches!(
        message_key,
        "parser.invalid-declaration-modifiers"
            | "parser.invalid-declaration-name"
            | "parser.type-variants-required"
    )
}

/// Takes out the errors of unfinished `import` and operator declarations, each
/// with the range of its declaration. The declaration checks usually say more
/// about them, so these are reported only where nothing else is.
fn take_declaration_gaps(
    artifact: &mut DiagnosticArtifact,
    root: &CstNode,
    tokens: &[Token],
) -> Vec<(ByteRange, Diagnostic)> {
    let ranges: Vec<_> = root
        .children
        .iter()
        .filter(|top| {
            top.children
                .iter()
                .any(|node| matches!(node.kind.as_str(), "error-import" | "error-operator"))
        })
        .filter_map(|top| byte_range_for_node(top, tokens))
        .collect();
    let mut gaps = Vec::new();
    artifact.diagnostics.retain(|diagnostic| {
        let start = diagnostic.primary.start;
        let range = ranges
            .iter()
            .find(|range| range.start <= start && start <= range.end);
        if let Some(range) = range {
            gaps.push((*range, diagnostic.clone()));
        }
        range.is_none()
    });
    gaps
}

fn byte_range_for_node(node: &CstNode, tokens: &[Token]) -> Option<ByteRange> {
    let source_tokens = tokens.get(node.start_token..node.end_token)?;
    let start = source_tokens
        .iter()
        .find(|token| !is_trivia(token.kind))?
        .start;
    let end = source_tokens
        .iter()
        .rev()
        .find(|token| !is_trivia(token.kind))
        .map(|token| token.end)
        .unwrap_or(start);
    Some(ByteRange { start, end })
}

fn missing_surface_body_diagnostics(
    declarations: &[SurfaceDecl],
    tokens: &[Token],
    existing: &[Diagnostic],
) -> Vec<Diagnostic> {
    declarations
        .iter()
        .filter_map(|declaration| {
            let (span, effect_body) = match declaration {
                SurfaceDecl::Let {
                    body: None, span, ..
                }
                | SurfaceDecl::Fn {
                    body: None, span, ..
                } => (*span, false),
                SurfaceDecl::EffectFn {
                    body: None, span, ..
                } => (*span, true),
                _ => return None,
            };
            if existing.iter().any(|diagnostic| {
                diagnostic.code == "SES-P0001"
                    && diagnostic.primary.start >= span.start
                    && diagnostic.primary.start <= span.end
            }) {
                return None;
            }
            let primary = if effect_body {
                invalid_body_range(tokens, span.start, span.end)
            } else {
                malformed_pure_body_range(tokens, span.start, span.end)
            }?;
            Some(Diagnostic {
                type_difference: None,
                inference_conflict: None,
                id: String::new(),
                code: "SES-P0001".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "parser.expected-expression".to_owned(),
                primary,
                related: Vec::new(),
                fixes: Vec::new(),
            })
        })
        .collect()
}

fn invalid_body_range(
    tokens: &[Token],
    declaration_start: usize,
    declaration_end: usize,
) -> Option<ByteRange> {
    let equals = tokens.iter().find(|token| {
        token.kind == TokenKind::OperatorEquals
            && token.start >= declaration_start
            && token.end <= declaration_end
    });
    let equals = equals?;
    let body = tokens
        .iter()
        .filter(|token| {
            token.start >= equals.end
                && token.end <= declaration_end
                && token.kind != TokenKind::Eof
                && !is_trivia(token.kind)
        })
        .collect::<Vec<_>>();
    match (body.first(), body.last()) {
        (Some(first), Some(last)) => Some(ByteRange {
            start: first.start,
            end: last.end,
        }),
        _ => Some(ByteRange {
            start: equals.end,
            end: equals.end,
        }),
    }
}

fn malformed_pure_body_range(
    tokens: &[Token],
    declaration_start: usize,
    declaration_end: usize,
) -> Option<ByteRange> {
    let equals = tokens.iter().find(|token| {
        token.kind == TokenKind::OperatorEquals
            && token.start >= declaration_start
            && token.end <= declaration_end
    })?;
    let body = tokens
        .iter()
        .filter(|token| {
            token.start >= equals.end
                && token.end <= declaration_end
                && token.kind != TokenKind::Eof
                && !is_trivia(token.kind)
        })
        .collect::<Vec<_>>();
    match (body.first(), body.last()) {
        (Some(first), Some(last))
            if first.kind == TokenKind::PunctuationParenLeft
                && last.kind == TokenKind::PunctuationParenRight
                && body
                    .iter()
                    .rev()
                    .nth(1)
                    .is_some_and(|token| token.kind == TokenKind::PunctuationComma) =>
        {
            Some(ByteRange {
                start: first.start,
                end: last.end,
            })
        }
        (Some(first), Some(last))
            if body.iter().enumerate().any(|(index, token)| {
                token.kind == TokenKind::OperatorLambda
                    && !index
                        .checked_sub(1)
                        .and_then(|previous| body.get(previous))
                        .is_some_and(|previous| {
                            previous.kind == TokenKind::Unknown && previous.raw == "'"
                        })
            }) =>
        {
            Some(ByteRange {
                start: first.start,
                end: last.end,
            })
        }
        _ => None,
    }
}

fn integer_literal_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::LiteralInteger)
        .filter_map(|token| {
            crate::decode_integer_literal(&token.raw)
                .err()
                .map(|error| (token, error))
        })
        .map(|(token, error)| Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-P0203".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: match error {
                crate::IntegerLiteralError::InvalidSpelling => "literal.int-invalid",
                crate::IntegerLiteralError::OutsideSafeRange => "literal.int-outside-range",
            }
            .to_owned(),
            primary: ByteRange {
                start: token.start,
                end: token.end,
            },
            related: Vec::new(),
            fixes: Vec::new(),
        })
        .collect()
}

fn float_literal_diagnostics(tokens: &[Token]) -> Vec<Diagnostic> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::LiteralFloat)
        .filter(|token| !float_literal_is_valid(&token.raw))
        .map(|token| Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-P0203".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "literal.float-invalid".to_owned(),
            primary: ByteRange {
                start: token.start,
                end: token.end,
            },
            related: Vec::new(),
            fixes: Vec::new(),
        })
        .collect()
}

fn float_literal_is_valid(raw: &str) -> bool {
    let (mantissa, exponent) = raw.find(['e', 'E']).map_or((raw, None), |index| {
        (&raw[..index], Some(&raw[index + 1..]))
    });
    let mantissa_valid = if let Some(index) = mantissa.find('.') {
        if mantissa[index + 1..].contains('.') {
            return false;
        }
        let integer = &mantissa[..index];
        let fraction = &mantissa[index + 1..];
        valid_decimal_integer_part(integer) && valid_decimal_digits(fraction)
    } else {
        valid_decimal_integer_part(mantissa)
    };
    let exponent_valid = exponent.is_none_or(|exponent| {
        let digits = exponent
            .strip_prefix('+')
            .or_else(|| exponent.strip_prefix('-'))
            .unwrap_or(exponent);
        valid_decimal_digits(digits)
    });
    if !mantissa_valid || !exponent_valid {
        return false;
    }
    raw.replace('_', "")
        .parse::<f64>()
        .is_ok_and(f64::is_finite)
}

fn valid_decimal_integer_part(raw: &str) -> bool {
    valid_decimal_digits(raw) && (!raw.starts_with('0') || raw == "0")
}

fn valid_decimal_digits(raw: &str) -> bool {
    let mut previous_was_digit = false;
    let mut saw_digit = false;
    for char in raw.chars() {
        if char.is_ascii_digit() {
            previous_was_digit = true;
            saw_digit = true;
        } else if char == '_' && previous_was_digit {
            previous_was_digit = false;
        } else {
            return false;
        }
    }
    saw_digit && previous_was_digit
}

fn is_trivia(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::TriviaComment | TokenKind::TriviaNewline | TokenKind::TriviaSpace
    )
}

fn diagnostics_from_cst(cst: &CstArtifact, tokens: &[Token]) -> DiagnosticArtifact {
    let diagnostics = cst
        .errors
        .iter()
        .enumerate()
        // Unclosed and unmatched brackets are recorded in the CST for tooling;
        // surface validation and `mistakes::explain` own their diagnostics so
        // declaration-header errors are not duplicated or downgraded.
        .filter(|(index, _)| !cst.bracket_error_indices.contains(index))
        .map(|(index, error)| diagnostic_from_cst_error(index, error, &cst.missing, tokens))
        .collect();

    DiagnosticArtifact {
        schema: 1,
        source: cst.source.clone(),
        position_encoding: "utf-8".to_owned(),
        diagnostics,
    }
}

fn diagnostic_from_cst_error(
    index: usize,
    error: &CstError,
    missing: &[CstMissing],
    tokens: &[Token],
) -> Diagnostic {
    let primary = primary_range_for_error(error, missing, tokens);
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: format!("d{}", index + 1),
        code: error.code.clone(),
        severity: DiagnosticSeverity::Error,
        message_key: message_key_for_code(&error.code).to_owned(),
        primary,
        related: Vec::new(),
        fixes: Vec::new(),
    }
}

fn primary_range_for_error(
    error: &CstError,
    missing: &[CstMissing],
    tokens: &[Token],
) -> ByteRange {
    if let Some(missing) = missing
        .iter()
        .find(|missing| missing.at_token == error.start_token)
    {
        return ByteRange {
            start: missing.at_byte,
            end: missing.at_byte,
        };
    }

    let start = tokens
        .get(error.start_token)
        .map(|token| token.start)
        .unwrap_or_else(|| tokens.last().map(|token| token.end).unwrap_or(0));
    let end = error
        .end_token
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .map(|token| token.end)
        .unwrap_or(start)
        .max(start);
    ByteRange { start, end }
}

fn message_key_for_code(code: &str) -> &str {
    match code {
        "SES-P0001" => "parser.expected-expression",
        "SES-P0201" => "literal.invalid-escape",
        "SES-P0202" => "literal.char-scalar-count",
        "SES-P0203" => "literal.int-outside-range",
        _ => "parser.error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::parse_surface_ast;

    #[test]
    fn internal_compiler_error_has_an_explicit_message_and_reporting_note() {
        let diagnostic = Diagnostic {
            id: "d1".to_owned(),
            code: "SES-I0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "internal.compiler-error".to_owned(),
            primary: ByteRange { start: 0, end: 0 },
            related: Vec::new(),
            fixes: Vec::new(),
            type_difference: None,
            inference_conflict: None,
        };
        let note = "This is a bug in the compiler, not an error in your source. Please report it with the source that triggers it.";
        assert_eq!(diagnostic.message(), "Internal compiler error");
        assert_eq!(diagnostic.notes(), [note]);
        let encoded = serde_json::to_value(diagnostic).unwrap();
        assert_eq!(encoded["message"], "Internal compiler error");
        assert_eq!(encoded["notes"], serde_json::json!([note]));
    }

    #[test]
    fn reports_incomplete_trait_and_instance_method_signatures_instead_of_dropping_them() {
        for source in [
            "// 雫\ntrait Render<A> { fn render value -> String }\n",
            "// 雫\ntype Label = | Label\ninstance Show<Label> { fn show value = \"selected\" }\n",
            "// 雫\ntype Label = | Label\ninstance Show<Label> { fn show value: Label = \"selected\" }\n",
            "// 雫\ntype Box<A> = | Box A\ninstance<A> Show<Box<A>> where Show<A> { fn show value = \"box\" }\n",
        ] {
            let artifact = parse_diagnostics("methods-λ.ssrg", source);
            let diagnostic = artifact.diagnostics.iter().find(|diagnostic| {
                diagnostic.message_key == "parser.function-annotations-required"
            }).unwrap_or_else(|| panic!("{source}\n{artifact:#?}"));
            assert_eq!(diagnostic.code, "SES-P0001");
            assert!(source[diagnostic.primary.start..diagnostic.primary.end].starts_with("fn "));
            assert!(source.is_char_boundary(diagnostic.primary.start));
            assert!(source.is_char_boundary(diagnostic.primary.end));
        }
    }

    #[test]
    fn validates_all_method_headers_without_confusing_nested_record_braces() {
        let source = "trait Render<A> { fn first value -> String\nfn second value: A -> String\nfn third value: { count: Int } = \"bad\" }\n";
        let artifact = parse_diagnostics("methods.ssrg", source);
        assert_eq!(artifact.diagnostics.len(), 2, "{artifact:#?}");
        for diagnostic in artifact.diagnostics {
            assert_eq!(
                diagnostic.message_key,
                "parser.function-annotations-required"
            );
        }
        let source = "trait Render<A> { fn render value: A -> String = \"not a contract\" }\n";
        let artifact = parse_diagnostics("methods.ssrg", source);
        assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "parser.trait-method-body-forbidden"
        );
    }

    #[test]
    fn keeps_deprecation_prefixes_out_of_previous_trait_signatures() {
        let source = "trait Render<A> {\nfn first deprecated: A -> since: A -> A\ndeprecated \"Use first\" since \"0.4.1\"\nfn legacy value: A -> A\ndeprecated \"Use legacy\"\nfn last value: A -> A\n}\n";
        let artifact = parse_diagnostics("methods.ssrg", source);
        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
        let module = crate::parse_surface_ast("methods.ssrg", source);
        let crate::SurfaceDecl::Trait { methods, .. } = &module.declarations[0] else {
            panic!("trait declaration was lost")
        };
        assert_eq!(
            methods
                .iter()
                .map(|method| method.name.as_str())
                .collect::<Vec<_>>(),
            ["first", "legacy", "last"]
        );
        assert_eq!(methods[0].parameters[0].name, "deprecated");
        assert_eq!(methods[0].parameters[1].name, "since");

        let semicolons = source.replace("-> A\n", "-> A; ");
        let artifact = parse_diagnostics("methods.ssrg", &semicolons);
        assert!(artifact.diagnostics.is_empty(), "{artifact:#?}");
        let module = crate::parse_surface_ast("methods.ssrg", &semicolons);
        let crate::SurfaceDecl::Trait { methods, .. } = &module.declarations[0] else {
            panic!("semicolon-delimited trait declaration was lost")
        };
        assert_eq!(methods.len(), 3);

        let broken = source.replace("deprecated: A", "deprecated");
        let artifact = parse_diagnostics("methods.ssrg", &broken);
        assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "parser.function-annotations-required"
        );
        assert!(!broken
            [artifact.diagnostics[0].primary.start..artifact.diagnostics[0].primary.end]
            .contains("Use first"));
    }

    #[test]
    fn empty_source_diagnostics_for_valid_module() {
        let diagnostics = parse_diagnostics("main.ssrg", "pub let answer: Int = 42\n");

        assert_eq!(diagnostics.schema, 1);
        assert_eq!(diagnostics.source, "main.ssrg");
        assert_eq!(diagnostics.position_encoding, "utf-8");
        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn reports_missing_let_expression() {
        let diagnostics = parse_diagnostics("main.ssrg", "pub let answer: Int =");

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].id, "d1");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "parser.expected-expression"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 21, end: 21 }
        );
    }

    #[test]
    fn reports_an_invalid_template_escape() {
        let diagnostics = parse_diagnostics(
            "main.ssrg",
            r#"pub let message: String = `bad\qescape`
"#,
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0201");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "literal.invalid-escape"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 30, end: 32 }
        );
    }

    #[test]
    fn reports_a_template_that_starts_with_a_list_open_at_that_backtick() {
        let sources = [
            "fn label flag: Bool -> String = match flag {\n  True -> `[ok] yes`\n  False -> `[ng] no`\n}\n\nfn shout s: String -> String = (\\err -> err) s\n",
            "fn a -> String = `[a]`\nfn f s: String -> String = (\\err -> err) s\nfn c -> String = `c`\n",
            "pub effect fn main -> Unit with Console fails ConsoleError =\n  println `[ok]`\n",
        ];
        for source in sources {
            let diagnostics = parse_diagnostics("repro.ssrg", source);
            assert!(
                diagnostics
                    .diagnostics
                    .iter()
                    .all(|diagnostic| diagnostic.code != "SES-P0201"),
                "{source}\n{diagnostics:#?}"
            );
            assert!(
                diagnostics
                    .diagnostics
                    .iter()
                    .all(|diagnostic| diagnostic.message_key != "parser.expected-expression"),
                "{source}\n{diagnostics:#?}"
            );
            let opens = diagnostics
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.message_key == "parser.template-list-open")
                .collect::<Vec<_>>();
            assert_eq!(
                opens.len(),
                source.matches("`[").count(),
                "{source}\n{diagnostics:#?}"
            );
            for diagnostic in opens {
                assert_eq!(diagnostic.code, "SES-P0001");
                assert_eq!(
                    &source[diagnostic.primary.start..diagnostic.primary.end],
                    "`["
                );
                assert_eq!(
                    diagnostic.message(),
                    "A template string cannot start with `[`, which is read as a List literal."
                );
                assert_eq!(
                    diagnostic.helps(),
                    vec!["Embed the opening bracket, as in `${\"[\"}${tag}]`.".to_owned()]
                );
            }
        }
    }

    #[test]
    fn keeps_list_literals_and_patterns_when_no_template_closes_on_that_line() {
        let source = "pub fn values -> List<Int> = `[1, 2, 3]\npub fn empty -> List<Int> = `[]\nfn head values: List<Int> -> Int = match values { `[] -> 0; `[head, ...tail] -> head }\nfn both -> String = `[1, 2] `ok`\n";
        let diagnostics = parse_diagnostics("lists.ssrg", source);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.message_key != "parser.template-list-open"),
            "{diagnostics:#?}"
        );
        let tokens = crate::lex("lists.ssrg", source);
        assert!(tokens.tokens.iter().any(|token| {
            token.kind == crate::TokenKind::PunctuationListLeft && token.raw == "`["
        }));
        assert!(tokens
            .tokens
            .iter()
            .any(|token| token.kind == crate::TokenKind::LiteralTemplate && token.raw == "`ok`"));
    }

    #[test]
    fn keeps_list_literals_when_a_backtick_is_quoted_or_commented() {
        let source = "fn quoted -> List<String> = `[\"`\"]\nfn noted -> List<Int> = `[1, 2] // note `\nfn braced -> List<String> = `[\"${\"]\nfn later -> String = `later`\n";
        let diagnostics = parse_diagnostics("lists.ssrg", source);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.message_key != "parser.template-list-open"),
            "{diagnostics:#?}"
        );
        let tokens = crate::lex("lists.ssrg", source);
        assert_eq!(
            tokens
                .tokens
                .iter()
                .filter(|token| {
                    token.kind == crate::TokenKind::PunctuationListLeft && token.raw == "`["
                })
                .count(),
            3
        );
        assert!(
            tokens
                .tokens
                .iter()
                .any(|token| token.kind == crate::TokenKind::LiteralTemplate
                    && token.raw == "`later`")
        );
    }

    #[test]
    fn keeps_a_list_whose_element_is_a_multiline_template() {
        let source = "fn values -> List<String> = `[`hello\nworld`]\nfn second -> List<String> = `[1, `hello\nworld`]\nfn nested -> List<List<Int>> = `[`[1], `[2]]\n";
        let diagnostics = parse_diagnostics("lists.ssrg", source);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.message_key != "parser.template-list-open"),
            "{diagnostics:#?}"
        );
        let tokens = crate::lex("lists.ssrg", source);
        assert_eq!(
            tokens
                .tokens
                .iter()
                .filter(|token| {
                    token.kind == crate::TokenKind::PunctuationListLeft && token.raw == "`["
                })
                .count(),
            5
        );
        assert_eq!(
            tokens
                .tokens
                .iter()
                .filter(|token| token.kind == crate::TokenKind::LiteralTemplate)
                .count(),
            2
        );
    }

    #[test]
    fn keeps_a_list_with_multiline_template_operands_inside_element_expressions() {
        let source = "\
fn parens -> List<String> = `[(`hello\nworld`)]\n\
fn applied f: String -> String -> List<String> = `[f `hello\nworld`]\n\
fn record -> List<{ text: String }> = `[{ text: `hello\nworld` }]\n\
fn nested_array -> List<Array<String>> = `[[`hello\nworld`]]\n\
fn pair -> (List<Int>, String) = (`[1, 2], `hello\nworld`)\n\
fn pair_newline -> (List<Int>, String) = (`[1, 2], `\nworld`)\n\
fn pair_space -> (List<Int>, String) = (`[1, 2], ` world\nnext`)\n\
fn record_after -> { items: List<Int>, body: String } = { items: `[1, 2], body: `\nworld` }\n\
fn f xs: List<Int> -> s: String -> String = s\n\
fn adjacent -> String = f `[1]`\nworld`\n";
        let diagnostics = parse_diagnostics("lists.ssrg", source);
        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:#?}");
        let tokens = crate::lex("lists.ssrg", source);
        assert_eq!(
            tokens
                .tokens
                .iter()
                .filter(|token| {
                    token.kind == crate::TokenKind::PunctuationListLeft && token.raw == "`["
                })
                .count(),
            9
        );
        assert_eq!(
            tokens
                .tokens
                .iter()
                .filter(|token| token.kind == crate::TokenKind::LiteralTemplate)
                .count(),
            9
        );
    }

    #[test]
    fn preserves_adjacent_template_arguments_even_with_unrelated_errors() {
        let with_syntax_error = "\
fn f xs: List<Int> -> s: String -> String = s\n\
fn adjacent -> String = f `[1]`\nworld`\n\
pub let broken =\n";
        let diagnostics = parse_diagnostics("lists.ssrg", with_syntax_error);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.message_key != "parser.template-list-open"),
            "{diagnostics:#?}"
        );
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message_key == "parser.expected-expression"),
            "{diagnostics:#?}"
        );

        let with_escape_error = "\
fn f xs: List<Int> -> s: String -> String = s\n\
fn adjacent -> String = f `[1]`\nworld`\n\
pub let bad: String = \"\\q\"\n";
        let diagnostics = parse_diagnostics("lists.ssrg", with_escape_error);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.message_key != "parser.template-list-open"),
            "{diagnostics:#?}"
        );
        assert_eq!(diagnostics.diagnostics.len(), 1, "{diagnostics:#?}");
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0201");
    }

    #[test]
    fn reports_an_invalid_string_escape_with_human_guidance() {
        let diagnostics = parse_diagnostics(
            "main.ssrg",
            r#"pub let message: String = "bad\qescape"
"#,
        );

        assert_eq!(diagnostics.diagnostics.len(), 1);
        let diagnostic = &diagnostics.diagnostics[0];
        assert_eq!(diagnostic.code, "SES-P0201");
        assert_eq!(diagnostic.message_key, "literal.invalid-escape");
        assert_eq!(diagnostic.primary, ByteRange { start: 30, end: 32 });
        assert_eq!(
            diagnostic.message(),
            "Literal contains an invalid or unsupported escape sequence"
        );
        assert_eq!(diagnostic.helps().len(), 1);
    }

    #[test]
    fn accepts_every_supported_string_escape() {
        let diagnostics = parse_diagnostics(
            "main.ssrg",
            r#"pub let message: String = "line\nreturn\rtab\tzero\0slash\\quote\"lambda\u{03BB}"
"#,
        );

        assert!(diagnostics.diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn reports_malformed_tuple_expressions_instead_of_silently_dropping_the_body() {
        for source in ["let singleton = (1,)\n", "let trailing = (1, 2,)\n"] {
            let diagnostics = parse_diagnostics("main.ssrg", source);

            assert_eq!(diagnostics.diagnostics.len(), 1);
            assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
            assert!(
                diagnostics.diagnostics[0].primary.start < diagnostics.diagnostics[0].primary.end
            );
        }
    }

    #[test]
    fn reports_a_malformed_lambda_instead_of_dropping_the_body() {
        let source = "let broken = \\ -> 42\n";
        let diagnostics = parse_diagnostics("main.ssrg", source);

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "parser.lambda-parameter"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 15, end: 17 }
        );
    }

    #[test]
    fn reports_a_malformed_nested_lambda_inside_an_application_body() {
        let source = r#"import * as arrays from "std/array"

pub fn text parts: Array<String> -> String =
  arrays.reduce "" (\current: String -> part: String -> current + part) parts
"#;
        let diagnostics = parse_diagnostics("main.ssrg", source);
        let second_arrow = source.rfind("->").unwrap();

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "parser.expected-expression"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange {
                start: second_arrow,
                end: second_arrow + "->".len(),
            }
        );
    }

    #[test]
    fn does_not_treat_character_escapes_as_malformed_lambdas() {
        let source = "pub let newline: Char = '\\n'\npub let lambda: Char = '\\u{03BB}'\n";
        let diagnostics = parse_diagnostics("main.ssrg", source);

        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "SES-P0001"),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn reports_operator_sections_that_cannot_be_function_values() {
        for operator in ["&&", "||", "??", "|>", "$", ":=", "!", "..", "..=", "^"] {
            let source = format!("let operation = ({operator})\n");
            let diagnostics = parse_diagnostics("main.ssrg", &source);
            let start = source.find(operator).unwrap();

            assert_eq!(diagnostics.diagnostics.len(), 1, "{operator}");
            assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
            assert_eq!(
                diagnostics.diagnostics[0].message_key,
                "parser.expected-expression"
            );
            assert_eq!(
                diagnostics.diagnostics[0].primary,
                ByteRange {
                    start,
                    end: start + operator.len(),
                }
            );
        }
    }

    #[test]
    fn reports_and_recovers_a_missing_match_arm_expression() {
        let source = "type Label =\n  | Missing\n  | Present String\n\nfn recover value: Label -> String =\n  match value {\n    Missing ->\n    Present item -> item\n    Missing -> \"missing\"\n  }\n";
        let diagnostics = parse_diagnostics("main.ssrg", source);
        let missing_body = source.find("->\n").expect("fixture has a missing arm body") + 2;

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "parser.expected-expression"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange {
                start: missing_body,
                end: missing_body,
            }
        );

        let surface = parse_surface_ast("main.ssrg", source);
        let SurfaceDecl::Fn {
            body: Some(crate::SurfaceExpr::Match { arms, .. }),
            ..
        } = &surface.declarations[1]
        else {
            panic!("recovery must preserve the surrounding match")
        };
        assert_eq!(arms.len(), 3);
        assert!(matches!(arms[0].body, crate::SurfaceExpr::Error { .. }));
    }

    #[test]
    fn reports_invalid_adt_names_at_the_source_token() {
        for (source, expected) in [
            ("type bad = | Rock\n", ByteRange { start: 5, end: 8 }),
            ("type Bad = | rock\n", ByteRange { start: 13, end: 17 }),
        ] {
            let diagnostics = parse_diagnostics("main.ssrg", source);

            assert_eq!(diagnostics.diagnostics.len(), 1, "{source:?}");
            assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
            assert_eq!(diagnostics.diagnostics[0].primary, expected);
        }
    }

    #[test]
    fn reports_an_empty_adt_at_the_missing_variant_position() {
        let source = "type Empty =\n";
        let diagnostics = parse_diagnostics("main.ssrg", source);

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange {
                start: source.find('\n').expect("fixture contains a newline"),
                end: source.find('\n').expect("fixture contains a newline"),
            }
        );
    }

    #[test]
    fn reports_an_adt_payload_that_surface_syntax_cannot_normalize() {
        let source = "type Bad = | Good Int extra\npub let answer: Int = 42\n";
        let diagnostics = parse_diagnostics("main.ssrg", source);

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0001");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "parser.invalid-type-declaration"
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 0, end: 27 }
        );
    }

    #[test]
    fn reports_integer_literal_outside_safe_integer_range() {
        let diagnostics =
            parse_diagnostics("main.ssrg", "pub let tooLarge: Int = 9007199254740992\n");

        assert_eq!(diagnostics.diagnostics.len(), 1);
        assert_eq!(diagnostics.diagnostics[0].code, "SES-P0203");
        assert_eq!(
            diagnostics.diagnostics[0].message_key,
            "literal.int-outside-range"
        );
        assert_eq!(
            diagnostics.diagnostics[0].message(),
            "Integer literal is outside the Int safe range"
        );
        assert_eq!(
            diagnostics.diagnostics[0].helps(),
            vec![
                "Use a value from -9007199254740991 through 9007199254740991, or use BigInt."
                    .to_owned()
            ]
        );
        assert_eq!(
            diagnostics.diagnostics[0].primary,
            ByteRange { start: 24, end: 40 }
        );
    }

    #[test]
    fn rejects_malformed_and_overflowing_float_literals() {
        for source in [
            "pub let value: Float = 1.\n",
            "pub let value: Float = .5\n",
            "pub let value: Float = 1e\n",
            "pub let value: Float = 1e999\n",
        ] {
            let diagnostics = parse_diagnostics("main.ssrg", source);
            assert!(diagnostics
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "SES-P0203"));
        }
    }

    #[test]
    fn accepts_valid_float_literal_spellings() {
        let diagnostics = parse_diagnostics(
            "main.ssrg",
            "let values: Array<Float> = [1.0, 6.022e23, 1e9, 1.0e-9, -0.0, 1_000.25_0]\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn accepts_an_effectful_for_expression() {
        let source = "pub effect fn main = for n <- 1..=3 { println $ `${n}` }\n";
        let diagnostics = parse_diagnostics("main.ssrg", source);

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn accepts_safe_integer_literal_boundaries() {
        let diagnostics = parse_diagnostics(
            "main.ssrg",
            "let maximum: Int = 9007199254740991\nlet minimum: Int = -9007199254740991\n",
        );

        assert!(diagnostics.diagnostics.is_empty());
    }

    #[test]
    fn duplicate_and_empty_deriving_clauses_emit_a_single_diagnostic() {
        for (source, expected_key) in [
            (
                "type T deriving Eq deriving Show = | A\n",
                "parser.duplicate-clause",
            ),
            ("type T deriving = | A\n", "parser.empty-clause"),
            (
                "newtype N deriving Eq deriving Show = Int\n",
                "parser.duplicate-clause",
            ),
            ("newtype N deriving = Int\n", "parser.empty-clause"),
            ("pub newtype N deriving = Int\n", "parser.empty-clause"),
            ("opaque newtype N deriving = Int\n", "parser.empty-clause"),
            (
                "pub opaque newtype N deriving Eq deriving Show = Int\n",
                "parser.duplicate-clause",
            ),
            (
                "struct S deriving Eq deriving Show { x: Int }\n",
                "parser.duplicate-clause",
            ),
            ("struct S deriving { x: Int }\n", "parser.empty-clause"),
            (
                "trait T<A> where Eq<A> where Show<A> { fn f x: A -> Int }\n",
                "parser.duplicate-clause",
            ),
            (
                "trait T<A> where { fn f x: A -> Int }\n",
                "parser.empty-clause",
            ),
        ] {
            let diagnostics = parse_diagnostics("main.ssrg", source).diagnostics;
            assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
            assert_eq!(diagnostics[0].message_key, expected_key, "{source}");
        }

        for (source, first_key, second_key) in [
            (
                "newtype N deriving = Array<Int\n",
                "parser.invalid-type",
                "parser.empty-clause",
            ),
            (
                "newtype N<> = Maybe<1>\n",
                "parser.invalid-type",
                "parser.empty-type-parameters",
            ),
            (
                "type N deriving = | A Int Int\n",
                "parser.variant-payloads",
                "parser.empty-clause",
            ),
        ] {
            let diagnostics = parse_diagnostics("main.ssrg", source).diagnostics;
            let mut keys: Vec<_> = diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message_key.as_str())
                .collect();
            keys.sort();
            let mut expected = vec![first_key, second_key];
            expected.sort();
            assert_eq!(keys, expected, "{source}: {diagnostics:?}");
        }

        let missing_target = parse_diagnostics("main.ssrg", "newtype N deriving =\n").diagnostics;
        assert!(
            missing_target
                .iter()
                .any(|diagnostic| diagnostic.message_key == "parser.empty-clause"),
            "{missing_target:?}"
        );
        assert!(
            missing_target
                .iter()
                .any(|diagnostic| diagnostic.message_key == "parser.type-target-required"),
            "{missing_target:?}"
        );
    }
}
