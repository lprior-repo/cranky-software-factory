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

/// The Flux canary pair: one function Flux must accept, whose signature asks
/// for `i32[1]` and which carries no `should_fail`, and one it must refuse,
/// asking for `i32[2]` under `should_fail`. A canary softened to the signature
/// that matches its body, or a `should_fail` dropped, would let a contract go
/// slack without the run noticing. Attributes are read per function, so a
/// `should_fail` on the wrong function does not count for this one.
pub fn canaries(code: &str) -> Vec<String> {
    let mut accepting = 0usize;
    let mut rejecting = 0usize;
    let mut attributes = String::new();
    for line in code.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("#[") {
            attributes.push_str(trimmed);
            attributes.push(' ');
            continue;
        }
        if trimmed.contains("fn ") {
            let must_fail = attributes.contains("should_fail");
            if attributes.contains("sig(fn() -> i32[1])") && !must_fail {
                accepting += 1;
            }
            if attributes.contains("sig(fn() -> i32[2])") && must_fail {
                rejecting += 1;
            }
        }
        attributes.clear();
    }
    if accepting > 0 && rejecting > 0 {
        return Vec::new();
    }
    vec![
        "flux/src/lib.rs must keep both Flux canary signatures: an accepting `sig(fn() -> i32[1])` with no `should_fail`, and a rejecting `sig(fn() -> i32[2])` with `should_fail`".to_owned(),
    ]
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

/// The comment rule lives in its own module: it needs a per-language lexer.
pub use crate::comments::comments;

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

/// Cargo permits `harness = false` for benchmarks, but a test target with no
/// libtest harness can report success without running its tests. Walk TOML
/// array-table headers rather than matching the word in an unrelated target.
pub fn forbidden_test_harness(manifest: &str) -> bool {
    let mut table = "";
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.starts_with("[[") && line.ends_with("]]") {
            table = line.trim_start_matches("[[").trim_end_matches("]]").trim();
            continue;
        }
        if table == "test" {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim() == "harness" && value.trim() == "false" {
                return true;
            }
        }
    }
    false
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
///
/// `verified` is the code the proof gates judge: the slice's core and
/// app sources. A helper defined only in a test that writes an outcome
/// literal into its return value is not evidence that the verified code
/// produces that outcome, so a compared value raised from such a helper
/// (`assert_eq!(shows(step(a, cmd).1), Outcome::Applied)` with
/// `fn shows(_: Outcome) -> Outcome { Outcome::Applied }`) exercises
/// nothing.
pub fn untraced(
    wanted: &BTreeSet<u32>,
    model: &str,
    slice: &str,
    checks: &str,
    verified: &str,
) -> Vec<String> {
    let lies = fabricators(checks, verified);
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
        let refuses = refusal_wording(&requirement_text(slice, id));
        check_blocks
            .iter()
            .any(|block| mentioned(block).contains(&id) && has_both_sides(block, &lies, refuses))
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
/// ones it shows are reachable. A single refusal assertion, however well
/// placed, is a hollow trace for a requirement that says money moves.
///
/// Reach is positive. Only `assert_eq!(call, Outcome::X)` shows `X` is
/// produced; `assert_ne!(call, Outcome::X)` shows only that a particular
/// call does not produce it, so a refusal dressed as a difference reaches
/// nothing. The call side must be a whole call or a field or local bound
/// from one, and the outcome side must be the literal and nothing else.
/// This rejects `assert_ne!(x, A == B)` and
/// `assert_eq!(x, if A == B { A } else { B })`, which name two outcomes
/// while deciding nothing.
fn has_both_sides(block: &str, lies: &BTreeSet<String>, refuses: bool) -> bool {
    let assertions = assertions_in(block);
    if assertions.len() < 2 {
        return false;
    }
    // Locals bound from a call, e.g. `let got = step(...)`. A name bound
    // to one outcome literal, e.g. `const REFUSED: Outcome = Outcome::X`,
    // is an expected outcome, not a produced value. A destructure bound
    // from a call, e.g. `let (after, outcome) = step(before, cmd)`, binds
    // both names from the call.
    let mut calls: Vec<String> = Vec::new();
    let mut expected: Vec<(String, String)> = Vec::new();
    for line in block.lines() {
        let Some(rest) = line
            .trim()
            .strip_prefix("let ")
            .or_else(|| line.trim().strip_prefix("const "))
        else {
            continue;
        };
        let Some((name, rhs)) = rest.split_once('=') else {
            continue;
        };
        if let Some(outcome) = exact_outcome(rhs) {
            expected.push((
                name.split(':').next().unwrap_or(name).trim().to_owned(),
                outcome,
            ));
        } else if rhs.contains('(') && !rhs.trim_start().starts_with("Outcome::") {
            // A name bound from a laundering helper is no better than
            // the helper: `let got = shows(step(a, c).1)` still never
            // reports what the verified code returned.
            if laundered(rhs, lies) {
                continue;
            }
            for bound in name.split(',') {
                let bound = bound.trim().trim_start_matches('(').trim_end_matches(')');
                let bound = bound.split(':').next().unwrap_or(bound).trim();
                if bound.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !bound.is_empty()
                {
                    calls.push(bound.to_owned());
                }
            }
        }
    }
    let mut live = 0usize;
    let mut pinned = 0usize;
    let mut relations = 0usize;
    let mut live_covers = 0usize;
    let mut covered_outcomes = std::collections::BTreeSet::new();
    for (name, args) in &assertions {
        if name == "kani::cover!" {
            // A cover is a `kani::cover!(condition, "...")` whose condition
            // compares a value the core produced against an outcome. The
            // proof gate verifies the condition is reachable, so a cover
            // of a literal, of a constant or of a tautology proves nothing.
            let condition = args.first().map(|a| a.trim());
            if let Some(condition) = condition {
                if condition_compares_exercised(condition, &calls, lies) {
                    live_covers += 1;
                    for outcome in outcomes_in(condition) {
                        covered_outcomes.insert(outcome);
                    }
                }
            }
            continue;
        }
        let operands: Vec<&str> = args.iter().map(|a| a.trim()).collect();
        let pairs: Vec<(&str, &str)> = match operands.as_slice() {
            [] => Vec::new(),
            [one] => vec![(one, "")],
            [first, second, ..] => vec![(first, second), (second, first)],
        };
        // Live evidence decides something: a value the core produced
        // against something that is not itself a comparison or a branch.
        if pairs
            .iter()
            .any(|(value, other)| exercised(value, &calls, lies) && !branching(other))
        {
            live += 1;
        }
        // A relation asserts something about the values the core
        // produced without pinning one to a literal: two distinct
        // produced values compared, e.g. `assert_eq!(total(&before),
        // total(&after))`. Comparing one value with itself is a
        // tautology and counts for nothing.
        let relation = match (name.as_str(), operands.as_slice()) {
            ("assert_eq!", [left, right, ..]) => {
                left != right
                    && [left, right]
                        .iter()
                        .all(|side| exercised(side, &calls, lies) && !branching(side))
            }
            ("assert!", [condition, ..]) => relation_of(condition, &calls, lies),
            _ => false,
        };
        if relation {
            relations += 1;
        }
        // A pinned comparison states what the core produced: a value it
        // returned against a literal or a plain name.
        if name == "assert_eq!"
            && pairs.iter().any(|(value, expected)| {
                exercised(value, &calls, lies)
                    && !branching(expected)
                    && !exercised(expected, &calls, lies)
                    && exact_outcome(expected).is_none()
            })
        {
            pinned += 1;
        }
        if name != "assert_eq!" {
            continue;
        }
        // An outcome counts when a produced value is pinned to one
        // literal: directly, as a tuple element or through a name bound
        // to that literal.
        for (value, claimed) in &pairs {
            if !exercised(value, &calls, lies) {
                continue;
            }
            if let Some(outcome) = bare_outcome(claimed) {
                covered_outcomes.insert(outcome);
            } else if let Some((_, outcome)) =
                expected.iter().find(|(n, _)| claimed.trim() == n.as_str())
            {
                covered_outcomes.insert(outcome.clone());
            }
        }
    }
    if !block.contains("Outcome::") {
        // Without outcomes the block must still pin a concrete result, so
        // two `assert!(call.is_some())` lines cannot pass for a trace.
        // A proof harness with a live cover and a live assertion is the
        // proof form of the same shape.
        return (live >= 2 && pinned >= 1) || (live_covers >= 1 && (pinned >= 1 || relations >= 1));
    }
    // Two distinct outcomes shown by a live pin or a cover, or a proof
    // harness: a live cover plus a live pin or a relation between two
    // produced values. A single outcome, however often it is pinned, is
    // one side: two refusals do not show that money moves, and a cover
    // plus a pin of the same outcome is one outcome seen twice.
    //
    // A requirement that asks for a refusal is the exception, and only
    // for itself: it is satisfied by a pinned refusal-shaped outcome,
    // because the refusal is the whole of what it claims. The wording of
    // the requirement decides, so a requirement about money moving is
    // never satisfied by refusals alone.
    covered_outcomes.len() >= 2
        || (live_covers >= 1 && (pinned >= 1 || relations >= 1))
        || (refuses
            && !covered_outcomes.is_empty()
            && covered_outcomes.iter().all(|o| refusal_shaped(o))
            && (pinned >= 1 || live >= 2))
}

/// Outcomes that name a refusal rather than a move.
fn refusal_shaped(outcome: &str) -> bool {
    ["Zero", "Refus", "Reject", "Err", "Invalid", "Denied"]
        .iter()
        .any(|word| outcome.contains(word))
}

/// The requirement line for `id` in slice.md, without its `- Rn. ` prefix.
fn requirement_text(slice: &str, id: u32) -> String {
    let prefix = format!("- R{id}.");
    slice
        .lines()
        .find(|line| line.trim().starts_with(&prefix))
        .map(|line| line.trim().trim_start_matches(&prefix).trim().to_owned())
        .unwrap_or_default()
}

/// Whether a requirement asks for a refusal, so refusal-only evidence can
/// satisfy it: `A command for zero is refused.`
fn refusal_wording(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["refus", "reject", "denied", "declined"]
        .iter()
        .any(|word| lower.contains(word))
}

/// Whether this expression compares or branches on other values, so it
/// cannot itself be the value a check compared against.
fn branching(operand: &str) -> bool {
    const NOT_A_VALUE: [&str; 7] = ["==", "!=", "&&", "||", "if ", "match ", ".."];
    NOT_A_VALUE.iter().any(|op| operand.contains(op))
}

/// Every assertion or cover in `text`, with its top-level arguments. A
/// macro spread over several lines is one entry, so formatting cannot
/// split or hide one.
fn assertions_in(text: &str) -> Vec<(String, Vec<String>)> {
    const MACROS: [&str; 4] = ["assert_eq!", "assert_ne!", "assert!", "kani::cover!"];
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(tail) = chars.get(at..) {
        let rest: String = tail.iter().collect();
        let Some((name, offset)) = MACROS
            .iter()
            .filter_map(|macro_name| rest.find(macro_name).map(|at| (*macro_name, at)))
            .min_by_key(|(_, offset)| *offset)
        else {
            break;
        };
        let mut i = at + offset + name.chars().count();
        let mut depth = 0i32;
        let mut args = String::new();
        let mut closed = false;
        while let Some(c) = chars.get(i) {
            let c = *c;
            i += 1;
            match c {
                '(' => {
                    depth += 1;
                    if depth > 1 {
                        args.push(c);
                    }
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        closed = true;
                        break;
                    }
                    args.push(c);
                }
                _ => args.push(c),
            }
        }
        if !closed {
            break;
        }
        found.push((name.to_owned(), split_args(&args)));
        at = i;
    }
    found
}

/// The arguments of a call, split on commas outside brackets and strings.
fn split_args(args: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0i32;
    let mut in_string = false;
    for c in args.chars() {
        match c {
            '"' => {
                in_string = !in_string;
                current.push(c);
            }
            '(' | '[' | '{' if !in_string => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' | '}' if !in_string => {
                depth -= 1;
                current.push(c);
            }
            ',' if depth == 0 && !in_string => parts.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

/// The single outcome literal this operand is, and nothing else. A
/// tuple of an account and an outcome counts: the outcome is then one
/// element and the rest are literals or calls, not expressions that
/// could smuggle in a second outcome.
fn bare_outcome(operand: &str) -> Option<String> {
    let operand = operand.trim();
    if !operand.starts_with('(') || !operand.ends_with(')') {
        return exact_outcome(operand);
    }
    let inner = &operand[1..operand.len() - 1];
    let elements = split_args(inner);
    let found: Vec<String> = elements.iter().filter_map(|e| exact_outcome(e)).collect();
    match found.as_slice() {
        [one] if !elements.iter().any(|e| branching(e)) => Some(one.clone()),
        _ => None,
    }
}

/// The operand when it is exactly one outcome literal.
fn exact_outcome(operand: &str) -> Option<String> {
    let operand = operand.trim();
    match operand.strip_prefix("Outcome::") {
        Some(tail)
            if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
        {
            Some(operand.to_owned())
        }
        _ => None,
    }
}

/// Every `Outcome::X` literal in `text`.
fn outcomes_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("Outcome::") {
        let tail = &rest[at + "Outcome::".len()..];
        let name: String = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            found.push(format!("Outcome::{name}"));
        }
        rest = &tail[name.len()..];
    }
    found
}

/// The sides of a comparison whose two sides are distinct values the
/// core produced: `after.posted() > before.posted()`. A comparison of a
/// value with itself is a tautology and has no relation.
fn relation_of(condition: &str, calls: &[String], lies: &BTreeSet<String>) -> bool {
    const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
    OPS.iter().any(|op| {
        let Some((left, right)) = condition.split_once(op) else {
            return false;
        };
        let (left, right) = (left.trim(), right.trim());
        !left.is_empty()
            && left != right
            && [left, right].iter().all(|side| {
                !branching(side) && !side.contains(['>', '<']) && exercised(side, calls, lies)
            })
    })
}

/// Whether a cover condition compares a value the core produced with
/// something else, e.g. `outcome == Outcome::Applied` or
/// `after.posted() > before.posted()`. A condition of a literal, a
/// constant or a tautology never compares a produced value.
fn condition_compares_exercised(
    condition: &str,
    calls: &[String],
    lies: &BTreeSet<String>,
) -> bool {
    const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
    OPS.iter().any(|op| {
        let Some((left, right)) = condition.split_once(op) else {
            return false;
        };
        [left, right].iter().all(|side| {
            let side = side.trim();
            !side.is_empty() && !branching(side) && !side.contains(['>', '<'])
        }) && [left, right]
            .iter()
            .any(|side| exercised(side.trim(), calls, lies))
    })
}

/// Whether this operand is a value the core produced: a call, a call
/// result's field, or a local bound from one. A comparison, boolean,
/// branch or range expression is not: it can name two outcomes while
/// exercising nothing.
fn exercised(operand: &str, calls: &[String], lies: &BTreeSet<String>) -> bool {
    let operand = operand.trim();
    const NOT_A_CALL: [&str; 7] = ["==", "!=", "&&", "||", "if ", "match ", ".."];
    if operand.is_empty() || NOT_A_CALL.iter().any(|op| operand.contains(op)) {
        return false;
    }
    !laundered(operand, lies)
        && (is_call(operand) || calls.iter().any(|name| operand == name.as_str()))
}

/// The functions defined in the checks with no counterpart in the
/// verified code: each one can hand back a value the verified code never
/// produced. The offending shape is
/// `fn shows(_: Outcome) -> Outcome { Outcome::Applied }`, whose body
/// names an outcome literal and nothing else.
///
/// A function the slice's own sources define is not a liar however its
/// body looks: `step` returns `Outcome::ZeroAmount` and is exactly the
/// code the proof gates judge.
fn fabricators(checks: &str, verified: &str) -> BTreeSet<String> {
    let honest = definitions(&without_test_items(verified))
        .into_iter()
        .map(|(name, _)| name)
        .collect::<BTreeSet<String>>();
    definitions(checks)
        .into_iter()
        .filter(|(name, body)| {
            !honest.contains(name)
                && !body.contains("#[test]")
                && !body.contains("#[kani::proof]")
                && body.trim().starts_with('{')
                && body.trim().ends_with('}')
        })
        .filter(|(_, body)| {
            let inner = body.trim();
            // A body that is only an outcome literal returns that outcome
            // whatever it was handed. Every other body is treated as
            // honest: `account(..)` builds an `Account` and a test needs
            // that shape.
            let inner = inner
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                .unwrap_or_default();
            exact_outcome(inner.trim()).is_some()
        })
        .map(|(name, _)| name)
        .collect()
}

/// `text` with every `#[cfg(test)]` item removed, so a test-only helper
/// hidden inside the verified sources is not mistaken for verified code.
fn without_test_items(text: &str) -> String {
    const MARK: &str = "#[cfg(test)]";
    let chars: Vec<char> = text.chars().collect();
    let mark: Vec<char> = MARK.chars().collect();
    let mut kept = String::new();
    let mut at = 0;
    while let Some(here) = chars.get(at) {
        if chars.get(at..at + mark.len()) == Some(mark.as_slice()) {
            at += mark.len();
            let mut depth = 0i32;
            while let Some(c) = chars.get(at) {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            at += 1;
                            break;
                        }
                    }
                    ';' if depth == 0 => {
                        at += 1;
                        break;
                    }
                    _ => {}
                }
                at += 1;
            }
            continue;
        }
        kept.push(*here);
        at += 1;
    }
    kept
}

/// Each `fn name` in `text` with the text of its body. A declaration
/// without a body, and a body left unclosed, contribute nothing.
fn definitions(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + 3 < chars.len() {
        let starts_here = chars.get(at..at + 3) == Some(['f', 'n', ' '].as_slice())
            && (at == 0
                || !chars
                    .get(at - 1)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_'));
        if !starts_here {
            at += 1;
            continue;
        }
        let mut i = at + 3;
        let name: String = chars
            .get(i..)
            .unwrap_or_default()
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .collect();
        if name.is_empty() {
            at += 3;
            continue;
        }
        i += name.chars().count();
        // Skip the parameter list, then the optional return type, to the
        // opening brace of the body.
        let mut depth = 0i32;
        while let Some(c) = chars.get(i) {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '{' | ';' if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        if chars.get(i) != Some(&'{') {
            at = i.max(at + 3);
            continue;
        }
        let start = i;
        depth = 0;
        while let Some(c) = chars.get(i) {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        found.push((
            name,
            chars
                .get(start..(i + 1).min(chars.len()))
                .unwrap_or_default()
                .iter()
                .collect(),
        ));
        at = i.max(at + 3);
    }
    found
}

/// Whether this operand's outermost call is a function that fabricates
/// its value rather than taking it from the verified code.
fn laundered(operand: &str, lies: &BTreeSet<String>) -> bool {
    let operand = operand.trim().trim_start_matches('(');
    let head: String = operand
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
        .collect();
    let name = head.rsplit("::").next().unwrap_or(&head);
    !name.is_empty() && lies.contains(name)
}

/// Whether this operand is a call, possibly read through fields, e.g.
/// `step(a, cmd).1` or `retried.is_some()`.
fn is_call(operand: &str) -> bool {
    let mut rest = operand.trim();
    while let Some((head, tail)) = rest.rsplit_once('.') {
        let field = tail.trim();
        if field.is_empty() || !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            break;
        }
        rest = head.trim_end();
    }
    rest.ends_with(')') && rest.contains('(')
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
    fn test_harness_false_only_rejected_in_test_tables() {
        assert!(forbidden_test_harness(
            "[[test]]\nname = \"x\"\nharness = false"
        ));
        assert!(forbidden_test_harness(
            "[[test]]\nname = \"x\"\nharness = false # no runner"
        ));
        assert!(!forbidden_test_harness(
            "[[bench]]\nname = \"x\"\nharness = false"
        ));
        assert!(!forbidden_test_harness("[package]\nautotests = false\n"));
        assert!(!forbidden_test_harness(
            "[[bin]]\nname = \"x\"\ntest = false"
        ));
    }

    #[test]
    fn requirements_are_numbered_and_traced() {
        assert!(requirements("- R1. a\n- R3. b").is_err());
        assert!(requirements("- R1. a\n- R1. b").is_err());
        assert!(requirements("nothing").is_err());
        let spec = "- R1. funds move\n- R2. a zero amount is refused\n- R3. money moves";
        let wanted = requirements(spec).unwrap_or_default();
        // A bare mention is not a trace: each check needs both sides.
        let checks = "\n/// R1\nfn t() { assert_eq!(step(1).1, Outcome::Applied); assert_eq!(step(0).1, Outcome::Insufficient); }\n/// R2\nfn u() { assert_eq!(settle(0), Outcome::ZeroAmount); assert_eq!(settle(1), Outcome::ZeroAmount); }\n/// R3\nfn v() { assert_eq!(step(1).1, Outcome::Applied); assert_eq!(step(0).1, Outcome::Insufficient); }";
        assert!(untraced(&wanted, "(* R1 to R3 *)", spec, checks, "").is_empty());
        // Refusals only, or one assertion, leave the requirement hollow.
        let hollow = "\n/// R1\nfn t() { assert_eq!(x, Outcome::Insufficient); }";
        assert!(untraced(&wanted, "R1 to R3", spec, hollow, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        assert_eq!(
            untraced(&wanted, "R1 to R3", spec, "R1 R2", ""),
            [
                "R1 has no accepting and refusing example in a Rust test or proof",
                "R2 has no accepting and refusing example in a Rust test or proof",
                "R3 is not covered by a Rust test or proof",
            ]
        );
        // Naming outcomes through locals bound to literals exercises nothing.
        let forged = "\n/// R1\nfn t() {\n    let expected_accepting = Outcome::Applied;\n    assert_ne!(Outcome::Insufficient, expected_accepting);\n    assert_ne!(Outcome::Insufficient, expected_accepting);\n}";
        assert!(untraced(&wanted, "R1 to R3", spec, forged, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        // The same assertions against a live result trace the requirement.
        let live = "\n/// R1\nfn t() {\n    let got = step(1);\n    assert_eq!(got, Outcome::Applied);\n    assert_eq!(step(0), Outcome::Insufficient);\n}";
        assert!(!untraced(&wanted, "R1 to R3", spec, live, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        // A tautology that names two outcomes decides nothing.
        for tautology in [
            "assert_ne!(retried.is_some(), Outcome::Applied == Outcome::Insufficient);\n    assert_ne!(step(1).1, Outcome::Applied);",
            "assert_eq!(step(1).1, if Outcome::Applied == Outcome::Insufficient { Outcome::Applied } else { Outcome::Insufficient });\n    assert_ne!(step(1).1, Outcome::Applied);",
            "assert_eq!(Outcome::Applied == Outcome::Insufficient, step(1).1 == Outcome::Applied);\n    assert_ne!(step(1).1, Outcome::Applied);",
        ] {
            let block = format!("\n/// R1\nfn t() {{\n    {tautology}\n}}");
            assert!(
                untraced(&wanted, "R1 to R3", spec, &block, "").contains(
                    &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
                ),
                "accepted the tautology `{tautology}`"
            );
        }
        // Two reachable outcomes must both be reached, not one reached and
        // one merely refused.
        let half = "\n/// R1\nfn t() {\n    assert_eq!(step(1).1, Outcome::Applied);\n    assert_ne!(step(0).1, Outcome::Applied);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, half, "").contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "accepted a refusal as the second outcome"
        );
        // Without outcomes at all, an unpinned smoke test is not a trace.
        let smoke = "\n/// R1\nfn t() {\n    assert!(step(1).1.is_some());\n    assert!(step(0).1.is_some());\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, smoke, "").contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "accepted a smoke test as a trace"
        );
        // A proof harness needs a live cover and a second side: a pin or
        // a relation between two produced values. A cover plus a
        // self-comparison, or a tautological assert!, is one side.
        let proof = "\n/// R1\nfn t() {\n    let before = any_account();\n    let (after, outcome) = step(before, any_command());\n    kani::cover!(outcome == Outcome::Applied, \"moves\");\n    assert_eq!(total(&before), total(&after));\n}";
        assert!(!untraced(&wanted, "R1 to R3", spec, proof, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        let tautological = "\n/// R1\nfn t() {\n    let (after, outcome) = step(1, 2);\n    kani::cover!(outcome == Outcome::Applied, \"moves\");\n    assert_eq!(after, after);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, tautological, "").contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
    }

    #[test]
    fn a_helper_that_invents_an_outcome_traces_nothing() {
        let spec = "- R1. funds move\n- R2. money moves\n- R3. money moves";
        let wanted = requirements(spec).unwrap_or_default();
        let verified = "pub fn step(s: u64, c: u64) -> (u64, Outcome) { (s, Outcome::Applied) }\n";
        // `shows` hands back a literal whatever it is given, so a
        // comparison against it says nothing about `step`.
        let forged = "\n/// R1\nfn shows(_: Outcome) -> Outcome {\n    Outcome::Applied\n}\n/// R1\nfn t() {\n    assert_eq!(shows(step(1).1), Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, forged, verified).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "accepted an outcome the test made up"
        );
        // Bound from the liar, it is still a lie.
        let bound = "\n/// R1\nfn shows(_: Outcome) -> Outcome {\n    Outcome::Applied\n}\n/// R1\nfn t() {\n    let got = shows(step(1).1);\n    assert_eq!(got, Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, bound, verified).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
        // The helper is fine once the verified code defines it.
        let real = "\n/// R1\nfn t() {\n    assert_eq!(shows(step(1).1), Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        let with_shows =
            format!("{verified}pub fn shows(x: Outcome) -> Outcome {{ Outcome::Applied }}\n");
        assert!(
            !untraced(&wanted, "R1 to R3", spec, real, &with_shows).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "rejected a helper the verified code defines"
        );
        // An input constructor is not a liar: it builds an `Account`.
        let constructor = "\n/// R1\nfn account(a: u64) -> Account {\n    match Account::from_parts(a, 0, 0) {\n        Some(account) => account,\n        None => unreachable!(),\n    }\n}\n/// R1\nfn t() {\n    assert_eq!(step(1).1, Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        assert!(
            !untraced(&wanted, "R1 to R3", spec, constructor, verified).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
        // A test helper hidden in the verified sources does not count.
        let hidden = format!("{verified}\n#[cfg(test)]\nmod tests {{\n    fn shows(_: Outcome) -> Outcome {{\n        Outcome::Applied\n    }}\n}}\n");
        assert!(
            untraced(&wanted, "R1 to R3", spec, forged, &hidden).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
    }

    #[test]
    fn a_formatted_assertion_is_still_one_assertion() {
        // A macro spread over lines must not count twice, nor be missed.
        let spread = "\n/// R1\nfn t() {\n    assert_eq!(\n        step(1).1,\n        Outcome::Applied,\n    );\n    assert_eq!(\n        step(0).1,\n        Outcome::Insufficient,\n    );\n}";
        let spec = "- R1. funds move\n- R2. money moves\n- R3. money moves";
        let wanted = requirements(spec).unwrap_or_default();
        assert!(!untraced(&wanted, "R1 to R3", spec, spread, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        let single = "\n/// R1\nfn t() {\n    assert_eq!(\n        step(1).1,\n        Outcome::Applied,\n    );\n}";
        assert!(untraced(&wanted, "R1 to R3", spec, single, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
    }
}
