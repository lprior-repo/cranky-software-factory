use super::{make, output, repo_bench, stdout, write, Checked};
use std::{env, process::Command};

const GUARD: &str = r#"csf-contract batch \"$ID\" \"$TREE\" 2>&1"#;
const MODEL: &str = include_str!("AssessmentAib16.tla");
const GRAPH: &str = include_str!("../../../../.fabro/workflows/aws-inventory/workflow.fabro");

fn replay(model: &str, name: &str) -> Checked<String> {
    let bench = repo_bench(name)?;
    let dir = bench.project.join("specs/tla/assessment_aib16");
    make(&dir)?;
    let path = dir.join("AssessmentAib16.tla");
    write(&path, model)?;
    let git = |args: &[&str]| -> Checked<String> {
        let out = output(Command::new("git").current_dir(&bench.project).args(args))?;
        if !out.status.success() {
            return Err(format!("{out:?}"));
        }
        Ok(stdout(&out).trim().to_owned())
    };
    git(&["add", "specs"])?;
    let tree = git(&["write-tree"])?;
    write(&path, "not the sealed model")?;
    let guard = GUARD.replace("\\\"", "\"");
    let checked = output(
        Command::new("sh")
            .args(["-ec", &format!("{guard}\necho sealed")])
            .current_dir(&bench.project)
            .env("ID", "aib16")
            .env("TREE", tree),
    )?;
    let text = stdout(&checked);
    assert_eq!(
        checked.status.success(),
        text.ends_with("sealed\n"),
        "{text}"
    );
    Ok(text)
}

#[test]
fn streamlined_spec_gate_routes_veil_failures_to_repair() -> Checked {
    let (_, start) = GRAPH.split_once("    spec_gate [").ok_or("spec_gate")?;
    let (gate, _) = start.split_once("    fix_spec [").ok_or("fix_spec")?;
    let (_, after) = gate.split_once("csf repo spec").ok_or("no spec check")?;
    assert!(gate.contains("specs/veil/$ID"));
    for removed in [
        "csf-contract batch",
        "tlc",
        "specs/tla",
        "verus",
        "cargo-mutants",
    ] {
        assert!(!GRAPH.contains(removed), "{removed}");
    }
    assert!(
        include_str!("../../../../.fabro/workflows/aws-inventory/workflow.toml")
            .contains("CSF_REPO_PROFILE = \"streamlined\"")
    );
    assert!(after.contains("spec_seal"));
    assert!(GRAPH.contains("spec_gate -> fix_spec"));
    Ok(())
}

#[test]
fn batch_contract_rejects_wrong_verdict_and_vacuous_coverage() -> Checked {
    if !env::var("CSF_PROOF_DEFECTS").is_ok_and(|v| {
        v.split(',')
            .any(|gate| matches!(gate.trim(), "all" | "tla"))
    }) {
        super::say("SKIPPED     factory batch replay: run with CSF_PROOF_DEFECTS=tla");
        return Ok(());
    }
    let good = replay(MODEL, "batch-good")?;
    assert!(
        good.contains("PASS independent batch contract") && good.ends_with("sealed\n"),
        "{good}"
    );
    for (name, from, to, reason) in [
        (
            "batch-zero",
            "Bad(input')",
            "FALSE",
            "Invariant FactoryBatchVerdict is violated",
        ),
        (
            "batch-last",
            "Bad(input')",
            "(input'[Len(input')].classification \\in Kinds)",
            "Invariant FactoryBatchVerdict is violated",
        ),
        (
            "batch-sticky",
            "Bad(input')",
            "(rejected \\/ Bad(input'))",
            "Invariant FactoryBatchVerdict is violated",
        ),
        (
            "batch-absent",
            "<<Unknown(k), Known>>",
            "<<Known, Unknown(k)>>",
            "expected a reachable violation of NoUnknownThenKnown",
        ),
        (
            "batch-dropped",
            ":> 1)",
            ":> 0)",
            "Invariant FactoryZeroBucket is violated",
        ),
    ] {
        let bad = replay(&MODEL.replace(from, to), name)?;
        assert!(!bad.ends_with("sealed\n") && bad.contains(reason), "{bad}");
    }
    Ok(())
}
