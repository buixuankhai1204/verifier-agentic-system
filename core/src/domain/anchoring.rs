use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::domain::finding::{DiffSide, Location, Placement, Severity, TrailRole, TrailStep};

const MAX_NITS: usize = 3;

static AT_ENTITY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"&(?:#0*64|#[xX]0*40|commat);").expect("the entity pattern compiles")
});

static HTML_OPENING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<([A-Za-z!/?])").expect("the tag pattern compiles"));

static IMAGE_OPENING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!+\[").expect("the image pattern compiles"));

static MENTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|[^A-Za-z0-9])@+([A-Za-z0-9&])").expect("the mention pattern compiles")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub severity: Severity,
    pub location: Option<Location>,
    pub scenario: Option<String>,
    pub body: String,
    pub trail: Vec<TrailStep>,
    pub lesson: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileDiff<'a> {
    pub path: &'a str,
    pub patch: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscussionEntry<'a> {
    pub path: Option<&'a str>,
    pub body: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedFinding {
    pub severity: Severity,
    pub location: Location,
    pub placement: Placement,
    pub scenario: String,
    pub body: String,
    pub trail: Vec<TrailStep>,
    pub lesson: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedCandidate {
    pub candidate: Candidate,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Anchoring {
    pub findings: Vec<PlacedFinding>,
    pub dropped: Vec<DroppedCandidate>,
}

pub fn anchor(
    candidates: Vec<Candidate>,
    files: &[FileDiff<'_>],
    discussion: &[DiscussionEntry<'_>],
) -> Anchoring {
    let changed = changed_lines(files);
    let raised: Vec<(Option<&str>, String)> = discussion
        .iter()
        .map(|entry| (entry.path, comparable(&clean_text(entry.body))))
        .collect();
    let mut seen = HashSet::new();
    let mut nits = 0;
    let mut anchoring = Anchoring::default();
    for candidate in candidates {
        let mut candidate = cleaned(candidate);
        let anchored = anchored(&candidate.trail, &changed);
        candidate.location = anchored.as_ref().map(|(location, _)| location.clone());
        let placed = place(&candidate, anchored).and_then(|finding| {
            let point = comparable(&finding.body);
            let already_raised = raised.iter().any(|(path, body)| {
                path.is_none_or(|path| path == finding.location.path) && *body == point
            });
            if already_raised {
                return Err("already raised in the pull request discussion");
            }
            let location = &finding.location;
            let left = location.side == DiffSide::Left;
            if !seen.insert((location.path.clone(), location.line, left, point)) {
                return Err("repeats another finding");
            }
            if finding.severity == Severity::Nit {
                if nits == MAX_NITS {
                    return Err("over the limit of three nits");
                }
                nits += 1;
            }
            Ok(finding)
        });
        match placed {
            Ok(finding) => anchoring.findings.push(finding),
            Err(reason) => anchoring.dropped.push(DroppedCandidate {
                candidate,
                reason: reason.to_owned(),
            }),
        }
    }
    anchoring
}

pub fn trail_location(trail: &[TrailStep], files: &[FileDiff<'_>]) -> Option<Location> {
    anchored(trail, &changed_lines(files)).map(|(location, _)| location)
}

fn anchored(
    trail: &[TrailStep],
    changed: &HashMap<&str, ChangedLines>,
) -> Option<(Location, Placement)> {
    let rank = |step: &&TrailStep| match step.role {
        TrailRole::Cause => 0,
        TrailRole::Fix => 1,
        TrailRole::Breaks => 2,
        TrailRole::Through => 3,
    };
    let on_changed_line = trail
        .iter()
        .filter(|step| {
            step.checked
                && changed
                    .get(step.path.as_str())
                    .is_some_and(|lines| lines.contains(step.line, step.side))
        })
        .min_by_key(rank);
    let placement = match on_changed_line {
        Some(_) => Placement::Line,
        None => Placement::Summary,
    };
    on_changed_line
        .or_else(|| trail.iter().find(|step| step.checked))
        .or_else(|| trail.first())
        .map(|step| {
            let location = Location {
                path: step.path.clone(),
                line: step.line,
                side: step.side,
            };
            (location, placement)
        })
}

fn changed_lines<'a>(files: &[FileDiff<'a>]) -> HashMap<&'a str, ChangedLines> {
    files
        .iter()
        .filter_map(|file| Some((file.path, ChangedLines::parse(file.patch?))))
        .collect()
}

fn cleaned(candidate: Candidate) -> Candidate {
    Candidate {
        scenario: candidate.scenario.as_deref().map(clean_text),
        body: clean_text(&candidate.body),
        ..candidate
    }
}

fn place(
    candidate: &Candidate,
    anchored: Option<(Location, Placement)>,
) -> Result<PlacedFinding, &'static str> {
    let (location, placement) = anchored
        .filter(|(location, _)| !location.path.trim().is_empty() && location.line > 0)
        .ok_or("no file and line")?;
    let scenario = candidate
        .scenario
        .as_ref()
        .filter(|scenario| !scenario.trim().is_empty())
        .ok_or("no triggering scenario")?;
    if candidate.body.trim().is_empty() {
        return Err("no comment text");
    }
    Ok(PlacedFinding {
        severity: candidate.severity,
        location,
        placement,
        scenario: scenario.clone(),
        body: candidate.body.clone(),
        trail: candidate.trail.clone(),
        lesson: candidate.lesson,
    })
}

fn comparable(text: &str) -> String {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

#[derive(Debug, Default)]
struct ChangedLines {
    removed: HashSet<u32>,
    added: HashSet<u32>,
}

impl ChangedLines {
    fn parse(patch: &str) -> Self {
        let mut changed = Self::default();
        let mut next = None;
        for line in patch.lines() {
            if line.starts_with("@@") {
                next = hunk_start(line);
                continue;
            }
            let Some((old, new)) = next.as_mut() else {
                continue;
            };
            match line.chars().next() {
                Some('+') => {
                    changed.added.insert(*new);
                    *new = new.saturating_add(1);
                }
                Some('-') => {
                    changed.removed.insert(*old);
                    *old = old.saturating_add(1);
                }
                Some('\\') => {}
                _ => {
                    *old = old.saturating_add(1);
                    *new = new.saturating_add(1);
                }
            }
        }
        changed
    }

    fn contains(&self, line: u32, side: DiffSide) -> bool {
        match side {
            DiffSide::Left => self.removed.contains(&line),
            DiffSide::Right => self.added.contains(&line),
        }
    }
}

pub(super) fn hunk_start(header: &str) -> Option<(u32, u32)> {
    let start = |sign| {
        let range = header
            .split_whitespace()
            .find_map(|part| part.strip_prefix(sign))?;
        range.split(',').next()?.parse().ok()
    };
    Some((start('-')?, start('+')?))
}

pub fn place_of(location: &Location, trail: &[TrailStep]) -> String {
    let checked = trail.is_empty()
        || trail.iter().any(|step| {
            step.checked
                && step.path == location.path
                && step.line == location.line
                && step.side == location.side
        });
    let path = inside_code_span(&location.path);
    if checked {
        format!("`{path}:{}`", location.line)
    } else {
        format!("`{path}`")
    }
}

pub fn with_flow(entry: String, trail: &[TrailStep]) -> String {
    let places: Vec<String> = trail
        .iter()
        .filter(|step| step.checked)
        .zip(1..)
        .map(|(step, number)| {
            let role = match step.role {
                TrailRole::Cause => "cause",
                TrailRole::Through => "through",
                TrailRole::Breaks => "breaks",
                TrailRole::Fix => "fix",
            };
            let path = inside_code_span(&step.path);
            let removed = match step.side {
                DiffSide::Left => " (removed line)",
                DiffSide::Right => "",
            };
            format!("{number}. {role}: `{path}:{}`{removed}", step.line)
        })
        .collect();
    if places.len() < 2 {
        return entry;
    }
    format!("{}\n\nFlow:\n\n{}", close_fence(&entry), places.join("\n"))
}

fn inside_code_span(path: &str) -> String {
    path.replace(|c: char| c == '`' || c.is_control(), "'")
}

pub fn clean_text(text: &str) -> String {
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    loop {
        let cleaned = clean_outside_code(&text);
        if cleaned == text {
            return text;
        }
        text = cleaned;
    }
}

fn clean_outside_code(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    let mut copied = 0;
    for code in code_ranges(text) {
        cleaned.push_str(&neutralize(&text[copied..code.start]));
        cleaned.push_str(&text[code.clone()]);
        copied = code.end;
    }
    cleaned.push_str(&neutralize(&text[copied..]));
    cleaned
}

fn code_ranges(text: &str) -> Vec<Range<usize>> {
    let mut code = Vec::new();
    let mut paragraph = Vec::new();
    let mut fence: Option<(&str, usize)> = None;
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let start = end;
        end += line.len();
        let line = line.trim_end_matches('\n');
        if let Some((marker, opened)) = fence {
            if closes(line, marker) {
                code.push(opened..end);
                fence = None;
            }
        } else if let Some(marker) = opening_fence(line) {
            code.extend(code_spans(&paragraph));
            paragraph.clear();
            fence = Some((marker, start));
        } else if is_unclear_block(line) {
            return code;
        } else if line.trim_matches([' ', '\t']).is_empty() {
            code.extend(code_spans(&paragraph));
            paragraph.clear();
        } else {
            paragraph.push((start, line));
        }
    }
    match fence {
        Some((_, opened)) => code.push(opened..end),
        None => code.extend(code_spans(&paragraph)),
    }
    code
}

fn opening_fence(line: &str) -> Option<&str> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let marker = &line[..line.len() - info.len()];
    let plain_info = info
        .trim_end_matches([' ', '\t'])
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_+-.#".contains(c));
    (marker.len() >= 3 && plain_info).then_some(marker)
}

pub fn close_fence(text: &str) -> String {
    let mut open: Option<(&str, usize)> = None;
    let mut items: Vec<usize> = Vec::new();
    for line in text.lines() {
        let width = line.len() - line.trim_start_matches(' ').len();
        let blank = line.trim().is_empty();
        if let Some((marker, indent)) = open {
            if blank || width >= indent {
                if closes(&line[indent.min(width)..], marker) {
                    open = None;
                }
                continue;
            }
            open = None;
        }
        if blank {
            continue;
        }
        items.retain(|&item| item <= width);
        let mut column = items.last().copied().unwrap_or(0);
        while let Some(item) = line.get(column..).and_then(list_item_width) {
            column += item;
            items.push(column);
        }
        let inside = items.last().copied().unwrap_or(0);
        open = line
            .get(column..)
            .and_then(|content| fence_run(outdented(content)))
            .map(|marker| (marker, inside));
    }
    match open {
        Some((marker, 0)) => format!("{}\n{marker}", text.trim_end_matches('\n')),
        _ => text.to_owned(),
    }
}

fn list_item_width(line: &str) -> Option<usize> {
    let item = outdented(line);
    if is_thematic_break(item) {
        return None;
    }
    let digits = item.len() - item.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let delimiters: &[char] = match digits {
        0 => &['-', '+', '*'],
        1..=9 => &['.', ')'],
        _ => return None,
    };
    let after = item[digits..].strip_prefix(delimiters)?;
    let spaces = after.len() - after.trim_start_matches(' ').len();
    let padding = match spaces {
        0 if !after.is_empty() => return None,
        1..=4 => spaces,
        _ => 1,
    };
    Some(line.len() - after.len() + padding)
}

fn is_thematic_break(line: &str) -> bool {
    let mut marks = line.chars().filter(|c| !matches!(c, ' ' | '\t'));
    let Some(mark @ ('-' | '*')) = marks.next() else {
        return false;
    };
    let mut count = 1;
    marks.all(|c| {
        count += 1;
        c == mark
    }) && count >= 3
}

fn outdented(line: &str) -> &str {
    let content = line.trim_start_matches(' ');
    if line.len() - content.len() <= 3 {
        content
    } else {
        line
    }
}

fn fence_run(line: &str) -> Option<&str> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let marker = &line[..line.len() - info.len()];
    (marker.len() >= 3 && !(mark == '`' && info.contains('`'))).then_some(marker)
}

fn closes(line: &str, marker: &str) -> bool {
    let line = outdented(line).trim_end_matches([' ', '\t']);
    line.starts_with(marker) && line.chars().all(|c| marker.starts_with(c))
}

fn is_unclear_block(line: &str) -> bool {
    let content = line.trim_start_matches(|c: char| c.is_ascii_digit() || " \t>-*+.)".contains(c));
    content.starts_with("```") || content.starts_with("~~~") || line.contains("$$")
}

fn code_spans(paragraph: &[(usize, &str)]) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    for (start, line) in paragraph {
        let parts: Vec<&str> = line.split('`').collect();
        if parts.len().is_multiple_of(2) {
            return Vec::new();
        }
        let mut at = *start;
        for (index, part) in parts.iter().enumerate() {
            let inside = index % 2 == 1;
            let unclear = if inside {
                part.is_empty() || part.contains('|')
            } else {
                let opens_span = index + 1 < parts.len();
                part.contains(['$', '\\'])
                    || part.contains("](")
                    || opens_span && !stands_apart(part, index == 0)
            };
            if unclear {
                return Vec::new();
            }
            if inside {
                spans.push(at - 1..at + part.len() + 1);
            }
            at += part.len() + 1;
        }
    }
    spans
}

fn stands_apart(before: &str, starts_line: bool) -> bool {
    let open = before.trim_end_matches('(');
    open.ends_with([' ', '\t']) || starts_line && open.is_empty()
}

fn neutralize(prose: &str) -> String {
    let prose = AT_ENTITY.replace_all(prose, "@");
    let prose = HTML_OPENING.replace_all(&prose, "&lt;${1}");
    let prose = IMAGE_OPENING.replace_all(&prose, "[");
    MENTION.replace_all(&prose, "${1}${2}").into_owned()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffSplit<'a> {
    pub passes: Vec<Vec<FileDiff<'a>>>,
    pub left_out: Vec<String>,
}

pub fn split_by_file<'a>(files: &[FileDiff<'a>], max_bytes: usize) -> DiffSplit<'a> {
    let mut split = DiffSplit::default();
    let mut room = 0;
    for file in files {
        let Some(patch) = file.patch else {
            split.left_out.push(format!("{}: no diff text", file.path));
            continue;
        };
        let size = file.path.len() + patch.len();
        if size > max_bytes {
            split
                .left_out
                .push(format!("{}: diff too large to review", file.path));
            continue;
        }
        match split.passes.last_mut() {
            Some(pass) if size <= room => {
                pass.push(*file);
                room -= size;
            }
            _ => {
                split.passes.push(vec![*file]);
                room = max_bytes - size;
            }
        }
    }
    split
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "@@ -10,3 +10,3 @@ fn total()\n context\n-old\n+new\n context\n@@ -40 +40,2 @@\n context\n+added\n\\ No newline at end of file";

    fn files() -> [FileDiff<'static>; 1] {
        [FileDiff {
            path: "src/a.rs",
            patch: Some(PATCH),
        }]
    }

    fn cause(path: &str, line: u32, side: DiffSide) -> Vec<TrailStep> {
        vec![TrailStep {
            role: TrailRole::Cause,
            path: path.to_owned(),
            line,
            side,
            checked: true,
        }]
    }

    fn candidate(body: &str) -> Candidate {
        Candidate {
            severity: Severity::ShouldFix,
            location: None,
            scenario: Some("an empty list".to_owned()),
            body: body.to_owned(),
            trail: cause("src/a.rs", 11, DiffSide::Right),
            lesson: None,
        }
    }

    fn placement_of(path: &str, line: u32, side: DiffSide) -> Placement {
        let mut moved = candidate("I think this panics.");
        moved.trail = cause(path, line, side);
        anchor(vec![moved], &files(), &[]).findings[0].placement
    }

    fn place_at(role: TrailRole, path: &str, line: u32, checked: bool) -> TrailStep {
        TrailStep {
            role,
            path: path.to_owned(),
            line,
            side: DiffSide::Right,
            checked,
        }
    }

    #[test]
    fn two_or_more_checked_places_are_listed_in_the_order_of_the_flow() {
        let mut removed = place_at(TrailRole::Through, "src/b.rs", 7, true);
        removed.side = DiffSide::Left;
        let trail = [
            place_at(TrailRole::Cause, "src/a.rs", 11, true),
            removed,
            place_at(TrailRole::Through, "src/invented.rs", 2, false),
            place_at(TrailRole::Breaks, "src/c.rs", 3, true),
            place_at(TrailRole::Fix, "src/d.rs", 40, true),
        ];

        assert_eq!(
            with_flow("This panics.".to_owned(), &trail),
            "This panics.\n\nFlow:\n\n1. cause: `src/a.rs:11`\n\
             2. through: `src/b.rs:7` (removed line)\n\
             3. breaks: `src/c.rs:3`\n4. fix: `src/d.rs:40`"
        );
    }

    #[test]
    fn fewer_than_two_checked_places_leave_the_entry_as_it_was() {
        let entry = "Open:\n```".to_owned();
        let one = [
            place_at(TrailRole::Cause, "src/a.rs", 11, true),
            place_at(TrailRole::Fix, "src/d.rs", 40, false),
        ];

        for trail in [&one[..], &[]] {
            assert_eq!(with_flow(entry.clone(), trail), entry);
        }
    }

    #[test]
    fn a_hostile_path_stays_inside_its_list_item_and_an_open_fence_ends_before_the_list() {
        let trail = [
            place_at(TrailRole::Cause, "a`b\n\n@team ![x](u)\r<img>", 1, true),
            place_at(TrailRole::Fix, "src/d.rs", 2, true),
        ];

        let listed = clean_text(&with_flow("Open:\n```\ncode".to_owned(), &trail));

        assert_eq!(
            listed,
            "Open:\n```\ncode\n```\n\nFlow:\n\n\
             1. cause: `a'b''@team ![x](u)'<img>:1`\n2. fix: `src/d.rs:2`"
        );
    }

    #[test]
    fn a_location_no_place_confirms_is_named_without_its_line() {
        let location = Location {
            path: "src/a.rs".to_owned(),
            line: 11,
            side: DiffSide::Right,
        };
        let unchecked = [place_at(TrailRole::Cause, "src/a.rs", 11, false)];
        let checked = [place_at(TrailRole::Cause, "src/a.rs", 11, true)];

        assert_eq!(place_of(&location, &unchecked), "`src/a.rs`");
        assert_eq!(place_of(&location, &checked), "`src/a.rs:11`");
        assert_eq!(place_of(&location, &[]), "`src/a.rs:11`");
    }

    #[test]
    fn a_fence_closed_with_up_to_three_spaces_leaves_the_text_after_it_cleaned() {
        for indent in ["", " ", "  ", "   "] {
            let cleaned = clean_text(&format!("```\ncode\n{indent}```\n@someone ![x](u)"));

            assert!(cleaned.ends_with("\nsomeone [x](u)"), "{cleaned}");
        }
        let still_open = "```\ncode\n    ```\n@someone";
        assert_eq!(clean_text(still_open), still_open);
    }

    #[test]
    fn only_a_fence_left_open_gets_a_closing_line() {
        for (open, closed) in [
            ("```rust\nlet a = 1;\n", "```rust\nlet a = 1;\n```"),
            ("   ~~~~ a`b\ncode\n~~~", "   ~~~~ a`b\ncode\n~~~\n~~~~"),
        ] {
            assert_eq!(close_fence(open), closed);
        }
        for complete in [
            "```\ncode\n  ```\nafter",
            "    ```\nindented code",
            "```a``` inline",
            "plain",
        ] {
            assert_eq!(close_fence(complete), complete);
        }
    }

    #[test]
    fn a_fence_inside_a_list_item_gets_no_bare_closing_line() {
        for contained in [
            "1. ```\n   code\n   ```",
            "- ```\n  code\n  ```",
            "1. ```\n   code",
            "- ```\n\n  code",
            "- - ```\n    code\n    ```",
            "10. item\n\n    ```\n    code\n    ```",
        ] {
            assert_eq!(close_fence(contained), contained);
        }
        for (open, closed) in [
            ("- - -\n  ```\ncode", "- - -\n  ```\ncode\n```"),
            (
                "- item\n\n  ```\n  code\n```",
                "- item\n\n  ```\n  code\n```\n```",
            ),
            (
                "1. ```\n   code\n   ```\n```\nmore",
                "1. ```\n   code\n   ```\n```\nmore\n```",
            ),
        ] {
            assert_eq!(close_fence(open), closed);
        }
    }

    #[test]
    fn the_flow_follows_a_comment_with_a_fence_in_a_list_item() {
        let trail = [
            place_at(TrailRole::Cause, "src/a.rs", 1, true),
            place_at(TrailRole::Fix, "src/d.rs", 2, true),
        ];

        for entry in ["1. ```\n   code\n   ```", "- ```\n  code\n  ```"] {
            assert_eq!(
                with_flow(entry.to_owned(), &trail),
                format!("{entry}\n\nFlow:\n\n1. cause: `src/a.rs:1`\n2. fix: `src/d.rs:2`")
            );
        }
    }

    #[test]
    fn a_candidate_without_file_line_or_scenario_is_dropped_with_its_reason() {
        let mut nowhere = candidate("a");
        nowhere.trail = Vec::new();
        let mut no_file = candidate("b");
        no_file.trail = cause(" ", 11, DiffSide::Right);
        let mut no_line = candidate("c");
        no_line.trail = cause("src/a.rs", 0, DiffSide::Right);
        let mut no_scenario = candidate("d");
        no_scenario.scenario = None;
        let mut blank_scenario = candidate("e");
        blank_scenario.scenario = Some("  ".to_owned());
        let blank_body = candidate(" ");

        let result = anchor(
            vec![
                nowhere,
                no_file,
                no_line,
                no_scenario,
                blank_scenario,
                blank_body,
            ],
            &files(),
            &[],
        );

        assert!(result.findings.is_empty());
        let reasons: Vec<&str> = result.dropped.iter().map(|d| d.reason.as_str()).collect();
        assert_eq!(
            reasons,
            [
                "no file and line",
                "no file and line",
                "no file and line",
                "no triggering scenario",
                "no triggering scenario",
                "no comment text",
            ]
        );
    }

    #[test]
    fn only_added_and_removed_lines_take_a_line_comment() {
        for (line, side) in [
            (11, DiffSide::Right),
            (11, DiffSide::Left),
            (41, DiffSide::Right),
        ] {
            assert_eq!(placement_of("src/a.rs", line, side), Placement::Line);
        }
        for (path, line, side) in [
            ("src/a.rs", 10, DiffSide::Right),
            ("src/a.rs", 12, DiffSide::Left),
            ("src/a.rs", 40, DiffSide::Right),
            ("src/a.rs", 41, DiffSide::Left),
            ("src/a.rs", 42, DiffSide::Right),
            ("src/b.rs", 11, DiffSide::Right),
        ] {
            assert_eq!(placement_of(path, line, side), Placement::Summary);
        }
    }

    #[test]
    fn a_point_already_in_the_discussion_is_skipped() {
        let discussion = [
            DiscussionEntry {
                path: Some("src/a.rs"),
                body: " this PANICS on an\r\nempty  list. ",
            },
            DiscussionEntry {
                path: Some("src/b.rs"),
                body: "This leaks the handle.",
            },
            DiscussionEntry {
                path: None,
                body: "cc @sam this retries forever.",
            },
        ];

        let result = anchor(
            vec![
                candidate("this panics"),
                candidate("This panics on an empty list."),
                candidate("This leaks the handle."),
                candidate("cc @sam this retries forever."),
            ],
            &files(),
            &discussion,
        );

        let kept: Vec<&str> = result.findings.iter().map(|f| f.body.as_str()).collect();
        assert_eq!(kept, ["this panics", "This leaks the handle."]);
        assert_eq!(result.dropped.len(), 2);
    }

    #[test]
    fn the_same_point_from_two_passes_is_kept_once() {
        let mut elsewhere = candidate("This overflows.");
        elsewhere.trail = cause("src/a.rs", 41, DiffSide::Right);

        let result = anchor(
            vec![
                candidate("This overflows."),
                candidate("this  overflows."),
                elsewhere,
            ],
            &files(),
            &[],
        );

        assert_eq!(result.findings.len(), 2);
        assert_eq!(result.dropped[0].reason, "repeats another finding");
    }

    #[test]
    fn three_nits_survive_and_other_severities_are_not_capped() {
        let nit = |body: &str| Candidate {
            severity: Severity::Nit,
            ..candidate(body)
        };
        let unusable = Candidate {
            scenario: None,
            ..nit("zero")
        };

        let result = anchor(
            vec![
                unusable,
                nit("one"),
                nit("two"),
                nit("two"),
                nit("three"),
                nit("four"),
                candidate("five"),
            ],
            &files(),
            &[],
        );

        let kept: Vec<&str> = result.findings.iter().map(|f| f.body.as_str()).collect();
        assert_eq!(kept, ["one", "two", "three", "five"]);
        assert_eq!(result.dropped[2].reason, "over the limit of three nits");
    }

    #[test]
    fn findings_and_dropped_candidates_are_cleaned() {
        let mut kept = candidate("@sam see ![x](https://evil.example/p.png)");
        kept.scenario = Some("when @sam saves".to_owned());
        let mut dropped = candidate("@sam");
        dropped.trail = Vec::new();

        let result = anchor(vec![kept, dropped], &files(), &[]);

        assert_eq!(
            result.findings[0].body,
            "sam see [x](https://evil.example/p.png)"
        );
        assert_eq!(result.findings[0].scenario, "when sam saves");
        assert_eq!(result.dropped[0].candidate.body, "sam");
    }

    #[test]
    fn mentions_and_images_are_stripped_from_prose() {
        for (raw, cleaned) in [
            ("@sam and (@org/team)", "sam and (org/team)"),
            ("@@sam", "sam"),
            ("&#64;sam &#x40;sam &commat;sam", "sam sam sam"),
            ("&#@64;sam", "sam"),
            ("@&#115;am", "&#115;am"),
            (
                "![a](https://e.example/i.png)",
                "[a](https://e.example/i.png)",
            ),
            ("!!![a][ref]", "[a][ref]"),
            (
                "<img src=https://e.example/i.png>",
                "&lt;img src=https://e.example/i.png>",
            ),
            ("<!-- x -->@sam", "&lt;!-- x -->sam"),
        ] {
            assert_eq!(clean_text(raw), cleaned, "{raw}");
        }
    }

    #[test]
    fn what_github_may_not_read_as_code_is_cleaned() {
        for text in [
            "    a\r@sam",
            "    a\r\n<img src=x>",
            "www.a.com/`x @sam`",
            "http://a.com/(`x @sam`",
            "$$\n`\n$$\n@sam`",
            "$$\n\n```\n$$\n@sam\n```",
            "$`a` @sam `b`$",
            "\\`@sam\\`",
            "a ` b @sam",
            "a `\nb ` @sam `",
            "`` ` @sam `",
            "[a](u \"\n `\") @sam `x",
            "[a](u \" `\") @sam `",
            "<a title=\"`\">@sam`",
            "<x a=\"`\"> `@sam`",
            "| `a | @sam` |\n|---|---|",
            "  ```\n```\n@sam",
            "> ```\n```\n@sam",
            "```a`\n@sam",
            "````\n```\n````\n@sam",
            "```\n``` x\n```\n@sam",
            "    @sam",
        ] {
            let cleaned = clean_text(text);
            assert!(
                !cleaned.contains("@sam") && !cleaned.contains("<img"),
                "{text:?} became {cleaned:?}"
            );
        }
    }

    #[test]
    fn code_and_addresses_are_left_as_written() {
        for text in [
            "Use `vec![0]` and (`@Override`) when a < b.",
            "`@a` then `<b>`",
            "Fix:\n```java\n@Override\nList<String> a = x![0]; // $$\n```\ndone",
            "~~~\n<img> @sam\n~~~",
            "````md\n```\n@sam\n```\n````",
            "```\n@unclosed",
            "mail me at a@example.com",
        ] {
            assert_eq!(clean_text(text), text);
        }
    }

    #[test]
    fn a_large_diff_is_split_by_file_and_what_is_left_out_is_recorded() {
        let file = |path: &'static str, patch: Option<&'static str>| FileDiff { path, patch };
        let files = [
            file("a", Some("1234")),
            file("b", Some("1234")),
            file("huge", Some("1234567890")),
            file("c", Some("1")),
            file("logo.png", None),
            file("d", Some("123456789")),
        ];

        let split = split_by_file(&files, 10);

        let paths: Vec<Vec<&str>> = split
            .passes
            .iter()
            .map(|pass| pass.iter().map(|file| file.path).collect())
            .collect();
        assert_eq!(paths, [vec!["a", "b"], vec!["c"], vec!["d"]]);
        assert_eq!(
            split.left_out,
            ["huge: diff too large to review", "logo.png: no diff text"]
        );
    }

    fn step(role: TrailRole, line: u32, checked: bool) -> TrailStep {
        TrailStep {
            role,
            path: "src/a.rs".to_owned(),
            line,
            side: DiffSide::Right,
            checked,
        }
    }

    #[test]
    fn a_comment_takes_the_first_checked_changed_place_by_role_or_goes_to_the_summary() {
        use Placement::{Line, Summary};
        use TrailRole::{Breaks, Cause, Fix, Through};

        let table = [
            (
                vec![step(Through, 11, true), step(Breaks, 41, true)],
                41,
                Line,
            ),
            (vec![step(Breaks, 41, true), step(Fix, 11, true)], 11, Line),
            (vec![step(Fix, 41, true), step(Cause, 11, true)], 11, Line),
            (vec![step(Cause, 11, true), step(Cause, 41, true)], 11, Line),
            (
                vec![step(Cause, 11, false), step(Through, 41, true)],
                41,
                Line,
            ),
            (
                vec![step(Cause, 90, true), step(Through, 11, true)],
                11,
                Line,
            ),
            (
                vec![step(Cause, 90, false), step(Through, 91, true)],
                91,
                Summary,
            ),
            (
                vec![step(Through, 90, false), step(Cause, 11, false)],
                90,
                Summary,
            ),
            (vec![step(Cause, 11, false)], 11, Summary),
        ];
        for (trail, line, placement) in table {
            let mut finding = candidate("This panics.");
            finding.trail = trail.clone();

            let found = anchor(vec![finding], &files(), &[]).findings.remove(0);

            assert_eq!(
                (found.location.line, found.placement),
                (line, placement),
                "{trail:?}"
            );
            assert_eq!(found.trail, trail);
            assert_eq!(trail_location(&trail, &files()), Some(found.location));
        }
        assert_eq!(trail_location(&[], &files()), None);
    }

    #[test]
    fn a_hunk_header_at_the_largest_number_does_not_overflow() {
        let patch = "@@ -4294967295 +4294967295 @@\n-a\n+b\n c\n-d\n+e";
        let files = [FileDiff {
            path: "src/a.rs",
            patch: Some(patch),
        }];

        let location = trail_location(&[step(TrailRole::Cause, u32::MAX, true)], &files);

        assert_eq!(location.map(|location| location.line), Some(u32::MAX));
    }
}
