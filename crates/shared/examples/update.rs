//! Updates the tracers without the window: `update HOME WORK [TRACER=SOURCE …]`. HOME is
//! the folder with the programs, WORK the one to build in, which can be the same, and a
//! source is a branch, a commit or a folder.
//!
//! `update HOME WORK again` builds those that are in use once more, as after an update of
//! TracerForge, if HOME has others.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{env, process};

use tracerforge_shared::program;
use tracerforge_shared::tools::Tools;
use tracerforge_shared::update::{self, Places};

fn again(places: &Places) -> Result<Tools, String> {
    let commits = update::own_commits(&places.home)?;
    let carried = update::carried(places, &commits, |_, _, _| None);
    println!("{carried:#?}");
    let tools = update::rebuild(places, &carried)?;
    update::clean(places);
    Ok(tools)
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [home, work, wanted @ ..] = &arguments[..] else {
        eprintln!("update HOME WORK [again | TRACER=SOURCE …]");
        process::exit(2);
    };
    let places = Places {
        home: PathBuf::from(home),
        work: PathBuf::from(work),
    };
    let result = match wanted {
        [word] if word == "again" => again(&places),
        _ => {
            let sources = wanted.iter().filter_map(|word| word.split_once('='));
            let sources = sources.map(|(name, source)| (name.to_owned(), source.to_owned()));
            update::update(&places, &sources.collect::<BTreeMap<_, _>>())
        }
    };
    match result.and_then(|tools| Ok((program::versions(&tools)?, tools))) {
        Ok((versions, tools)) => {
            println!("{}", tools.tracers.display());
            for (name, version) in versions {
                println!("{name} {version}");
            }
        }
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    }
}
