use crate::failure::Lowered;
use crate::json_ops::runtime_json_operation_for_feature;
use crate::source_uri;
use crate::{
    bytes_ops::runtime_bytes_operation_for_feature,
    display_ops::runtime_display_dictionary_for_feature,
    effect_ops::runtime_effect_operation_for_feature, int_ops::runtime_int_operation_for_feature,
    prelude_ops::runtime_prelude_dictionary_for_feature,
    provider_service_ops::runtime_provider_service_operation_for_feature,
    regex_ops::runtime_regex_operation_for_feature,
    signal_ops::runtime_signal_operation_for_feature, sum_ops::runtime_sum_constructor_for_feature,
    web_html_ops::runtime_web_html_operation_for_feature, SourceSpan, TypeScriptBinding,
    TypeScriptDecisionBranch, TypeScriptExpr, TypeScriptFunction, TypeScriptModule,
    TypeScriptStatement,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::imports::render_import_lines;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceMap {
    pub version: u32,
    pub file: String,
    pub source_root: String,
    pub sources: Vec<String>,
    pub sources_content: Vec<String>,
    pub names: Vec<String>,
    pub mappings: String,
    #[serde(
        default,
        rename = "x_seseragi_deprecations",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub deprecations: Vec<super::metadata::GeneratedDeprecation>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Mapping {
    generated_line: usize,
    original_line: usize,
    original_column: usize,
    name_index: usize,
}

pub(super) fn source_map_for_module(
    module: &TypeScriptModule,
    source_text: &str,
    generated_typescript_path: &str,
) -> Lowered<SourceMap> {
    let helper_names = runtime_helper_names(module);
    let (names, mappings) =
        module_names_and_mappings(module, &SourceLines::new(source_text), &helper_names)?;
    Ok(SourceMap {
        version: 3,
        file: generated_typescript_path.to_owned(),
        source_root: String::new(),
        sources: vec![source_uri(&module.module)],
        sources_content: vec![source_text.to_owned()],
        names,
        mappings: encode_mappings(&mappings),
        deprecations: Vec::new(),
    })
}

fn module_names_and_mappings(
    module: &TypeScriptModule,
    source: &SourceLines,
    helper_names: &BTreeMap<String, String>,
) -> Lowered<(Vec<String>, Vec<Mapping>)> {
    let mut names = Vec::new();
    let mut mappings = Vec::new();
    let mut generated_line = generated_declaration_start_line(module)?;
    for dictionary in &module.closed_display_dictionaries {
        collect_expr_names(&dictionary.factory, helper_names, &mut names);
    }

    for adt in &module.adts {
        push_declaration_mapping(
            &mut names,
            &mut mappings,
            generated_line + usize::from(adt.erased_newtype),
            &adt.name,
            &adt.origin,
            source,
        );
        let type_lines = if adt.variants.is_empty() {
            1
        } else {
            1 + adt.variants.len()
        };
        for (index, variant) in adt.variants.iter().enumerate() {
            push_declaration_mapping(
                &mut names,
                &mut mappings,
                generated_line + type_lines + index,
                &variant.name,
                &variant.origin,
                source,
            );
        }
        generated_line += type_lines + adt.variants.len();
    }
    for structure in &module.structs {
        push_declaration_mapping(
            &mut names,
            &mut mappings,
            generated_line + 1,
            &structure.name,
            &structure.origin,
            source,
        );
        let mut rendered = String::new();
        super::render_struct(&mut rendered, structure);
        generated_line += rendered.lines().count();
    }

    for alias in &module.aliases {
        if let Some(rendered) = super::render_type_alias(alias) {
            push_declaration_mapping(
                &mut names,
                &mut mappings,
                generated_line,
                &alias.name,
                &alias.origin,
                source,
            );
            generated_line += rendered.lines().count();
        }
    }

    for instance in &module.instances {
        push_declaration_mapping(
            &mut names,
            &mut mappings,
            generated_line,
            &instance.dictionary_export,
            &instance.origin,
            source,
        );
        generated_line += 1;
    }

    for function in &module.functions {
        match function {
            TypeScriptFunction::ConstFunction {
                name, body, origin, ..
            } => {
                push_declaration_mapping(
                    &mut names,
                    &mut mappings,
                    generated_line,
                    name,
                    origin,
                    source,
                );
                collect_expr_names(body, helper_names, &mut names);
                generated_line += 1;
            }
        }
    }
    for binding in &module.bindings {
        match binding {
            TypeScriptBinding::Const {
                name,
                initializer,
                origin,
                ..
            } => {
                push_declaration_mapping(
                    &mut names,
                    &mut mappings,
                    generated_line,
                    name,
                    origin,
                    source,
                );
                collect_expr_names(initializer, helper_names, &mut names);
                generated_line += 1;
            }
        }
    }
    Ok((names, mappings))
}

fn push_declaration_mapping(
    names: &mut Vec<String>,
    mappings: &mut Vec<Mapping>,
    generated_line: usize,
    name: &str,
    origin: &SourceSpan,
    source: &SourceLines,
) {
    let name_index = names.len();
    names.push(name.to_owned());
    let (original_line, original_column) = source.position(origin.start);
    mappings.push(Mapping {
        generated_line,
        original_line,
        original_column,
        name_index,
    });
}

fn generated_declaration_start_line(module: &TypeScriptModule) -> Lowered<usize> {
    let import_lines = render_import_lines(module).len();
    Ok(import_lines
        + module.runtime_sources.len()
        + 1 // Unicode ABI guard precedes every source declaration.
        + super::render_kind_declarations(module)?.lines().count()
        + module.closed_display_dictionaries.len()
        + usize::from(
            import_lines > 0
                && (!module.adts.is_empty()
                    || module.aliases.iter().any(|alias| super::render_type_alias(alias).is_some())
                    || !module.structs.is_empty()
                    || !module.instances.is_empty()
                    || !module.bindings.is_empty()
                    || !module.functions.is_empty()),
        ))
}

fn runtime_helper_names(module: &TypeScriptModule) -> BTreeMap<String, String> {
    let mut names = module
        .imports
        .iter()
        .filter_map(|import| {
            runtime_source_name_for_feature(&import.feature)
                .map(|name| (import.local.clone(), name.to_owned()))
        })
        .collect::<BTreeMap<_, _>>();
    for binding in module
        .source_imports
        .iter()
        .flat_map(|import| import.bindings.iter())
    {
        names.insert(binding.local.clone(), binding.source_local.clone());
    }
    names
}

fn runtime_source_name_for_feature(feature: &str) -> Option<&'static str> {
    runtime_effect_operation_for_feature(feature)
        .map(|operation| operation.source_map_name)
        .or_else(|| {
            runtime_bytes_operation_for_feature(feature)
                .or_else(|| crate::text_ops::runtime_text_operation_for_feature(feature))
                .or_else(|| runtime_regex_operation_for_feature(feature))
                .map(|operation| operation.source_map_name)
                .or_else(|| {
                    runtime_json_operation_for_feature(feature)
                        .map(|operation| operation.source_map_name)
                })
        })
        .or_else(|| {
            runtime_int_operation_for_feature(feature).map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            crate::numeric_ops::runtime_numeric_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            crate::iterator_ops::runtime_iterator_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            crate::list_ops::runtime_list_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            crate::range_ops::runtime_range_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            crate::stream_ops::runtime_stream_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            runtime_sum_constructor_for_feature(feature)
                .map(|constructor| constructor.source_map_name)
        })
        .or_else(|| {
            runtime_display_dictionary_for_feature(feature)
                .map(|dictionary| dictionary.source_map_name)
        })
        .or_else(|| {
            runtime_prelude_dictionary_for_feature(feature)
                .map(|dictionary| dictionary.source_map_name)
        })
        .or_else(|| {
            runtime_web_html_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            runtime_signal_operation_for_feature(feature).map(|operation| operation.source_map_name)
        })
        .or_else(|| {
            runtime_provider_service_operation_for_feature(feature)
                .map(|operation| operation.source_map_name)
        })
}

fn collect_expr_names(
    expr: &TypeScriptExpr,
    helper_names: &BTreeMap<String, String>,
    names: &mut Vec<String>,
) {
    match expr {
        TypeScriptExpr::CheckedResult { value, .. } => {
            collect_expr_names(value, helper_names, names)
        }
        TypeScriptExpr::RuntimeReference { name }
        | TypeScriptExpr::CurriedRuntimeReference { name, .. } => {
            names.push(
                helper_names
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| name.clone()),
            );
        }
        TypeScriptExpr::Call {
            callee, arguments, ..
        }
        | TypeScriptExpr::ForeignTaskCall {
            callee, arguments, ..
        }
        | TypeScriptExpr::TypeApplicationCall {
            callee, arguments, ..
        }
        | TypeScriptExpr::RuntimeCall { callee, arguments } => {
            names.push(
                helper_names
                    .get(callee)
                    .cloned()
                    .unwrap_or_else(|| callee.clone()),
            );
            for argument in arguments {
                collect_expr_names(argument, helper_names, names);
            }
        }
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => {
            // A call that reads its method with the checked instantiation
            // wraps the dictionary; the name is still the dictionary's.
            let mut dictionary = dictionary.as_ref();
            while let TypeScriptExpr::CheckedResult { value, .. } = dictionary {
                dictionary = value;
            }
            match dictionary {
                TypeScriptExpr::Identifier { name } => names.push(name.clone()),
                expression => collect_expr_names(expression, helper_names, names),
            }
            for argument in arguments {
                collect_expr_names(argument, helper_names, names);
            }
        }
        TypeScriptExpr::Await { value } => collect_expr_names(value, helper_names, names),
        TypeScriptExpr::Lambda { body, .. } => collect_expr_names(body, helper_names, names),
        TypeScriptExpr::Tuple { elements } | TypeScriptExpr::Array { elements, .. } => {
            for element in elements {
                collect_expr_names(element, helper_names, names);
            }
        }
        TypeScriptExpr::FieldAccess { receiver, .. }
        | TypeScriptExpr::OptionalFieldAccess { receiver, .. } => {
            collect_expr_names(receiver, helper_names, names);
        }
        TypeScriptExpr::Record { items, .. } => {
            for item in items {
                collect_expr_names(item.value(), helper_names, names);
            }
        }
        TypeScriptExpr::Binary { left, right, .. } => {
            collect_expr_names(left, helper_names, names);
            collect_expr_names(right, helper_names, names);
        }
        TypeScriptExpr::Unary { operand, .. } => {
            collect_expr_names(operand, helper_names, names);
        }
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_names(condition, helper_names, names);
            collect_expr_names(then_branch, helper_names, names);
            collect_expr_names(else_branch, helper_names, names);
        }
        TypeScriptExpr::Decision {
            scrutinee,
            branches,
            ..
        } => {
            collect_expr_names(scrutinee, helper_names, names);
            for branch in branches {
                collect_decision_branch_names(branch, helper_names, names);
            }
        }
        TypeScriptExpr::Sequence { statements, result } => {
            for statement in statements {
                collect_statement_names(statement, helper_names, names);
            }
            collect_expr_names(result, helper_names, names);
        }
        TypeScriptExpr::MonadDo {
            dictionary,
            statements,
            result,
        } => {
            collect_expr_names(dictionary, helper_names, names);
            for statement in statements {
                collect_statement_names(statement, helper_names, names);
            }
            collect_expr_names(result, helper_names, names);
        }
        TypeScriptExpr::Undefined
        | TypeScriptExpr::EmptyDictionary
        | TypeScriptExpr::Bigint { .. }
        | TypeScriptExpr::Number { .. }
        | TypeScriptExpr::Boolean { .. }
        | TypeScriptExpr::Identifier { .. }
        | TypeScriptExpr::String { .. } => {}
    }
}

fn collect_decision_branch_names(
    branch: &TypeScriptDecisionBranch,
    helper_names: &BTreeMap<String, String>,
    names: &mut Vec<String>,
) {
    for binding in &branch.bindings {
        names.push(binding.name.clone());
    }
    if let Some(guard) = &branch.guard {
        collect_expr_names(guard, helper_names, names);
    }
    collect_expr_names(&branch.value, helper_names, names);
}

fn collect_statement_names(
    statement: &TypeScriptStatement,
    helper_names: &BTreeMap<String, String>,
    names: &mut Vec<String>,
) {
    match statement {
        TypeScriptStatement::Effect { value } => collect_expr_names(value, helper_names, names),
        TypeScriptStatement::PureLet {
            name, initializer, ..
        }
        | TypeScriptStatement::Const {
            name, initializer, ..
        } => {
            names.push(name.clone());
            collect_expr_names(initializer, helper_names, names);
        }
        TypeScriptStatement::LocalFunction { name, body, .. } => {
            names.push(name.clone());
            collect_expr_names(body, helper_names, names);
        }
    }
}

/// A source and the start of each of its lines, found once for the module.
struct SourceLines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> SourceLines<'a> {
    fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(newline, _)| newline + 1))
            .collect();
        Self { text, starts }
    }

    /// The line and the column in UTF-16 code units, both from zero.
    fn position(&self, byte_offset: usize) -> (usize, usize) {
        let mut offset = byte_offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        let column = self.text[self.starts[line]..offset].encode_utf16().count();
        (line, column)
    }
}

fn encode_mappings(mappings: &[Mapping]) -> String {
    let mut output = String::new();
    let mut generated_line = 0usize;
    let mut previous_source = 0i64;
    let mut previous_original_line = 0i64;
    let mut previous_original_column = 0i64;
    let mut previous_name = 0i64;

    for mapping in mappings {
        while generated_line < mapping.generated_line {
            output.push(';');
            generated_line += 1;
        }
        output.push_str(&encode_vlq(0));
        output.push_str(&encode_vlq(-previous_source));
        previous_source = 0;
        output.push_str(&encode_vlq(
            mapping.original_line as i64 - previous_original_line,
        ));
        previous_original_line = mapping.original_line as i64;
        output.push_str(&encode_vlq(
            mapping.original_column as i64 - previous_original_column,
        ));
        previous_original_column = mapping.original_column as i64;
        output.push_str(&encode_vlq(mapping.name_index as i64 - previous_name));
        previous_name = mapping.name_index as i64;
    }
    output
}

fn encode_vlq(value: i64) -> String {
    const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut value = if value < 0 {
        ((-value) as u64) << 1 | 1
    } else {
        (value as u64) << 1
    };
    let mut output = String::new();
    loop {
        let mut digit = (value & 31) as usize;
        value >>= 5;
        if value != 0 {
            digit |= 32;
        }
        output.push(BASE64[digit] as char);
        if value == 0 {
            return output;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TypeScriptSourceImport, TypeScriptSourceImportBinding};

    #[test]
    fn encodes_signed_source_map_vlq_values() {
        assert_eq!(encode_vlq(0), "A");
        assert_eq!(encode_vlq(1), "C");
        assert_eq!(encode_vlq(-1), "D");
        assert_eq!(encode_vlq(16), "gB");
        assert_eq!(encode_vlq(-16), "hB");
    }

    #[test]
    fn maps_declarations_from_generated_and_original_lines() {
        let mappings = encode_mappings(&[
            Mapping {
                generated_line: 2,
                original_line: 1,
                original_column: 3,
                name_index: 0,
            },
            Mapping {
                generated_line: 3,
                original_line: 4,
                original_column: 0,
                name_index: 2,
            },
        ]);

        assert_eq!(mappings, ";;AACGA;AAGHE");
    }

    #[test]
    fn counts_original_columns_as_utf16_code_units() {
        assert_eq!(SourceLines::new("// 🌊\npub let").position(8), (1, 0));
        assert_eq!(SourceLines::new("// 🌊pub let").position(7), (0, 5));
    }

    #[test]
    fn finds_positions_around_line_ends() {
        let lines = SourceLines::new("a\r\n\nb🌊\n");
        let positions = [0, 1, 2, 3, 4, 5, 7, 9, 10, 99].map(|offset| lines.position(offset));
        assert_eq!(
            positions,
            [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 0),
                (2, 0),
                (2, 1),
                // Inside a scalar, the position is that of its start.
                (2, 1),
                (2, 3),
                (3, 0),
                (3, 0),
            ]
        );
        assert_eq!(SourceLines::new("").position(0), (0, 0));
    }

    #[test]
    fn public_alias_projection_maps_alias_and_following_value_to_actual_lines() {
        let source = "pub alias Item = Int\npub fn value -> Int = 42\n";
        let module = crate::lower_core_module_to_typescript_ir(
            crate::lower_typed_module(seseragi_semantics::type_module(
                "artifact/alias-map/main.ssrg",
                source,
            ))
            .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        let generated = super::super::render_typescript(&module);
        let (names, mappings) = module_names_and_mappings(
            &module,
            &SourceLines::new(source),
            &runtime_helper_names(&module),
        )
        .expect("valid test lowering input");
        for (name, prefix, original_line) in [
            ("Item", "export type Item", 0),
            ("value", "export const value", 1),
        ] {
            let actual_line = generated
                .lines()
                .position(|line| line.starts_with(prefix))
                .unwrap();
            let mapping = mappings
                .iter()
                .find(|mapping| names[mapping.name_index] == name)
                .unwrap();
            assert_eq!(mapping.generated_line, actual_line, "{name}");
            assert_eq!(mapping.original_line, original_line, "{name}");
        }
    }

    #[test]
    fn higher_kind_helpers_preserve_source_declaration_mappings() {
        let source = "pub type Box<F<_>, A> = | Box F<A>\npub alias Wrapped<F<_>, A> = Box<F, A>\npub fn value -> Int = 42\n";
        let module = crate::lower_core_module_to_typescript_ir(
            crate::lower_typed_module(seseragi_semantics::type_module(
                "artifact/kind-map/main.ssrg",
                source,
            ))
            .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        assert!(module.higher_kinds.is_some());
        let generated = super::super::render_typescript(&module);
        let (names, mappings) = module_names_and_mappings(
            &module,
            &SourceLines::new(source),
            &runtime_helper_names(&module),
        )
        .expect("valid test lowering input");
        for (name, prefix, original_line) in [
            ("Wrapped", "export type Wrapped", 1),
            ("value", "export const value", 2),
        ] {
            let actual_line = generated
                .lines()
                .position(|line| line.starts_with(prefix))
                .unwrap();
            let mapping = mappings
                .iter()
                .find(|mapping| names[mapping.name_index] == name)
                .unwrap();
            assert_eq!(mapping.generated_line, actual_line, "{name}");
            assert_eq!(mapping.original_line, original_line, "{name}");
        }
    }

    #[test]
    fn lazy_display_helpers_preserve_source_declaration_mappings() {
        let source="pub fn kernel value: Int -> String = show (value, value + 1, True)\npub fn value -> Int = 42\n";
        let module = crate::lower_core_module_to_typescript_ir(
            crate::lower_typed_module(seseragi_semantics::type_module("display/main.ssrg", source))
                .expect("valid test lowering input"),
        )
        .expect("valid test lowering input");
        assert_eq!(module.closed_display_dictionaries.len(), 1);
        let generated = super::super::render_typescript(&module);
        let (names, mappings) = module_names_and_mappings(
            &module,
            &SourceLines::new(source),
            &runtime_helper_names(&module),
        )
        .expect("valid test lowering input");
        for (name, original_line) in [("kernel", 0), ("value", 1)] {
            let actual = generated
                .lines()
                .position(|line| line.starts_with(&format!("export const {name}")))
                .unwrap();
            let mapping = mappings
                .iter()
                .find(|mapping| names[mapping.name_index] == name)
                .unwrap();
            assert_eq!(mapping.generated_line, actual, "{name}");
            assert_eq!(mapping.original_line, original_line, "{name}");
        }
    }

    #[test]
    fn counts_type_only_and_side_effect_source_import_lines_before_declarations() {
        let origin = SourceSpan {
            source: "main.ssrg".to_owned(),
            start: 0,
            end: 20,
        };
        let module = TypeScriptModule {
            higher_kinds: None,
            closed_display_dictionaries: Vec::new(),
            foreign_modules: Vec::new(),
            schema: 1,
            stage: "typescript-ir".to_owned(),
            module: "fixture/game::main".to_owned(),
            runtime_sources: Vec::new(),
            runtime_requirements: Vec::new(),
            imports: Vec::new(),
            type_imports: Vec::new(),
            source_imports: vec![TypeScriptSourceImport {
                reexports: Vec::new(),
                module: "fixture/game::domain".to_owned(),
                specifier: "./domain.js".to_owned(),
                runtime_edge: true,
                bindings: vec![TypeScriptSourceImportBinding {
                    imported: "Hand".to_owned(),
                    local: "LocalHand".to_owned(),
                    source_local: "LocalHand".to_owned(),
                    canonical: "fixture/game::domain::Hand".to_owned(),
                    type_only: true,
                    origin: origin.clone(),
                }],
                origin,
            }],
            adts: Vec::new(),
            aliases: Vec::new(),
            structs: Vec::new(),
            instances: Vec::new(),
            bindings: Vec::new(),
            functions: vec![TypeScriptFunction::ConstFunction {
                exported: true,
                is_async: false,
                is_effect: false,
                scalar_tail_loop: false,
                name: "run".to_owned(),
                value_type: None,
                type_parameters: Vec::new(),
                constraints: Vec::new(),
                parameters: Vec::new(),
                body: TypeScriptExpr::Undefined,
                origin: SourceSpan {
                    source: "main.ssrg".to_owned(),
                    start: 21,
                    end: 24,
                },
            }],
        };

        assert_eq!(render_import_lines(&module).len(), 3);
        // Two source import lines, the ABI import, the guard, then a blank line.
        assert_eq!(
            generated_declaration_start_line(&module).expect("valid test lowering input"),
            5
        );

        let mut inferred_only = module;
        inferred_only.source_imports[0].runtime_edge = false;
        assert_eq!(
            render_import_lines(&inferred_only),
            vec![
                "import { type Hand as LocalHand } from \"./domain.js\"",
                "import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from \"@seseragi/runtime/unicode-version\"",
            ],
        );
        assert_eq!(
            generated_declaration_start_line(&inferred_only).expect("valid test lowering input"),
            4
        );
    }
}
