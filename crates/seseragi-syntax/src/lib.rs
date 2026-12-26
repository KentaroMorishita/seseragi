mod cst;
mod declaration;
mod diagnostics;
mod documentation;
mod integer_literal;
mod interface;
mod interface_model;
mod lexer;
mod line_continuation;
mod literal;
mod resource;
mod source;
mod standard_operator;
mod surface;
mod surface_model;
mod template;
mod token;
pub mod type_functions;
pub mod unicode;
mod unicode_data;

pub use cst::{parse_cst, parse_cst_from_tokens, CstArtifact, CstError, CstMissing, CstNode};
pub use diagnostics::{
    order_by_source_position, parse_diagnostics, ByteRange, Diagnostic, DiagnosticArtifact,
    DiagnosticEdit, DiagnosticFix, DiagnosticSeverity, InferenceConflict, InferenceConstraint,
    InferenceExplanation, InferenceTraceNode, InstanceCandidate, InstanceSearch, LintEvidence,
    RelatedDiagnostic, TypeDifference, TypeDifferenceEntry, TypeDifferenceKind,
    TypeDifferencePathSegment,
};
pub use documentation::{
    extract_document_comments, DocumentComment, DocumentComments, DocumentSubject,
};
pub use integer_literal::{decode_integer_literal, IntegerLiteralError};
pub use interface::{
    namespace_deprecations, parse_import_free_module_interface, parse_module_interface,
    parse_unlinked_module_interface, parse_unlinked_module_interface_recovering, ImportOccurrence,
    InterfaceConstraint, InterfaceDependency, InterfaceExport, InterfaceImport, InterfaceInstance,
    InterfaceMethod, InterfaceNamespaceDeprecation, InterfaceOperator,
    InterfaceOperatorDeprecation, InterfaceRecordField, InterfaceScheme, InterfaceType,
    ModuleHeader, ModuleHeaderName, ModuleInterface, UnlinkedModuleInterface,
};
pub use lexer::{is_custom_operator_candidate, is_identifier_spelling, lex};
pub use literal::{decode_char_literal, decode_string_literal, LiteralDecodeError};
pub use source::{read_source, LineColumn, LineIndex, SourceSnapshot, Span};
pub use standard_operator::{
    declarable_standard_operator, impl_operator_instances, impl_operator_spelling,
    operator_section_policy, standard_operator, standard_operators, standard_trait_operator,
    standard_trait_operators, OperatorAssociativity, OperatorSectionPolicy, StandardOperator,
    StandardOperatorKind, StandardTraitOperator,
};
pub use surface::{
    parse_surface_ast, ByteSpan, CallbackLifetime, ForeignCallKind, ForeignCallMode,
    ForeignCallbackLifetime, ForeignRelease, ForeignReleaseHost, SurfaceBlockItem,
    SurfaceComprehensionClause, SurfaceConstraint, SurfaceDecl, SurfaceDoItem, SurfaceExpr,
    SurfaceForeignMember, SurfaceForeignModule, SurfaceImplMember, SurfaceImport,
    SurfaceImportItem, SurfaceInfixStep, SurfaceLambdaParameter, SurfaceMatchArm, SurfaceMethod,
    SurfaceModule, SurfaceParameter, SurfacePattern, SurfacePatternBinding, SurfaceRecordItem,
    SurfaceRecordPatternField, SurfaceRequirement, SurfaceTemplatePart, SurfaceVariant,
    TypeParameter, TypeRecordField, TypeRef, Visibility,
};
pub use surface_model::{DeclarationDeprecation, Deprecation};
pub use token::{Token, TokenKind, TokenStream};
