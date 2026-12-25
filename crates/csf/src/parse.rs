//! Pure readers of tool output. Each one demands positive evidence:
//! silence, truncated output and zero counts are all failures.

pub type Verdict = Result<String, String>;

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
    let results = text
        .split_once("verification results::")
        .ok_or("Verus printed no results")?
        .1;
    let errors = number_before(results, " errors").ok_or("Verus printed no error count")?;
    if errors > 0 {
        return Err(format!("{errors} Verus errors"));
    }
    positive(number_before(results, " verified"), "verified functions")
        .map(|n| format!("{n} functions verified"))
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
    let name = report.split("...").next().unwrap_or_default();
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

/// Veil prints one tick per proof goal.
pub fn veil(text: &str) -> Verdict {
    if text.contains("Trusting SMT solver") {
        return Err("Veil trusted the solver: set veil.smt.trust to false".to_owned());
    }
    if text.contains('❌') || text.contains("error:") || text.contains("error(") {
        return Err("Veil rejected the model".to_owned());
    }
    let proved = text
        .lines()
        .filter(|l| l.contains("...") && l.contains('✅'))
        .count();
    let goals = text.lines().filter(|l| l.contains("...")).count();
    if proved == 0 || proved != goals {
        return Err(format!("{proved} of {goals} Veil goals proved"));
    }
    Ok(format!("{proved} goals proved for unbounded state"))
}

/// Sum the passing tests, refuse ignored ones.
pub fn tests(text: &str) -> Verdict {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("test result:"))
        .collect();
    if lines
        .iter()
        .any(|l| number_before(l, " failed") != Some(0) || number_before(l, " ignored") != Some(0))
    {
        return Err("failed or ignored tests".to_owned());
    }
    positive(
        Some(
            lines
                .iter()
                .filter_map(|l| number_before(l, " passed"))
                .sum(),
        ),
        "tests",
    )
    .map(|n| format!("{n} tests passed"))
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
    fn veil_needs_kernel_checked_goals() {
        assert!(veil("  conservation ... ✅\n").is_ok());
        assert!(veil("  conservation ... ❌\n").is_err());
        assert!(veil("  a ... ✅\n  b ... ?\n").is_err());
        assert!(veil("  a ... ✅\nwarning: Trusting SMT solver for 1 goals").is_err());
        assert!(veil("").is_err());
    }

    #[test]
    fn ignored_tests_are_failures() {
        let line = "test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured";
        assert!(tests(line).is_ok());
        assert!(tests(&line.replace("0 ignored", "1 ignored")).is_err());
        assert!(tests(&line.replace("7 passed", "0 passed")).is_err());
        assert!(tests("").is_err());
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
