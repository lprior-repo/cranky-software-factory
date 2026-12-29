use crate::core::GpuPair;
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub tracker: PathBuf,
    pub reserve_tracker: Option<PathBuf>,
    pub reserve_prefix: String,
    pub base: PathBuf,
    pub remote: String,
    pub branch: String,
    pub prefix: String,
    pub campaign: PathBuf,
    pub state: PathBuf,
    pub workflow: PathBuf,
    pub reserve_workflow: Option<PathBuf>,
    pub verus: PathBuf,
    pub reference: PathBuf,
    pub catalog: PathBuf,
    pub catalog_inputs: Vec<String>,
    pub catalog_build: Vec<String>,
    pub actor: String,
    pub bd: String,
    pub git: String,
    pub fabro: String,
    pub start: Vec<String>,
    pub first: Vec<String>,
    pub tries: usize,
    pub max_parallel: usize,
    pub balance_gpus: bool,
    pub poll_seconds: u64,
    pub watch_seconds: u64,
    pub max_run_seconds: u64,
    pub min_free_gb: u64,
    pub disks: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        let start = "run --detach --environment local --label csf=feed --label csf-feed={key} \
            -I bead={id} -I tracker={tracker} -I reference={reference} \
            -I catalog={catalog} {workflow}";
        let inputs = "crates/catalog-tool crates/harness crates/core scripts/catalog-inputs Cargo.toml Cargo.lock \
            models.lock moon.yml .gitmodules .gitattributes .local/aws-models";
        Self {
            tracker: "~/.local/share/csf/live-tracker".into(),
            reserve_tracker: None,
            reserve_workflow: None,
            reserve_prefix: "reserve-".into(),
            base: "~/.local/share/csf/aws-inventory-v2".into(),
            remote: "https://github.com/lprior-repo/aws-inventory-v2.git".into(),
            branch: "main".into(),
            prefix: "aws-inventory-v2-".into(),
            campaign: "~/.local/state/aiv2-campaign-1222".into(),
            state: "~/.local/state/csf-feed".into(),
            workflow: "~/src/cranky-software-factory/.fabro/workflows/aws-inventory/workflow.toml"
                .into(),
            verus: "~/.local/share/verus/0.2026.12.06.d8ac11a/verus-x86-linux/verus".into(),
            reference: "~/src/cranky-software-factory/reference/holds".into(),
            catalog: "~/.local/share/csf/catalog".into(),
            catalog_inputs: inputs.split(' ').map(str::to_owned).collect(),
            catalog_build: [
                "git lfs install --local",
                "git fetch --no-tags origin fabcbd702dad135aace124ae477add0685afc99e",
                "git lfs fetch origin fabcbd702dad135aace124ae477add0685afc99e",
                "moon run --force aws-inventory:catalog-bootstrap",
            ]
            .map(str::to_owned)
            .to_vec(),
            actor: "csf-feed".into(),
            bd: "bd".into(),
            git: "git".into(),
            fabro: "~/.local/bin/fabro".into(),
            start: start.split(' ').map(str::to_owned).collect(),
            first: Vec::new(),
            tries: 2,
            max_parallel: 1,
            balance_gpus: false,
            poll_seconds: 60,
            watch_seconds: 15,
            max_run_seconds: 14400,
            min_free_gb: 100,
            disks: vec!["~/.local/share/csf".into(), "~/.fabro/storage".into()],
        }
    }
}

fn expand(path: &Path, home: &Path) -> PathBuf {
    path.strip_prefix("~")
        .map_or_else(|_| path.to_owned(), |rest| home.join(rest))
}

fn real(path: &Path) -> PathBuf {
    match (fs::canonicalize(path), path.parent(), path.file_name()) {
        (Ok(real), _, _) => real,
        (Err(_), Some(parent), Some(name)) => real(parent).join(name),
        (Err(_), Some(parent), None) if path.ends_with("..") => {
            let mut resolved = real(parent);
            resolved.pop();
            resolved
        }
        _ => path.to_owned(),
    }
}

impl Config {
    pub fn is_reserve(&self, id: &str) -> bool {
        id.starts_with(&self.reserve_prefix)
    }

    pub fn tracker_for(&self, id: &str) -> Result<&Path, String> {
        if self.is_reserve(id) {
            self.reserve_tracker
                .as_deref()
                .ok_or_else(|| format!("reserve_tracker is not configured for {id}"))
        } else if id.starts_with(&self.prefix) {
            Ok(&self.tracker)
        } else {
            Err(format!("unknown tracker prefix for {id}"))
        }
    }

    pub fn short<'a>(&self, id: &'a str) -> &'a str {
        id.strip_prefix(&self.prefix)
            .or_else(|| id.strip_prefix(&self.reserve_prefix))
            .map_or(id, std::convert::identity)
    }

    fn workflow_for(&self, id: &str) -> &Path {
        if let Some(path) = &self.reserve_workflow {
            let short = self.short(id);
            if self.is_reserve(id)
                && short.strip_prefix("rv").is_some_and(|digits| {
                    digits.len() == 4
                        && digits.bytes().all(|byte| byte.is_ascii_digit())
                        && ("0001"..="0400").contains(&digits)
                })
            {
                return path;
            }
        }
        &self.workflow
    }

    pub fn arguments(&self, id: &str, key: &str, pair: Option<GpuPair>) -> Vec<String> {
        let tracker = if self.is_reserve(id) {
            let Ok(path) = self.tracker_for(id) else {
                return Vec::new();
            };
            path
        } else {
            self.tracker.as_path()
        };
        let holes = [
            ("{id}", self.short(id).to_owned()),
            ("{key}", key.to_owned()),
            ("{workflow}", self.workflow_for(id).display().to_string()),
            ("{tracker}", tracker.display().to_string()),
            ("{verus}", self.verus.display().to_string()),
            ("{reference}", self.reference.display().to_string()),
            ("{catalog}", self.catalog.display().to_string()),
        ];
        let fill = |arg: &String| {
            holes
                .iter()
                .fold(arg.clone(), |arg, (hole, value)| arg.replace(hole, value))
        };
        let mut args = vec!["--json".to_owned()];
        for arg in &self.start {
            if arg == "{workflow}" {
                if let Some(pair) = pair {
                    args.extend(["-I".to_owned(), pair.input().to_owned()]);
                }
            }
            args.push(fill(arg));
        }
        args
    }

    fn required_verus(&self) -> Option<&PathBuf> {
        self.start
            .iter()
            .any(|arg| arg.contains("{verus}"))
            .then_some(&self.verus)
    }

    pub fn missing(&self) -> Option<String> {
        [&self.workflow, &self.reference]
            .into_iter()
            .chain(self.required_verus())
            .chain(&self.reserve_workflow)
            .find(|path| !path.exists())
            .map(|path| format!("{} does not exist", path.display()))
    }

    pub fn load(path: Option<&str>) -> Result<Self, String> {
        let home = PathBuf::from(env::var("HOME").map_err(|_| "HOME is not set")?);
        let fallback = home.join(".config/csf-feed.toml");
        let text = match path {
            Some(path) => fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
            None if fallback.exists() => {
                fs::read_to_string(&fallback).map_err(|e| e.to_string())?
            }
            None => String::new(),
        };
        Self::parse(&text, &home)
    }

    fn parse(text: &str, home: &Path) -> Result<Self, String> {
        let mut config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        for path in [
            &mut config.tracker,
            &mut config.base,
            &mut config.campaign,
            &mut config.state,
            &mut config.workflow,
            &mut config.verus,
            &mut config.reference,
            &mut config.catalog,
        ]
        .into_iter()
        .chain(&mut config.reserve_tracker)
        .chain(&mut config.reserve_workflow)
        .chain(&mut config.disks)
        {
            *path = expand(path, home);
        }
        for program in [&mut config.bd, &mut config.git, &mut config.fabro] {
            *program = expand(Path::new(program), home)
                .to_string_lossy()
                .into_owned();
        }
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        if self.reserve_workflow.is_some() {
            if self.reserve_tracker.is_none() {
                return Err("reserve_workflow requires reserve_tracker".into());
            }
            let mut slots = self.start.iter().filter(|arg| arg.contains("{workflow}"));
            if slots.next().map(String::as_str) != Some("{workflow}") || slots.next().is_some() {
                return Err("reserve_workflow requires one standalone {workflow}".into());
            }
        }
        if self.balance_gpus
            && (self.start.iter().filter(|s| *s == "{workflow}").count() != 1
                || self.start.iter().any(|s| s.contains("gpu_pair=")))
        {
            return Err("balance_gpus requires one standalone {workflow} and owns gpu_pair".into());
        }
        if !(1..=8).contains(&self.max_parallel) {
            return Err("max_parallel must be between 1 and 8".to_owned());
        }
        let (base, tracker) = (real(&self.base), real(&self.tracker));
        let paths = [
            &self.base,
            &self.tracker,
            &self.state,
            &self.workflow,
            &self.reference,
            &self.catalog,
        ];
        if paths
            .into_iter()
            .chain(self.required_verus())
            .chain(&self.reserve_tracker)
            .chain(&self.reserve_workflow)
            .any(|p| !p.is_absolute())
        {
            return Err("paths must be absolute or start with ~/".to_owned());
        }
        if base.starts_with(&tracker) || tracker.starts_with(&base) {
            return Err("the base clone overlaps the tracker checkout".to_owned());
        }
        let catalog = real(&self.catalog);
        if self.prefix.trim().is_empty()
            || self.reserve_prefix.trim().is_empty()
            || self.prefix.starts_with(&self.reserve_prefix)
            || self.reserve_prefix.starts_with(&self.prefix)
        {
            return Err(
                "prefix and reserve_prefix must be nonempty and non-overlapping".to_owned(),
            );
        }
        if let Some(path) = &self.reserve_tracker {
            let reserve = real(path);
            if [&base, &tracker, &catalog, &real(&self.state)]
                .into_iter()
                .any(|other| reserve.starts_with(other) || other.starts_with(&reserve))
            {
                return Err(
                    "reserve_tracker overlaps the tracker, base, catalog or state".to_owned(),
                );
            }
        }
        if [&base, &tracker]
            .iter()
            .any(|other| catalog.starts_with(other) || other.starts_with(&catalog))
        {
            return Err("the catalog overlaps a checkout".to_owned());
        }
        if self.actor.trim().is_empty() {
            return Err("actor is empty".to_owned());
        }
        if self.watch_seconds == 0
            || self.poll_seconds == 0
            || self.tries == 0
            || self.max_run_seconds == 0
        {
            return Err(
                "tries, poll_seconds, watch_seconds and max_run_seconds must be positive"
                    .to_owned(),
            );
        }
        if let Some(arg) = self
            .arguments(&format!("{}x", self.prefix), "x", None)
            .iter()
            .find(|arg| arg.contains('{'))
        {
            return Err(format!("start has an unknown placeholder: {arg}"));
        }
        for hole in ["{id}", "{key}"]
            .into_iter()
            .chain(self.reserve_tracker.as_ref().map(|_| "{tracker}"))
        {
            if !self.start.iter().any(|arg| arg.contains(hole)) {
                return Err(format!("start has no {hole}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_legacy_launches_require_verus() -> Result<(), String> {
        let home = Path::new("/nowhere/home");
        let settings = "workflow='/'\nreference='/'\nverus='~/missing'";
        let default = Config::parse(settings, home)?;
        assert_eq!(default.missing(), None);
        let legacy = Config::parse(
            &format!("{settings}\nstart=['{{id}}', '{{key}}', 'verus={{verus}}']"),
            home,
        )?;
        assert_eq!(
            legacy.missing().as_deref(),
            Some("/nowhere/home/missing does not exist")
        );
        assert_eq!(
            legacy.arguments("a", "key", None),
            ["--json", "a", "key", "verus=/nowhere/home/missing"]
        );
        Ok(())
    }

    #[test]
    fn max_parallel_defaults_to_one_and_accepts_only_one_through_eight() -> Result<(), String> {
        let parse = |text: &str| Config::parse(text, Path::new("/nowhere/home"));
        assert_eq!(parse("")?.max_parallel, 1);
        for limit in 1..=8 {
            assert_eq!(
                parse(&format!("max_parallel = {limit}"))?.max_parallel,
                limit
            );
        }
        for invalid in ["-1", "0", "9", "1.5", "'2'"] {
            assert!(
                parse(&format!("max_parallel = {invalid}")).is_err(),
                "{invalid}"
            );
        }
        Ok(())
    }

    #[test]
    fn max_run_seconds_defaults_to_four_hours_and_must_be_positive() -> Result<(), String> {
        let parse = |text: &str| Config::parse(text, Path::new("/nowhere/home"));
        assert_eq!(parse("")?.max_run_seconds, 14400);
        for limit in [1, 3600, 14400] {
            assert_eq!(
                parse(&format!("max_run_seconds = {limit}"))?.max_run_seconds,
                limit
            );
        }
        for invalid in ["-1", "0", "1.5", "'14400'"] {
            assert!(
                parse(&format!("max_run_seconds = {invalid}")).is_err(),
                "{invalid}"
            );
        }
        Ok(())
    }

    #[test]
    fn defaults_expand_and_bad_settings_are_refused() {
        let home = Path::new("/nowhere/home");
        let parse = |text: &str| Config::parse(text, home);
        assert!(
            parse("").is_ok_and(|c| c.base == home.join(".local/share/csf/aws-inventory-v2")
                && c.tracker == home.join(".local/share/csf/live-tracker"))
        );
        for bad in [
            "base = '~/.local/share/csf/live-tracker'",
            "base = '~/.local/share/csf/live-tracker/base'",
            "base = '~/.local/share/csf'",
            "base = 'relative'",
            "start = ['run', '{id}']",
            "start = ['{id}', '{key}', '{typo}']",
            "catalog = '~/.local/share/csf/live-tracker/catalog'",
            "actor = ''",
            "tries = 0",
            "max_run_seconds = 0",
            "typo = 1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reserve_workflow_only_routes_exact_reserve_ids_in_range() -> Result<(), String> {
        let home = Path::new("/nowhere/home");
        let settings =
            "reserve_tracker='~/backup'\nreserve_prefix='extra-'\nworkflow='/'\nreference='/'";
        let default = Config::parse(settings, home)?;
        assert!(default.reserve_workflow.is_none());
        assert_eq!(default.workflow_for("extra-rv0001"), Path::new("/"));
        let config = Config::parse(&format!("{settings}\nreserve_workflow='~/alternate'"), home)?;
        assert_eq!(
            config.missing().as_deref(),
            Some("/nowhere/home/alternate does not exist")
        );
        let workflow = |id| config.arguments(id, "key", None).pop();
        for id in ["extra-rv0001", "extra-rv0234", "extra-rv0400"] {
            assert_eq!(
                workflow(id).as_deref(),
                Some("/nowhere/home/alternate"),
                "{id}"
            );
        }
        for id in [
            "aws-inventory-v2-rv0001",
            "rv0001",
            "extra-rv0000",
            "extra-rv0401",
            "extra-rv001",
            "extra-rv00001",
            "extra-rv01a2",
            "extra-rv+001",
            "extra-rv0001x",
            "extra-RV0001",
        ] {
            assert_eq!(workflow(id).as_deref(), Some("/"), "{id}");
        }
        Ok(())
    }

    #[test]
    fn reserve_workflow_requires_absolute_path_tracker_and_one_standalone_slot() {
        let parse = |text: &str| Config::parse(text, Path::new("/nowhere/home"));
        assert!(parse("reserve_workflow='~/alternate'").is_err());
        assert!(parse("reserve_tracker='~/backup'\nreserve_workflow='relative'").is_err());
        let settings = "reserve_tracker='~/backup'\nreserve_workflow='~/alternate'";
        for slots in [
            "",
            ", 'file={workflow}'",
            ", '{workflow}', '{workflow}'",
            ", '{workflow}', 'file={workflow}'",
        ] {
            let text = format!("{settings}\nstart=['{{id}}','{{key}}','{{tracker}}'{slots}]");
            assert!(parse(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn reserve_briefs_use_the_full_prefix_and_matching_tracker() -> Result<(), String> {
        let home = Path::new("/nowhere/home");
        let config = Config::parse(
            "tracker = '~/primary'\nreserve_tracker = '~/backup'\nreserve_prefix = 'extra-work-'",
            home,
        )?;
        assert!(config.is_reserve("extra-work-42"));
        assert!(!config.is_reserve("extra-42"));
        assert!(!config.is_reserve("aws-inventory-v2-extra-work-42"));
        assert!(config.tracker_for("extra-42").is_err());
        assert_eq!(config.short("extra-42"), "extra-42");
        for (id, directory) in [
            ("aws-inventory-v2-42", "primary"),
            ("extra-work-42", "backup"),
        ] {
            let path = home.join(directory);
            assert_eq!(config.tracker_for(id)?, path.as_path());
            let args = config.arguments(id, "key", None);
            assert!(args.iter().any(|arg| arg == "bead=42"));
            assert!(args.contains(&format!("tracker={}", path.display())));
        }
        Ok(())
    }

    #[test]
    fn reserve_is_optional_but_never_routes_to_primary_when_missing() -> Result<(), String> {
        let config = Config::parse("start = ['{id}', '{key}']", Path::new("/nowhere/home"))?;
        assert!(config.reserve_tracker.is_none());
        assert!(config.is_reserve("reserve-42"));
        assert!(config.tracker_for("reserve-42").is_err());
        assert!(config.arguments("reserve-42", "key", None).is_empty());
        assert_eq!(config.arguments("x", "key", None), ["--json", "x", "key"]);
        Ok(())
    }

    #[test]
    fn reserve_requires_isolated_paths_prefixes_and_tracker_placeholder() {
        let parse = |text: &str| Config::parse(text, Path::new("/nowhere/home"));
        for invalid in [
            "relative",
            "~/.local/share/csf",
            "~/.local/share/csf/live-tracker",
            "~/.local/share/csf/aws-inventory-v2/sub",
            "~/.local/share/csf/catalog/sub",
            "~/.local/state/csf-feed",
            "~/other/../.local/state/csf-feed",
        ] {
            assert!(
                parse(&format!("reserve_tracker = '{invalid}'")).is_err(),
                "{invalid}"
            );
        }
        for invalid in [
            "prefix = ''",
            "reserve_prefix = ' '",
            "prefix = 'reserve-'",
            "prefix = 'res'",
            "prefix = 'reserve-more-'",
            "start = ['{id}', '{key}']",
            "reserve_prefix = 'x'\nstart = ['{id}', '{key}', '{tracker}', '{unknown}']",
        ] {
            assert!(
                parse(&format!("reserve_tracker = '~/backup'\n{invalid}")).is_err(),
                "{invalid}"
            );
        }
    }
}
