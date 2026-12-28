//! Updates the tracers without the window: `update HOME [TRACER=SOURCE …]`. HOME is
//! the folder with the programs, and a source is a branch, a commit or a folder.

use std::path::PathBuf;
use std::{env, process};

use tracerforge_shared::update::Places;
use tracerforge_shared::{program, update};

fn main() {
    let mut arguments = env::args().skip(1);
    let Some(home) = arguments.next() else {
        eprintln!("update HOME [TRACER=SOURCE …]");
        process::exit(2);
    };
    let wanted = arguments.filter_map(|argument| {
        let (name, source) = argument.split_once('=')?;
        Some((name.to_owned(), source.to_owned()))
    });
    let places = Places::in_one(PathBuf::from(home));
    let result = update::update(&places, &wanted.collect())
        .and_then(|tools| Ok((program::versions(&tools)?, tools)));
    match result {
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
