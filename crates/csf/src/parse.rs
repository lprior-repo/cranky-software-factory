//! Pure readers of tool output. Each one demands positive evidence:
//! silence, truncated output and zero counts are all failures.

pub type Verdict = Result<String, String>;

/// A wrapper may announce its scratch directory before the tool gets a seat.
pub fn silent(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .all(|line| line.is_empty() || line.starts_with("Scratch evidence:"))
}

/// The integer that directly follows `label`.
pub fn number_after(text: &str, label: &str) -> Option<u64> {
    let rest = text.split_once(label)?.1.trim_start();
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .collect();
    digits.replace(',', "").parse().ok()
}

/// The integer that directly precedes `label`, e.g. `12 verified`.
pub fn number_before(text: &str, label: &str) -> Option<u64> {
    let before = text.split_once(label)?.0;
    let digits: Vec<char> = before
        .trim_end()
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    digits.into_iter().rev().collect::<String>().parse().ok()
}

fn positive(count: Option<u64>, what: &str) -> Result<u64, String> {
    match count {
        Some(n) if n > 0 => Ok(n),
        Some(_) => Err(format!("zero {what}: nothing was checked")),
        None => Err(format!("no {what} count in the output")),
    }
}

/// TLC must finish, visit states, and take every action at least once.
pub fn tlc(text: &str) -> Verdict {
    if !text.contains("Model checking completed. No error has been found.") {
        return Err("TLC did not report a clean, completed run".to_owned());
    }
    let states = positive(
        number_before(text, " distinct states found"),
        "distinct states",
    )?;
    let actions = tlc_actions(text);
    if actions.is_empty() {
        return Err("TLC printed no action coverage".to_owned());
    }
    let dead: Vec<&str> = actions
        .iter()
        .filter(|(_, taken)| *taken == 0)
        .map(|(name, _)| name.as_str())
        .collect();
    if !dead.is_empty() {
        return Err(format!("actions never taken: {}", dead.join(", ")));
    }
    Ok(format!(
        "{states} distinct states, {} actions all taken",
        actions.len()
    ))
}

/// Action lines look like `<Commit line 60, col 1 to line 60, col 6 of module Spec>: 3:9`.
/// Variables print one number, actions print `distinct:taken`.
fn tlc_actions(text: &str) -> Vec<(String, u64)> {
    text.lines()
        .filter_map(|line| {
            let (head, counts) = line.strip_prefix('<')?.split_once(">: ")?;
            let name = head.split_once(" line ")?.0;
            let taken = counts.split_once(':')?.1.trim().parse().ok()?;
            Some((name.to_owned(), taken))
        })
        .collect()
}

/// Verus prints `verification results:: N verified, M errors`.
pub fn verus(text: &str) -> Verdict {
    let Some((_, results)) = text.split_once("verification results::") else {
        // A source that does not compile prints rustc errors and no results,
        // and naming one turns "no results" into something to act on.
        return match compile_errors(text) {
            Some(why) => Err(why),
            // An empty log is a different problem from a log whose results are
            // missing, and the reader can only tell if the verdict says which.
            None if silent(text) => Err("Verus printed nothing".to_owned()),
            None => Err("Verus printed no results".to_owned()),
        };
    };
    let errors = number_before(results, " errors").ok_or("Verus printed no error count")?;
    if errors > 0 {
        return Err(format!("{errors} Verus errors"));
    }
    positive(number_before(results, " verified"), "verified functions")
        .map(|n| format!("{n} functions verified"))
}

/// The message of a rustc error line, in either form it prints: `error: no
/// method` or `error[E0599]: no method`. A warning is not an error.
fn error_message(line: &str) -> Option<&str> {
    // rustc and cargo both repeat the count of earlier errors.
    if line.starts_with("error: aborting due to") || line.starts_with("error: could not compile") {
        return None;
    }
    let (head, message) = line.split_once(':')?;
    let named = head == "error" || (head.starts_with("error[") && head.ends_with(']'));
    let message = message.trim();
    (named && !message.is_empty()).then_some(message)
}

/// The first rustc error in a log, where it is, and how many there were. Verus
/// runs the compiler first, so a proof file that does not build never reports
/// results.
fn compile_errors(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim);
    let first = lines.find_map(error_message)?;
    // Only the arrow immediately under this error belongs to it. A warning
    // below a locationless error can have an arrow of its own.
    let place = lines
        .clone()
        .next()
        .and_then(|line| line.strip_prefix("--> "));
    let count = lines.filter_map(error_message).count() + 1;
    let named = match place {
        Some(at) => format!("{first} at {at}"),
        None => first.to_owned(),
    };
    match count {
        1 => Some(format!("Verus did not compile: {named}")),
        n => Some(format!("Verus did not compile, {n} errors, first: {named}")),
    }
}

/// Every harness must have run and reached a cover of its own. One without a cover
/// may assume something impossible, and then it proves nothing.
pub fn kani(text: &str, harnesses: usize) -> Verdict {
    let wanted = format!(
        "Complete - {harnesses} successfully verified harnesses, 0 failures, {harnesses} total."
    );
    if harnesses == 0 {
        return Err("the slice has no Kani harness".to_owned());
    }
    if !text.contains(&wanted) {
        return Err(format!("expected `{wanted}`"));
    }
    let runs: Vec<(&str, u64, u64)> = text
        .split("Checking harness ")
        .skip(1)
        .map(covers)
        .collect();
    if runs.len() != harnesses {
        return Err(format!(
            "{} harness reports for {harnesses} harnesses",
            runs.len()
        ));
    }
    if let Some((name, ..)) = runs.iter().find(|(_, _, all)| *all == 0) {
        return Err(format!(
            "{name} reached no kani::cover, so its assumptions may be impossible"
        ));
    }
    if let Some((name, ..)) = runs.iter().find(|(_, hit, all)| hit != all) {
        return Err(format!("a kani::cover in {name} is unreachable"));
    }
    let total: u64 = runs.iter().map(|(_, _, all)| all).sum();
    Ok(format!("{harnesses} harnesses, {total} covers reached"))
}

/// The harness that a report is about, with its covers reached and declared.
fn covers(report: &str) -> (&str, u64, u64) {
    let name = report.split_once("...").map_or(report, |(name, _)| name);
    let (hit, all) = report
        .lines()
        .filter(|line| line.contains("cover properties satisfied"))
        .filter_map(|line| {
            let (hit, rest) = line.split_once(" of ")?;
            let hit = hit.rsplit(' ').next()?.parse().ok()?;
            Some((hit, rest.split(' ').next()?.parse().ok()?))
        })
        .fold((0, 0), |(h, a), (hit, all): (u64, u64)| (h + hit, a + all));
    (name, hit, all)
}

/// Veil prints one tick per proof goal, under two fixed headers: the
/// initial state first, then one indented block per action. A ticked line
/// anywhere else, a missing section, or an action with no properties is a
/// log that Veil did not print, however many ticks it carries.
pub fn veil(text: &str) -> Verdict {
    if text.contains("Trusting SMT solver") {
        return Err("Veil trusted the solver: set veil.smt.trust to false".to_owned());
    }
    if text.contains('❌')
        || text.contains("error:")
        || text.contains("error(")
        || text.contains("Counterexample")
    {
        return Err("Veil rejected the model".to_owned());
    }
    let init_header = "Initialization must establish the invariant:";
    let actions_header =
        "The following set of actions must preserve the invariant and successfully terminate:";
    let ticked = |line: &str, indent: &str| -> Option<()> {
        let body = line.strip_prefix(indent)?;
        if body.starts_with(' ') || body.is_empty() {
            return None;
        }
        let (name, mark) = body.split_once(" ... ")?;
        if name.is_empty() || name.split_whitespace().count() != 1 || mark != "✅" {
            return None;
        }
        Some(())
    };
    let mut phase = 0; // 0 before the headers, 1 initial state, 2 actions
    let mut initial = 0u64;
    let mut actions = 0u64;
    let mut in_action = false;
    let mut action_properties = 0u64;
    let mut total_properties = 0u64;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if line == init_header {
            if phase != 0 {
                return Err("Veil printed the initialization header twice".to_owned());
            }
            phase = 1;
            continue;
        }
        if line == actions_header {
            if phase != 1 || initial == 0 {
                return Err("Veil printed no ticked initial property".to_owned());
            }
            phase = 2;
            continue;
        }
        match phase {
            1 => {
                if ticked(line, "  ").is_none() {
                    return Err(format!("unproved or misplaced Veil line: `{line}`"));
                }
                initial += 1;
                total_properties += 1;
            }
            2 => {
                if let Some(name) = line
                    .strip_prefix("  ")
                    .filter(|body| !body.starts_with(' ') && !body.contains(" ... "))
                {
                    if in_action && action_properties == 0 {
                        return Err("Veil printed an action with no proved property".to_owned());
                    }
                    if name.is_empty() || name.split_whitespace().count() != 1 {
                        return Err(format!("unreadable Veil action: `{line}`"));
                    }
                    in_action = true;
                    action_properties = 0;
                    actions += 1;
                } else if ticked(line, "    ").is_some() {
                    if !in_action {
                        return Err("Veil printed a property before any action".to_owned());
                    }
                    action_properties += 1;
                    total_properties += 1;
                } else {
                    return Err(format!("unproved or misplaced Veil line: `{line}`"));
                }
            }
            _ => return Err(format!("Veil output before its headers: `{line}`")),
        }
    }
    if phase != 2 || initial == 0 || actions == 0 || (in_action && action_properties == 0) {
        return Err("Veil log is missing its initial state or action properties".to_owned());
    }
    Ok(format!(
        "{total_properties} goals proved for unbounded state"
    ))
}

/// Flux prints one summary per crate it checks, in the form
/// `summary. N functions processed: C checked; T trusted; I ignored.
/// K constraints solved. Finished in D`, wrapped in ANSI bold/grey codes
/// when colour is on. The last summary is the crate under judgment, so it
/// must show real work: at least one function checked, none ignored, and
/// the counts adding up. Every summary must at least parse and add up, so
/// a pasted or truncated line cannot stand in for a run.
pub fn flux_summary(text: &str) -> Verdict {
    let mut summaries = Vec::new();
    for line in strip_ansi(text).lines() {
        let line = line.trim();
        if !line.starts_with("summary.") {
            continue;
        }
        let summary =
            flux_summary_line(line).ok_or_else(|| format!("malformed Flux summary: `{line}`"))?;
        if summary.processed != summary.checked + summary.trusted + summary.ignored {
            return Err(format!(
                "Flux summary counts do not add up: {} processed, {} checked, {} trusted, {} ignored",
                summary.processed, summary.checked, summary.trusted, summary.ignored
            ));
        }
        summaries.push(summary);
    }
    let Some(last) = summaries.last() else {
        return Err("Flux printed no summary".to_owned());
    };
    if last.processed == 0 || last.checked == 0 {
        return Err(format!(
            "Flux summary shows {} processed, {} checked: nothing was checked",
            last.processed, last.checked
        ));
    }
    if last.ignored > 0 {
        return Err(format!(
            "Flux summary shows {} ignored functions",
            last.ignored
        ));
    }
    Ok(format!(
        "{} of {} functions checked, {} constraints solved",
        last.checked, last.processed, last.constraints
    ))
}

struct FluxSummary {
    processed: u64,
    checked: u64,
    trusted: u64,
    ignored: u64,
    constraints: u64,
}

fn flux_summary_line(line: &str) -> Option<FluxSummary> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 16 {
        return None;
    }
    let (head, duration) = tokens.split_at(15);
    let ["summary.", processed, "functions", "processed:", checked, "checked;", trusted, "trusted;", ignored, "ignored.", constraints, "constraints", "solved.", "Finished", "in"] =
        head
    else {
        return None;
    };
    let duration = duration.join(" ");
    if !flux_duration(&duration) {
        return None;
    }
    Some(FluxSummary {
        processed: parse_count(processed)?,
        checked: parse_count(checked)?,
        trusted: parse_count(trusted)?,
        ignored: parse_count(ignored)?,
        constraints: parse_count(constraints)?,
    })
}

fn parse_count(token: &str) -> Option<u64> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    token.parse().ok()
}

/// The durations Flux's `fmt_duration` prints: `123ns`, `1.23µs`, `1.23ms`,
/// `1.23s`, or compounds such as `1m 2s`, `1h 2m 3s`, `1d 2h 3m 4s`.
fn flux_duration(duration: &str) -> bool {
    let parts: Vec<&str> = duration.split(' ').collect();
    if parts.is_empty() || parts.len() > 4 {
        return false;
    }
    let mut rank = usize::MAX;
    for part in &parts {
        let Some((value, unit_rank)) = duration_part(part) else {
            return false;
        };
        if unit_rank >= rank {
            return false;
        }
        rank = unit_rank;
        if !decimal(value) {
            return false;
        }
    }
    parts.len() == 1 || rank == 3
}

fn duration_part(part: &str) -> Option<(&str, usize)> {
    for (suffix, rank) in [
        ("ns", 0),
        ("µs", 1),
        ("ms", 2),
        ("s", 3),
        ("m", 4),
        ("h", 5),
        ("d", 6),
    ] {
        if let Some(value) = part.strip_suffix(suffix) {
            return Some((value, rank));
        }
    }
    None
}

fn decimal(value: &str) -> bool {
    let (whole, fraction) = match value.split_once('.') {
        Some(parts) => parts,
        None => (value, ""),
    };
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && (fraction.is_empty() || fraction.bytes().all(|b| b.is_ascii_digit()))
}

/// Remove ANSI escape sequences, so a coloured log parses like a plain one.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next() == Some('[') {
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// `running 7 tests`, or `running 1 test` for a single test.
fn header_count(line: &str) -> Option<u64> {
    let rest = line.trim_end().strip_prefix("running ")?;
    let count = rest
        .strip_suffix(" tests")
        .or_else(|| rest.strip_suffix(" test"))?;
    parse_count(count)
}

/// Sum the passing tests, refuse ignored ones. A `test result:` line is
/// evidence only inside a `running N tests` block and only when the
/// `test ... ok` lines above it number exactly what it claims, so a
/// pasted result line cannot stand in for a run.
pub fn tests(text: &str) -> Verdict {
    let mut total: u64 = 0;
    let mut in_block = false;
    let mut ok_lines: u64 = 0;
    let mut announced: u64 = 0;
    for line in text.lines() {
        if let Some(count) = header_count(line) {
            if in_block {
                return Err("a test run ended without a test result".to_owned());
            }
            in_block = true;
            ok_lines = 0;
            announced = count;
            continue;
        }
        if line.starts_with("test result:") {
            if !in_block {
                return Err("test result without a `running` block".to_owned());
            }
            if number_before(line, " failed") != Some(0)
                || number_before(line, " ignored") != Some(0)
            {
                return Err("failed or ignored tests".to_owned());
            }
            let passed =
                number_before(line, " passed").ok_or("test result without a passed count")?;
            if passed != ok_lines {
                return Err(format!(
                    "test result claims {passed} passed but {ok_lines} test lines ran"
                ));
            }
            if passed != announced {
                return Err(format!(
                    "the run announced {announced} tests but {passed} passed"
                ));
            }
            total += passed;
            in_block = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("test ") {
            let ended = rest.trim_end();
            if ended.ends_with(" ... FAILED") || ended.ends_with(" ... ignored") {
                return Err("failed or ignored tests".to_owned());
            }
            if !ended.ends_with(" ... ok") {
                return Err(format!("unreadable test line: `{line}`"));
            }
            if !in_block {
                return Err("test output before its `running` header".to_owned());
            }
            ok_lines += 1;
        }
    }
    if in_block {
        return Err("a test run ended without a test result".to_owned());
    }
    positive(Some(total), "tests").map(|n| format!("{n} tests passed"))
}

/// `key=value` counters, as printed by the kit.
pub fn counter(text: &str, key: &str) -> Option<u64> {
    text.split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

pub fn counters(text: &str, keys: &[&str]) -> Verdict {
    keys.iter()
        .map(|key| positive(counter(text, key), key).map(|n| format!("{key}={n}")))
        .collect::<Result<Vec<_>, _>>()
        .map(|all| all.join(" "))
}

/// One exported transition: `state cmd` in, `next outcome` out.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Transition {
    pub input: String,
    pub state_len: usize,
    pub expected: String,
}

/// Read `<<"CSF", <<s..>>, <<c..>>, <<n..>>, outcome>>` tuples, even across line breaks.
pub fn transitions(text: &str) -> Result<Vec<Transition>, String> {
    let mut found = text
        .split("<<\"CSF\",")
        .skip(1)
        .map(|chunk| transition(chunk).ok_or_else(|| "unreadable CSF tuple".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    found.sort();
    found.dedup();
    if found.is_empty() {
        return Err("TLC exported no transitions".to_owned());
    }
    Ok(found)
}

fn transition(chunk: &str) -> Option<Transition> {
    let (state, rest) = tuple(chunk)?;
    let (cmd, rest) = tuple(rest)?;
    let (next, rest) = tuple(rest)?;
    let outcome: i128 = rest
        .split_once(">>")?
        .0
        .trim()
        .trim_start_matches(',')
        .trim()
        .parse()
        .ok()?;
    Some(Transition {
        input: format!("{} {}", join(&state), join(&cmd)),
        state_len: state.len(),
        expected: format!("{} {outcome}", join(&next)),
    })
}

fn tuple(text: &str) -> Option<(Vec<i128>, &str)> {
    let (inside, rest) = text.split_once("<<")?.1.split_once(">>")?;
    let values = inside
        .split(',')
        .map(|v| v.trim().parse().ok())
        .collect::<Option<Vec<_>>>()?;
    Some((values, rest))
}

fn join(values: &[i128]) -> String {
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TLC: &str = "<done line 2, col 1 to line 2, col 4 of module Spec>: 4\n\
        <Init line 1, col 1 to line 1, col 4 of module Spec>: 1:1\n\
        <Commit line 6, col 1 to line 6, col 6 of module Spec>: 3:9\n\
        Model checking completed. No error has been found.\n\
        99 states generated, 1,204 distinct states found, 0 states left on queue.\n";

    #[test]
    fn tlc_needs_completion_states_and_live_actions() {
        assert!(tlc(TLC).is_ok_and(|s| s.starts_with("1204 ")));
        assert!(tlc("").is_err());
        assert!(tlc(&TLC.replace(": 3:9", ": 0:0")).is_err_and(|e| e.contains("Commit")));
        assert!(tlc(&TLC.replace("1,204", "0")).is_err());
        assert!(tlc(&TLC.replace('<', "")).is_err());
    }

    #[test]
    fn verus_needs_verified_functions() {
        assert!(verus("verification results:: 9 verified, 0 errors").is_ok());
        assert!(verus("verification results:: 0 verified, 0 errors").is_err());
        assert!(verus("verification results:: 9 verified, 1 errors").is_err());
        assert!(verus("").is_err());
    }

    /// A proof file that does not compile prints rustc errors and no results.
    /// The verdict must name the error, not just say the results are missing.
    #[test]
    fn a_verus_compile_error_is_named() -> Result<(), String> {
        let broken = "error: #[verus_verify] attributes should be applied before #[verus_spec].
   --> specs/verus/../../crates/survivor/src/s20.rs:137:5
    |
137 |     #[cfg_attr(inventory_verus, verus_spec(result => ensures result == 1))]
    |     ^^^

error: #[verus_verify] attributes should be applied before #[verus_spec].
   --> crates/survivor/src/s20.rs:147:5

error: aborting due to 2 previous errors
";
        let why = verus(broken)
            .err()
            .ok_or("a source that does not compile was accepted")?;
        assert!(why.contains("Verus did not compile"), "{why}");
        // Two real errors: the closing count must not be counted as one.
        assert!(why.contains("2 errors"), "{why}");
        assert!(
            why.contains("#[verus_verify] attributes should be applied"),
            "{why}"
        );
        // rustc prints the place under the error, and a reader needs it.
        assert!(
            why.contains("at specs/verus/../../crates/survivor/src/s20.rs:137:5"),
            "{why}"
        );
        // rustc also names the error code, and cargo repeats the count.
        let coded = "error[E0599]: no method named `step` found for struct `S`
  --> crates/survivor/src/s20.rs:12:9
error: could not compile `survivor` (lib) due to 1 previous error
";
        assert_eq!(
            compile_errors(coded).as_deref(),
            Some(
                "Verus did not compile: no method named `step` found for struct `S` \
                 at crates/survivor/src/s20.rs:12:9"
            )
        );
        // A log with neither results nor errors stays unspecific.
        assert_eq!(
            verus("Verifying specs/verus/proof.rs\n").err().as_deref(),
            Some("Verus printed no results")
        );
        // A log with nothing in it says so: that points at the run, not the proof.
        assert_eq!(
            verus("  \n").err().as_deref(),
            Some("Verus printed nothing")
        );
        Ok(())
    }

    #[test]
    fn a_warning_does_not_supply_the_error_location() {
        let text = "error: invalid option\nwarning: unused item\n  --> other.rs:42:5\n";
        assert_eq!(
            verus(text).err().as_deref(),
            Some("Verus did not compile: invalid option")
        );
    }

    #[test]
    fn kani_needs_every_harness_and_cover() {
        let one = "Checking harness p::a...\n ** 2 of 2 cover properties satisfied\n";
        let two = "Checking harness p::b...\n ** 1 of 1 cover properties satisfied\n";
        let end = "Complete - 2 successfully verified harnesses, 0 failures, 2 total.";
        let ok = format!("{one}{two}{end}");
        assert!(kani(&ok, 2).is_ok());
        assert!(kani(&ok, 3).is_err());
        assert!(kani(&ok, 0).is_err());
        assert!(kani(&ok.replace("2 of 2", "1 of 2"), 2).is_err());
        assert!(kani(
            &ok.replace(" ** 1 of 1 cover properties satisfied\n", ""),
            2
        )
        .is_err_and(|why| why.contains("p::b")));
        assert!(kani(&format!("{one}{end}"), 2).is_err());
    }

    #[test]
    fn veil_needs_a_full_ticked_log() {
        let init = "Initialization must establish the invariant:\n  conservation ... ✅\n";
        let actions = "The following set of actions must preserve the invariant and successfully terminate:\n  post\n    conservation ... ✅\n";
        let ok = format!("{init}{actions}");
        assert!(veil(&ok).is_ok());
        // A ticked line with no section around it is not a Veil log.
        assert!(veil("  conservation ... ✅\n").is_err());
        assert!(veil(&format!("{init}  more ... ✅\n")).is_err());
        // Dropping the initial property, or the action's property, leaves a log
        // that no Veil run could have printed.
        assert!(veil(&ok.replacen("  conservation ... ✅\n", "", 1)).is_err());
        assert!(veil(&ok.replace("  post\n", "  post with space\n")).is_err());
        assert!(veil(&ok.replace("conservation ... ✅", "conservation ... ❌")).is_err());
        assert!(veil(&ok.replace("conservation ... ✅", "conservation ... ?")).is_err());
        assert!(veil(&ok.replace("    conservation ... ✅\n", "")).is_err());
        assert!(veil(&format!("{init}{actions}")).is_ok());
        assert!(veil("").is_err());
        assert!(veil(&ok.replace("✅", "✅\nCounterexample (WP):")).is_err());
        assert!(veil(&ok.replace("✅", "✅\nwarning: Trusting SMT solver for 1 goals")).is_err());
        assert!(veil(&ok.replace("conservation", "conservation two")).is_err());
    }

    #[test]
    fn ignored_tests_are_failures() {
        let run = "running 7 tests\ntest a ... ok\ntest b ... ok\ntest c ... ok\n\
            test d ... ok\ntest e ... ok\ntest f ... ok\ntest g ... ok\n\
            test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured\n";
        assert!(tests(run).is_ok());
        assert!(tests(&run.replace("0 ignored", "1 ignored")).is_err());
        assert!(tests(&run.replace("7 passed", "0 passed")).is_err());
        assert!(tests(&run.replace("7 passed", "9 passed")).is_err());
        assert!(tests("").is_err());
        // A result line with no run above it, or a run with no result, is not a test log.
        assert!(tests("test result: ok. 7 passed; 0 failed; 0 ignored").is_err());
        assert!(tests("running 7 tests\ntest a ... ok\n").is_err());
        assert!(tests(&run.replace("test a ... ok\n", "test a ... FAILED\n")).is_err());
        assert!(tests(&format!("{run}{run}")).is_ok_and(|why| why.starts_with("14 ")));
        // A package with no tests is not a passing test.
        assert!(tests("running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored").is_err());
    }

    #[test]
    fn flux_summary_needs_honest_counts() {
        let plain = "summary. 60 functions processed: 2 checked; 58 trusted; 0 ignored. 0 constraints solved. Finished in 1.23s\n";
        assert!(flux_summary(plain).is_ok());
        let colored = "\u{1b}[1msummary.\u{1b}[0m 8 functions processed: 8 checked; 0 trusted; 0 ignored. 14 constraints solved. Finished in 123ns\u{1b}[0m\n";
        assert!(flux_summary(colored).is_ok());
        let two = format!("{plain}summary. 8 functions processed: 8 checked; 0 trusted; 0 ignored. 14 constraints solved. Finished in 1m 2s\n");
        assert!(flux_summary(&two).is_ok_and(|s| s.starts_with("8 of 8")));
        assert!(flux_summary("").is_err());
        assert!(flux_summary("summary. 0 functions processed: 0 checked; 0 trusted; 0 ignored. 0 constraints solved. Finished in 1ns\n").is_err());
        assert!(flux_summary("summary. 8 functions processed: 0 checked; 8 trusted; 0 ignored. 0 constraints solved. Finished in 1ns\n").is_err());
        assert!(flux_summary("summary. 8 functions processed: 7 checked; 0 trusted; 1 ignored. 0 constraints solved. Finished in 1ns\n").is_err());
        assert!(flux_summary("summary. 8 functions processed: 7 checked; 0 trusted; 0 ignored. 0 constraints solved. Finished in 1ns\n").is_err());
        assert!(flux_summary("summary. 8 functions processed: 8 checked; 0 trusted; 0 ignored. 14 constraints solved.\n").is_err());
        assert!(flux_summary("summary. 8 functions processed: 8 checked; 0 trusted; 0 ignored. 14 constraints solved. Finished in yesterday\n").is_err());
        assert!(flux_summary(&format!("{plain}summary. 1 function processed: 1 checked; 0 trusted; 0 ignored. 0 constraints solved. Finished in 1ns\n")).is_err());
    }

    #[test]
    fn transitions_survive_line_wrapping_and_duplicates() {
        let text = "<<\"CSF\", <<3, 0>>, <<0, 1>>,\n  <<2, 1>>, 0>>\n<<\"CSF\", <<3, 0>>, <<0, 1>>, <<2, 1>>, 0>>";
        let expected = Transition {
            input: "3 0 0 1".into(),
            state_len: 2,
            expected: "2 1 0".into(),
        };
        assert_eq!(transitions(text), Ok(vec![expected]));
        assert!(transitions("").is_err());
        assert!(transitions("<<\"CSF\", <<3>>, <<0").is_err());
    }

    #[test]
    fn counters_must_be_present_and_positive() {
        assert!(counters("faults crashes=3 torn=1", &["crashes", "torn"]).is_ok());
        assert!(counters("faults crashes=0", &["crashes"]).is_err());
        assert!(counters("faults", &["crashes"]).is_err());
    }
}
