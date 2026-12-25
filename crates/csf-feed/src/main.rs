//! `csf-feed`: keeps the factory supplied with one tracker item at a time.

mod config;
mod core;
mod feed;
mod world;

use config::Config;
use feed::Feed;
use std::process::ExitCode;

const USAGE: &str = "usage: csf-feed [--config FILE] <command>

  run      feed the factory forever, one item at a time
  once     carry one item to its end, then stop
  plan     show what would be picked now, changing nothing
  status   show the current item, the last results and what waits

Settings come from FILE or ~/.config/csf-feed.toml, and all are optional.
Create a file named `stop` in the state directory to take no new work.";

fn dispatch(args: &[&str]) -> Result<(), String> {
    let (path, command) = match args {
        ["--config", path, command] => (Some(*path), *command),
        [command] => (None, *command),
        _ => return Err(USAGE.to_owned()),
    };
    match command {
        "run" => Feed::open(&Config::load(path)?)?.run(false),
        "once" => Feed::open(&Config::load(path)?)?.run(true),
        "plan" => feed::plan(&Config::load(path)?).map(|text| println!("{text}")),
        "status" => {
            let config = Config::load(path)?;
            let now = world::World(&config).now();
            println!(
                "{}",
                core::report(&feed::load(&config)?, feed::alive(&config), now)
            );
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
