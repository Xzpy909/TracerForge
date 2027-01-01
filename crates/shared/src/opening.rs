//! What happens while a file is opened, step by step.

use serde::{Deserialize, Serialize};

/// The steps, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// Reading what the file has in it.
    Contents,
    /// Finding all frames.
    Frames,
    /// Looking for Dolby Vision and HDR10+.
    Hdr,
}

/// Why the frames need no search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Known {
    /// They were found before.
    Before,
    /// The file lists them.
    Table,
}

/// What the start of a file tells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contents {
    pub container: String,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// Frames per second, as a fraction, if the file tells.
    pub fps: Option<(u32, u32)>,
    /// In seconds, if the file tells.
    pub duration: Option<f64>,
    pub audio: usize,
    pub subtitles: usize,
    pub chapters: usize,
    pub attachments: usize,
}

/// What is new. The rest stays as it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct News {
    /// The step that begins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<Step>,
    /// The size of the file in bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contents: Option<Contents>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<Known>,
    /// How far into the file the search for frames is, in bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<usize>,
    /// How far into the video that is, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    /// How many places were left out because they are damaged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damaged: Option<usize>,
    /// The kinds of HDR metadata that were found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr: Option<Vec<String>>,
}
