//! Shows single frames of a script.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tools::Tools;

/// A process that runs one script at a time. It ends with this.
pub struct Preview {
    child: Child,
    requests: ChildStdin,
    answers: BufReader<ChildStdout>,
    count: u64,
}

/// What a script puts out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    /// Frames per second, as a fraction.
    pub fps: (i64, i64),
    pub bits: u32,
    pub format: String,
}

/// Whether a video is interlaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fields {
    pub is_interlaced: bool,
    /// Whether the first row belongs to the earlier field, if that is known.
    pub is_top_first: Option<bool>,
}

/// A picture with red, green, blue and an unused byte for each pixel.
pub struct Screen {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The script is wrong. Others still work.
    Script(String),
    /// The process is gone.
    Process(String),
}

impl Failure {
    pub fn text(&self) -> &str {
        match self {
            Failure::Script(text) | Failure::Process(text) => text,
        }
    }
}

fn broken(error: impl ToString) -> Failure {
    Failure::Process(format!("VapourSynth stopped: {}", error.to_string()))
}

impl Preview {
    pub fn start(tools: &Tools) -> Result<Preview, Failure> {
        let mut command = tools.worker().map_err(Failure::Process)?;
        command
            .arg("preview")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = command.spawn().map_err(broken)?;
        let requests = child.stdin.take().expect("it was asked for");
        let answers = BufReader::new(child.stdout.take().expect("it was asked for"));
        Ok(Preview {
            child,
            requests,
            answers,
            count: 0,
        })
    }

    fn ask(&mut self, mut request: Value) -> Result<(Value, Vec<u8>), Failure> {
        self.count += 1;
        request["id"] = self.count.into();
        writeln!(self.requests, "{request}").map_err(broken)?;
        let mut line = String::new();
        if self.answers.read_line(&mut line).map_err(broken)? == 0 {
            return Err(broken("it gave no answer"));
        }
        let answer: Value = serde_json::from_str(&line).map_err(broken)?;
        let mut data = vec![0; answer["size"].as_u64().unwrap_or(0) as usize];
        self.answers.read_exact(&mut data).map_err(broken)?;
        match answer["error"].as_str() {
            Some(error) => Err(Failure::Script(error.to_owned())),
            None => Ok((answer, data)),
        }
    }

    /// Runs a script and describes one of its outputs.
    pub fn open(&mut self, script: &str) -> Result<Vec<(u32, Output)>, Failure> {
        let (mut answer, _) = self.ask(json!({ "do": "open", "script": script }))?;
        let outputs: std::collections::BTreeMap<u32, Output> =
            serde_json::from_value(answer["outputs"].take()).map_err(broken)?;
        Ok(outputs.into_iter().collect())
    }

    /// Compares the rows of a frame with those around it. [`Preview::fields`] knows
    /// what the result means.
    pub fn look(&mut self, output: u32, number: usize) -> Result<Value, Failure> {
        let request = json!({ "do": "look", "output": output, "number": number });
        let (mut answer, _) = self.ask(request)?;
        Ok(answer["look"].take())
    }

    /// Decides from looks at several frames.
    pub fn fields(&mut self, looks: &[Value]) -> Result<Fields, Failure> {
        let (mut answer, _) = self.ask(json!({ "do": "fields", "looks": looks }))?;
        serde_json::from_value(answer["fields"].take()).map_err(broken)
    }

    pub fn frame(&mut self, output: u32, number: usize) -> Result<Screen, Failure> {
        let request = json!({ "do": "frame", "output": output, "number": number });
        let (answer, data) = self.ask(request)?;
        let side = |name: &str| answer[name].as_u64().unwrap_or(0) as u32;
        let (red, rest) = data.split_at(data.len() / 3);
        let (green, blue) = rest.split_at(rest.len() / 2);
        let mut pixels = Vec::with_capacity(red.len() * 4);
        for ((&red, &green), &blue) in red.iter().zip(green).zip(blue) {
            pixels.extend([red, green, blue, 255]);
        }
        Ok(Screen {
            width: side("width"),
            height: side("height"),
            pixels,
        })
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        // Nothing is lost, it only reads.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
