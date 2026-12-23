use std::cmp::Reverse;

use chrono::{DateTime, Duration, Utc};

pub const FIX_WINDOW_DAYS: i64 = 90;
pub const FIXES_PER_SCAN: usize = 3;
pub const FIX_ATTEMPTS: u32 = 3;
const FIX_WORDS: [&str; 4] = ["fix", "bugfix", "hotfix", "revert"];
const BUG_LABEL_ENDING: &str = "bug";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergedFix {
    pub number: u64,
    pub merged_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixAttempt {
    pub number: u64,
    pub attempts: u32,
    pub attempted_at: DateTime<Utc>,
}

pub fn fixes_a_bug(title: &str, labels: &[String]) -> bool {
    let first_word = title
        .split(|letter: char| !letter.is_alphanumeric())
        .find(|word| !word.is_empty());
    first_word.is_some_and(|first| {
        FIX_WORDS
            .iter()
            .any(|word| first.eq_ignore_ascii_case(word))
    }) || labels
        .iter()
        .any(|label| label.to_lowercase().ends_with(BUG_LABEL_ENDING))
}

pub fn merged_recently(merged_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now - merged_at <= Duration::days(FIX_WINDOW_DAYS)
}

pub fn next_fixes(unread: &[MergedFix], attempts: &[FixAttempt]) -> Vec<u64> {
    let tried = |fix: &MergedFix| attempts.iter().find(|tried| tried.number == fix.number);
    let mut waiting: Vec<&MergedFix> = unread
        .iter()
        .filter(|fix| tried(fix).is_none_or(|tried| tried.attempts < FIX_ATTEMPTS))
        .collect();
    waiting.sort_by_key(|fix| {
        (
            tried(fix).map(|tried| tried.attempted_at),
            Reverse(fix.merged_at),
        )
    });
    waiting
        .into_iter()
        .take(FIXES_PER_SCAN)
        .map(|fix| fix.number)
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn day(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    #[test]
    fn a_fix_is_known_by_the_first_word_of_its_title_or_by_a_bug_label() {
        let titles = [
            ("fix the total", true),
            ("Fix: rounding", true),
            ("fix(core): rounding", true),
            ("BUGFIX rounding", true),
            ("hotfix/login", true),
            ("Revert \"Add totals\"", true),
            ("[fix] rounding", true),
            ("fixes rounding", false),
            ("prefix the key", false),
            ("Add a fix for totals", false),
            ("", false),
        ];
        for (title, expected) in titles {
            assert_eq!(fixes_a_bug(title, &[]), expected, "{title}");
        }

        let labels = [
            ("bug", true),
            ("type: Bug", true),
            ("kind/BUG", true),
            ("bugs", false),
            ("bug-report", false),
            ("feature", false),
        ];
        for (label, expected) in labels {
            let given = ["docs".to_owned(), label.to_owned()];
            assert_eq!(fixes_a_bug("Add totals", &given), expected, "{label}");
        }
    }

    #[test]
    fn a_fix_merged_more_than_ninety_days_ago_is_too_old() {
        let now = day(20);
        let oldest = now - Duration::days(FIX_WINDOW_DAYS);

        assert!(merged_recently(oldest, now));
        assert!(!merged_recently(oldest - Duration::seconds(1), now));
    }

    #[test]
    fn untried_fixes_go_first_then_the_least_recently_tried_and_dropped_ones_never() {
        let fix = |number, merged| MergedFix {
            number,
            merged_at: day(merged),
        };
        let tried = |number, attempts, at| FixAttempt {
            number,
            attempts,
            attempted_at: day(at),
        };
        let unread = [fix(1, 9), fix(2, 8), fix(3, 1), fix(4, 2), fix(5, 7)];
        let attempts = [tried(1, 0, 6), tried(2, 2, 5), tried(5, FIX_ATTEMPTS, 1)];

        assert_eq!(next_fixes(&unread, &attempts), [4, 3, 2]);
        assert_eq!(next_fixes(&unread[..2], &attempts), [2, 1]);
    }
}
