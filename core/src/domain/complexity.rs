const LOW_MAX_FILES: usize = 5;
const LOW_MAX_LINES: usize = 150;
const HIGH_MIN_FILES: usize = 25;
const HIGH_MIN_LINES: usize = 800;
const RISKY_WORDS: [&str; 11] = [
    "migration",
    "migrations",
    "auth",
    "security",
    "secret",
    "secrets",
    "token",
    "tokens",
    "permission",
    "permissions",
    "crypto",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Complexity {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy)]
pub struct FileChange<'a> {
    pub path: &'a str,
    pub patch: Option<&'a str>,
}

impl Complexity {
    pub fn id(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        [Self::Low, Self::Medium, Self::High]
            .into_iter()
            .find(|level| level.id() == id)
    }

    pub fn rate(files: &[FileChange<'_>]) -> Complexity {
        let changed_lines: usize = files
            .iter()
            .map(|file| file.patch.map_or(0, changed_lines))
            .sum();
        let missing_patch = files.iter().any(|file| file.patch.is_none());
        let by_size = if files.len() > HIGH_MIN_FILES || changed_lines > HIGH_MIN_LINES {
            Complexity::High
        } else if files.len() <= LOW_MAX_FILES && changed_lines <= LOW_MAX_LINES {
            Complexity::Low
        } else {
            Complexity::Medium
        };
        let base = if missing_patch {
            if by_size == Complexity::Low {
                Complexity::Medium
            } else {
                by_size
            }
        } else {
            by_size
        };
        if files.iter().any(|file| is_risky(file.path)) {
            base.raised()
        } else {
            base
        }
    }

    fn raised(self) -> Complexity {
        match self {
            Complexity::Low => Complexity::Medium,
            Complexity::Medium | Complexity::High => Complexity::High,
        }
    }
}

fn changed_lines(patch: &str) -> usize {
    patch
        .lines()
        .skip_while(|line| !line.starts_with("@@"))
        .filter(|line| line.starts_with('+') || line.starts_with('-'))
        .count()
}

fn is_risky(path: &str) -> bool {
    let chars: Vec<char> = path.chars().collect();
    [SplitRule::AcronymThenWord, SplitRule::AcronymBeforeWord]
        .into_iter()
        .flat_map(|rule| path_words(&chars, rule))
        .any(|word| RISKY_WORDS.contains(&word.as_str()))
}

#[derive(Clone, Copy)]
enum SplitRule {
    AcronymThenWord,
    AcronymBeforeWord,
}

fn starts_word(chars: &[char], index: usize, rule: SplitRule) -> bool {
    if index == 0 {
        return false;
    }
    let current = chars[index];
    let previous = chars[index - 1];
    let next = chars.get(index + 1).copied();
    let after_lower_or_digit = previous.is_lowercase() || previous.is_numeric();
    match rule {
        SplitRule::AcronymThenWord => {
            current.is_uppercase()
                && (after_lower_or_digit
                    || (previous.is_uppercase() && next.is_some_and(char::is_lowercase)))
        }
        SplitRule::AcronymBeforeWord => {
            (current.is_uppercase() && after_lower_or_digit)
                || (current.is_lowercase()
                    && previous.is_uppercase()
                    && index >= 2
                    && chars[index - 2].is_uppercase())
        }
    }
}

fn path_words(chars: &[char], rule: SplitRule) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for (index, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            push_word(&mut words, &mut current);
            continue;
        }
        if starts_word(chars, index, rule) {
            push_word(&mut words, &mut current);
        }
        current.extend(c.to_lowercase());
    }
    push_word(&mut words, &mut current);
    words
}

fn push_word(words: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        words.push(std::mem::take(current));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type OwnedFiles = Vec<(String, Option<usize>)>;

    fn patch(lines: usize) -> String {
        let body: String = (0..lines).map(|_| "+x\n").collect();
        format!("@@ -0,0 +1 @@\n{body}")
    }

    fn rate(files: &[(&str, Option<usize>)]) -> Complexity {
        let patches: Vec<Option<String>> = files.iter().map(|(_, n)| n.map(patch)).collect();
        let changes: Vec<FileChange> = files
            .iter()
            .zip(&patches)
            .map(|((path, _), p)| FileChange {
                path,
                patch: p.as_deref(),
            })
            .collect();
        Complexity::rate(&changes)
    }

    fn many(count: usize, lines_each: usize) -> Vec<(String, Option<usize>)> {
        (0..count)
            .map(|i| (format!("src/f{i}.rs"), Some(lines_each)))
            .collect()
    }

    fn rate_owned(files: &[(String, Option<usize>)]) -> Complexity {
        let borrowed: Vec<(&str, Option<usize>)> =
            files.iter().map(|(p, n)| (p.as_str(), *n)).collect();
        rate(&borrowed)
    }

    #[test]
    fn size_table_rates_each_level_and_edge() {
        let cases: Vec<(OwnedFiles, Complexity)> = vec![
            (vec![], Complexity::Low),
            (many(1, 1), Complexity::Low),
            (many(5, 30), Complexity::Low),
            (many(1, 150), Complexity::Low),
            (many(1, 151), Complexity::Medium),
            (many(6, 1), Complexity::Medium),
            (many(25, 1), Complexity::Medium),
            (many(1, 800), Complexity::Medium),
            (many(26, 1), Complexity::High),
            (many(1, 801), Complexity::High),
        ];
        for (files, expected) in cases {
            assert_eq!(rate_owned(&files), expected);
        }
    }

    #[test]
    fn file_without_patch_counts_as_medium_at_least() {
        assert_eq!(rate(&[("a.png", None)]), Complexity::Medium);
        assert_eq!(
            rate(&[("a.rs", Some(1)), ("b.bin", None)]),
            Complexity::Medium
        );
    }

    #[test]
    fn missing_patch_does_not_lower_a_high_rating() {
        let mut files = many(26, 1);
        files.push(("x.bin".into(), None));
        assert_eq!(rate_owned(&files), Complexity::High);
    }

    #[test]
    fn risky_path_raises_one_level_and_never_above_high() {
        assert_eq!(
            rate(&[("db/migrations/1.sql", Some(1))]),
            Complexity::Medium
        );
        assert_eq!(rate(&[("src/Auth/login.rs", Some(200))]), Complexity::High);
        let mut files = many(26, 1);
        files.push(("src/crypto.rs".into(), Some(1)));
        assert_eq!(rate_owned(&files), Complexity::High);
    }

    #[test]
    fn content_lines_starting_with_dashes_or_pluses_are_counted_and_context_is_not() {
        let p = "@@ -1,3 +1,3 @@\n context\n--- x\n+++i;\n-old\n+new\n";
        let files = [FileChange {
            path: "x.rs",
            patch: Some(p),
        }];
        assert_eq!(changed_lines(p), 4);
        assert_eq!(Complexity::rate(&files), Complexity::Low);
    }

    #[test]
    fn risky_words_match_whole_path_words_only() {
        assert_eq!(rate(&[("docs/author.md", Some(1))]), Complexity::Low);
        assert_eq!(rate(&[("src/tokenizer.rs", Some(1))]), Complexity::Low);
        for path in [
            "src/AUTHOR.md",
            "src/Authority.ts",
            "src/TOKENIZER.rs",
            "src/URLs.ts",
        ] {
            assert_eq!(rate(&[(path, Some(1))]), Complexity::Low, "{path}");
        }
        assert_eq!(
            rate(&[("src/auth_service.rs", Some(1))]),
            Complexity::Medium
        );
        assert_eq!(rate(&[("src/tokens/mod.rs", Some(1))]), Complexity::Medium);
        for path in [
            "src/services/AuthService.ts",
            "src/UserTokenStore.java",
            "src/AuthContext.tsx",
            "src/APIToken.ts",
            "src/JWTSecretStore.ts",
            "src/AUTHService.ts",
            "src/ABCtoken.rs",
            "src/OAuthToken.ts",
            "src/AUTH.ts",
            "src/2FAToken.ts",
            "src/TOKEN_STORE.ts",
            "src/V2Auth.ts",
        ] {
            assert_eq!(rate(&[(path, Some(1))]), Complexity::Medium, "{path}");
        }
    }

    #[test]
    fn rating_is_repeatable_and_independent_of_file_order() {
        let a = patch(100);
        let b = patch(60);
        let forward = [
            FileChange {
                path: "a.rs",
                patch: Some(&a),
            },
            FileChange {
                path: "b.rs",
                patch: Some(&b),
            },
        ];
        let backward = [forward[1], forward[0]];
        let first = Complexity::rate(&forward);
        assert_eq!(first, Complexity::Medium);
        assert_eq!(Complexity::rate(&forward), first);
        assert_eq!(Complexity::rate(&backward), first);
    }

    #[test]
    fn every_level_parses_back_from_its_id() {
        for level in [Complexity::Low, Complexity::Medium, Complexity::High] {
            assert_eq!(Complexity::parse(level.id()), Some(level));
        }
        assert_eq!(Complexity::parse("extreme"), None);
    }
}
