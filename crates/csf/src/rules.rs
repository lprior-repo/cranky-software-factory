use std::collections::BTreeSet;

pub struct Source {
    pub path: String,
    pub text: String,
}

pub fn code_only(text: &str) -> String {
    strip(text, false)
}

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

const UNCHECKED_CALLS: [&str; 8] = [
    ".unwrap(",
    ".expect(",
    ".unwrap_err(",
    ".expect_err(",
    "::unwrap(",
    "::expect(",
    "::unwrap_err(",
    "::expect_err(",
];

fn marker_hits(path: &str, text: &str, markers: &[&str]) -> Vec<String> {
    let (code, lines) = compact(text);
    markers
        .iter()
        .flat_map(|marker| {
            let bare: String = marker.split_whitespace().collect();
            code.match_indices(&bare)
                .filter(|(at, _)| !permitted(path, code.get(..*at), marker))
                .filter_map(|(at, _)| lines.get(at))
                .map(|line| format!("{path}:{line}: `{marker}`"))
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn repo_shortcuts(sources: &[Source]) -> Vec<String> {
    let mut problems = shortcuts(sources);
    for source in sources.iter().filter(|s| s.path.ends_with(".rs")) {
        let code = code_only(&source.text);
        for (at, bang) in code.match_indices('!') {
            if !code
                .get(at.saturating_add(bang.len())..)
                .is_some_and(|rest| rest.trim_start().starts_with(['(', '[', '{']))
            {
                continue;
            }
            let Some(before) = code.get(..at) else {
                continue;
            };
            let prefix = before.trim_end();
            let name = prefix
                .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                .next();
            if let Some(mac @ ("panic" | "unreachable")) = name {
                let line = prefix.lines().count();
                problems.push(format!("{}:{line}: `{mac}!`", source.path));
            }
        }
    }
    problems
}

pub fn shortcuts(sources: &[Source]) -> Vec<String> {
    sources
        .iter()
        .flat_map(|source| {
            let extension = source.path.rsplit('.').next();
            let Some((_, markers)) = SHORTCUTS.iter().find(|(e, _)| Some(*e) == extension) else {
                return Vec::new();
            };
            let mut hits = marker_hits(&source.path, &source.text, markers);
            if extension == Some("rs") {
                hits.extend(marker_hits(
                    &source.path,
                    &code_only(&source.text),
                    &UNCHECKED_CALLS,
                ));
            }
            hits
        })
        .collect()
}

fn permitted(path: &str, before: Option<&str>, marker: &str) -> bool {
    marker == "assume("
        && (path.ends_with("core/src/proofs.rs") || path.contains("-kani/"))
        && before.is_some_and(|code| code.ends_with("kani::"))
}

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

pub use crate::comments::comments;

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

fn named_checks(checks: &str) -> Vec<(BTreeSet<u32>, String)> {
    code_only(checks)
        .split("#[")
        .skip(1)
        .filter_map(|item| {
            let item = item
                .strip_prefix("test]")
                .or_else(|| item.strip_prefix("kani::proof]"))?
                .trim_start();
            let name = item.strip_prefix("fn ")?.split_once('(')?.0;
            let ids: BTreeSet<u32> = name
                .split('_')
                .map_while(|part| part.strip_prefix('r')?.parse().ok())
                .collect();
            if ids.is_empty() {
                return None;
            }
            let (found, body) = definitions(item).into_iter().next()?;
            (found == name && body.ends_with('}')).then_some((ids, body))
        })
        .collect()
}

pub fn untraced(
    wanted: &BTreeSet<u32>,
    model: &str,
    slice: &str,
    checks: &str,
    verified: &str,
) -> Vec<String> {
    let lies = fabricators(checks, verified);
    let model_seen = mentioned(model);
    let mut check_seen = mentioned(checks);
    let named = named_checks(checks);
    for (ids, _) in &named {
        check_seen.extend(ids);
    }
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
            || named
                .iter()
                .any(|(ids, body)| ids.contains(&id) && has_both_sides(body, &lies, refuses))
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

fn has_both_sides(block: &str, lies: &BTreeSet<String>, refuses: bool) -> bool {
    let assertions = assertions_in(block);
    if assertions.len() < 2 {
        return false;
    }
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
        if pairs
            .iter()
            .any(|(value, other)| exercised(value, &calls, lies) && !branching(other))
        {
            live += 1;
        }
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
        return (live >= 2 && pinned >= 1) || (live_covers >= 1 && (pinned >= 1 || relations >= 1));
    }
    covered_outcomes.len() >= 2
        || (live_covers >= 1 && (pinned >= 1 || relations >= 1))
        || (refuses
            && !covered_outcomes.is_empty()
            && covered_outcomes.iter().all(|o| refusal_shaped(o))
            && (pinned >= 1 || live >= 2))
}

fn refusal_shaped(outcome: &str) -> bool {
    ["Zero", "Refus", "Reject", "Err", "Invalid", "Denied"]
        .iter()
        .any(|word| outcome.contains(word))
}

fn requirement_text(slice: &str, id: u32) -> String {
    let prefix = format!("- R{id}.");
    slice
        .lines()
        .find(|line| line.trim().starts_with(&prefix))
        .map(|line| line.trim().trim_start_matches(&prefix).trim().to_owned())
        .unwrap_or_default()
}

fn refusal_wording(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["refus", "reject", "denied", "declined"]
        .iter()
        .any(|word| lower.contains(word))
}

fn branching(operand: &str) -> bool {
    const NOT_A_VALUE: [&str; 7] = ["==", "!=", "&&", "||", "if ", "match ", ".."];
    NOT_A_VALUE.iter().any(|op| operand.contains(op))
}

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

fn exercised(operand: &str, calls: &[String], lies: &BTreeSet<String>) -> bool {
    let operand = operand.trim();
    const NOT_A_CALL: [&str; 7] = ["==", "!=", "&&", "||", "if ", "match ", ".."];
    if operand.is_empty() || NOT_A_CALL.iter().any(|op| operand.contains(op)) {
        return false;
    }
    !laundered(operand, lies)
        && (is_call(operand) || calls.iter().any(|name| operand == name.as_str()))
}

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
            let inner = inner
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                .unwrap_or_default();
            exact_outcome(inner.trim()).is_some()
        })
        .map(|(name, _)| name)
        .collect()
}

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

fn laundered(operand: &str, lies: &BTreeSet<String>) -> bool {
    let operand = operand.trim().trim_start_matches('(');
    let head: String = operand
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
        .collect();
    let name = head.rsplit("::").next().unwrap_or(&head);
    !name.is_empty() && lies.contains(name)
}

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
            ("core/tests/a.rs", "result . expect_err(\"invalid\");"),
            ("core/tests/a.rs", "result.unwrap_err();"),
            ("core/src/lib.rs", "Option::unwrap(value)"),
            ("core/src/lib.rs", "Result::expect(value, msg)"),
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
        assert!(shortcuts(&source(
            "core/src/lib.rs",
            r#"let note = ".expect("; value.unwrap_or_default()"#
        ))
        .is_empty());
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
    fn named_trace_requires_evidence_in_the_named_check() -> Result<(), String> {
        let spec = "- R1. funds move\n- R2. funds move";
        let wanted = requirements(spec)?;
        let live = "fn r1_r2_moves() { assert_eq!(step(1).1, Outcome::Applied); assert_eq!(step(0).1, Outcome::Insufficient); }";
        let trace = |checks: &str| untraced(&wanted, "R1_R2_Effects", spec, checks, "");
        for attr in ["#[test]", "#[kani::proof]"] {
            assert!(trace(&format!("{attr}\n{live}")).is_empty());
            let split = format!(
                "{attr}\nfn r1_r2_empty() {{}}\n{attr}\n{}",
                live.replace("r1_r2_", "")
            );
            assert_eq!(trace(&split).len(), 2);
        }
        assert_eq!(trace(live).len(), 2);
        assert_eq!(trace(&format!("// #[test]\n{live}")).len(), 2);
        Ok(())
    }

    #[test]
    fn requirements_are_numbered_and_traced() {
        assert!(requirements("- R1. a\n- R3. b").is_err());
        assert!(requirements("- R1. a\n- R1. b").is_err());
        assert!(requirements("nothing").is_err());
        let spec = "- R1. funds move\n- R2. a zero amount is refused\n- R3. money moves";
        let wanted = requirements(spec).unwrap_or_default();
        let checks = "\n/// R1\nfn t() { assert_eq!(step(1).1, Outcome::Applied); assert_eq!(step(0).1, Outcome::Insufficient); }\n/// R2\nfn u() { assert_eq!(settle(0), Outcome::ZeroAmount); assert_eq!(settle(1), Outcome::ZeroAmount); }\n/// R3\nfn v() { assert_eq!(step(1).1, Outcome::Applied); assert_eq!(step(0).1, Outcome::Insufficient); }";
        assert!(untraced(&wanted, "(* R1 to R3 *)", spec, checks, "").is_empty());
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
        let forged = "\n/// R1\nfn t() {\n    let expected_accepting = Outcome::Applied;\n    assert_ne!(Outcome::Insufficient, expected_accepting);\n    assert_ne!(Outcome::Insufficient, expected_accepting);\n}";
        assert!(untraced(&wanted, "R1 to R3", spec, forged, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
        let live = "\n/// R1\nfn t() {\n    let got = step(1);\n    assert_eq!(got, Outcome::Applied);\n    assert_eq!(step(0), Outcome::Insufficient);\n}";
        assert!(!untraced(&wanted, "R1 to R3", spec, live, "").contains(
            &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
        ));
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
        let half = "\n/// R1\nfn t() {\n    assert_eq!(step(1).1, Outcome::Applied);\n    assert_ne!(step(0).1, Outcome::Applied);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, half, "").contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "accepted a refusal as the second outcome"
        );
        let smoke = "\n/// R1\nfn t() {\n    assert!(step(1).1.is_some());\n    assert!(step(0).1.is_some());\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, smoke, "").contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "accepted a smoke test as a trace"
        );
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
        let forged = "\n/// R1\nfn shows(_: Outcome) -> Outcome {\n    Outcome::Applied\n}\n/// R1\nfn t() {\n    assert_eq!(shows(step(1).1), Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, forged, verified).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "accepted an outcome the test made up"
        );
        let bound = "\n/// R1\nfn shows(_: Outcome) -> Outcome {\n    Outcome::Applied\n}\n/// R1\nfn t() {\n    let got = shows(step(1).1);\n    assert_eq!(got, Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        assert!(
            untraced(&wanted, "R1 to R3", spec, bound, verified).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
        let real = "\n/// R1\nfn t() {\n    assert_eq!(shows(step(1).1), Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        let with_shows =
            format!("{verified}pub fn shows(x: Outcome) -> Outcome {{ Outcome::Applied }}\n");
        assert!(
            !untraced(&wanted, "R1 to R3", spec, real, &with_shows).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            ),
            "rejected a helper the verified code defines"
        );
        let constructor = "\n/// R1\nfn account(a: u64) -> Account {\n    match Account::from_parts(a, 0, 0) {\n        Some(account) => account,\n        None => unreachable!(),\n    }\n}\n/// R1\nfn t() {\n    assert_eq!(step(1).1, Outcome::Applied);\n    assert_eq!(step(0).1, Outcome::Insufficient);\n}";
        assert!(
            !untraced(&wanted, "R1 to R3", spec, constructor, verified).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
        let hidden = format!("{verified}\n#[cfg(test)]\nmod tests {{\n    fn shows(_: Outcome) -> Outcome {{\n        Outcome::Applied\n    }}\n}}\n");
        assert!(
            untraced(&wanted, "R1 to R3", spec, forged, &hidden).contains(
                &"R1 has no accepting and refusing example in a Rust test or proof".to_owned()
            )
        );
    }

    #[test]
    fn a_formatted_assertion_is_still_one_assertion() {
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
