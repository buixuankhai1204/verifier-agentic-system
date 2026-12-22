use crate::domain::budget::Usage;
use crate::domain::finding::{DiffSide, Severity};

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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expected {
    pub planted: Vec<Place>,
    pub cause: Vec<Place>,
    pub fix: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailPlace {
    pub path: String,
    pub line: u32,
    pub side: DiffSide,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    pub severity: Severity,
    pub path: String,
    pub line: u32,
    pub scenario: String,
    pub body: String,
    pub trail: Vec<TrailPlace>,
}

impl Reported {
    fn is_in(&self, places: &[Place]) -> bool {
        places
            .iter()
            .any(|place| place.holds(&self.path, self.line))
    }

    fn names(&self, places: &[Place]) -> bool {
        self.is_in(places)
            || self
                .trail
                .iter()
                .filter(|step| step.checked && step.side == DiffSide::Right)
                .any(|step| {
                    places
                        .iter()
                        .any(|place| place.holds(&step.path, step.line))
                })
    }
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
    pub on_cause: Option<bool>,
    pub names_fix: Option<bool>,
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
pub struct Share {
    pub hit: usize,
    pub of: usize,
}

impl Share {
    fn count(&mut self, outcome: Option<bool>) {
        self.of += usize::from(outcome.is_some());
        self.hit += usize::from(outcome == Some(true));
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub planted: usize,
    pub found: usize,
    pub missed: usize,
    pub false_alarms: usize,
    pub on_cause: Share,
    pub names_fix: Share,
    pub tokens: Usage,
}

pub fn score(expected: &Expected, comments: Vec<Reported>, tokens: Usage) -> CaseScore {
    let mut found = false;
    let comments: Vec<Judged> = comments
        .into_iter()
        .map(|comment| {
            let found_the_bug = !found && comment.is_in(&expected.planted);
            found |= found_the_bug;
            Judged {
                found_the_bug,
                has_trigger: !comment.scenario.trim().is_empty(),
                has_fix: has_fix(&comment.body),
                comment,
            }
        })
        .collect();
    let finder = comments
        .iter()
        .find(|judged| judged.found_the_bug)
        .map(|judged| &judged.comment);
    let on_cause = finder
        .filter(|_| !expected.cause.is_empty())
        .map(|comment| comment.is_in(&expected.cause));
    let names_fix = finder
        .filter(|_| !expected.fix.is_empty())
        .map(|comment| comment.names(&expected.fix));
    CaseScore {
        planted: !expected.planted.is_empty(),
        on_cause,
        names_fix,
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
        totals.on_cause.count(score.on_cause);
        totals.names_fix.count(score.names_fix);
        totals.tokens += score.tokens;
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(path: &str, first_line: u32, last_line: u32) -> Place {
        Place {
            path: path.to_owned(),
            first_line,
            last_line,
        }
    }

    fn planted() -> Expected {
        Expected {
            planted: vec![place("src/a.rs", 4, 6), place("src/b.rs", 9, 9)],
            ..Expected::default()
        }
    }

    fn flow() -> Expected {
        Expected {
            cause: vec![place("src/a.rs", 4, 4)],
            fix: vec![place("src/c.rs", 2, 3)],
            ..planted()
        }
    }

    fn step(path: &str, line: u32, side: DiffSide, checked: bool) -> TrailPlace {
        TrailPlace {
            path: path.to_owned(),
            line,
            side,
            checked,
        }
    }

    fn at(path: &str, line: u32) -> Reported {
        Reported {
            severity: Severity::Nit,
            path: path.to_owned(),
            line,
            scenario: "an empty list".to_owned(),
            body: "impact\n\ntrigger\n\nfix".to_owned(),
            trail: Vec::new(),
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
        let score = score(&Expected::default(), vec![at("src/a.rs", 5)], tokens(1));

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
    fn a_found_bug_is_on_the_cause_only_when_its_comment_line_is_in_a_cause_place() {
        for (line, on_cause) in [(4, true), (5, false)] {
            let trail = vec![step("src/a.rs", 4, DiffSide::Right, true)];
            let comment = Reported {
                trail,
                ..at("src/a.rs", line)
            };

            let score = score(&flow(), vec![comment], tokens(1));

            assert_eq!(score.on_cause, Some(on_cause), "line {line}");
        }
    }

    #[test]
    fn the_fix_is_named_by_the_comment_line_or_a_checked_trail_place_at_the_head() {
        use DiffSide::{Left, Right};
        for (trail, named) in [
            (Vec::new(), false),
            (vec![step("src/c.rs", 3, Right, true)], true),
            (vec![step("src/c.rs", 3, Right, false)], false),
            (vec![step("src/c.rs", 3, Left, true)], false),
            (vec![step("src/c.rs", 4, Right, true)], false),
            (vec![step("src/a.rs", 2, Right, true)], false),
        ] {
            let comment = Reported {
                trail: trail.clone(),
                ..at("src/a.rs", 4)
            };

            let score = score(&flow(), vec![comment], tokens(1));

            assert_eq!(score.names_fix, Some(named), "{trail:?}");
        }
        let on_the_fix = Expected {
            fix: vec![place("src/a.rs", 4, 4)],
            ..planted()
        };

        let score = score(&on_the_fix, vec![at("src/a.rs", 4)], tokens(1));

        assert_eq!(score.names_fix, Some(true));
    }

    #[test]
    fn only_the_comment_that_found_the_bug_is_judged_for_placement() {
        let second = Reported {
            trail: vec![step("src/c.rs", 2, DiffSide::Right, true)],
            ..at("src/a.rs", 4)
        };

        let score = score(&flow(), vec![at("src/b.rs", 9), second], tokens(1));

        assert_eq!(
            (score.on_cause, score.names_fix),
            (Some(false), Some(false))
        );
    }

    #[test]
    fn placement_is_counted_only_over_found_bugs_that_name_the_place() {
        let scores = [
            score(&flow(), vec![at("src/a.rs", 4)], tokens(1)),
            score(&flow(), vec![at("src/a.rs", 5)], tokens(1)),
            score(&flow(), Vec::new(), tokens(1)),
            score(&planted(), vec![at("src/a.rs", 4)], tokens(1)),
        ];

        let totals = totals(&scores);

        assert_eq!(totals.on_cause, Share { hit: 1, of: 2 });
        assert_eq!(totals.names_fix, Share { hit: 0, of: 2 });
    }

    #[test]
    fn totals_add_up_bugs_alarms_and_tokens_over_the_cases() {
        let scores = [
            score(&planted(), vec![at("src/a.rs", 5)], tokens(10)),
            score(&planted(), Vec::new(), tokens(20)),
            score(&Expected::default(), vec![at("src/a.rs", 5)], tokens(30)),
        ];

        let totals = totals(&scores);

        assert_eq!(
            totals,
            Totals {
                planted: 2,
                found: 1,
                missed: 1,
                false_alarms: 1,
                on_cause: Share::default(),
                names_fix: Share::default(),
                tokens: tokens(60),
            }
        );
    }
}
