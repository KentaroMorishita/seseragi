use super::{error, type_target, walk_module_types, TypeAnnotationVisitor};
use crate::typed::{standard_service_name, SemanticTypeKey, TypedResolution};
use crate::ResolvedModule;
use seseragi_project::standard_services;
use seseragi_syntax::{ByteRange, Diagnostic, RelatedDiagnostic, SurfaceRequirement};

/// `with Name` leaves out the field name, so `Name` must be a standard
/// service, which has one of its own (spec 5.4). Any other type needs a
/// field name, as in `with primary: Database`.
pub(super) fn collect(
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut requirements = ShorthandRequirements::default();
    walk_module_types(&resolved.declarations, &mut requirements);
    for requirement in requirements.0 {
        let SurfaceRequirement::Shorthand { name, span, .. } = &requirement else {
            continue;
        };
        // A name without a target is an implicit standard service, or is
        // reported as unresolved.
        let Some(target) = type_target(resolved, *span) else {
            continue;
        };
        let key = resolution
            .semantic_value_from_type_ref(&requirement.type_ref())
            .key;
        let names_an_environment = matches!(
            key,
            SemanticTypeKey::Record(_) | SemanticTypeKey::RequirementMerge(_)
        );
        if names_an_environment
            || matches!(key, SemanticTypeKey::Invalid)
            || standard_service_name(&key).is_some()
        {
            continue;
        }
        let canonical = resolved
            .symbols
            .get(target.0 as usize)
            .and_then(|symbol| symbol.canonical.as_deref())
            .unwrap_or_default();
        let member = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(_, name)| name);
        let message = if !canonical.starts_with("std/") {
            format!(
                "`{name}` has no field name of its own; write one, as in `{}: {name}`",
                seseragi_syntax::unicode::lowercase_first(member)
            )
        } else if standard_services().any(|(_, service)| service == member) {
            format!("`{name}` takes no type arguments")
        } else {
            format!("`{name}` is not a service")
        };
        let mut diagnostic = error("SES-E0001", "effect.requirement-without-field-name", *span);
        diagnostic.related.push(RelatedDiagnostic {
            source: None,
            message,
            primary: ByteRange {
                start: span.start,
                end: span.end,
            },
        });
        diagnostics.push(diagnostic);
    }
}

#[derive(Default)]
struct ShorthandRequirements(Vec<SurfaceRequirement>);

impl TypeAnnotationVisitor for ShorthandRequirements {
    fn visit_requirement(&mut self, requirement: &SurfaceRequirement) {
        if matches!(requirement, SurfaceRequirement::Shorthand { .. }) {
            self.0.push(requirement.clone());
        }
    }
}
