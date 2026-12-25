//! Comment detection, used by the "no comment added" rule.
//!
//! An opener counts only where the language really starts a comment: not
//! inside a string literal, so a URL or a colour code is not a comment, and
//! not inside a shell expansion, where `#` is a length or a prefix strip.
//! A glued opener (`;//`, `;--`) still counts, because trimming a line
//! before looking for one would let a comment hide behind a statement.

use crate::rules::Source;

#[derive(Clone, Copy)]
enum Family {
    Rust,
    Tla,
    Cfg,
    Lean,
    Sql,
    Sh,
    Toml,
}

fn family(extension: &str) -> Option<Family> {
    match extension {
        "rs" => Some(Family::Rust),
        "tla" => Some(Family::Tla),
        "cfg" => Some(Family::Cfg),
        "lean" => Some(Family::Lean),
        "sql" => Some(Family::Sql),
        "sh" => Some(Family::Sh),
        "toml" => Some(Family::Toml),
        _ => None,
    }
}

/// The line with every string literal blanked out, so an opener that appears
/// only inside quotes cannot be mistaken for a comment. Blanking keeps the
/// line's length, so a boundary test still looks at the real neighbours.
fn mask(line: &str, family: Family) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = chars.clone();
    let at_char = |i: usize| chars.get(i).copied();
    let blank = |out: &mut Vec<char>, i: usize| {
        if let Some(cell) = out.get_mut(i) {
            *cell = ' ';
        }
    };
    let mut at = 0;
    while at < chars.len() {
        if matches!(family, Family::Rust) {
            if let Some(end) = raw_string(&chars, at) {
                let stop = end.min(chars.len());
                for i in at..stop {
                    blank(&mut out, i);
                }
                at = stop;
                continue;
            }
        }
        let Some(quote) = at_char(at) else { break };
        let quoted = match quote {
            '"' => true,
            '\'' => matches!(
                family,
                Family::Sh | Family::Toml | Family::Sql | Family::Rust
            ),
            _ => false,
        };
        if !quoted {
            at += 1;
            continue;
        }
        // In Rust an apostrophe is usually a lifetime, not a literal.
        if quote == '\'' && matches!(family, Family::Rust) && !char_literal(&chars, at) {
            at += 1;
            continue;
        }
        let escapes = quote == '"' || matches!(family, Family::Rust);
        blank(&mut out, at);
        let mut to = at + 1;
        let mut closed = false;
        while to < chars.len() {
            let Some(c) = at_char(to) else { break };
            if escapes && c == '\\' {
                blank(&mut out, to);
                blank(&mut out, to + 1);
                to += 2;
                continue;
            }
            blank(&mut out, to);
            to += 1;
            if c == quote {
                closed = true;
                break;
            }
        }
        at = if closed { to } else { chars.len() };
    }
    out.into_iter().collect()
}

/// End of a Rust raw string literal starting at `at`, if one does. The hash
/// count after `r` decides how many hashes close it, so `r#"a"#` is one
/// literal and a brace or a slash inside it is not code.
fn raw_string(chars: &[char], at: usize) -> Option<usize> {
    let start = match chars.get(at) {
        Some('r') => at,
        Some('b' | 'c') if chars.get(at + 1) == Some(&'r') => at + 1,
        _ => return None,
    };
    if let Some(before) = chars.get(at.wrapping_sub(1)) {
        if at > 0 && (before.is_alphanumeric() || *before == '_') {
            return None;
        }
    }
    let mut i = start + 1;
    let mut hashes = 0usize;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    i += 1;
    while i < chars.len() {
        if chars.get(i) == Some(&'"') {
            let mut seen = 0usize;
            while chars.get(i + 1 + seen) == Some(&'#') {
                seen += 1;
            }
            if seen >= hashes {
                return Some(i + 1 + hashes);
            }
        }
        i += 1;
    }
    Some(chars.len())
}

fn char_literal(chars: &[char], at: usize) -> bool {
    match chars.get(at + 1) {
        Some('\\') => chars.get(at + 2).is_some_and(|c| *c != '\n'),
        Some(first) if *first != '\n' && *first != '\'' => chars.get(at + 2) == Some(&'\''),
        _ => false,
    }
}

/// The opener of the first comment on an already masked line.
fn opener(masked: &str, family: Family) -> Option<&'static str> {
    let any =
        |openers: &[&'static str]| openers.iter().find(|open| masked.contains(*open)).copied();
    match family {
        Family::Rust => any(&["//", "/*"]),
        Family::Sql => any(&["--", "/*"]),
        Family::Tla => any(&["\\*", "(*"]),
        Family::Cfg => any(&["\\*"]),
        Family::Lean => any(&["--", "/-"]),
        Family::Toml => any(&["#"]),
        // `#` starts a shell comment only at the start of a word, so
        // `${#arr[@]}`, `$#` and `16#ff` are arithmetic, not comments.
        Family::Sh => masked
            .char_indices()
            .find(|(at, c)| {
                *c == '#'
                    && masked
                        .get(..*at)
                        .and_then(|before| before.chars().next_back())
                        .is_none_or(|before| {
                            before.is_whitespace() || matches!(before, ';' | '|' | '&' | '(')
                        })
            })
            .map(|_| "#"),
    }
}

/// Added lines that open a comment in the syntax of their own language.
pub fn comments(added: &[Source]) -> Vec<String> {
    added
        .iter()
        .flat_map(|source| {
            let extension = source.path.rsplit('.').next().unwrap_or_default();
            let Some(family) = family(extension) else {
                return Vec::new();
            };
            source
                .text
                .lines()
                .filter_map(move |line| {
                    opener(&mask(line, family), family)
                        .map(|_| format!("{}: comment `{}`", source.path, line.trim_end()))
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(path: &str, text: &str) -> usize {
        comments(&[Source {
            path: path.to_owned(),
            text: text.to_owned(),
        }])
        .len()
    }

    #[test]
    fn every_language_opens_a_comment_where_it_should() {
        assert_eq!(count("a.rs", "//! doc\nlet x = 1;"), 1);
        assert_eq!(count("A.tla", "Init == x = 0 \\* start\n(* block *)"), 2);
        assert_eq!(count("Model.lean", "-- note\nsafety [a] x = y"), 1);
        assert_eq!(count("q.sql", "select 1; -- why"), 1);
        assert_eq!(count("run.sh", "set -euo pipefail # why"), 1);
        assert_eq!(count("Cargo.toml", "[package] # why"), 1);
        assert_eq!(count("M.cfg", "SPECIFICATION Spec\n\\* why"), 1);
        assert_eq!(count("w.tsv", "# header"), 0);
    }

    #[test]
    fn a_glued_opener_is_still_a_comment() {
        for (path, text) in [
            ("a.rs", "let x = 1;// why"),
            ("a.rs", "let x = 1;/* why */"),
            ("a.rs", "let x = 1;//! why"),
            ("a.rs", "fn f() -> u8 { 1 }/* why"),
            ("A.tla", "Init == x = 0\\* why"),
            ("A.tla", "Init == x = 0(* why *)"),
            ("M.cfg", "SPECIFICATION Spec\\* why"),
            ("Model.lean", "def x := 1-- why"),
            ("Model.lean", "def x := 1/- why -/"),
            ("q.sql", "select 1;-- why"),
            ("run.sh", "set -eu;# why"),
            ("Cargo.toml", "[package]# why"),
        ] {
            assert_eq!(count(path, text), 1, "missed `{text}` in {path}");
        }
    }

    #[test]
    fn a_hash_in_a_string_or_an_expansion_is_not_a_comment() {
        for (path, text) in [
            ("run.sh", "count=${#services[@]}"),
            ("run.sh", "if [[ $# -ne 2 ]]; then exit 1; fi"),
            ("run.sh", "name=${table#*_}"),
            ("run.sh", "trimmed=${1##*_}"),
            ("run.sh", "sku=$((16#ff))"),
            ("run.sh", "printf '%s#%s' \"$a\" \"$b\""),
            ("Cargo.toml", "colour = \"#2463A6\""),
            ("Cargo.toml", "literal = 'a # b'"),
            ("a.rs", "let url = \"https://example.com\";"),
            ("a.rs", "let doc = \"has // and /* inside\";"),
            ("a.rs", "let tick = '#';"),
            ("a.rs", "fn f<'a>(s: &'a str) -> &'a str { s }"),
            ("a.rs", "const SEP: char = '/';"),
            ("a.rs", "let raw = r#\"{\"a\":\"s3://bucket\"}\"#;"),
            ("a.rs", "let raw = r\"has // inside\";"),
            ("a.rs", "let raw = br#\"// not a comment\"#;"),
            ("a.rs", "let raw = r##\"a #// b\"##;"),
            ("Model.lean", "def note : String := \"a -- b\""),
            ("Model.lean", "def arrow : String := \"a /- b\""),
            ("A.tla", "Msg == \"a \\\\* b\""),
            ("A.tla", "Msg == \"(* not a comment *)\""),
        ] {
            assert_eq!(count(path, text), 0, "flagged `{text}` in {path}");
        }
    }

    #[test]
    fn a_comment_after_a_string_literal_is_still_found() {
        assert_eq!(count("a.rs", "let url = \"https://x\"; // why"), 1);
        assert_eq!(count("run.sh", "echo \"# not a comment\" # this is"), 1);
        assert_eq!(count("Cargo.toml", "colour = \"#2463A6\" # why"), 1);
    }
}
