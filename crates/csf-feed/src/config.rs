//! Settings. Every field has a default, and `~/` means the home directory.

use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Checkout that holds the tracker. Only `bd` and read-only `git` run here.
    pub tracker: PathBuf,
    /// The feeder's own clone. It is reset on every refresh.
    pub base: PathBuf,
    pub remote: String,
    pub branch: String,
    /// Prefix of tracker ids. The campaign, the workflow and result branches leave it out.
    pub prefix: String,
    /// State of the other campaign, never written. Empty means there is none.
    pub campaign: PathBuf,
    pub state: PathBuf,
    pub workflow: PathBuf,
    /// Verus binary that the target repository needs.
    pub verus: PathBuf,
    /// Finished project that the workflow shows as an example.
    pub reference: PathBuf,
    /// Generated `catalog/` of the target repository. Git ignores it, so a clone has none.
    /// The feeder rebuilds it, and keeps the commit it was built from in a `.commit` file beside it.
    pub catalog: PathBuf,
    /// Paths in the target repository that the catalog is made from.
    pub catalog_inputs: Vec<String>,
    /// Commands that write `catalog/` in the base clone, one per entry, split at spaces.
    pub catalog_build: Vec<String>,
    /// Name the claims are made under. Nobody else may use it.
    pub actor: String,
    pub bd: String,
    pub git: String,
    pub fabro: String,
    /// Arguments that start a run. `{id}` (without the prefix), `{key}`, `{workflow}`, `{tracker}`,
    /// `{verus}`, `{reference}` and `{catalog}` are filled in.
    pub start: Vec<String>,
    /// Items to take ahead of the ranking, in this order, with or without the prefix.
    pub first: Vec<String>,
    pub tries: usize,
    pub poll_seconds: u64,
    /// Below the tracker's five minute lease, because each look renews it.
    pub watch_seconds: u64,
    pub min_free_gb: u64,
    /// Places whose free space matters.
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
            tracker: "~/src/aws-inventory-v2".into(),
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
                // Forced, because a cached result would write no files into a clean clone.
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

/// Resolves links in the part of the path that exists.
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

    /// The command line that starts a run, without the program.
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

    /// The first thing a run needs that is not there.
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

    /// The base clone gets reset, so it must never touch the tracker checkout.
    fn check(&self) -> Result<(), String> {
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
        // The catalog directory gets replaced.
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
    fn defaults_expand_and_bad_settings_are_refused() {
        let home = Path::new("/nowhere/home");
        let parse = |text: &str| Config::parse(text, home);
        assert!(parse("").is_ok_and(|c| c.base == home.join(".local/share/csf/aws-inventory-v2")));
        for bad in [
            "base = '~/src/aws-inventory-v2'",
            "base = '~/src/aws-inventory-v2/base'",
            "base = '~/src'",
            "base = 'relative'",
            "start = ['run', '{id}']",
            "start = ['{id}', '{key}', '{typo}']",
            "catalog = '~/src/aws-inventory-v2/catalog'",
            "actor = ''",
            "tries = 0",
            "typo = 1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
