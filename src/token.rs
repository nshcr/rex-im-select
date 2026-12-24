//! VSCodeVim interpolates {im} in a shell command. Expose only a fixed
//! keyword or hex digits, even for third-party input source identifiers.
use crate::model::{Operation, Source, SourceKind};
use anyhow::{Context, Result, ensure};
use std::fmt::Write;

pub const DIRECT: &str = "ascii";

pub fn encode(source: &Source) -> String {
    if source.kind == SourceKind::AsciiLayout {
        return DIRECT.to_owned();
    }
    let mut token = String::from("im-");
    for byte in source.id.as_bytes() {
        write!(token, "{byte:02x}").unwrap();
    }
    token
}

pub fn decode(token: &str) -> Result<Operation> {
    if token == DIRECT {
        return Ok(Operation::Ascii {});
    }
    let hex = token
        .strip_prefix("im-")
        .context("invalid input source token")?;
    ensure!(
        (2..=1024).contains(&hex.len())
            && hex.len().is_multiple_of(2)
            && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid input source token"
    );
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()?;
    let id = String::from_utf8(bytes)?;
    ensure!(!id.contains(char::is_control), "invalid input source token");
    Ok(Operation::Set { id })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arbitrary_source_ids_never_become_shell_syntax() {
        let mut source = Source {
            id: "Third-party ⌨ '$(x)' & a%b".into(),
            name: String::new(),
            languages: vec![],
            kind: SourceKind::InputMethod,
        };
        let token = encode(&source);
        assert!(
            token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        );
        assert_eq!(
            decode(&token).unwrap(),
            Operation::Set {
                id: source.id.clone()
            }
        );
        source.kind = SourceKind::AsciiLayout;
        assert_eq!(encode(&source), DIRECT);
        assert_eq!(decode(DIRECT).unwrap(), Operation::Ascii {});
        for invalid in ["abc", "im-", "im-1", "im-ff", "im-00", "im-20;id", "im-⌨a"] {
            assert!(decode(invalid).is_err(), "{invalid}");
        }
    }
}
