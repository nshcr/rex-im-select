use super::Action;
use anyhow::{Context, Result, ensure};
use jsonc_parser::{
    ParseOptions,
    ast::{Object, Value},
    common::Ranged,
    parse_to_ast,
};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, is_separator},
};

const ENABLE: &str = "vim.autoSwitchInputMethod.enable";
const DEFAULT: &str = "vim.autoSwitchInputMethod.defaultIM";
const OBTAIN: &str = "vim.autoSwitchInputMethod.obtainIMCmd";
const SWITCH: &str = "vim.autoSwitchInputMethod.switchIMCmd";
const GET_ARGS: &str = " --local --token get";
const SET_ARGS: &str = " --local --token set {im}";

// VSCodeVim validates a single literal executable path before passing the
// command to child_process.exec. Shell escapes would change the validated path.
fn executable(tool: &str, windows: bool) -> Result<String> {
    ensure!(
        !tool.is_empty() && !tool.contains("{im}") && !tool.contains(char::is_control),
        "invalid VSCodeVim executable path"
    );
    // Leave simple paths literal for VSCodeVim's executable check.
    if tool
        .chars()
        .all(|c| c.is_alphanumeric() || "/._-:".contains(c) || (windows && matches!(c, '\\' | '~')))
    {
        return Ok(tool.to_owned());
    }
    if windows {
        ensure!(
            !tool.contains(['"', '%', '!']),
            "unsafe cmd.exe expansion in VSCodeVim executable path"
        );
    } else if tool.contains(['$', '`', '\\', '"']) {
        ensure!(
            !tool.contains('\''),
            "VSCodeVim cannot quote this executable path"
        );
        return Ok(format!("'{tool}'"));
    }
    Ok(format!(r#""{tool}""#))
}

// The upstream VSCodeVim validator checks the first space-delimited token, including quotes.
// Shorten only the directory so replacing the executable cannot change its alias.
#[cfg(windows)]
fn short_executable(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    let dir: Vec<_> = path.parent()?.to_str()?.encode_utf16().chain([0]).collect();
    // SAFETY: dir is NUL-terminated. The size query includes the final NUL.
    let size = unsafe { GetShortPathNameW(dir.as_ptr(), std::ptr::null_mut(), 0) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u16; size as usize];
    // SAFETY: buf has space for exactly size UTF-16 code units.
    let len = unsafe { GetShortPathNameW(dir.as_ptr(), buf.as_mut_ptr(), size) };
    if len == 0 || len >= size {
        return None;
    }
    let parent = String::from_utf16(&buf[..len as usize]).ok()?;
    let alias = Path::new(&parent).join(path.file_name()?);
    let short = alias.to_str()?;
    // Short names can be disabled or unavailable for individual components.
    if executable(short, true).ok()? != short
        || alias.canonicalize().ok()? != path.canonicalize().ok()?
    {
        return None;
    }
    Some(short.to_owned())
}

fn parse(body: &str) -> Result<Option<Object<'_>>> {
    let options = ParseOptions {
        allow_comments: true,
        allow_trailing_commas: true,
        allow_loose_object_property_names: false,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    };
    let ast = parse_to_ast(body, &Default::default(), &options)
        .context("invalid VS Code settings.json")?;
    let object = match ast.value {
        Some(Value::Object(object)) => object,
        None => return Ok(None),
        _ => anyhow::bail!("VS Code settings must be an object"),
    };
    let mut seen = HashSet::new();
    for prop in &object.properties {
        let key = prop.name.as_str();
        if matches!(key, ENABLE | DEFAULT | OBTAIN | SWITCH) {
            ensure!(seen.insert(key), "duplicate setting {key}");
        }
    }
    Ok(Some(object))
}

// Detect ownership by the exact pair of commands. A user who disabled the
// extension or changed either command must explicitly opt back in.
fn is_managed(object: &Object<'_>) -> bool {
    let string = |key| object.get_string(key).map(|s| s.value.as_ref());
    let Some(quoted) = string(OBTAIN).and_then(|s| s.strip_suffix(GET_ARGS)) else {
        return false;
    };
    if !object.get_boolean(ENABLE).is_some_and(|v| v.value)
        || string(DEFAULT) != Some(crate::token::DIRECT)
        || string(SWITCH).and_then(|s| s.strip_suffix(SET_ARGS)) != Some(quoted)
    {
        return false;
    }
    // Only accept a path the generator would quote this way, never a shell pipeline.
    let path = quoted
        .strip_prefix(['\'', '"'])
        .and_then(|p| p.strip_suffix(['\'', '"']))
        .unwrap_or(quoted);
    let name = format!("{}{}", env!("CARGO_BIN_NAME"), std::env::consts::EXE_SUFFIX);
    Path::new(path).is_absolute()
        && path.rsplit(is_separator).next() == Some(name.as_str())
        && executable(path, cfg!(windows)).is_ok_and(|s| s == quoted)
}

pub(super) fn configure(
    text: &str,
    action: Action,
    tool: impl FnOnce() -> Result<String>,
) -> Result<Option<String>> {
    let body = text.trim_start_matches('\u{feff}');
    let offset = text.len() - body.len();
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let object = parse(body)?;
    if action != Action::Install && !object.as_ref().is_some_and(is_managed) {
        return Ok(None);
    }
    let path = tool()?;
    let tool = executable(&path, cfg!(windows))?;
    #[cfg(windows)]
    let tool = if tool != path {
        short_executable(Path::new(&path)).unwrap_or(tool)
    } else {
        tool
    };
    if action != Action::Status && tool.starts_with(['"', '\'']) {
        eprintln!(
            "VSCodeVim must support quoted executable paths. If validation fails, use a path without spaces or the nshcr/VSCodeVim fork."
        );
    }
    let mut settings = BTreeMap::from([
        (ENABLE, serde_json::Value::Bool(true)),
        (DEFAULT, crate::token::DIRECT.into()),
        (OBTAIN, format!("{tool}{GET_ARGS}").into()),
        (SWITCH, format!("{tool}{SET_ARGS}").into()),
    ]);
    let mut output = text.to_owned();
    let (at, properties) = match object {
        Some(object) => (offset + object.start() + 1, object.properties),
        None => {
            // Missing file or a document containing only comments.
            if !body.is_empty() && !body.ends_with('\n') {
                output.push_str(newline);
            }
            let at = output.len() + 1;
            output.push_str("{}");
            output.push_str(newline);
            (at, Vec::new())
        }
    };
    // Reverse byte ranges allow edits without reserializing the JSONC document.
    for prop in properties.iter().rev() {
        let key = prop.name.as_str();
        ensure!(
            !matches!(key, "vim" | "vim.autoSwitchInputMethod"),
            "conflicting nested setting {key}"
        );
        let Some(replacement) = settings.remove(key) else {
            continue;
        };
        ensure!(
            !matches!(prop.value, Value::Array(_) | Value::Object(_)),
            "conflicting structured setting {key}"
        );
        output.replace_range(
            offset + prop.value.start()..offset + prop.value.end(),
            &replacement.to_string(),
        );
    }
    if settings.is_empty() {
        return Ok(Some(output));
    }
    let indent = properties
        .first()
        .and_then(|p| body[..p.start()].rsplit_once('\n'))
        .map(|(_, prefix)| prefix)
        .filter(|s| !s.is_empty() && s.trim().is_empty())
        .unwrap_or("  ");
    let mut added = settings
        .into_iter()
        .map(|(name, value)| format!("{newline}{indent}\"{name}\": {value}"))
        .collect::<Vec<_>>()
        .join(",");
    if !properties.is_empty() {
        added.push(',');
    }
    if !output[at..].starts_with(newline) {
        added.push_str(newline);
    }
    output.insert_str(at, &added);
    Ok(Some(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOOL: &str = if cfg!(windows) {
        r"C:\Program Files\Rex Tools\rex-im-select.exe"
    } else {
        "/Applications/Rex Tools/rex-im-select"
    };

    fn install(text: &str, tool: &str) -> Result<String> {
        configure(text, Action::Install, || Ok(tool.to_owned()))?.context("expected settings")
    }

    fn managed(text: &str) -> Result<bool> {
        Ok(configure(text, Action::Update, || Ok(TOOL.to_owned()))?.is_some())
    }

    #[test]
    fn fresh_settings_and_repeat_install() -> Result<()> {
        let text = install("", TOOL)?;
        let settings: serde_json::Value = serde_json::from_str(&text)?;
        assert_eq!(settings["vim.autoSwitchInputMethod.enable"], true);
        assert_eq!(settings["vim.autoSwitchInputMethod.defaultIM"], "ascii");
        for (key, command) in [("obtainIMCmd", "get"), ("switchIMCmd", "set {im}")] {
            assert_eq!(
                settings[format!("vim.autoSwitchInputMethod.{key}")],
                format!("\"{TOOL}\" --local --token {command}")
            );
        }
        assert_eq!(install(&text, TOOL)?, text);
        Ok(())
    }

    #[test]
    fn preserve_comment_only_document() -> Result<()> {
        let header = "\u{feff}// Preferences ⌨\r\n// user";
        let text = install(header, TOOL)?;
        assert_eq!(
            text,
            format!("{header}\r\n{}", install("", TOOL)?.replace('\n', "\r\n"))
        );
        assert_eq!(install(&text, TOOL)?, text);
        Ok(())
    }

    #[test]
    fn patch_only_top_level_values() -> Result<()> {
        let text = concat!(
            "\u{feff}// Preferences ⌨\r\n{\r\n",
            "\t\"[rust]\": {\"vim.autoSwitchInputMethod.enable\": false},\r\n",
            "\t\"vim.autoSwitchInputMethod.enable\": /* active */ false,\r\n",
            "\t\"vim.autoSwitchInputMethod.defaultIM\": \"old\", // keep\r\n",
            "\t\"unrelated\": \"{im}//\",\r\n}\r\n"
        );
        let result = install(text, TOOL)?;
        assert!(result.starts_with("\u{feff}// Preferences ⌨\r\n{\r\n\t"));
        assert!(!result.replace("\r\n", "").contains('\n'));
        let kept = text
            .split_once("{\r\n")
            .unwrap()
            .1
            .replace("*/ false", "*/ true")
            .replace("\"old\"", "\"ascii\"");
        assert!(result.ends_with(&kept));
        assert_eq!(install(&result, TOOL)?, result);
        Ok(())
    }

    #[test]
    fn refuse_ambiguous_or_invalid_settings() {
        for text in [
            "[]",
            "{",
            "{'a': 1}",
            r#"{"x": 2 "y": 3}"#,
            "{unquoted: 1}",
            r#"{"vim": {}}"#,
            r#"{"vim.autoSwitchInputMethod": {}}"#,
            r#"{"vim.autoSwitchInputMethod.enable":true,"vim.autoSwitchInputMethod.\u0065nable":false}"#,
            r#"{"vim.autoSwitchInputMethod.switchIMCmd": {/* keep */}}"#,
        ] {
            assert!(install(text, TOOL).is_err(), "{text}");
        }
    }

    #[test]
    fn detect_only_enabled_matching_executables() -> Result<()> {
        let text = install("// saved\r\n{\r\n\t\"a\": true,\r\n}", TOOL)?;
        assert!(managed(&text)?);
        let unix = "/opt/café/bin/rex-im-select";
        let windows = r"C:\Rex Tools\rex-im-select.exe";
        assert_eq!(managed(&install("{}", unix)?)?, cfg!(unix));
        assert_eq!(managed(&install("{}", windows)?)?, cfg!(windows));
        for unowned in [
            "rex-im-select",
            "./rex-im-select",
            r".\rex-im-select.exe",
            "rex-im-select.exe",
            "/tmp/old-rex-im-select",
            r"C:\Tools\old-rex-im-select.exe",
        ] {
            assert!(!managed(&install("{}", unowned)?)?, "{unowned}");
        }
        assert!(!managed(
            &text.replace("enable\": true", "enable\": false")
        )?);
        assert!(!managed(&text.replace("set {im}", "set {im} --debug"))?);
        assert!(!managed(&text.replacen("Rex Tools", "Other Tools", 1))?);
        assert!(!managed(&text.replace("--token get", "get"))?);
        assert!(!managed(&format!("/* {text} */ {{}}"))?);
        assert!(!managed(&format!("{{\"nested\": {text}}}"))?);
        assert!(!managed("// no settings")?);
        Ok(())
    }

    #[test]
    fn windows_short_directories_remain_literal() -> Result<()> {
        let path = r"C:\Users\TESTUS~1\LOCAL~1\bin\rex-im-select.exe";
        assert_eq!(executable(path, true)?, path);
        assert_eq!(
            executable("/tmp/test~1/tool", false)?,
            "\"/tmp/test~1/tool\""
        );
        assert_eq!(
            executable(r"C:\Tools~1&A\tool.exe", true)?,
            r#""C:\Tools~1&A\tool.exe""#
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn migrate_quoted_commands_and_keep_the_executable_name() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bin = dir.path().join("User With Spaces");
        let file = bin.join("rex-im-select.exe");
        std::fs::create_dir(&bin)?;
        let path = file.to_str().unwrap();
        // Without an existing file we cannot verify an alias. This also
        // produces the quoted settings written by earlier installers.
        let old = install("{}", path)?;
        std::fs::write(&file, [])?;
        let update = |text: &str| configure(text, Action::Update, || Ok(path.into()));
        let next = update(&old)?.context("quoted path was not recognized")?;
        let settings: serde_json::Value = serde_json::from_str(&next)?;
        let cmd = settings[OBTAIN]
            .as_str()
            .unwrap()
            .strip_suffix(GET_ARGS)
            .unwrap();
        if cmd.starts_with('"') {
            assert_eq!(cmd, format!("\"{path}\""));
            assert_eq!(old, next);
        } else {
            assert!(!cmd.contains(' '));
            assert!(cmd.ends_with(r"\rex-im-select.exe"));
            assert_eq!(Path::new(cmd).canonicalize()?, file.canonicalize()?);
        }
        assert_eq!(settings[SWITCH], format!("{cmd}{SET_ARGS}"));
        assert_eq!(update(&next)?, Some(next));
        Ok(())
    }

    #[test]
    fn shell_paths_do_not_interpolate() -> Result<()> {
        for (path, windows) in [
            ("/opt/homebrew/bin/rex-im-select", false),
            (r"C:\Tools\rex-im-select.exe", true),
        ] {
            assert_eq!(executable(path, windows)?, path);
        }
        assert_eq!(
            executable("/tmp/$foo/my tool", false)?,
            "'/tmp/$foo/my tool'"
        );
        assert_eq!(
            executable(r"C:\a & b\tool.exe", true)?,
            r#""C:\a & b\tool.exe""#
        );
        for path in [r"C:\%programdata%\tool", r"C:\!x!\tool", "C:\\bad\"name"] {
            assert!(executable(path, true).is_err());
        }
        for path in ["", "/tmp/\ng", "/tmp/{im}", "/tmp/it's $HOME"] {
            assert!(executable(path, false).is_err());
        }
        Ok(())
    }
}
