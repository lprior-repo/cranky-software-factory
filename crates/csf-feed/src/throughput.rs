use crate::core::{End, GpuPair, Record, State};
use std::collections::BTreeSet;

fn window(records: &[Record], now: u64, hours: u32) -> String {
    let start = now.saturating_sub(u64::from(hours) * 3600);
    let mut kept = BTreeSet::new();
    let mut failed = 0;
    let mut withdrawn = 0;
    let mut needs_human = 0;
    for record in records.iter().filter(|r| (start..=now).contains(&r.at)) {
        match &record.end {
            End::Kept { .. } => {
                kept.insert(&record.id);
            }
            End::Failed { .. } => failed += 1,
            End::Withdrawn { .. } => withdrawn += 1,
            End::NeedsHuman { .. } => needs_human += 1,
        }
    }
    let tickets = kept.len();
    let rate = tickets as f64 / f64::from(hours);
    format!("{hours}h  kept={tickets} failed={failed} withdrawn={withdrawn} needs-human={needs_human} kept tickets/hour={rate:.2}")
}

pub fn report(state: &State, cap: usize, now: u64) -> String {
    let mut normal = 0;
    let mut reverse = 0;
    let mut unspecified = 0;
    for job in state.active() {
        match job.gpu_pair {
            Some(GpuPair::Normal) => normal += 1,
            Some(GpuPair::Reverse) => reverse += 1,
            None => unspecified += 1,
        }
    }
    let age = match state.scan.at {
        0 => "unknown".to_owned(),
        at => format!("{}s", now.saturating_sub(at)),
    };
    let mut lines = vec![
        format!("active={}/{cap} queue={} scan age={age}", state.active().count(), state.scan.waiting.len()),
        format!("GPU normal (5090 primary, 3090 review)={normal} reverse (3090 primary, 5090 review)={reverse} unspecified={unspecified}"),
        "Kept counts distinct ticket IDs per window. Failed, withdrawn and needs-human count attempts.".to_owned(),
    ];
    lines.extend([1, 6, 24].map(|hours| window(&state.records, now, hours)));
    if state.records.is_empty() {
        lines.push("No recorded history. Zeros do not establish inactivity.".to_owned());
    } else {
        lines.push(format!(
            "{} retained records. Truncated or missing history can understate full-window rates.",
            state.records.len()
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(id: &str, at: u64) -> Record {
        Record {
            id: id.to_owned(),
            at,
            base: String::new(),
            run: None,
            end: End::Kept {
                branch: String::new(),
                commit: String::new(),
                note: String::new(),
            },
        }
    }

    #[test]
    fn includes_both_boundaries_but_not_future_or_older_records() {
        let now = 100_000;
        for hours in [1, 6, 24] {
            let start = now - u64::from(hours) * 3600;
            let records = [
                kept("start", start),
                kept("now", now),
                kept("old", start - 1),
                kept("future", now + 1),
            ];
            assert!(window(&records, now, hours).contains("kept=2 "));
        }
    }

    #[test]
    fn only_kept_tickets_are_deduplicated() {
        let ticket = kept("a", 42);
        let failed = Record {
            end: End::Failed {
                reason: String::new(),
            },
            ..ticket.clone()
        };
        let withdrawn = Record {
            end: End::Withdrawn {
                reason: String::new(),
            },
            ..ticket.clone()
        };
        let human = Record {
            end: End::NeedsHuman {
                reason: String::new(),
            },
            ..ticket.clone()
        };
        let records = [
            ticket.clone(),
            ticket,
            failed.clone(),
            failed,
            withdrawn.clone(),
            withdrawn,
            human.clone(),
            human,
        ];
        assert_eq!(
            window(&records, 22000, 6),
            "6h  kept=0 failed=0 withdrawn=0 needs-human=0 kept tickets/hour=0.00"
        );
        assert_eq!(
            window(&records, 21600, 6),
            "6h  kept=1 failed=2 withdrawn=2 needs-human=2 kept tickets/hour=0.17"
        );
    }

    #[test]
    fn missing_history_and_scan_are_explicit() {
        let text = report(&State::default(), 4, 100_000);
        assert!(text.contains("active=0/4 queue=0 scan age=unknown"));
        assert!(text.contains("No recorded history"));
    }
}
