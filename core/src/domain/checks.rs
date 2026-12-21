use globset::{GlobBuilder, GlobMatcher};

pub const CHECKS_PATH: &str = ".pr-reviewer/checks.md";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRule {
    pub pattern: String,
    pub rules: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    pub rules: Vec<CheckRule>,
    pub notes: Vec<String>,
}

pub fn matching_checks(text: &str, changed_paths: &[&str]) -> Checks {
    let mut checks = Checks::default();
    let (sections, unclosed_fence) = sections(text.trim_start_matches('\u{feff}'));
    if sections.is_empty() {
        checks.note("no `## <path glob>` heading, so no rule applies");
    }
    if unclosed_fence {
        checks.note("a code block is not closed, so headings after it are read as rules");
    }
    for section in sections {
        let Some(glob) = matcher(&section.pattern) else {
            checks.note(&format!("`{}` is not a path glob", section.pattern));
            continue;
        };
        if section.rules.is_empty() {
            checks.note(&format!("`{}` has no rules", section.pattern));
        } else if changed_paths.iter().any(|path| glob.is_match(path)) {
            checks.rules.push(section);
        }
    }
    checks
}

impl Checks {
    pub fn note(&mut self, problem: &str) {
        self.notes.push(format!("{CHECKS_PATH}: {problem}"));
    }
}

fn sections(text: &str) -> (Vec<CheckRule>, bool) {
    let mut sections: Vec<CheckRule> = Vec::new();
    let mut open = false;
    let mut fence = None;
    for line in text.lines() {
        let marker = ["```", "~~~"]
            .into_iter()
            .find(|marker| line.trim_start().starts_with(marker));
        if fence.is_none() {
            if let Some(heading) = line.strip_prefix("## ") {
                sections.push(CheckRule {
                    pattern: heading.trim().trim_matches('`').to_owned(),
                    rules: String::new(),
                });
                open = true;
                continue;
            }
            open &= !line.starts_with("# ");
            fence = marker;
        } else if marker == fence {
            fence = None;
        }
        if let Some(section) = sections.last_mut().filter(|_| open) {
            section.rules.push_str(line);
            section.rules.push('\n');
        }
    }
    for section in &mut sections {
        section.rules = section.rules.trim().to_owned();
    }
    (sections, fence.is_some())
}

fn matcher(pattern: &str) -> Option<GlobMatcher> {
    if pattern.is_empty() {
        return None;
    }
    let anchored = pattern.trim_end_matches('/').contains('/');
    let mut glob = pattern.trim_start_matches('/').to_owned();
    if glob.ends_with('/') {
        glob.push_str("**");
    }
    if !anchored {
        glob.insert_str(0, "**/");
    }
    GlobBuilder::new(&glob)
        .literal_separator(true)
        .build()
        .ok()
        .map(|glob| glob.compile_matcher())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patterns(checks: &Checks) -> Vec<&str> {
        checks
            .rules
            .iter()
            .map(|rule| rule.pattern.as_str())
            .collect()
    }

    #[test]
    fn only_the_rules_whose_pattern_matches_a_changed_path_apply() {
        let text = "# Checks\n\nintro\n\n## src/*.rs\n- a\n## `*.sql`\n- b\n## docs/\n- c\n## /ui/**\n- d\n";

        let checks = matching_checks(text, &["src/pay/tax.rs", "db/migrations/1.sql"]);
        assert_eq!(patterns(&checks), ["*.sql"]);

        let checks = matching_checks(text, &["src/tax.rs", "docs/a/b.md", "ui/x/y.ts"]);
        assert_eq!(patterns(&checks), ["src/*.rs", "docs/", "/ui/**"]);
        assert_eq!(checks.rules[0].rules, "- a");
        assert!(checks.notes.is_empty());
    }

    #[test]
    fn a_heading_inside_a_code_block_belongs_to_the_rules() {
        let text = "## *.md\n```\n## *.rs\n```\n- after\n# Notes\nnot a rule\n";

        let checks = matching_checks(text, &["a.md", "a.rs"]);

        assert_eq!(patterns(&checks), ["*.md"]);
        assert_eq!(checks.rules[0].rules, "```\n## *.rs\n```\n- after");
    }

    #[test]
    fn a_malformed_file_is_noted_and_the_good_sections_still_apply() {
        for (text, problem) in [
            ("just prose", "heading"),
            ("", "heading"),
            ("## a{b\n- x\n## *.rs\n- y", "not a path glob"),
            ("## *.md\n\n## *.rs\n- y", "has no rules"),
            ("## *.rs\n- y\n```\n", "not closed"),
        ] {
            let checks = matching_checks(text, &["a.rs"]);

            assert_eq!(checks.notes.len(), 1, "{text:?}: {:?}", checks.notes);
            assert!(
                checks.notes[0].contains(problem),
                "{text:?}: {:?}",
                checks.notes
            );
            assert_eq!(checks.rules.is_empty(), problem == "heading", "{text:?}");
        }
    }
}
