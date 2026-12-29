use serde_json::{json, Value};
use std::{fs, io, process::Command, thread, time::Duration};

pub(super) fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd, item, tracker] if cmd == "brief" => brief(item, tracker, None),
        [cmd, item, tracker, verus] if cmd == "brief" => brief(item, tracker, Some(verus)),
        [cmd] if cmd == "tally" => {
            let results: Vec<Value> =
                serde_json::from_reader(io::stdin().lock()).map_err(|e| e.to_string())?;
            print!("{}", tally(&results));
            Ok(())
        }
        _ => Err("usage: csf-contract brief ITEM TRACKER [VERUS] | tally".into()),
    }
}

fn show(item: &str, tracker: &str) -> Result<Value, String> {
    for attempt in 1..=5 {
        let got = Command::new("timeout")
            .args([
                "-s",
                "KILL",
                "120",
                "bd",
                "-C",
                tracker,
                "--readonly",
                "show",
                item,
                "--json",
            ])
            .output()
            .map_err(|e| format!("bd show: {e}"))?;
        if got.status.success() {
            let items: Vec<Value> =
                serde_json::from_slice(&got.stdout).map_err(|e| format!("bd show: {e}"))?;
            return requested_item(items, item);
        }
        if attempt == 5 {
            let error = String::from_utf8_lossy(&got.stderr);
            let tail: String = error
                .chars()
                .skip(error.chars().count().saturating_sub(500))
                .collect();
            return Err(format!("bd show failed: {}: {tail}", got.status));
        }
        thread::sleep(Duration::from_secs(10));
    }
    Err("bd show failed".into())
}

fn requested_item(mut items: Vec<Value>, item: &str) -> Result<Value, String> {
    let bead = items.pop().ok_or("bd show returned no item")?;
    let id = field(&bead, "id");
    if !items.is_empty() || (id != item && !id.ends_with(&format!("-{item}"))) {
        return Err(format!(
            "expected exactly one result for {item}, got {id:?}"
        ));
    }
    Ok(bead)
}

fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).map_or("", |s| s)
}

fn markdown(bead: &Value) -> Result<String, String> {
    if field(bead, "description").is_empty() && field(bead, "acceptance_criteria").is_empty() {
        return Err("the item has no description and no acceptance criteria".into());
    }
    let id = bead
        .get("id")
        .and_then(Value::as_str)
        .ok_or("missing bead id")?;
    let mut text = format!("# {id}: {}\n", field(bead, "title"));
    for (key, heading) in [
        ("description", "Description"),
        ("design", "Design"),
        ("acceptance_criteria", "Acceptance criteria"),
        ("notes", "Notes"),
    ] {
        let body = field(bead, key);
        if !body.is_empty() {
            text.push_str(&format!("\n## {heading}\n\n{body}\n"));
        }
    }
    if let Some(deps) = bead.get("dependencies").filter(|v| !v.is_null()) {
        let deps = deps.as_array().ok_or("invalid dependencies")?;
        if !deps.is_empty() {
            text.push_str("\n## Depends on\n\n");
            for dep in deps {
                text.push_str(&format!(
                    "- {}: {}\n",
                    field(dep, "id"),
                    field(dep, "title")
                ));
            }
        }
    }
    Ok(text)
}

fn quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }
}

fn git(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    let hash = String::from_utf8_lossy(&output.stdout);
    let hash = hash.trim();
    if !output.status.success()
        || !matches!(hash.len(), 40 | 64)
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(hash.to_owned())
}

fn brief(item: &str, tracker: &str, verus: Option<&str>) -> Result<(), String> {
    if item.is_empty()
        || !item
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err("bad item id".into());
    }
    let text = markdown(&show(item, tracker)?)?;
    let path = format!(".csf/brief/{item}.md");
    fs::create_dir_all(".csf/brief")
        .and_then(|()| fs::write(&path, &text))
        .map_err(|e| format!("{path}: {e}"))?;
    let base = git(&["rev-parse", "HEAD"])?;
    let blob = git(&["hash-object", "-w", &path])?;
    let mut env = format!("export CSF_BASE={base}\n");
    if let Some(path) = verus {
        env.push_str(&format!("export VERUS_BIN={}\n", quote(path)));
    }
    fs::write(".csf/env", env).map_err(|e| format!(".csf/env: {e}"))?;
    println!("{text}");
    println!(
        "{}",
        json!({"context_updates":{"base_seal":format!("{base} {blob}")}})
    );
    Ok(())
}

fn tally(results: &[Value]) -> String {
    let mut output = String::new();
    let mut overall = "satisfied";
    for who in ["red_team", "judge"] {
        let mut votes = Vec::new();
        let mut findings = Vec::new();
        for result in results.iter().filter(|r| field(r, "id") == who) {
            let Some(said) = result.get("context_updates") else {
                votes.push("missing");
                continue;
            };
            let vote = field(said, &format!("{who}_verdict"));
            votes.push(
                if vote == "rejected" || field(result, "status") == "succeeded" {
                    vote
                } else {
                    "missing"
                },
            );
            let finding = field(said, &format!("{who}_findings"));
            if !finding.is_empty() {
                findings.push(finding);
            }
        }
        let verdict = if votes.contains(&"rejected") {
            "rejected"
        } else if votes == ["satisfied"] {
            "satisfied"
        } else {
            "missing"
        };
        if verdict == "rejected" || overall == "satisfied" {
            overall = verdict;
        }
        if findings.is_empty() {
            findings.push("(no findings)");
        }
        output.push_str(&format!("## {who}: {verdict}\n{}\n", findings.join("\n")));
    }
    let route = json!({"context_updates":{"review_verdict":overall}});
    format!("{output}{route}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_requires_exactly_one_matching_issue() -> Result<(), String> {
        let bead = json!({"id":"project-aib16"});
        assert_eq!(requested_item(vec![bead.clone()], "aib16")?, bead);
        assert!(requested_item(vec![bead.clone()], "aib1").is_err());
        assert!(requested_item(vec![bead.clone(), bead], "aib16").is_err());
        assert!(requested_item(vec![], "aib16").is_err());
        Ok(())
    }

    #[test]
    fn brief_preserves_sections_and_requires_actionable_content() -> Result<(), String> {
        assert!(markdown(&json!({"id":"a","design":"only"})).is_err());
        assert_eq!(
            markdown(&json!({"id":"a","acceptance_criteria":"pass"}))?,
            "# a: \n\n## Acceptance criteria\n\npass\n"
        );
        let bead = json!({"id":"a","title":"Task","description":"one\ntwo","design":"plan","acceptance_criteria":"pass","notes":"note","dependencies":[{"id":"b","title":"First"},{"id":"c"}]});
        assert_eq!(markdown(&bead)?,"# a: Task\n\n## Description\n\none\ntwo\n\n## Design\n\nplan\n\n## Acceptance criteria\n\npass\n\n## Notes\n\nnote\n\n## Depends on\n\n- b: First\n- c: \n");
        Ok(())
    }

    #[test]
    fn shell_quotes_verus_path() {
        assert_eq!(quote("bin/verus"), "bin/verus");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a'b $cmd"), "'a'\"'\"'b $cmd'");
    }
}
