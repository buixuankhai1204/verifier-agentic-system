use std::sync::LazyLock;

use regex::Regex;

const MIN_NAME: usize = 3;
const LITERAL_CHARS: std::ops::RangeInclusive<usize> = 4..=120;
const CONTEXT_LINES: u64 = 3;

static DEFINITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:\b(?:fn|struct|enum|trait|type|union|const|static|mod|macro_rules!|class|interface|def|function\*?|func(?:\s*\([^)]*\))?)\s+)([A-Za-z_$][A-Za-z0-9_$]*)",
    )
    .expect("the definition pattern compiles")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    Definition(String),
    Literal(String),
}

impl Term {
    pub fn text(&self) -> &str {
        match self {
            Self::Definition(text) | Self::Literal(text) => text,
        }
    }

    pub fn is_used_in(&self, line: &str) -> bool {
        match self {
            Self::Literal(literal) => line.contains(literal),
            Self::Definition(name) => line.match_indices(name.as_str()).any(|(start, _)| {
                let before = line[..start].chars().next_back();
                let after = line[start + name.len()..].chars().next();
                !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
            }),
        }
    }
}

#[derive(Debug, Default)]
pub struct Patch<'a> {
    changed: Vec<&'a str>,
    shown: Vec<(u64, u64)>,
}

impl<'a> Patch<'a> {
    pub fn parse(patch: &'a str) -> Self {
        let mut parsed = Self::default();
        for line in patch.lines() {
            if line.starts_with("@@") {
                parsed.shown.extend(new_side(line));
            } else if let Some(changed) = line.strip_prefix(['+', '-']) {
                parsed.changed.push(changed);
            }
        }
        parsed
    }

    pub fn shows(&self, line: u64) -> bool {
        self.shown
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&line))
    }
}

fn new_side(header: &str) -> Option<(u64, u64)> {
    let range = header
        .split_whitespace()
        .find_map(|part| part.strip_prefix('+'))?;
    let (first, count) = range.split_once(',').unwrap_or((range, "1"));
    let (first, count): (u64, u64) = (first.parse().ok()?, count.parse().ok()?);
    (count > 0).then(|| (first, first + count - 1))
}

pub fn search_terms(patches: &[Patch<'_>]) -> Vec<Term> {
    let lines = || patches.iter().flat_map(|patch| patch.changed.iter());
    let names = lines()
        .filter(|line| !is_comment(line))
        .flat_map(|line| DEFINITION.captures_iter(line))
        .map(|found| found[1].to_owned())
        .filter(|name| name.len() >= MIN_NAME)
        .map(Term::Definition);
    let literals = lines()
        .filter(|line| !is_comment(line))
        .flat_map(|line| literals(line))
        .map(Term::Literal);
    let mut terms = Vec::new();
    for term in names.chain(literals) {
        if !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms
}

fn is_comment(line: &str) -> bool {
    let line = line.trim_start();
    ["//", "/*", "* ", "# "]
        .iter()
        .any(|start| line.starts_with(start))
}

fn is_name_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_' || character == '$'
}

fn literals(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open: Option<(char, usize)> = None;
    let mut previous = ' ';
    let mut characters = line.char_indices();
    while let Some((at, character)) = characters.next() {
        match open {
            Some((quote, start)) if character == quote => {
                let text = &line[start..at];
                found.extend(searchable(text));
                open = None;
            }
            Some(_) if character == '\\' => {
                characters.next();
            }
            None if matches!(character, '"' | '`') => open = Some((character, at + 1)),
            None if character == '\'' && !(is_name_char(previous) || "<&".contains(previous)) => {
                open = Some((character, at + 1));
            }
            _ => {}
        }
        previous = character;
    }
    found
}

fn searchable(literal: &str) -> Option<String> {
    let text = literal.split("${").next().unwrap_or_default();
    let words = text.chars().filter(|c| c.is_alphanumeric()).count();
    (LITERAL_CHARS.contains(&text.chars().count()) && words >= 3 && text == text.trim())
        .then(|| text.to_owned())
}

pub fn excerpt_ranges(lines: &[u64]) -> Vec<(u64, u64)> {
    let mut lines = lines.to_vec();
    lines.sort_unstable();
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for line in lines {
        let first = line.saturating_sub(CONTEXT_LINES).max(1);
        match ranges.last_mut() {
            Some((_, last)) if first <= *last + 1 => *last = line + CONTEXT_LINES,
            _ => ranges.push((first, line + CONTEXT_LINES)),
        }
    }
    ranges
}

pub fn parent_directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

pub fn is_test_of(candidate: &str, changed: &str) -> bool {
    let name = stem(candidate);
    let base = [".test", ".spec", "_test", "_spec", "Tests", "Test"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .or_else(|| name.strip_prefix("test_"));
    let in_test_directory = parent_directory(candidate)
        .split('/')
        .any(|part| matches!(part, "test" | "tests" | "__tests__"));
    match base {
        Some(base) => base == stem(changed),
        None => in_test_directory && name == stem(changed),
    }
}

pub fn test_directories(path: &str) -> Vec<String> {
    let mut directory = parent_directory(path);
    let mut found = vec![join(directory, "__tests__")];
    loop {
        found.push(join(directory, "tests"));
        found.push(join(directory, "test"));
        if directory.is_empty() {
            return found;
        }
        directory = parent_directory(directory);
    }
}

fn join(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

pub fn is_generated(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".lock")
        || name.ends_with("-lock.json")
        || name.ends_with("-lock.yaml")
        || name.contains(".min.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(name: &str) -> Term {
        Term::Definition(name.to_owned())
    }

    fn literal(text: &str) -> Term {
        Term::Literal(text.to_owned())
    }

    #[test]
    fn names_and_literals_come_from_removed_and_added_lines_only() {
        let patch = Patch::parse(
            "@@ -1,4 +1,4 @@ fn header()\n fn untouched() { \"context\" }\n-pub fn old_total(x: u8) {}\n+pub(crate) fn new_total(x: u8) {}\n+export const ROUTE = '/orders';\n+func (s *Shop) Charge() { emit(`order.paid.${id}`) }\n+// the type of thing \"commented out\"\n+class Invoice: pass",
        );

        assert_eq!(
            search_terms(&[patch]),
            [
                definition("old_total"),
                definition("new_total"),
                definition("ROUTE"),
                definition("Charge"),
                definition("Invoice"),
                literal("/orders"),
                literal("order.paid."),
            ]
        );
    }

    #[test]
    fn lifetimes_apostrophes_and_short_or_blank_strings_are_not_literals() {
        let patch = Patch::parse(
            "+fn pick<'a, 'b>(x: &'a str, y: &'b str) -> &'a str { x }\n+x(\"\", \"ab\", \"  padded  \", \"----\", \"say \\\"hello\\\"\")",
        );

        assert_eq!(
            search_terms(&[patch]),
            [definition("pick"), literal("say \\\"hello\\\"")]
        );
    }

    #[test]
    fn a_name_is_used_only_as_a_whole_word() {
        let total = definition("total");

        assert!(total.is_used_in("let x = total(1);"));
        assert!(total.is_used_in("subtotal(); total"));
        assert!(!total.is_used_in("subtotal(); total_price(); totals"));
    }

    #[test]
    fn only_lines_inside_a_hunk_count_as_already_shown() {
        let patch = Patch::parse("@@ -1 +1 @@\n-a\n+b\n@@ -9,3 +20,3 @@\n c\n@@ -40,2 +50,0 @@");

        let shown: Vec<u64> = (0..60).filter(|line| patch.shows(*line)).collect();

        assert_eq!(shown, [1, 20, 21, 22]);
    }

    #[test]
    fn nearby_lines_share_one_excerpt() {
        assert_eq!(excerpt_ranges(&[30, 2, 8]), [(1, 11), (27, 33)]);
    }

    #[test]
    fn tests_are_matched_to_the_file_they_name() {
        for candidate in [
            "src/tax.test.ts",
            "src/tax_test.go",
            "tests/test_tax.py",
            "core/tests/tax.rs",
            "a/TaxTest.java",
        ] {
            let changed = if candidate.ends_with("java") {
                "a/Tax.java"
            } else {
                "src/tax.rs"
            };
            assert!(is_test_of(candidate, changed), "{candidate}");
        }
        for candidate in ["src/tax.rs", "tests/price.rs", "src/price.test.ts"] {
            assert!(!is_test_of(candidate, "src/tax.rs"), "{candidate}");
        }
        assert_eq!(
            test_directories("core/src/tax.rs"),
            [
                "core/src/__tests__",
                "core/src/tests",
                "core/src/test",
                "core/tests",
                "core/test",
                "tests",
                "test"
            ]
        );
    }
}
