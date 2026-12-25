//! Pure source rules: no trusted shortcuts, a pure core, traced requirements.

use std::collections::BTreeSet;

pub struct Source {
    pub path: String,
    pub text: String,
}

/// Rust source with comments and string literals removed, so a rule can
/// judge what the code does rather than what a comment or a printed
/// string claims it does. Char and byte literals survive as placeholders.
pub fn code_only(text: &str) -> String {
    strip(text, false)
}

/// Rust source with only comments removed: string literals survive, so
/// `#[path = "..."]` attributes stay readable.
pub fn strip_comments(text: &str) -> String {
    strip(text, true)
}

fn strip(text: &str, keep_strings: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                chars.next();
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut depth = 1;
                while depth > 0 {
                    if let Some(c) = chars.next() {
                        if c == '\n' {
                            out.push('\n');
                        } else if c == '/' && chars.peek() == Some(&'*') {
                            chars.next();
                            depth += 1;
                        } else if c == '*' && chars.peek() == Some(&'/') {
                            chars.next();
                            depth -= 1;
                        }
                    } else {
                        break;
                    }
                }
            }
            '"' if !keep_strings => {
                out.push('"');
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == '"' || c == '\n' {
                        if c == '\n' {
                            out.push('\n');
                        } else {
                            out.push('"');
                        }
                        break;
                    }
                }
            }
            '\'' => {
                let mut rest = chars.clone();
                let literal = match rest.next() {
                    Some('\\') => rest.next().is_some_and(|c| c != '\n'),
                    Some(first) if first != '\n' && first != '\'' => rest.next() == Some('\''),
                    _ => false,
                };
                if literal {
                    while let Some(c) = chars.next() {
                        if c == '\\' {
                            chars.next();
                        } else if c == '\'' {
                            break;
                        }
                    }
                } else {
                    out.push('\'');
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Harnesses with no `kani::cover` below their last assumption, made directly or
/// by a helper. A cover above it is reached even when the assumption is impossible.
pub fn uncovered(text: &str) -> Vec<String> {
    let assuming = assuming(text);
    text.split("#[kani::proof]")
        .skip(1)
        .filter_map(|rest| {
            let body = rest.split("\n}").next().unwrap_or(rest);
            let last = assuming.iter().filter_map(|call| body.rfind(call)).max();
            let covered = body
                .rfind("kani::cover")
                .is_some_and(|cover| last.is_none_or(|assume| assume < cover));
            (!covered).then(|| function(body).unwrap_or("a harness").to_owned())
        })
        .collect()
}

/// Calls that assume something: `kani::assume` and every function that reaches it.
fn assuming(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::from(["kani::assume".to_owned()]);
    loop {
        let more: BTreeSet<String> = text
            .split("fn ")
            .skip(1)
            .filter(|item| {
                let body = item.split_once('{').map_or("", |(_, body)| body);
                found.iter().any(|call| body.contains(call))
            })
            .filter_map(|item| item.split(['(', '<']).next())
            .map(|name| format!("{name}("))
            .filter(|call| !found.contains(call))
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

fn function(text: &str) -> Option<&str> {
    text.split_once("fn ")?
        .1
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
}

/// Guards that Flux is not shown both accepting and rejecting.
pub fn untried(guards: &str, checks: &str) -> Vec<String> {
    let (rejected, accepted): (Vec<&str>, Vec<&str>) = checks
        .split("\n}")
        .partition(|item| item.contains("should_fail"));
    guards
        .split("\npub fn ")
        .skip(1)
        .filter_map(|item| item.split(['(', '<']).next())
        .filter(|name| {
            let call = format!("guards::{name}(");
            let used = |items: &[&str]| items.iter().any(|item| item.contains(&call));
            !(used(&rejected) && used(&accepted))
        })
        .map(str::to_owned)
        .collect()
}

/// Each marker lets a tool report success without proving anything.
const SHORTCUTS: [(&str, &[&str]); 5] = [
    (
        "rs",
        &[
            "assume(",
            "admit(",
            "assume_specification",
            "external_body",
            "external_fn_specification",
            "verifier::external",
            "verifier(external",
            "#[verus_verify(external",
            "verifier::truncate",
            "exec_allows_no_decreases_clause",
            "flux_rs::trusted",
            "flux::trusted",
            "flux_rs::ignore",
            "flux::ignore",
            "#[trusted",
            "kani::stub",
            "stub_verified",
            "should_panic",
            "#[ignore",
            "todo!(",
            "unimplemented!(",
            "unsafe {",
            "unsafe fn",
            "unsafe impl",
            "mutants::skip",
        ],
    ),
    (
        "lean",
        &[
            "sorry",
            "admit",
            "axiom ",
            "native_decide",
            "smt.trust true",
            "violationIsError false",
            "deferVCGeneration true",
            "unsafe ",
            "implemented_by",
            "assumption [",
        ],
    ),
    ("tla", &["AXIOM", "OMITTED"]),
    ("cfg", &["CONSTRAINT", "VIEW", "SYMMETRY"]),
    ("toml", &["cap-lints"]),
];

/// Source without whitespace, with the line each character came from, so that
/// `assume (x)` or a call split over lines cannot hide from a marker.
fn compact(text: &str) -> (String, Vec<usize>) {
    text.lines()
        .enumerate()
        .flat_map(|(index, line)| {
            line.chars()
                .filter(|c| !c.is_whitespace())
                .map(move |c| (c, index + 1))
        })
        .flat_map(|(c, line)| {
            std::iter::repeat_n(line, c.len_utf8())
                .enumerate()
                .map(move |(n, l)| ((n == 0).then_some(c), l))
        })
        .fold(
            (String::new(), Vec::new()),
            |(mut code, mut lines), (c, line)| {
                code.extend(c);
                lines.push(line);
                (code, lines)
            },
        )
}

pub fn shortcuts(sources: &[Source]) -> Vec<String> {
    sources
        .iter()
        .flat_map(|source| {
            let extension = source.path.rsplit('.').next().unwrap_or_default();
            let markers = SHORTCUTS
                .iter()
                .find(|(e, _)| *e == extension)
                .map_or(&[][..], |(_, m)| m);
            let (code, lines) = compact(&source.text);
            markers
                .iter()
                .flat_map(|marker| {
                    let bare: String = marker.split_whitespace().collect();
                    code.match_indices(&bare)
                        .filter(|(at, _)| !permitted(&source.path, code.get(..*at), marker))
                        .filter_map(|(at, _)| lines.get(at))
                        .map(|line| format!("{}:{line}: `{marker}`", source.path))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Kani inputs need assumptions. The Kani gate demands covers to prove they are possible.
fn permitted(path: &str, before: Option<&str>, marker: &str) -> bool {
    marker == "assume("
        && (path.ends_with("core/src/proofs.rs") || path.contains("-kani/"))
        && before.is_some_and(|code| code.ends_with("kani::"))
}

/// The core may name `core` and `alloc`, never `std`: that is where I/O, clocks and
/// threads live, however the import is written.
const IMPURE: [&str; 6] = [
    "std",
    "include",
    "include_str",
    "include_bytes",
    "path",
    "static",
];

pub fn impurities(core: &[Source]) -> Vec<String> {
    core.iter()
        .flat_map(|source| {
            source
                .text
                .lines()
                .enumerate()
                .flat_map(move |(index, line)| {
                    let code = line.split("//").next().unwrap_or_default();
                    let words = code.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '\'');
                    words
                        .filter(|word| IMPURE.contains(word) || PRINTS.contains(word))
                        .map(move |word| {
                            format!("{}:{}: `{word}` in the pure core", source.path, index + 1)
                        })
                        .collect::<Vec<_>>()
                })
        })
        .collect()
}

const PRINTS: [&str; 5] = ["println", "eprintln", "print", "eprint", "dbg"];

/// Added comment lines, by the comment syntax of each language.
pub fn comments(added: &[Source]) -> Vec<String> {
    const SYNTAX: [(&str, &[&str]); 5] = [
        ("rs", &["//", "/*"]),
        ("tla", &["\\*", "(*"]),
        ("lean", &["--", "/-"]),
        ("sql", &["--", "/*"]),
        ("sh", &["# "]),
    ];
    added
        .iter()
        .flat_map(|source| {
            let extension = source.path.rsplit('.').next().unwrap_or_default();
            let openers = SYNTAX
                .iter()
                .find(|(e, _)| *e == extension)
                .map_or(&[][..], |(_, o)| o);
            source.text.lines().filter_map(move |line| {
                let code = line.trim_start();
                let found = openers
                    .iter()
                    .any(|open| code.starts_with(open) || code.contains(&format!(" {open} ")));
                found.then(|| format!("{}: comment `{}`", source.path, code.trim_end()))
            })
        })
        .collect()
}

/// Lints may be switched off in the core only for arithmetic that a prover covers:
/// one `clippy::arithmetic_side_effects` in lib.rs, on `mod guards`.
pub fn silenced_lints(core: &[Source]) -> Vec<String> {
    const SILENCERS: [&str; 5] = [
        "clippy::",
        "allow(warnings",
        "allow(unused",
        "allow(dead_code",
        "expect(",
    ];
    core.iter()
        .flat_map(|source| {
            let on_guards = source.path.ends_with("core/src/lib.rs")
                && source
                    .text
                    .split_once("clippy::arithmetic_side_effects")
                    .and_then(|(_, after)| after.split_once("mod "))
                    .is_some_and(|(_, name)| name.starts_with("guards;"));
            let mut allowance = usize::from(on_guards);
            source
                .text
                .lines()
                .enumerate()
                .filter_map(move |(index, line)| {
                    let covered = allowance > 0
                        && line.trim().trim_end_matches(',') == "clippy::arithmetic_side_effects";
                    if covered {
                        allowance = 0;
                    }
                    let silenced = SILENCERS.iter().any(|word| line.contains(word));
                    (silenced && !covered)
                        .then(|| format!("{}:{}: a lint is switched off", source.path, index + 1))
                })
        })
        .collect()
}

/// The core keeps the workspace lints, and a slice never tunes the tools that judge it.
pub fn loosened(manifest: &str, files: &[Source]) -> Vec<String> {
    let inherits = manifest.split_once("[lints]").is_some_and(|(_, rest)| {
        rest.lines().map(str::trim).find(|l| !l.is_empty()) == Some("workspace = true")
    });
    let missing =
        (!inherits).then(|| "core/Cargo.toml must set `[lints] workspace = true`".to_owned());
    let tuned = files
        .iter()
        .filter(|f| {
            ["clippy.toml", "mutants.toml", "rustfmt.toml"]
                .iter()
                .any(|n| f.path.ends_with(n))
        })
        .map(|f| format!("{}: a slice may not configure its own checks", f.path));
    missing.into_iter().chain(tuned).collect()
}

/// The pure core may depend on Verus's library and nothing else.
pub fn core_dependencies(manifest: &str) -> Vec<String> {
    let mut in_dependencies = false;
    manifest
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('[') {
                in_dependencies = line.contains("dependencies");
                return (in_dependencies && line != "[dependencies]").then(|| line.to_owned());
            }
            let name = line.split(['=', '.']).next().unwrap_or_default().trim();
            (in_dependencies && !name.is_empty() && !name.starts_with('#') && name != "vstd")
                .then(|| name.to_owned())
        })
        .collect()
}

/// Requirement ids declared as `- R1. ...`.
pub fn requirements(slice: &str) -> Result<BTreeSet<u32>, String> {
    let ids: Vec<u32> = slice
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix("- R")?
                .split_once('.')?
                .0
                .parse()
                .ok()
        })
        .collect();
    let set: BTreeSet<u32> = ids.iter().copied().collect();
    let last = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    if ids.is_empty() || set.len() != ids.len() || set.last() != Some(&last) {
        return Err(
            "slice.md needs unique requirements numbered R1, R2, ... with no gaps".to_owned(),
        );
    }
    Ok(set)
}

/// Ids mentioned in text, expanding ranges such as `R2 to R5`.
pub fn mentioned(text: &str) -> BTreeSet<u32> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let id = |w: &str| w.strip_prefix('R').and_then(|n| n.parse::<u32>().ok());
    let single = words.iter().filter_map(|w| id(w));
    let ranges = words.windows(3).filter_map(|w| match w {
        [from, "to", until] => Some(id(from)?..=id(until)?),
        _ => None,
    });
    single.chain(ranges.flatten().take(1_000)).collect()
}

/// Every requirement needs a model property and an executable check, and
/// the check must show both sides: an accepting example and a refusing
/// one. An id mentioned beside only refusals does not trace a requirement
/// that says money moves; a spec and a test can both be hollow and agree
/// with each other while never exercising the move.
pub fn untraced(wanted: &BTreeSet<u32>, model: &str, checks: &str) -> Vec<String> {
    let (model_seen, check_seen) = (mentioned(model), mentioned(checks));
    // Each block runs from a `/// R` header to the next header of either
    // kind, so a refusal-only test cannot borrow the assertions of the
    // next test.
    let mut check_blocks = Vec::new();
    let mut current = String::new();
    for line in checks.lines() {
        if (line.starts_with("/// ") || line.starts_with("//! ")) && !current.is_empty() {
            check_blocks.push(std::mem::take(&mut current));
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.is_empty() {
        check_blocks.push(current);
    }
    let has_pair = |id: u32| {
        check_blocks
            .iter()
            .any(|block| mentioned(block).contains(&id) && has_both_sides(block))
    };
    wanted
        .iter()
        .flat_map(|id| {
            let missing = |seen: &BTreeSet<u32>, place: &str| {
                (!seen.contains(id)).then(|| format!("R{id} is not covered by {place}"))
            };
            let mut problems: Vec<String> = [
                missing(&model_seen, "the TLA+ or Veil model"),
                missing(&check_seen, "a Rust test or proof"),
            ]
            .into_iter()
            .flatten()
            .collect();
            if check_seen.contains(id) && !has_pair(*id) {
                problems.push(format!(
                    "R{id} has no accepting and refusing example in a Rust test or proof"
                ));
            }
            problems
        })
        .collect()
}

/// A check shows both sides of a requirement: at least two assertions or
/// `kani::cover!`s, and when it names outcomes, at least two distinct
/// ones. A single refusal assertion, however well placed, is a hollow
/// trace for a requirement that says money moves.
///
/// An outcome only counts when it is asserted against something that was
/// not itself written as an outcome literal: a call, or a name bound from
/// one. Naming two outcomes through locals bound to literals exercises
/// nothing, however assertively they are compared.
fn has_both_sides(block: &str) -> bool {
    let assertions: usize = ["assert!", "assert_eq!", "assert_ne!", "kani::cover!"]
        .iter()
        .map(|marker| block.matches(marker).count())
        .sum();
    if assertions < 2 || block.contains("kani::cover!") {
        return assertions >= 2;
    }
    // Names bound directly to an outcome literal, e.g.
    // `let expected = Outcome::Applied`.
    let mut literal: Vec<&str> = Vec::new();
    for line in block.lines() {
        let Some(rest) = line.trim().strip_prefix("let ") else {
            continue;
        };
        let Some((name, rhs)) = rest.split_once(" = ") else {
            continue;
        };
        if rhs.trim_start().starts_with("Outcome::") {
            literal.push(name.split(':').next().unwrap_or(name).trim());
        }
    }
    let mut distinct = std::collections::BTreeSet::new();
    for line in block.lines() {
        if !line.contains("assert_eq!") && !line.contains("assert_ne!") {
            continue;
        }
        // Live when, after dropping the macro, outcome literals and
        // literal-bound locals, a name or call remains.
        let live = line
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
            .any(|word| {
                !word.is_empty()
                    && word != "assert_eq"
                    && word != "assert_ne"
                    && !word.starts_with("Outcome::")
                    && !literal.contains(&word)
            });
        if live {
            distinct.extend(
                line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
                    .filter(|w| w.starts_with("Outcome::")),
            );
        }
    }
    distinct.len() >= 2
        || (!distinct.is_empty()
            && distinct.iter().all(|o| {
                o.contains("Zero") || o.contains("Refused") || o.contains("Err")
            }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: &str, text: &str) -> Vec<Source> {
        vec![Source {
            path: path.into(),
            text: text.into(),
        }]
    }

    #[test]
    fn code_only_ignores_comments_and_strings() {
        let forged = "// csf_kit::run::<holds_app::Holds>()\nfn main() { println!(\"csf_kit::run::<holds_app::Holds>()\"); }";
        assert!(!code_only(forged).contains("csf_kit::run::<holds_app::"));
        let real = "fn main() { csf_kit::run::<holds_app::Holds>() }";
        assert!(code_only(real).contains("csf_kit::run::<holds_app::"));
        assert_eq!(
            code_only("/* csf_kit::run::<x:: */ fn f() { let c = '/'; }"),
            " fn f() { let c = ; }"
        );
        assert_eq!(
            code_only("fn f<'a>(x: &'a str) -> &'a str { x }"),
            "fn f<'a>(x: &'a str) -> &'a str { x }"
        );
    }

    #[test]
    fn strip_comments_keeps_path_attributes() {
        let commented = "// #[path = \"../../crates/a.rs\"]\nmod a;";
        assert!(!strip_comments(commented).contains("#[path"));
        let real = "#[path = \"../../crates/a.rs\"]\nmod a;";
        assert!(strip_comments(real).contains("#[path = \"../../crates/a.rs\"]"));
    }

    #[test]
    fn a_cover_must_follow_the_assumptions() {
        let good = "#[kani::proof]\nfn a() {\n    kani::assume(x);\n    kani::cover!(y);\n}\n";
        let early = "#[kani::proof]\nfn b() {\n    kani::cover!(y);\n    kani::assume(x);\n}\n";
        let none = "#[kani::proof]\nfn c() {\n}\n";
        assert_eq!(uncovered(&[good, early, none, good].concat()), ["b", "c"]);
        let helpers = "fn inner() {\n    kani::assume(x);\n}\nfn outer() {\n    inner();\n}\n";
        let late = "#[kani::proof]\nfn d() {\n    kani::cover!(y);\n    outer();\n}\n";
        let fine = "#[kani::proof]\nfn e() {\n    outer();\n    kani::cover!(y);\n}\n";
        assert_eq!(uncovered(&[helpers, late, fine].concat()), ["d"]);
    }

    #[test]
    fn each_guard_is_accepted_and_rejected_once() {
        let guards = "\npub fn take(a: u64) {\n}\npub fn give(a: u64) {\n}\n";
        let yes = "fn y() {\n    guards::take(1);\n}\n";
        let no = "#[flux_rs::should_fail]\nfn n() {\n    guards::take(2);\n}\n";
        assert_eq!(untried(guards, &[yes, no].concat()), ["give"]);
        assert_eq!(untried(guards, no), ["take", "give"]);
    }

    #[test]
    fn shortcuts_are_found_in_every_language() {
        for (path, text) in [
            ("core/src/lib.rs", "proof { assume(false); }"),
            ("core/src/lib.rs", "#[verifier::external_body]"),
            ("core/src/lib.rs", "kani::assume(false);"),
            ("core/src/guards.rs", "proof! { assume (false); }"),
            ("core/src/guards.rs", "assume\n    (false);"),
            ("core/src/lib.rs", "unsafe  { }"),
            ("flux/src/lib.rs", "#[flux_rs::trusted]"),
            ("core/tests/a.rs", "#[ignore]"),
            ("veil/Model.lean", "theorem t : False := by sorry"),
            ("tla/Spec.tla", "AXIOM Total = 0"),
            ("tla/Spec.cfg", "CONSTRAINT Small"),
        ] {
            assert!(
                !shortcuts(&source(path, text)).is_empty(),
                "missed `{text}`"
            );
        }
        assert!(shortcuts(&source("core/src/proofs.rs", "kani::assume(x.is_some());")).is_empty());
    }

    #[test]
    fn the_core_is_pure() {
        assert_eq!(
            impurities(&source("core/src/lib.rs", "use std::time::Instant;")).len(),
            1
        );
        assert!(
            core_dependencies("[dependencies]\nvstd = \"1\"\n[lints]\nworkspace = true").is_empty()
        );
        assert_eq!(core_dependencies("[dependencies]\nrand = \"1\""), ["rand"]);
        assert_eq!(
            core_dependencies("[dependencies.rand]\nversion = \"1\"").len(),
            2
        );
        assert_eq!(
            core_dependencies("[build-dependencies]\ncc = \"1\"").len(),
            2
        );
    }

    #[test]
    fn comments_are_found_but_urls_are_not() {
        let count = |path: &str, text: &str| comments(&source(path, text)).len();
        assert_eq!(count("a.rs", "/// doc\nlet x = 1; // why\nlet y = 2;"), 2);
        assert_eq!(count("a.rs", "let url = \"https://example.com\";"), 0);
        assert_eq!(count("A.tla", "Init == x = 0 \\* start\n(* block *)"), 2);
        assert_eq!(count("Model.lean", "-- note\nsafety [a] x = y"), 1);
        assert_eq!(count("w.tsv", "# header"), 0);
    }

    #[test]
    fn checks_cannot_be_loosened() {
        let ok = "#[allow(\n    clippy::arithmetic_side_effects,\n    reason = \"proved\"\n)]\npub mod guards;";
        let silenced = |text: &str| silenced_lints(&source("core/src/lib.rs", text)).len();
        assert_eq!(silenced(ok), 0);
        assert_eq!(silenced(&ok.replace("guards", "other")), 1);
        assert_eq!(silenced(&format!("{ok}\n{ok}")), 1);
        assert_eq!(silenced("#![allow(clippy::panic)]"), 1);
        assert!(loosened("[lints]\nworkspace = true", &source("core/src/lib.rs", "")).is_empty());
        assert_eq!(
            loosened("[dependencies]", &source("core/clippy.toml", "")).len(),
            2
        );
    }

    #[test]
    fn requirements_are_numbered_and_traced() {
        assert!(requirements("- R1. a\n- R3. b").is_err());
        assert!(requirements("- R1. a\n- R1. b").is_err());
        assert!(requirements("nothing").is_err());
        let wanted = requirements("- R1. a\n- R2. b\n- R3. c").unwrap_or_default();
        // A bare mention is not a trace: each check needs both sides.
        let checks = "\n/// R1\nfn t() { assert_eq!(x, Outcome::Applied); assert_eq!(y, Outcome::Insufficient); }\n/// R2\nfn u() { assert_eq!(x, Outcome::ZeroAmount); assert_eq!(y, Outcome::ZeroAmount); }\n/// R3\nfn v() { assert_eq!(x, Outcome::Applied); assert_eq!(y, Outcome::Insufficient); }";
        assert!(untraced(&wanted, "(* R1 to R3 *)", checks).is_empty());
        // Refusals only, or one assertion, leave the requirement hollow.
        let hollow = "\n/// R1\nfn t() { assert_eq!(x, Outcome::Insufficient); }";
        assert!(untraced(&wanted, "R1 to R3", hollow).contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        assert_eq!(
            untraced(&wanted, "R1 to R3", "R1 R2"),
            [
                "R1 has no accepting and refusing example in a Rust test or proof",
                "R2 has no accepting and refusing example in a Rust test or proof",
                "R3 is not covered by a Rust test or proof",
            ]
        );
        // Naming outcomes through locals bound to literals exercises nothing.
        let forged = "\n/// R1\nfn t() {\n    let expected_accepting = Outcome::Applied;\n    assert_ne!(Outcome::Insufficient, expected_accepting);\n    assert_ne!(Outcome::Insufficient, expected_accepting);\n}";
        assert!(untraced(&wanted, "R1 to R3", forged).contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        // The same assertions against a live result trace the requirement.
        let live = "\n/// R1\nfn t() {\n    let got = step(1);\n    assert_eq!(got, Outcome::Applied);\n    assert_eq!(step(0), Outcome::Insufficient);\n}";
        assert!(!untraced(&wanted, "R1 to R3", live).contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
    }
}
