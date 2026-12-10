use super::*;

/// The standard `Eq`, `Ord` and `Hash` instances of `Byte` and `Bytes`
/// (spec 10.8): content equality, unsigned lexicographic order and a
/// content hash. Returns the value type, trait identity and method name.
pub(super) fn bytes_trait(
    identity: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match identity {
        "std/byte::Eq" => ("std/bytes::Byte", "std/prelude::Eq", "eq"),
        "std/byte::Ord" => ("std/bytes::Byte", "std/prelude::Ord", "compare"),
        "std/byte::Hash" => ("std/bytes::Byte", "std/prelude::Hash", "hash"),
        "std/bytes::Eq" => ("std/bytes::Bytes", "std/prelude::Eq", "eq"),
        "std/bytes::Ord" => ("std/bytes::Bytes", "std/prelude::Ord", "compare"),
        "std/bytes::Hash" => ("std/bytes::Bytes", "std/prelude::Hash", "hash"),
        _ => return None,
    })
}

impl Backend<'_> {
    /// Proves that a standard Byte or Bytes instance stands for exactly its
    /// own value type, with no type or child dictionary arguments.
    pub(super) fn validate_bytes_trait_type(
        &self,
        selected: &CoreCallEvidence,
        scope: &Scope,
    ) -> Result<bool> {
        let CoreInstanceEvidence::Standard {
            identity,
            type_arguments,
            evidence_arguments,
        } = &selected.evidence
        else {
            return Ok(false);
        };
        let Some((canonical, trait_identity, _)) = bytes_trait(identity) else {
            return Ok(false);
        };
        let [actual] = selected.constraint.arguments.as_slice() else {
            return Err("Rust backend: Bytes instance constraint arity".into());
        };
        if selected
            .constraint
            .trait_identity
            .as_deref()
            .is_some_and(|identity| identity != trait_identity)
            || !type_arguments.is_empty()
            || !evidence_arguments.is_empty()
            || self.declared_method_type_kind(actual, scope) != Some(0)
            || self.local_canonical_type(actual, scope)?
                != (CoreType::Named {
                    name: canonical.into(),
                    arguments: vec![],
                })
        {
            return Err("Rust backend: unproven canonical Bytes instance type".into());
        }
        Ok(true)
    }

    pub(super) fn bytes_trait_dictionary(
        &mut self,
        selected: &CoreCallEvidence,
        scope: &Scope,
    ) -> Result<Option<String>> {
        let CoreInstanceEvidence::Standard { identity, .. } = &selected.evidence else {
            return Ok(None);
        };
        let Some((_, trait_identity, _)) = bytes_trait(identity) else {
            return Ok(None);
        };
        match trait_identity {
            "std/prelude::Eq" => self.validate_eq_evidence(selected, scope)?,
            "std/prelude::Ord" => self.validate_ord_evidence(selected, scope)?,
            _ => self.validate_hash_evidence(selected, scope)?,
        }
        self.capabilities.insert("bytes".into());
        Ok(Some(format!(
            "native_bytes_trait_dictionary({})",
            quoted(identity)
        )))
    }

    pub(super) fn validate_bytes_dispatch(&self, expr: &CoreExpr, scope: &Scope) -> Result<()> {
        let CoreExpr::Call {
            arguments,
            evidence,
            trait_dispatch: Some(dispatch),
            type_ref,
            deferred_evidence_parameters,
            deferred_evidence_type_constructor_parameters,
            evidence_argument_index,
            ..
        } = expr
        else {
            return Ok(());
        };
        let Some(selected) = evidence.first() else {
            return Ok(());
        };
        let CoreInstanceEvidence::Standard { identity, .. } = &selected.evidence else {
            return Ok(());
        };
        let Some((_, trait_identity, method)) = bytes_trait(identity) else {
            return Ok(());
        };
        if evidence.len() != 1
            || dispatch.trait_identity != trait_identity
            || dispatch.method != method
            || dispatch.method_contract.is_some()
        {
            return Err("Rust backend: Bytes dictionary dispatch mismatch".into());
        }
        if method == "compare" {
            if arguments.len() > 2
                || !deferred_evidence_parameters.is_empty()
                || !deferred_evidence_type_constructor_parameters.is_empty()
                || evidence_argument_index.is_some()
            {
                return Err("Rust backend: unproven Bytes Ord source stages".into());
            }
            let full = arguments
                .iter()
                .rev()
                .try_fold(type_ref.clone(), |result, argument| {
                    Ok::<_, RustBackendError>(CoreType::Function {
                        parameter: Box::new(
                            local::method_argument_type(argument)
                                .ok_or("Rust backend: unproven Bytes Ord argument")?,
                        ),
                        result: Box::new(result),
                    })
                })?;
            self.validate_ord_method_value(dispatch, selected, &full, scope)?;
        }
        Ok(())
    }

    pub(super) fn bytes_comparison_binary(
        &mut self,
        operator: &str,
        left: &CoreExpr,
        right: &CoreExpr,
        evidence: &[CoreCallEvidence],
        type_ref: &CoreType,
        scope: &Scope,
    ) -> Result<Option<String>> {
        if !comparisons::is_comparison(operator) {
            return Ok(None);
        }
        let standard = evidence
            .first()
            .and_then(|selected| match &selected.evidence {
                CoreInstanceEvidence::Standard { identity, .. } => Some(identity.as_str()),
                _ => None,
            });
        if !matches!(standard, Some("std/byte::Ord" | "std/bytes::Ord")) {
            return Ok(None);
        }
        let [selected] = evidence else {
            return Err("Rust backend: Bytes comparison dictionary arity".into());
        };
        self.validate_ord_evidence(selected, scope)?;
        self.comparison_result_type(type_ref, 2, evidence, scope)?;
        let expected = selected.constraint.arguments[0].clone();
        for argument in [left, right] {
            let actual = local::method_argument_type(argument)
                .ok_or("Rust backend: unproven Bytes comparison argument")?;
            if self.local_canonical_type(&actual, scope)?
                != self.local_canonical_type(&expected, scope)?
            {
                return Err("Rust backend: Bytes comparison argument type".into());
            }
        }
        let dictionary = self
            .bytes_trait_dictionary(selected, scope)?
            .expect("proved Bytes Ord");
        let stage = self.fresh();
        Ok(Some(format!(
            "{{ let {stage}=({dictionary}).field(\"compare\").apply({}); native_ordering_comparison({}, {stage}.apply({})) }}",
            self.expr(left, scope)?,
            quoted(operator),
            self.expr(right, scope)?
        )))
    }
}
