use crate::domain::budget::Usage;
use crate::domain::finding::Severity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: String,
    pub first_line: u32,
    pub last_line: u32,
}

impl Place {
    fn holds(&self, path: &str, line: u32) -> bool {
        self.path == path && (self.first_line..=self.last_line).contains(&line)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    pub severity: Severity,
    pub path: String,
    pub line: u32,
    pub scenario: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub comment: Reported,
    pub found_the_bug: bool,
    pub has_trigger: bool,
    pub has_fix: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaseScore {
    pub planted: bool,
    pub comments: Vec<Judged>,
    pub tokens: Usage,
}

impl CaseScore {
    pub fn found(&self) -> bool {
        self.comments.iter().any(|judged| judged.found_the_bug)
    }

    pub fn missed(&self) -> bool {
        self.planted && !self.found()
    }

    pub fn false_alarms(&self) -> usize {
        self.comments
            .iter()
            .filter(|judged| !judged.found_the_bug)
            .count()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub planted: usize,
    pub found: usize,
    pub missed: usize,
    pub false_alarms: usize,
    pub tokens: Usage,
}

pub fn score(planted: &[Place], comments: Vec<Reported>, tokens: Usage) -> CaseScore {
    let mut found = false;
    let comments = comments
        .into_iter()
        .map(|comment| {
            let found_the_bug = !found
                && planted
                    .iter()
                    .any(|place| place.holds(&comment.path, comment.line));
            found |= found_the_bug;
            Judged {
                found_the_bug,
                has_trigger: !comment.scenario.trim().is_empty(),
                has_fix: has_fix(&comment.body),
                comment,
            }
        })
        .collect();
    CaseScore {
        planted: !planted.is_empty(),
        comments,
        tokens,
    }
}

fn has_fix(body: &str) -> bool {
    body.split("\n\n")
        .filter(|part| !part.trim().is_empty())
        .count()
        >= 3
}

pub fn totals<'a>(scores: impl IntoIterator<Item = &'a CaseScore>) -> Totals {
    let mut totals = Totals::default();
    for score in scores {
        totals.planted += usize::from(score.planted);
        totals.found += usize::from(score.found());
        totals.missed += usize::from(score.missed());
        totals.false_alarms += score.false_alarms();
        totals.tokens += score.tokens;
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planted() -> [Place; 2] {
        [("src/a.rs", 4, 6), ("src/b.rs", 9, 9)].map(|(path, first_line, last_line)| Place {
            path: path.to_owned(),
            first_line,
            last_line,
        })
    }

    fn at(path: &str, line: u32) -> Reported {
        Reported {
            severity: Severity::Nit,
            path: path.to_owned(),
            line,
            scenario: "an empty list".to_owned(),
            body: "impact\n\ntrigger\n\nfix".to_owned(),
        }
    }

    fn tokens(input_tokens: u64) -> Usage {
        Usage {
            input_tokens,
            ..Usage::default()
        }
    }

    #[test]
    fn a_comment_finds_the_bug_only_inside_a_planted_place() {
        for (path, line, found) in [
            ("src/a.rs", 3, false),
            ("src/a.rs", 4, true),
            ("src/a.rs", 6, true),
            ("src/a.rs", 7, false),
            ("src/b.rs", 9, true),
            ("src/c.rs", 5, false),
        ] {
            let score = score(&planted(), vec![at(path, line)], tokens(1));

            assert_eq!(score.found(), found, "{path}:{line}");
            assert_eq!(score.missed(), !found, "{path}:{line}");
            assert_eq!(score.false_alarms(), usize::from(!found), "{path}:{line}");
        }
    }

    #[test]
    fn a_second_comment_on_the_planted_bug_is_a_false_alarm() {
        let score = score(
            &planted(),
            vec![at("src/a.rs", 5), at("src/b.rs", 9)],
            tokens(1),
        );

        assert!(score.found());
        assert_eq!(score.false_alarms(), 1);
    }

    #[test]
    fn every_comment_on_a_clean_change_is_a_false_alarm_and_nothing_is_missed() {
        let score = score(&[], vec![at("src/a.rs", 5)], tokens(1));

        assert!(!score.found());
        assert!(!score.missed());
        assert_eq!(score.false_alarms(), 1);
    }

    #[test]
    fn a_blank_scenario_is_no_trigger_and_a_two_part_body_has_no_fix() {
        let comment = Reported {
            scenario: " ".to_owned(),
            body: "impact\n\ntrigger\n\n \n".to_owned(),
            ..at("src/a.rs", 5)
        };
        let judged = score(&planted(), vec![comment, at("src/a.rs", 5)], tokens(1)).comments;

        assert!(!judged[0].has_trigger && !judged[0].has_fix);
        assert!(judged[1].has_trigger && judged[1].has_fix);
    }

    #[test]
    fn totals_add_up_bugs_alarms_and_tokens_over_the_cases() {
        let scores = [
            score(&planted(), vec![at("src/a.rs", 5)], tokens(10)),
            score(&planted(), Vec::new(), tokens(20)),
            score(&[], vec![at("src/a.rs", 5)], tokens(30)),
        ];

        let totals = totals(&scores);

        assert_eq!(
            totals,
            Totals {
                planted: 2,
                found: 1,
                missed: 1,
                false_alarms: 1,
                tokens: tokens(60),
            }
        );
    }
}
