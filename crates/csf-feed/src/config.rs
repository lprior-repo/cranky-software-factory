use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub tracker: PathBuf,
    pub base: PathBuf,
    pub remote: String,
    pub branch: String,
    pub prefix: String,
    pub campaign: PathBuf,
    pub state: PathBuf,
    pub workflow: PathBuf,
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
    pub poll_seconds: u64,
    pub watch_seconds: u64,
    pub min_free_gb: u64,
    pub disks: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        let start = "run --detach --environment local --label csf=feed --label csf-feed={key} \
            -I bead={id} -I tracker={tracker} -I verus={verus} -I reference={reference} \
            -I catalog={catalog} {workflow}";
        let inputs = "crates/catalog-tool crates/harness crates/core scripts/catalog-inputs Cargo.toml Cargo.lock \
            models.lock moon.yml .gitmodules .gitattributes .local/aws-models";
        Self {
            tracker: "~/.local/share/csf/live-tracker".into(),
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
            poll_seconds: 300,
            watch_seconds: 60,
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
        _ => path.to_owned(),
    }
}

impl Config {
    pub fn short<'a>(&self, id: &'a str) -> &'a str {
        id.strip_prefix(&self.prefix).unwrap_or(id)
    }

    pub fn arguments(&self, id: &str, key: &str) -> Vec<String> {
        let holes = [
            ("{id}", self.short(id).to_owned()),
            ("{key}", key.to_owned()),
            ("{workflow}", self.workflow.display().to_string()),
            ("{tracker}", self.tracker.display().to_string()),
            ("{verus}", self.verus.display().to_string()),
            ("{reference}", self.reference.display().to_string()),
            ("{catalog}", self.catalog.display().to_string()),
        ];
        let fill = |arg: &String| {
            holes
                .iter()
                .fold(arg.clone(), |arg, (hole, value)| arg.replace(hole, value))
        };
        ["--json".to_owned()]
            .into_iter()
            .chain(self.start.iter().map(fill))
            .collect()
    }

    pub fn missing(&self) -> Option<String> {
        [&self.workflow, &self.verus, &self.reference]
            .into_iter()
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
        if !(1..=8).contains(&self.max_parallel) {
            return Err("max_parallel must be between 1 and 8".to_owned());
        }
        let (base, tracker) = (real(&self.base), real(&self.tracker));
        let paths = [
            &self.base,
            &self.tracker,
            &self.state,
            &self.workflow,
            &self.verus,
            &self.reference,
            &self.catalog,
        ];
        if paths.iter().any(|p| !p.is_absolute()) {
            return Err("paths must be absolute or start with ~/".to_owned());
        }
        if base.starts_with(&tracker) || tracker.starts_with(&base) {
            return Err("the base clone overlaps the tracker checkout".to_owned());
        }
        let catalog = real(&self.catalog);
        if [&base, &tracker]
            .iter()
            .any(|other| catalog.starts_with(other) || other.starts_with(&catalog))
        {
            return Err("the catalog overlaps a checkout".to_owned());
        }
        if self.actor.trim().is_empty() {
            return Err("actor is empty".to_owned());
        }
        if self.watch_seconds == 0 || self.poll_seconds == 0 || self.tries == 0 {
            return Err("tries, poll_seconds and watch_seconds must be positive".to_owned());
        }
        if let Some(arg) = self
            .arguments("x", "x")
            .iter()
            .find(|arg| arg.contains('{'))
        {
            return Err(format!("start has an unknown placeholder: {arg}"));
        }
        for hole in ["{id}", "{key}"] {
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
            "typo = 1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
