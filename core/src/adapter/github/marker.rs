const AI_LINE: &str = "_This review was written by an AI._";
const MARKER_START: &str = "<!-- pr-reviewer head=";
const MARKER_END: &str = " -->";

pub fn signed_body(summary: &str, head: &str) -> String {
    let footer = format!("{MARKER_START}{head}{MARKER_END}\n{AI_LINE}");
    match summary.trim_end() {
        "" => footer,
        text => format!("{text}\n\n{footer}"),
    }
}

pub fn head_of(body: &str) -> Option<String> {
    let mut lines = body
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    if lines.next()? != AI_LINE {
        return None;
    }
    let head = lines
        .next()?
        .strip_prefix(MARKER_START)?
        .strip_suffix(MARKER_END)?;
    Some(head.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_body_ends_with_the_ai_line_and_gives_back_its_head() {
        let body = signed_body("Looks risky.\n", "abc123");

        assert!(body.starts_with("Looks risky.\n\n"));
        assert!(body.ends_with(AI_LINE));
        assert_eq!(head_of(&body), Some("abc123".to_owned()));
        assert_eq!(
            head_of(&body.replace('\n', "\r\n")),
            Some("abc123".to_owned())
        );
    }

    #[test]
    fn a_marker_quoted_inside_a_review_does_not_count() {
        let quoted = format!("{}\nbut I disagree", signed_body("x", "abc123"));
        let unsigned = format!("{MARKER_START}abc123{MARKER_END}");

        assert_eq!(head_of(&quoted), None);
        assert_eq!(head_of(&unsigned), None);
        assert_eq!(
            head_of(&signed_body(&unsigned, "def456")),
            Some("def456".to_owned())
        );
    }
}
