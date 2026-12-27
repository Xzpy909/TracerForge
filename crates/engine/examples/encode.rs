//! Runs a job from a JSON file, without the window: `encode HOME JOB.json`.
//! HOME is the folder with the filters and programs.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::{env, fs, process, thread};

use tracerforge_engine::job::{Control, Job, Phase, start};
use tracerforge_engine::tools::Tools;

fn main() {
    let arguments: Vec<String> = env::args().collect();
    let [_, home, job] = &arguments[..] else {
        eprintln!("encode HOME JOB.json");
        process::exit(2);
    };
    let job: Job = serde_json::from_slice(&fs::read(job).expect("the job can be read"))
        .expect("the job is right");
    let tools = Tools::find(Path::new(home));
    let control = Arc::new(Control::default());
    let thread = start(job, tools, control.clone());
    let mut shown = 0;
    let mut is_done = false;
    while !is_done {
        is_done = thread.is_finished();
        let text = control.text(shown);
        shown += text.lines.len();
        text.lines.iter().for_each(|line| println!("{line}"));
        thread::sleep(Duration::from_millis(50));
    }
    let status = control.status();
    println!("{}", serde_json::to_string(&status).expect("it is plain"));
    process::exit((status.phase != Phase::Done).into());
}
