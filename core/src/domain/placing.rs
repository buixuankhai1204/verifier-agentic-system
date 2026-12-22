use crate::domain::anchoring::hunk_start;

pub const REACH: u32 = 50;
const DISTINCTIVE: usize = 4;

#[derive(Clone, Copy)]
enum Row<'a> {
    Removed(u32, &'a str),
    Added(u32, &'a str),
    Context(u32, &'a str),
    Unnumbered(&'a str),
}

fn rows(patch: &str) -> impl Iterator<Item = Row<'_>> {
    let mut next = None;
    patch.lines().map(move |line| {
        if line.starts_with("@@") {
            next = hunk_start(line);
            return Row::Unnumbered(line);
        }
        let Some((old, new)) = next.as_mut() else {
            return Row::Unnumbered(line);
        };
        let mut rest = line.chars();
        let sign = rest.next();
        let text = rest.as_str();
        match sign {
            Some('\\') => Row::Unnumbered(line),
            Some('-') => Row::Removed(advance(old), text),
            Some('+') => Row::Added(advance(new), text),
            _ => {
                advance(old);
                Row::Context(advance(new), text)
            }
        }
    })
}

fn advance(number: &mut u32) -> u32 {
    let current = *number;
    *number = current.saturating_add(1);
    current
}

pub fn number_patch(patch: &str) -> String {
    let numbered: Vec<String> = rows(patch)
        .map(|row| match row {
            Row::Removed(line, text) => format!("L{line} - {text}"),
            Row::Added(line, text) => format!("R{line} + {text}"),
            Row::Context(line, text) => format!("R{line}   {text}"),
            Row::Unnumbered(text) => text.to_owned(),
        })
        .collect();
    numbered.join("\n")
}

pub fn removed_lines(patch: &str) -> impl Iterator<Item = (u32, &str)> {
    rows(patch).filter_map(|row| match row {
        Row::Removed(line, text) => Some((line, text)),
        _ => None,
    })
}

pub fn locate<'a>(
    quote: &str,
    claimed: u32,
    lines: impl IntoIterator<Item = (u32, &'a str)>,
) -> Option<u32> {
    let quote = without_prefix(quote.trim_start()).trim();
    if quote.is_empty() {
        return None;
    }
    let letters_and_digits = quote.chars().filter(|c| c.is_alphanumeric()).count();
    let reach = if letters_and_digits < DISTINCTIVE {
        0
    } else {
        REACH
    };
    lines
        .into_iter()
        .filter(|(line, text)| line.abs_diff(claimed) <= reach && text.trim() == quote)
        .map(|(line, _)| line)
        .min_by_key(|line| (line.abs_diff(claimed), *line))
}

fn without_prefix(quote: &str) -> &str {
    numbered_text(quote, 'L', &[" - "])
        .or_else(|| numbered_text(quote, 'R', &[" + ", "   "]))
        .unwrap_or(quote)
}

fn numbered_text<'a>(quote: &'a str, side: char, signs: &[&str]) -> Option<&'a str> {
    let numbered = quote.strip_prefix(side)?;
    let after_number = numbered.trim_start_matches(|c: char| c.is_ascii_digit());
    if after_number.len() == numbered.len() {
        return None;
    }
    signs
        .iter()
        .find_map(|sign| after_number.strip_prefix(sign))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "@@ -10,4 +10,4 @@ fn total()\n context\n-old\n--- dashes\n+new\n+++i;\n\n@@ -40 +52,2 @@\n-gone\n+added\n+more\n\\ No newline at end of file";

    fn found(quote: &str, claimed: u32, lines: &[(u32, &str)]) -> Option<u32> {
        locate(quote, claimed, lines.iter().copied())
    }

    #[test]
    fn every_diff_line_of_every_hunk_gets_its_side_and_number() {
        assert_eq!(
            number_patch(PATCH),
            "@@ -10,4 +10,4 @@ fn total()\nR10   context\nL11 - old\nL12 - -- dashes\nR11 + new\nR12 + ++i;\nR13   \n@@ -40 +52,2 @@\nL40 - gone\nR52 + added\nR53 + more\n\\ No newline at end of file"
        );
    }

    #[test]
    fn lines_outside_a_readable_hunk_are_left_unnumbered() {
        let patch = "preamble\n@@ broken @@\n+a";
        assert_eq!(number_patch(patch), patch);
    }

    #[test]
    fn a_hunk_header_at_the_largest_number_stays_there() {
        let patch = "@@ -4294967295 +4294967295 @@\n-a\n+b\n c\n-d\n+e";
        assert_eq!(
            number_patch(patch),
            "@@ -4294967295 +4294967295 @@\nL4294967295 - a\nR4294967295 + b\nR4294967295   c\nL4294967295 - d\nR4294967295 + e"
        );
    }

    #[test]
    fn removed_lines_carry_their_old_numbers() {
        let removed: Vec<_> = removed_lines(PATCH).collect();
        assert_eq!(removed, [(11, "old"), (12, "-- dashes"), (40, "gone")]);
    }

    #[test]
    fn the_claimed_line_wins_over_an_identical_earlier_one() {
        let lines = [(9, "total()"), (10, "total()")];
        assert_eq!(found("total()", 10, &lines), Some(10));
    }

    #[test]
    fn a_wrong_number_moves_to_the_nearest_match_and_the_earlier_on_a_tie() {
        let lines = [(20, "total()"), (27, "total()")];
        assert_eq!(found("total()", 25, &lines), Some(27));
        let tied = [(28, "total()"), (22, "total()")];
        assert_eq!(found("total()", 25, &tied), Some(22));
    }

    #[test]
    fn a_match_is_taken_up_to_fifty_lines_away_and_no_further() {
        let lines = [(100, "total()")];
        for claimed in [50, 150] {
            assert_eq!(found("total()", claimed, &lines), Some(100), "{claimed}");
        }
        for claimed in [49, 151] {
            assert_eq!(found("total()", claimed, &lines), None, "{claimed}");
        }
    }

    #[test]
    fn a_text_that_is_nowhere_is_not_found() {
        assert_eq!(found("total()", 1, &[(1, "total(x)")]), None);
    }

    #[test]
    fn a_blank_quote_never_matches() {
        for quote in ["", "  \t", "R1   ", "R1 + "] {
            assert_eq!(found(quote, 1, &[(1, "")]), None, "{quote:?}");
        }
    }

    #[test]
    fn a_quote_with_under_four_letters_or_digits_matches_only_where_claimed() {
        for quote in ["}", "});", "abc", "R7 + end"] {
            let text = without_prefix(quote);
            assert_eq!(found(quote, 5, &[(5, text)]), Some(5), "{quote}");
            assert_eq!(found(quote, 5, &[(6, text)]), None, "{quote}");
        }
        assert_eq!(found("abcd", 5, &[(6, "abcd")]), Some(6));
    }

    #[test]
    fn a_numbering_prefix_in_a_quote_is_ignored() {
        for quote in ["L12 - total()", "R13 + total()", "  R14   total()"] {
            assert_eq!(found(quote, 3, &[(3, "total()")]), Some(3), "{quote}");
        }
    }

    #[test]
    fn text_that_only_resembles_a_prefix_is_kept() {
        for quote in ["R + total()", "L12 + total()", "Rate + total()"] {
            assert_eq!(found(quote, 3, &[(3, quote)]), Some(3), "{quote}");
        }
    }

    #[test]
    fn surrounding_whitespace_is_ignored_on_both_sides() {
        assert_eq!(found("\t total()  ", 3, &[(3, "    total()\r")]), Some(3));
    }
}
