//! Profile rule matching (SDS §4.2, FR-PRF-007). The AND and OR rules live
//! only here; `ValueResolver`, `Planner`, and `QueryService` call them.

use std::collections::BTreeMap;

use super::{EnabledOutputs, LocalSettings, Profile, ProfileRule};
use crate::host::HostContext;

/// A rule holds when every condition it writes holds (AND). Conditions it
/// leaves out do not restrict, so a rule without any matches every host.
pub(super) fn matches(rule: &ProfileRule, host: &HostContext, local: &LocalSettings) -> bool {
    rule.os.is_none_or(|os| os == host.platform)
        && rule
            .hostname
            .as_deref()
            .is_none_or(|name| name.eq_ignore_ascii_case(&host.hostname))
        && rule.tags.is_subset(&local.tags)
}

/// An output is enabled when any matching rule lists it (OR). The result
/// records the position in `profile.rules` of every rule that lists it.
pub(super) fn enabled(
    profile: &Profile,
    host: &HostContext,
    local: &LocalSettings,
) -> EnabledOutputs {
    let mut by_output = BTreeMap::new();
    for (index, rule) in profile.rules.iter().enumerate() {
        if !matches(rule, host, local) {
            continue;
        }
        for name in &rule.enable {
            let rules: &mut Vec<usize> = by_output.entry(name.value.clone()).or_default();
            // A rule that lists a name twice counts once.
            if rules.last() != Some(&index) {
                rules.push(index);
            }
        }
    }
    EnabledOutputs::new(by_output)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::*;
    use crate::diag::{Located, Origin, SourceLocation};
    use crate::host::Platform;
    use crate::name::{OutputName, Tag};

    /// `(os, hostname, tags, expected)`
    type Case = (
        Option<Platform>,
        Option<&'static str>,
        &'static [&'static str],
        bool,
    );

    fn at() -> SourceLocation {
        SourceLocation::new(Origin::Builtin("builtin:test"))
    }

    fn host(platform: Platform, hostname: &str) -> HostContext {
        HostContext::new(platform, hostname.into(), PathBuf::from("/home/u"), [])
    }

    fn tags(names: &[&str]) -> BTreeSet<Tag> {
        names.iter().map(|n| n.parse().unwrap()).collect()
    }

    fn local(names: &[&str]) -> LocalSettings {
        LocalSettings {
            tags: tags(names),
            ..LocalSettings::default()
        }
    }

    fn rule(
        index: usize,
        os: Option<Platform>,
        hostname: Option<&str>,
        need: &[&str],
        enable: &[&str],
    ) -> ProfileRule {
        ProfileRule {
            id: None,
            index,
            os,
            hostname: hostname.map(str::to_owned),
            tags: tags(need),
            enable: enable
                .iter()
                .map(|n| Located::new(n.parse::<OutputName>().unwrap(), at()))
                .collect(),
            values: Vec::new(),
            declared_at: at(),
        }
    }

    #[test]
    fn rule_conditions_are_anded_and_missing_ones_do_not_restrict() {
        let linux = host(Platform::Linux, "Work-PC");
        let have = local(&["laptop", "work"]);
        // (os, hostname, tags, expected)
        let cases: [Case; 14] = [
            (None, None, &[], true),
            (Some(Platform::Linux), None, &[], true),
            (Some(Platform::Windows), None, &[], false),
            (Some(Platform::Macos), None, &[], false),
            (None, Some("Work-PC"), &[], true),
            (None, Some("work-pc"), &[], true),
            (None, Some("WORK-PC"), &[], true),
            (None, Some("work"), &[], false),
            (None, None, &["work"], true),
            (None, None, &["work", "laptop"], true),
            (None, None, &["work", "desktop"], false),
            (None, None, &["Work"], false),
            (Some(Platform::Linux), Some("work-pc"), &["laptop"], true),
            (Some(Platform::Linux), Some("home-pc"), &["laptop"], false),
        ];
        for (os, hostname, need, expected) in cases {
            let r = rule(0, os, hostname, need, &[]);
            assert_eq!(
                r.matches(&linux, &have),
                expected,
                "os={os:?} host={hostname:?} tags={need:?}"
            );
        }
    }

    #[test]
    fn hostname_comparison_is_ascii_case_insensitive_only() {
        let r = rule(0, None, Some("straße"), &[], &[]);
        assert!(r.matches(&host(Platform::Linux, "STRAßE"), &local(&[])));
        assert!(!r.matches(&host(Platform::Linux, "STRASSE"), &local(&[])));
    }

    #[test]
    fn tags_must_all_be_local_tags() {
        let r = rule(0, None, None, &["a", "b"], &[]);
        let h = host(Platform::Linux, "h");
        assert!(!r.matches(&h, &local(&[])));
        assert!(!r.matches(&h, &local(&["a"])));
        assert!(r.matches(&h, &local(&["a", "b"])));
        assert!(r.matches(&h, &local(&["a", "b", "c"])));
    }

    #[test]
    fn enabled_is_the_union_of_matching_rules_in_any_order() {
        let h = host(Platform::Linux, "h");
        let have = local(&["laptop"]);
        let rules = vec![
            rule(0, None, None, &[], &["gitconfig", "nvim"]),
            rule(1, Some(Platform::Windows), None, &[], &["powershell"]),
            rule(
                2,
                Some(Platform::Linux),
                None,
                &["laptop"],
                &["ghostty", "nvim"],
            ),
            rule(3, None, None, &["work"], &["ssh-config"]),
        ];
        let profile = Profile { rules };
        let out = profile.enabled(&h, &have);
        let name = |n: &str| n.parse::<OutputName>().unwrap();

        let listed: Vec<_> = out
            .iter()
            .map(|(n, r)| (n.to_string(), r.to_vec()))
            .collect();
        assert_eq!(
            listed,
            [
                ("ghostty".to_owned(), vec![2]),
                ("gitconfig".to_owned(), vec![0]),
                ("nvim".to_owned(), vec![0, 2]),
            ]
        );
        assert!(out.contains(&name("nvim")));
        assert!(!out.contains(&name("powershell")));
        assert!(!out.contains(&name("ssh-config")));
        assert_eq!(out.rules(&name("ssh-config")), &[] as &[usize]);

        // Reordering the rules gives the same set of outputs.
        let mut reversed = profile.clone();
        reversed.rules.reverse();
        let names = |e: &EnabledOutputs| e.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        assert_eq!(names(&reversed.enabled(&h, &have)), names(&out));
    }

    #[test]
    fn enabled_keeps_names_that_are_not_in_the_manifest_and_counts_a_rule_once() {
        let h = host(Platform::Linux, "h");
        let profile = Profile {
            rules: vec![rule(0, None, None, &[], &["typo", "typo"])],
        };
        let out = profile.enabled(&h, &local(&[]));
        let typo: OutputName = "typo".parse().unwrap();
        assert!(out.contains(&typo));
        assert_eq!(out.rules(&typo), &[0]);
    }

    #[test]
    fn empty_profile_enables_nothing() {
        let out = Profile::default().enabled(&host(Platform::Linux, "h"), &local(&[]));
        assert_eq!(out, EnabledOutputs::default());
    }
}
