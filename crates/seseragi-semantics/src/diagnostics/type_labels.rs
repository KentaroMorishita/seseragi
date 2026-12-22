use std::collections::{BTreeMap, BTreeSet};

use crate::TypeDocument;

pub(super) fn type_label(type_ref: &crate::TypedType) -> String {
    readable_document(type_ref).render(crate::TypeRenderOptions::default())
}

/// The type as a reader sees it, without the names the checker made up.
pub(crate) fn readable_document(type_ref: &crate::TypedType) -> TypeDocument {
    let mut documents = [TypeDocument::from_typed_type(type_ref)];
    readable_let_parameters(&mut documents);
    let [document] = documents;
    document
}

/// Whether `name` is a parameter the checker made up for a `let` whose type
/// stays open, such as the `Let35T0` of `p` after `let (p, _) = (Nothing, 1)`.
fn is_let_parameter(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Let") else {
        return false;
    };
    let rest = rest.trim_end_matches('_');
    let Some((start, index)) = rest.split_once('T') else {
        return false;
    };
    !start.is_empty()
        && !index.is_empty()
        && start.bytes().all(|byte| byte.is_ascii_digit())
        && index.bytes().all(|byte| byte.is_ascii_digit())
}

/// Writes each made-up parameter of one message as a declared one reads, so
/// the reader never sees the checker's internal name. The open `A` of
/// `Nothing` keeps its name, and a `let` parameter takes a letter. A name
/// another type in the message already uses is skipped.
fn readable_let_parameters(documents: &mut [TypeDocument]) {
    let mut names = BTreeSet::new();
    for document in documents.iter() {
        collect_names(document, &mut names);
    }
    let made_up = names
        .iter()
        .filter(|name| {
            is_let_parameter(name) || crate::typed::declared_parameter_name(name).is_some()
        })
        .cloned()
        .collect::<Vec<_>>();
    if made_up.is_empty() {
        return;
    }
    let mut renames = BTreeMap::new();
    for name in &made_up {
        if let Some(declared) = crate::typed::declared_parameter_name(name) {
            if names.insert(declared.to_owned()) {
                renames.insert(name.clone(), declared.to_owned());
            }
        }
    }
    let mut letters = (b'A'..=b'Z')
        .map(|letter| char::from(letter).to_string())
        .chain((1..).flat_map(|round| {
            (b'A'..=b'Z').map(move |letter| format!("{}{round}", char::from(letter)))
        }))
        .filter(|letter| !names.contains(letter));
    for name in made_up {
        renames
            .entry(name)
            .or_insert_with(|| letters.next().expect("letters never run out"));
    }
    for document in documents.iter_mut() {
        rename(document, &renames);
    }
}

fn collect_names(document: &TypeDocument, names: &mut BTreeSet<String>) {
    match document {
        TypeDocument::Named { name, .. }
        | TypeDocument::Variable { name, .. }
        | TypeDocument::TypeConstructor { name, .. } => {
            names.insert(name.clone());
        }
        _ => {}
    }
    for child in children(document) {
        collect_names(child, names);
    }
}

fn rename(document: &mut TypeDocument, renames: &BTreeMap<String, String>) {
    match document {
        TypeDocument::Named { name, .. }
        | TypeDocument::Variable { name, .. }
        | TypeDocument::TypeConstructor { name, .. } => {
            if let Some(renamed) = renames.get(name) {
                *name = renamed.clone();
            }
        }
        _ => {}
    }
    for child in children_mut(document) {
        rename(child, renames);
    }
}

/// Which type each short type name means in the module whose diagnostics are
/// being written. The checker can carry a type with its full name, as it does
/// for an imported type, while an annotation of the same type has the short
/// name. The scope lets a message write both with the short name, so they
/// read as the same type.
pub(crate) struct TypeScope {
    /// `None` marks a name that more than one type or a type parameter uses.
    names: BTreeMap<String, Option<String>>,
    /// Declared type parameters whose name no type of the module has.
    parameters: BTreeSet<String>,
    pub(super) undetermined: super::derived::UndeterminedErrors,
}

impl TypeScope {
    pub(crate) fn new(resolved: &crate::ResolvedModule) -> Self {
        let mut scope = Self {
            names: BTreeMap::new(),
            parameters: BTreeSet::new(),
            undetermined: super::derived::UndeterminedErrors::new(resolved),
        };
        for symbol in &resolved.symbols {
            match symbol.kind {
                crate::SymbolKind::Type => scope.bind(&symbol.spelling, symbol.canonical.clone()),
                crate::SymbolKind::TypeParameter => {
                    scope.bind(&symbol.spelling, None);
                    scope.parameters.insert(symbol.spelling.clone());
                }
                _ => {}
            }
        }
        for import in &resolved.imports {
            if import.in_scope && import.export.namespace == "type" {
                scope.bind(&import.local_name, Some(import.export.symbol.clone()));
            }
        }
        for symbol in &resolved.symbols {
            if symbol.kind == crate::SymbolKind::Type {
                scope.parameters.remove(&symbol.spelling);
            }
        }
        scope
    }

    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self {
            names: BTreeMap::new(),
            parameters: BTreeSet::new(),
            undetermined: super::derived::UndeterminedErrors::empty(),
        }
    }

    fn bind(&mut self, name: &str, canonical: Option<String>) {
        match self.names.get(name) {
            None => {
                self.names.insert(name.to_owned(), canonical);
            }
            Some(existing) if *existing == canonical => {}
            Some(_) => {
                self.names.insert(name.to_owned(), None);
            }
        }
    }

    /// The full name that `name` stands for, if one type owns it. A name the
    /// module does not bind is the Prelude's.
    fn canonical(&self, name: &str) -> Option<String> {
        match self.names.get(name) {
            Some(canonical) => canonical.clone(),
            None => Some(format!("std/prelude::{name}")),
        }
    }

    /// Builds the documents of the two types of one message. A type is
    /// written by its short name when that name means it in the module. A
    /// short name that still stands for different types in the two, such as a
    /// module's own `Never` beside the Prelude's, is written with its full
    /// name so the reader can tell them apart.
    pub(super) fn documents(
        &self,
        expected: &crate::TypedType,
        actual: &crate::TypedType,
    ) -> [TypeDocument; 2] {
        let mut documents = [
            TypeDocument::from_typed_type(expected),
            TypeDocument::from_typed_type(actual),
        ];
        for document in &mut documents {
            self.shorten(document);
        }
        qualify_shared_names(&mut documents);
        readable_let_parameters(&mut documents);
        documents
    }

    /// Builds the documents of the types in one explanation, in source order.
    /// Type variables become `a`, `b`, `c` in the order they appear, and a type
    /// that inference did not fix is `<unknown>` (spec 12.14).
    pub(super) fn explained_documents(&self, types: &[&crate::TypedType]) -> Vec<TypeDocument> {
        let mut documents = types
            .iter()
            .map(|type_ref| TypeDocument::from_typed_type(type_ref))
            .collect::<Vec<_>>();
        let mut variables = BTreeMap::new();
        for document in &mut documents {
            self.name_variables(document, &mut variables);
            self.shorten(document);
        }
        qualify_shared_names(&mut documents);
        documents
    }

    fn name_variables(
        &self,
        document: &mut TypeDocument,
        variables: &mut BTreeMap<String, String>,
    ) {
        match document {
            TypeDocument::Unknown => {
                *document = TypeDocument::Named {
                    name: "<unknown>".to_owned(),
                    canonical: None,
                    arguments: Vec::new(),
                };
            }
            TypeDocument::Named {
                name,
                canonical: None,
                ..
            }
            | TypeDocument::Variable { name, .. }
            | TypeDocument::TypeConstructor { name, .. }
                if self.is_variable(name) =>
            {
                let next = variables.len();
                *name = variables
                    .entry(name.clone())
                    .or_insert_with(|| variable_letter(next))
                    .clone();
            }
            _ => {}
        }
        for child in children_mut(document) {
            self.name_variables(child, variables);
        }
    }

    fn is_variable(&self, name: &str) -> bool {
        crate::typed::is_identified_variable(name)
            || self.parameters.contains(name)
            || is_let_parameter(name)
            || crate::typed::declared_parameter_name(name).is_some()
            // A parameter of an imported function, such as the open `A` of
            // `Nothing`, has no symbol in this module.
            || (name.len() == 1
                && name.as_bytes()[0].is_ascii_uppercase()
                && !self.names.contains_key(name))
    }

    fn shorten(&self, document: &mut TypeDocument) {
        if let TypeDocument::Named {
            name, canonical, ..
        } = document
        {
            // A type that takes a Prelude type's name keeps its full name:
            // the checker writes the Prelude type itself with the short name.
            if canonical.is_some()
                && crate::prelude::type_constructor_arity(name).is_none()
                && *canonical == self.canonical(name)
            {
                *canonical = None;
            }
        }
        for child in children_mut(document) {
            self.shorten(child);
        }
    }
}

fn variable_letter(index: usize) -> String {
    let letter = char::from(b'a' + (index % 26) as u8);
    match index / 26 {
        0 => letter.to_string(),
        round => format!("{letter}{round}"),
    }
}

/// Renders the two types of one message, as [`TypeScope::documents`] builds
/// them.
pub(super) fn type_label_pair(
    expected: &crate::TypedType,
    actual: &crate::TypedType,
    scope: &TypeScope,
) -> (String, String) {
    let [expected, actual] = scope.documents(expected, actual);
    (
        expected.render(crate::TypeRenderOptions::default()),
        actual.render(crate::TypeRenderOptions::default()),
    )
}

/// Gives a type its full name wherever its short name also names another type
/// in `documents`. A type that the short name means keeps it.
fn qualify_shared_names(documents: &mut [TypeDocument]) {
    let mut identities = BTreeMap::<String, BTreeSet<Option<String>>>::new();
    for document in documents.iter() {
        collect_identities(document, &mut identities);
    }
    let shared = identities
        .into_iter()
        .filter(|(_, identities)| identities.len() > 1)
        .map(|(name, _)| name)
        .collect::<BTreeSet<_>>();
    if shared.is_empty() {
        return;
    }
    for document in documents.iter_mut() {
        qualify(document, &shared);
    }
}

fn collect_identities(
    document: &TypeDocument,
    identities: &mut BTreeMap<String, BTreeSet<Option<String>>>,
) {
    match document {
        TypeDocument::Named {
            name, canonical, ..
        } => {
            identities
                .entry(name.clone())
                .or_default()
                .insert(canonical.clone());
        }
        TypeDocument::Variable { name, .. } => {
            identities
                .entry(name.clone())
                .or_default()
                .insert(Some(format!("type parameter {name}")));
        }
        _ => {}
    }
    for child in children(document) {
        collect_identities(child, identities);
    }
}

fn qualify(document: &mut TypeDocument, shared: &BTreeSet<String>) {
    if let TypeDocument::Named {
        name,
        canonical: Some(canonical),
        ..
    } = document
    {
        if shared.contains(name.as_str()) {
            *name = canonical.clone();
        }
    }
    for child in children_mut(document) {
        qualify(child, shared);
    }
}

fn children(document: &TypeDocument) -> Vec<&TypeDocument> {
    match document {
        TypeDocument::TypeFunction { body, .. } => vec![body.as_ref()],
        TypeDocument::Named { arguments, .. } | TypeDocument::Variable { arguments, .. } => {
            arguments.iter().collect()
        }
        TypeDocument::Function { parameters, result } => {
            parameters.iter().chain([result.as_ref()]).collect()
        }
        TypeDocument::Tuple { elements } => elements.iter().collect(),
        TypeDocument::Record { fields, .. } => fields.iter().map(|field| &field.type_ref).collect(),
        TypeDocument::RequirementMerge { operands } => operands.iter().collect(),
        TypeDocument::TypeFunctionParameter { .. }
        | TypeDocument::TypeConstructor { .. }
        | TypeDocument::Unknown => Vec::new(),
    }
}

fn children_mut(document: &mut TypeDocument) -> Vec<&mut TypeDocument> {
    match document {
        TypeDocument::TypeFunction { body, .. } => vec![body.as_mut()],
        TypeDocument::Named { arguments, .. } | TypeDocument::Variable { arguments, .. } => {
            arguments.iter_mut().collect()
        }
        TypeDocument::Function { parameters, result } => {
            parameters.iter_mut().chain([result.as_mut()]).collect()
        }
        TypeDocument::Tuple { elements } => elements.iter_mut().collect(),
        TypeDocument::Record { fields, .. } => {
            fields.iter_mut().map(|field| &mut field.type_ref).collect()
        }
        TypeDocument::RequirementMerge { operands } => operands.iter_mut().collect(),
        TypeDocument::TypeFunctionParameter { .. }
        | TypeDocument::TypeConstructor { .. }
        | TypeDocument::Unknown => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_function_and_record_structure_in_diagnostic_labels() {
        let type_ref = crate::TypedType::Function {
            parameter: Box::new(crate::TypedType::Record {
                closed: false,
                fields: vec![crate::TypedRecordField {
                    name: "callback".to_owned(),
                    optional: true,
                    type_ref: crate::TypedType::Function {
                        parameter: Box::new(named("Int")),
                        result: Box::new(named("String")),
                    },
                }],
            }),
            result: Box::new(crate::TypedType::Named {
                name: "Array".to_owned(),
                arguments: vec![named("String")],
            }),
        };

        assert_eq!(
            type_label(&type_ref),
            "{ callback?: (Int -> String), ... } -> Array<String>"
        );
    }

    #[test]
    fn writes_a_made_up_let_parameter_with_an_unused_letter() {
        let maybe = |argument| crate::TypedType::Named {
            name: "Maybe".to_owned(),
            arguments: vec![argument],
        };
        assert_eq!(type_label(&maybe(named("Let36T0"))), "Maybe<A>");
        let (expected, actual) = type_label_pair(
            &maybe(named("Let36T0_")),
            &maybe(named("A")),
            &TypeScope::empty(),
        );
        assert_eq!(
            (expected.as_str(), actual.as_str()),
            ("Maybe<B>", "Maybe<A>")
        );
        assert!(!is_let_parameter("Letter"));
        assert!(!is_let_parameter("LetT0"));
    }

    fn named(name: &str) -> crate::TypedType {
        crate::TypedType::Named {
            name: name.to_owned(),
            arguments: Vec::new(),
        }
    }
}
