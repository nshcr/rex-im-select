use anyhow::{Result, ensure};
use clap::Subcommand;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    pub languages: Vec<String>,
}

/// An input method can be ASCII-capable and still intercept command keys.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    AsciiLayout,
    NonAsciiLayout,
    InputMethod,
    Unknown,
}

impl std::fmt::Display for SourceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::AsciiLayout => "ASCII",
            Self::NonAsciiLayout => "Layout",
            Self::InputMethod => "IME",
            Self::Unknown => "Unknown",
        })
    }
}

/// The CLI and the Rex action share one vocabulary. Empty struct variants
/// make serde reject stray fields even for operations without arguments.
#[derive(Debug, Subcommand, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Print the selected input source ID
    Get {},
    /// List enabled keyboard sources, types and languages
    List {},
    /// Select an enabled input source by ID
    Set { id: String },
    /// Keep the current ASCII keyboard layout or select a direct one
    Ascii {},
    /// Switch from A to B, or from any other source to A
    Toggle { a: String, b: String },
    /// Enter command mode, saving the original source only when switching
    Normal {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Undo a Normal switch once unless the user changed the source
    Insert {},
    /// Leave the editor on the command layout and clear its automatic restore
    Finish {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Remember the current source for an explicit restore
    Save {},
    /// Force restore and consume the saved source
    Restore {},
    /// Discard the saved source without switching
    Forget {},
    /// Show the route, active source and pending restore
    Status {},
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub saved: String,
    pub forced: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    Id(String),
    Sources(Vec<Source>),
    Status {
        current: String,
        snapshot: Option<Snapshot>,
    },
    Done,
}

/// A resolved execution context on the input desktop, never a caller-supplied
/// host path or executable.
#[cfg(any(target_os = "macos", windows))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pane {
    pub pid: i32,
    pub host: String,
    pub block: String,
}

pub fn validate_scope(scope: &str) -> Result<()> {
    ensure!(
        (1..=96).contains(&scope.len())
            && scope
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
        "scope requires 1–96 ASCII letters, digits, dots, dashes or underscores"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn action_arguments_are_objects_and_missing_targets_stay_absent() {
        let op = Operation::Normal { id: None };
        assert_eq!(serde_json::to_value(&op).unwrap(), json!({"name":"normal"}));
        assert_eq!(
            serde_json::from_value::<Operation>(json!({"name":"normal"})).unwrap(),
            op
        );
        for invalid in [
            json!("get"),
            json!({"name":"get", "command":"pwd"}),
            json!({"name":"set"}),
            json!({"name":"apply"}),
            json!({"name":"normal","command":"not an operation"}),
        ] {
            assert!(serde_json::from_value::<Operation>(invalid).is_err());
        }
    }
}
