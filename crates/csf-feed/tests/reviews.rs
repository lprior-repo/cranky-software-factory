use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

type Check = Result<(), Box<dyn std::error::Error>>;

#[test]
fn workflows_route_parallel_results_through_native_tally() -> Check {
    for workflow in [
        include_str!("../../../.fabro/workflows/aws-inventory/workflow.fabro"),
        include_str!("../../../.fabro/workflows/verified-slice/workflow.fabro"),
    ] {
        let (node, _) = workflow
            .split_once("    tally [")
            .and_then(|(_, tail)| tail.split_once("\n    ]"))
            .ok_or("missing tally node")?;
        assert!(node.contains("stdin_source=\"context.parallel.results\""));
        assert!(node.contains("output_schema=\"routing\""));
        assert!(node.contains("script=\"csf-contract tally\""));
    }
    Ok(())
}

fn review(who: &str, status: &str, verdict: &str, finding: &str) -> Value {
    json!({
        "id": who,
        "status": status,
        "context_updates": {
            (format!("{who}_verdict")): verdict,
            (format!("{who}_findings")): finding,
        }
    })
}

fn check(results: Value, verdict: &str, finding: &str) -> Check {
    let mut child = Command::new(env!("CARGO_BIN_EXE_csf-contract"))
        .arg("tally")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("missing stdin")?
        .write_all(&serde_json::to_vec(&results)?)?;
    let output = child.wait_with_output()?;
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout)?;
    let route: Value = serde_json::from_str(text.lines().last().ok_or("missing route")?)?;
    assert_eq!(
        route,
        json!({"context_updates": {"review_verdict": verdict}}),
        "{text}"
    );
    assert!(text.contains(finding), "{text}");
    Ok(())
}

#[test]
fn a_failed_reviewer_can_block_but_never_approve() -> Check {
    let judge = review("judge", "succeeded", "satisfied", "");
    let attack = review("red_team", "failed", "rejected", "wrong account");
    check(
        json!([attack, judge]),
        "rejected",
        "## red_team: rejected\nwrong account",
    )?;
    check(json!([attack]), "rejected", "## judge: missing")?;
    let failed = review("red_team", "failed", "satisfied", "");
    check(json!([failed, judge]), "missing", "## red_team: missing")
}

#[test]
fn certification_requires_two_distinct_successful_approvals() -> Check {
    let judge = review("judge", "succeeded", "satisfied", "");
    let red = review("red_team", "succeeded", "satisfied", "");
    let unknown = review("judge", "succeeded", "maybe", "");
    let reject = review("judge", "succeeded", "rejected", "wrong region");
    check(json!([red]), "missing", "## judge: missing")?;
    check(json!([red, unknown]), "missing", "## judge: missing")?;
    check(json!([red, reject]), "rejected", "wrong region")?;
    check(json!([red, reject, judge]), "rejected", "wrong region")?;
    check(
        json!([judge, red, red]),
        "missing",
        "## red_team: missing\n(no findings)",
    )?;
    check(
        json!([red, reject, review("judge", "failed", "rejected", "other")]),
        "rejected",
        "wrong region\nother",
    )?;
    check(json!([judge, red]), "satisfied", "## judge: satisfied")
}
