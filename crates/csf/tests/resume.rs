const GRAPH: &str = include_str!("../../../.fabro/workflows/aws-inventory/workflow.fabro");
const RESUME: &str = include_str!("../../../.fabro/workflows/aws-inventory/prompts/resume.md");

fn node(name: &str) -> Result<&'static str, String> {
    GRAPH
        .split_once(&format!("\n    {name} [\n"))
        .and_then(|(_, rest)| rest.split_once("\n    ]"))
        .map(|(body, _)| body)
        .ok_or_else(|| format!("missing node {name}"))
}

#[test]
fn r1_retries_recover_in_place_then_return_to_verification() -> Result<(), String> {
    for (stage, prompt) in [
        (
            "implement",
            include_str!("../../../.fabro/workflows/aws-inventory/prompts/implement.md"),
        ),
        (
            "fix",
            include_str!("../../../.fabro/workflows/aws-inventory/prompts/fix.md"),
        ),
    ] {
        assert!(node(stage)?.contains("max_retries=0"));
        assert!(GRAPH.contains(&format!(
            r#"{stage} -> wait_{stage} [label="Agent failed", condition="outcome=failed"]"#
        )));
        assert!(GRAPH.contains(&format!("wait_{stage} -> resume_{stage} -> {stage}")));
        assert!(GRAPH.contains(&format!("\n    {stage} -> verify\n")));
        let snapshot = node(&format!("resume_{stage}"))?;
        for required in [
            "context.spec_seal",
            "git status --short -uall",
            "git diff --stat",
            "$BASE",
            ".csf/logs/$ID",
            ".csf/resume-$ID",
            "head -c 3000",
        ] {
            assert!(snapshot.contains(required), "{stage}: missing {required}");
        }
        for forbidden in [
            "git reset",
            "git clean",
            "git checkout",
            "git read-tree",
            "git restore",
            "csf repo freeze",
        ] {
            assert!(!snapshot.contains(forbidden), "{stage}: {forbidden}");
        }
        assert!(prompt.contains(r#"{% include "resume.md" %}"#));
    }
    for required in [
        "before edits or builds",
        "prior diff",
        "log summaries",
        "40 lines and 3000 bytes",
        "Never skip verification or certification",
    ] {
        assert!(RESUME.contains(required), "missing {required}");
    }
    assert!(node("certify")?.contains("goal_gate=true"));
    Ok(())
}
