use std::collections::HashMap;

use chrono::{DateTime, Utc};
use globset::Glob;
use uuid::Uuid;

pub const LESSON_TEXT_BYTES: usize = 1_000;
pub const PROMPT_LESSON_BYTES: usize = 8_000;
const PATH_GLOB_LENGTH: usize = 200;
const NOT_HELPING_COMMENTS: u64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonStatus {
    Proposed,
    Accepted,
    Retired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceSource {
    File,
    ReviewComment,
    IssueComment,
    Review,
    Reaction,
    Commit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonOrigin {
    Document,
    Feedback,
    Correction,
    Fix,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub source: EvidenceSource,
    pub reference: String,
    pub author: Option<String>,
    pub excerpt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidLesson {
    #[error("a lesson needs some text")]
    Empty,
    #[error("a lesson can hold at most {LESSON_TEXT_BYTES} bytes")]
    TooLong,
    #[error("the path must be a glob such as core/**")]
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub status: LessonStatus,
    pub text: String,
    pub path: Option<String>,
    pub evidence: Vec<Evidence>,
    pub origin: Option<LessonOrigin>,
    pub created_at: DateTime<Utc>,
}

impl Lesson {
    pub fn accept(&mut self) {
        self.status = LessonStatus::Accepted;
    }

    pub fn retire(&mut self) {
        self.status = LessonStatus::Retired;
    }

    pub fn edit(&mut self, text: &str, path: Option<&str>) -> Result<(), InvalidLesson> {
        let text = text.trim();
        if text.is_empty() {
            return Err(InvalidLesson::Empty);
        }
        if text.len() > LESSON_TEXT_BYTES {
            return Err(InvalidLesson::TooLong);
        }
        let path = path_glob(path)?;
        self.text = text.to_owned();
        self.path = path;
        Ok(())
    }

    fn applies_to(&self, changed_paths: &[&str]) -> bool {
        let Some(pattern) = &self.path else {
            return true;
        };
        Glob::new(pattern).is_ok_and(|glob| {
            let matcher = glob.compile_matcher();
            changed_paths.iter().any(|path| matcher.is_match(path))
        })
    }
}

pub fn path_glob(path: Option<&str>) -> Result<Option<String>, InvalidLesson> {
    match path.map(str::trim).filter(|path| !path.is_empty()) {
        Some(path) if path.len() > PATH_GLOB_LENGTH || Glob::new(path).is_err() => {
            Err(InvalidLesson::Path)
        }
        path => Ok(path.map(str::to_owned)),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChosenLessons {
    pub texts: Vec<String>,
    pub ids: Vec<Uuid>,
    pub left_out: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LessonRecord {
    pub raised: u64,
    pub changed: u64,
    pub unchanged: u64,
    pub removed: u64,
}

impl LessonRecord {
    pub fn not_helping(self) -> bool {
        let against = self.removed + self.unchanged;
        against >= NOT_HELPING_COMMENTS && against > self.changed
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommentResults {
    pub changed: u64,
    pub unchanged: u64,
    pub removed: u64,
}

pub fn choose_lessons(
    lessons: &[Lesson],
    records: &HashMap<Uuid, LessonRecord>,
    changed_paths: &[&str],
) -> ChosenLessons {
    let mut applicable: Vec<&Lesson> = lessons
        .iter()
        .filter(|lesson| lesson.status == LessonStatus::Accepted)
        .filter(|lesson| lesson.applies_to(changed_paths))
        .collect();
    applicable.sort_by_key(|lesson| {
        let not_helping = records
            .get(&lesson.id)
            .is_some_and(|record| record.not_helping());
        (not_helping, lesson.path.is_none())
    });
    let mut chosen = ChosenLessons::default();
    let mut room = PROMPT_LESSON_BYTES;
    for lesson in applicable {
        match room.checked_sub(lesson.text.len()) {
            Some(left) => {
                room = left;
                chosen.texts.push(lesson.text.clone());
                chosen.ids.push(lesson.id);
            }
            None => chosen.left_out += 1,
        }
    }
    chosen
}

pub fn numbered_lesson(sent: &[Uuid], number: Option<usize>) -> Option<Uuid> {
    sent.get(number?.checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(status: LessonStatus, text: &str, path: Option<&str>) -> Lesson {
        Lesson {
            id: Uuid::now_v7(),
            repository_id: Uuid::nil(),
            status,
            text: text.to_owned(),
            path: path.map(str::to_owned),
            evidence: Vec::new(),
            origin: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn only_accepted_lessons_whose_path_matches_a_changed_file_are_chosen() {
        let lessons = [
            lesson(LessonStatus::Proposed, "proposed", None),
            lesson(LessonStatus::Retired, "retired", None),
            lesson(LessonStatus::Accepted, "general", None),
            lesson(LessonStatus::Accepted, "core", Some("core/**")),
            lesson(LessonStatus::Accepted, "ui", Some("ui/**")),
        ];

        let chosen = choose_lessons(&lessons, &HashMap::new(), &["core/src/lib.rs"]);

        assert_eq!(chosen.texts, ["core", "general"]);
        assert_eq!(chosen.ids, [lessons[3].id, lessons[2].id]);
        assert_eq!(chosen.left_out, 0);
    }

    #[test]
    fn a_lesson_is_not_helping_from_three_comments_against_it_that_outnumber_the_changed_ones() {
        let table = [
            (0, 2, 0, false),
            (0, 3, 0, true),
            (0, 0, 3, true),
            (0, 2, 1, true),
            (2, 2, 1, true),
            (3, 2, 1, false),
            (4, 2, 1, false),
            (0, 0, 0, false),
        ];

        for (changed, unchanged, removed, expected) in table {
            let record = LessonRecord {
                raised: 20,
                changed,
                unchanged,
                removed,
            };
            assert_eq!(record.not_helping(), expected, "{record:?}");
        }
    }

    #[test]
    fn a_lesson_that_is_not_helping_goes_last_and_is_the_one_left_out() {
        let long = "a".repeat(LESSON_TEXT_BYTES);
        let fitting = PROMPT_LESSON_BYTES / long.len();
        let mut lessons = vec![lesson(LessonStatus::Accepted, &long, Some("core/**"))];
        lessons.extend(vec![
            lesson(LessonStatus::Accepted, &long, None);
            fitting - 1
        ]);
        let weak = HashMap::from([(
            lessons[0].id,
            LessonRecord {
                removed: 3,
                ..LessonRecord::default()
            },
        )]);
        let changed_paths = ["core/src/lib.rs"];

        let fits = choose_lessons(&lessons, &weak, &changed_paths);
        lessons.push(lesson(LessonStatus::Accepted, &long, None));
        let over = choose_lessons(&lessons, &weak, &changed_paths);

        assert_eq!(fits.ids.len(), fitting);
        assert_eq!(fits.ids.last(), Some(&lessons[0].id));
        assert_eq!(over.left_out, 1);
        assert!(!over.ids.contains(&lessons[0].id));
    }

    #[test]
    fn a_lesson_number_counts_the_sent_lessons_from_one_and_nothing_else_names_a_lesson() {
        let sent = [Uuid::from_u128(1), Uuid::from_u128(2)];

        assert_eq!(numbered_lesson(&sent, Some(1)), Some(sent[0]));
        assert_eq!(numbered_lesson(&sent, Some(2)), Some(sent[1]));
        assert_eq!(numbered_lesson(&sent, Some(0)), None);
        assert_eq!(numbered_lesson(&sent, Some(3)), None);
        assert_eq!(numbered_lesson(&sent, None), None);
    }

    #[test]
    fn lessons_beyond_the_size_cap_are_counted_and_a_matching_path_goes_first() {
        let long = "a".repeat(LESSON_TEXT_BYTES);
        let mut lessons =
            vec![lesson(LessonStatus::Accepted, &long, None); PROMPT_LESSON_BYTES / long.len()];
        lessons.push(lesson(LessonStatus::Accepted, "core", Some("core/**")));

        let chosen = choose_lessons(&lessons, &HashMap::new(), &["core/src/lib.rs"]);

        assert_eq!(chosen.texts[0], "core");
        assert!(chosen.texts.iter().map(String::len).sum::<usize>() <= PROMPT_LESSON_BYTES);
        assert_eq!(chosen.left_out, 1);
    }

    #[test]
    fn an_edit_refuses_empty_oversized_or_unreadable_input_and_changes_nothing() {
        let mut edited = lesson(LessonStatus::Accepted, "before", Some("core/**"));

        assert_eq!(edited.edit("  ", None), Err(InvalidLesson::Empty));
        assert_eq!(
            edited.edit(&"a".repeat(LESSON_TEXT_BYTES + 1), None),
            Err(InvalidLesson::TooLong)
        );
        assert_eq!(edited.edit("after", Some("a[")), Err(InvalidLesson::Path));
        assert_eq!(
            (edited.text.as_str(), edited.path.as_deref()),
            ("before", Some("core/**"))
        );

        edited.edit(" after ", Some(" ")).unwrap();

        assert_eq!((edited.text.as_str(), edited.path), ("after", None));
        assert_eq!(edited.status, LessonStatus::Accepted);
    }
}
