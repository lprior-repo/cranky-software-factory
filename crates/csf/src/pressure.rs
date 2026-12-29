use std::path::{Component, Path};

pub(crate) fn mutation_jobs(requested: usize) -> usize {
    capacity(requested, |path| std::fs::read_to_string(path).ok())
}

fn avg60(text: &str, kind: &str) -> Option<f64> {
    let line = text
        .lines()
        .find(|line| line.split_whitespace().next() == Some(kind))?;
    let value = line
        .split_whitespace()
        .find_map(|field| field.strip_prefix("avg60="))?
        .parse()
        .ok()?;
    (0.0..=100.0).contains(&value).then_some(value)
}

fn capacity(requested: usize, read: impl Fn(&Path) -> Option<String>) -> usize {
    let mut jobs = requested;
    for (path, kind, high) in [
        ("/proc/pressure/io", "full", 10.0),
        ("/proc/pressure/cpu", "some", 40.0),
        ("/proc/pressure/memory", "full", 1.0),
    ] {
        if let Some(value) = read(Path::new(path)).and_then(|text| avg60(&text, kind)) {
            if value >= high {
                return jobs.min(1);
            }
            if value >= high / 2.0 {
                jobs = jobs.min(2);
            }
        }
    }

    let membership = read(Path::new("/proc/self/cgroup")).unwrap_or_default();
    let Some(group) = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
    else {
        return jobs;
    };
    let group = Path::new(group);
    if !group
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return jobs;
    }
    let bytes = |path: &Path| read(path)?.trim().parse::<u64>().ok().map(u128::from);
    for ancestor in group.ancestors() {
        let dir = Path::new("/sys/fs/cgroup").join(ancestor);
        let Some(limit) = bytes(&dir.join("memory.max")) else {
            continue;
        };
        let Some(used) = bytes(&dir.join("memory.current")) else {
            continue;
        };
        if used * 10 > limit * 9 {
            return jobs.min(1);
        }
        if limit > 0 && used * 10 >= limit * 8 {
            jobs = jobs.min(2);
        }
    }
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn psi(requested: usize, source: &str, text: &str) -> usize {
        capacity(requested, |path| {
            path.ends_with(source).then(|| text.to_owned())
        })
    }

    #[test]
    fn r1_pressure_caps_jobs_and_recovers() {
        assert_eq!(psi(8, "cpu", "some avg10=99 avg60=19.99"), 8);
        assert_eq!(psi(8, "cpu", "some avg60=20"), 2);
        assert_eq!(psi(8, "cpu", "some avg60=40"), 1);
        assert_eq!(psi(8, "memory", "full avg60=1"), 1);
        assert_eq!(psi(8, "io", "full avg60=10"), 1);
        assert_eq!(psi(8, "io", "some avg60=90\nfull avg60=0.01"), 8);
        assert_eq!(psi(1, "io", "full avg60=5"), 1);
        assert_eq!(psi(0, "io", "full avg60=10"), 0);
    }

    #[test]
    fn r1_unavailable_readings_preserve_request() {
        assert_eq!(capacity(9, |_| None), 9);
        for text in [
            "full avg10=80",
            "full avg60=bad",
            "full avg60=101",
            "full avg60=inf",
        ] {
            assert_eq!(psi(9, "memory", text), 9);
        }
    }

    #[test]
    fn r1_unlimited_child_inherits_ancestor_pressure() {
        let jobs = |current: &str| {
            capacity(6, |path| {
                Some(
                    match path.to_str()? {
                        "/proc/self/cgroup" => "0::/parent/child\n",
                        "/sys/fs/cgroup/parent/child/memory.max" => "max\n",
                        "/sys/fs/cgroup/parent/memory.max" => "100\n",
                        "/sys/fs/cgroup/parent/memory.current" => current,
                        _ => return None,
                    }
                    .to_owned(),
                )
            })
        };
        assert_eq!(jobs("91"), 1);
        assert_eq!(jobs("90"), 2);
        assert_eq!(jobs("80"), 2);
        assert_eq!(jobs("79"), 6);
        assert_eq!(jobs("bad"), 6);
    }
}
