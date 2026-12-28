use std::{env, process::ExitCode};

#[path = "contract/batch.rs"]
mod batch;
#[path = "contract/brief.rs"]
mod brief;
#[path = "contract/integrity.rs"]
mod integrity;
#[path = "contract/titania.rs"]
mod titania;

fn dispatch(args: &[String]) -> Result<(), String> {
    match args.split_first() {
        Some((name, rest)) => match name.as_str() {
            "brief" | "tally" => brief::run(args),
            "batch" => batch::run(rest),
            "integrity" => integrity::run(rest),
            "titania-base" if rest.is_empty() => {
                println!("{}", titania::upstream().map_err(|e| e.to_string())?);
                Ok(())
            }
            "titania" => titania::run(rest),
            _ => Err(format!("unknown contract: {name}")),
        },
        None => Err(
            "provide a contract: brief, tally, batch, integrity, titania-base or titania".into(),
        ),
    }
}

fn main() -> ExitCode {
    match dispatch(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
