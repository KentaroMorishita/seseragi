use semver::{Prerelease, Version};

pub(super) fn validate(value: &str) -> bool {
    !value.trim().is_empty()
        && value.split("||").all(|union| {
            let comparators = union.split_whitespace().collect::<Vec<_>>();
            !comparators.is_empty() && comparators.into_iter().all(parse_comparator)
        })
}

pub(super) fn matches(requirement: &str, version: &Version) -> bool {
    requirement
        .split("||")
        .map(|union| union.split_whitespace().collect::<Vec<_>>())
        .any(|comparators| {
            prerelease_allowed(&comparators, version)
                && comparators
                    .into_iter()
                    .all(|comparator| comparator_matches(comparator, version))
        })
}

fn parse_comparator(value: &str) -> bool {
    comparator_parts(value).is_some_and(|(_, version)| Version::parse(version).is_ok())
}

fn comparator_parts(value: &str) -> Option<(&str, &str)> {
    for operator in [">=", "<=", ">", "<", "^", "~"] {
        if let Some(version) = value.strip_prefix(operator) {
            return (!version.is_empty()).then_some((operator, version));
        }
    }
    (!value.is_empty()).then_some(("=", value))
}

fn comparator_matches(value: &str, candidate: &Version) -> bool {
    let Some((operator, version)) = comparator_parts(value) else {
        return false;
    };
    let Ok(version) = Version::parse(version) else {
        return false;
    };
    let precedence = candidate.cmp_precedence(&version);
    match operator {
        "=" => candidate == &version,
        ">" => precedence.is_gt(),
        ">=" => precedence.is_ge(),
        "<" => precedence.is_lt(),
        "<=" => precedence.is_le(),
        "^" => precedence.is_ge() && below_caret_upper(candidate, &version),
        "~" => precedence.is_ge() && below_minor_upper(candidate, &version),
        _ => false,
    }
}

fn prerelease_allowed(comparators: &[&str], candidate: &Version) -> bool {
    candidate.pre == Prerelease::EMPTY
        || comparators.iter().any(|comparator| {
            comparator_parts(comparator)
                .and_then(|(_, version)| Version::parse(version).ok())
                .is_some_and(|version| {
                    version.pre != Prerelease::EMPTY
                        && version.major == candidate.major
                        && version.minor == candidate.minor
                        && version.patch == candidate.patch
                })
        })
}

fn below_caret_upper(candidate: &Version, version: &Version) -> bool {
    if version.major > 0 {
        version
            .major
            .checked_add(1)
            .is_none_or(|major| candidate.cmp_precedence(&Version::new(major, 0, 0)).is_lt())
    } else if version.minor > 0 {
        below_minor_upper(candidate, version)
    } else {
        match version.patch.checked_add(1) {
            Some(patch) => candidate.cmp_precedence(&Version::new(0, 0, patch)).is_lt(),
            None => candidate.major == 0 && candidate.minor == 0,
        }
    }
}

fn below_minor_upper(candidate: &Version, version: &Version) -> bool {
    match version.minor.checked_add(1) {
        Some(minor) => candidate
            .cmp_precedence(&Version::new(version.major, minor, 0))
            .is_lt(),
        None => candidate.major == version.major,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(value: &str) -> Version {
        Version::parse(value).unwrap()
    }

    #[test]
    fn matches_exact_intersection_union_caret_and_tilde_ranges() {
        assert!(matches(">=0.1.0 <0.2.0", &version("0.1.7")));
        assert!(!matches(">=0.1.0 <0.2.0", &version("0.2.0")));
        assert!(matches("^0.2.3 || ~1.4.0", &version("0.2.9")));
        assert!(matches("^0.2.3 || ~1.4.0", &version("1.4.8")));
        assert!(!matches("^0.2.3 || ~1.4.0", &version("1.5.0")));
        assert!(matches("1.2.3", &version("1.2.3")));
    }

    #[test]
    fn range_bounds_ignore_build_metadata_on_either_side() {
        for (bound, candidate) in [
            ("1.2.3+ci", "1.2.3"),
            ("1.2.3", "1.2.3+ci"),
            ("1.2.3-beta+ci", "1.2.3-beta+local"),
        ] {
            let candidate = version(candidate);
            for op in [">=", "<=", "^", "~"] {
                assert!(
                    matches(&format!("{op}{bound}"), &candidate),
                    "{op}{bound} with {candidate}"
                );
            }
            for op in [">", "<"] {
                assert!(
                    !matches(&format!("{op}{bound}"), &candidate),
                    "{op}{bound} with {candidate}"
                );
            }
        }
    }

    #[test]
    fn exact_versions_still_distinguish_builds() {
        let candidate = version("1.2.3+ci");
        assert!(matches("1.2.3+ci", &candidate));
        assert!(!matches("1.2.3+local", &candidate));
    }

    #[test]
    fn explicit_prereleases_can_precede_the_exclusive_upper_bound() {
        for (range, upper) in [
            ("^1.2.3", "2.0.0"),
            ("^0.0.1", "0.0.2"),
            ("~1.2.3", "1.3.0"),
        ] {
            let candidate = version(&format!("{upper}-beta"));
            assert!(!matches(range, &candidate));
            assert!(matches(&format!("{range} >={upper}-alpha"), &candidate));
        }
    }

    #[test]
    fn requires_an_explicit_same_core_prerelease_comparator() {
        assert!(!matches(">=0.1.0 <0.2.0", &version("0.2.0-alpha.1")));
        assert!(matches(">=0.2.0-alpha.1 <0.2.0", &version("0.2.0-beta.1")));
        assert!(!matches(">=0.1.0-alpha <0.2.0", &version("0.2.0-beta.1")));
    }
}
