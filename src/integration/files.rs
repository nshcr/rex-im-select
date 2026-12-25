//! Build the whole edit set first. Never truncate a user's settings in place.
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

use super::{Action, Target};

#[derive(Serialize)]
pub struct Report {
    pub target: Target,
    pub status: &'static str,
    pub path: PathBuf,
}

struct Edit {
    path: PathBuf,
    before: Option<String>,
    after: String,
}

#[derive(Default)]
pub struct Plan {
    pub reports: Vec<Report>,
    pub rex_runtime: Option<&'static str>,
    edits: Vec<Edit>,
    owners: HashMap<PathBuf, Target>,
}

// Resolve symlinks on the existing prefix before folding ".." in directories
// the installer would create. Keep the original path for I/O and reporting.
fn destination(path: &Path) -> PathBuf {
    for base in path.ancestors() {
        let Ok(mut key) = base.canonicalize() else {
            continue;
        };
        if base == path {
            return key;
        }
        // New Vim directories may differ only by case. Ask the volume rather
        // than assuming a case-insensitive APFS installation.
        #[cfg(target_os = "macos")]
        let fold = std::ffi::CString::new(key.as_os_str().as_encoded_bytes()).is_ok_and(|dir| {
            // SAFETY: dir owns the terminated path for the duration of the call.
            unsafe { libc::pathconf(dir.as_ptr(), libc::_PC_CASE_SENSITIVE) == 0 }
        });
        #[cfg(not(target_os = "macos"))]
        let fold = cfg!(windows);
        for name in path.strip_prefix(base).unwrap() {
            if name == ".." {
                key.pop();
            } else if fold {
                key.push(name.to_ascii_lowercase());
            } else {
                key.push(name);
            }
        }
        return key;
    }
    path.into()
}

pub(super) fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

impl Plan {
    pub fn unmanaged(&mut self, action: Action, target: Target, path: &Path) -> Result<()> {
        ensure!(
            action != Action::Install,
            "refusing to overwrite unmanaged {}",
            path.display()
        );
        self.report(target, path, "unmanaged")
    }

    pub fn report(&mut self, target: Target, path: &Path, status: &'static str) -> Result<()> {
        // REX_CONFIG, for example, must never mix Lua into a shell file.
        if let Some(other) = self.owners.insert(destination(path), target) {
            use Target::{Nvim, Vim, Zsh, ZshVi};
            ensure!(
                matches!(
                    (target, other),
                    (Zsh, ZshVi) | (ZshVi, Zsh) | (Vim, Nvim) | (Nvim, Vim)
                ),
                "conflicting integrations at {}",
                path.display()
            );
        }
        self.reports.push(Report {
            target,
            path: path.into(),
            status,
        });
        Ok(())
    }

    // The two Zsh components share a destination. Render the second
    // against the planned text, keeping the original file for the final check.
    pub fn settings(
        &mut self,
        action: Action,
        target: Target,
        path: &Path,
        render: impl FnOnce(&str) -> Result<Option<String>>,
    ) -> Result<()> {
        if path.is_symlink() {
            return self.unmanaged(action, target, path);
        }
        if let Some(edit) = self.edits.iter_mut().find(|edit| edit.path == path) {
            let status = match render(&edit.after)? {
                None => "missing",
                Some(next) if next == edit.after => "current",
                Some(next) => {
                    edit.after = next;
                    "update"
                }
            };
            return self.report(target, path, status);
        }
        let before = read(path)?;
        match render(before.as_deref().unwrap_or_default())? {
            Some(next) => self.change(target, path, before, next),
            None => self.report(target, path, "missing"),
        }
    }

    pub fn change(
        &mut self,
        target: Target,
        path: &Path,
        before: Option<String>,
        after: String,
    ) -> Result<()> {
        let status = match &before {
            None => "install",
            Some(old) if old == &after => return self.report(target, path, "current"),
            Some(_) => "update",
        };
        // Vim and Neovim can share a plugin. Only a staged write counts,
        // not an earlier report for an unmanaged link to the same file.
        if self
            .edits
            .iter()
            .any(|e| e.after == after && destination(&e.path) == destination(path))
        {
            return self.report(target, path, "current");
        }
        self.report(target, path, status)?;
        self.edits.push(Edit {
            path: path.into(),
            before,
            after,
        });
        Ok(())
    }

    pub fn asset(
        &mut self,
        action: Action,
        target: Target,
        path: &Path,
        comment: &str,
        data: &str,
    ) -> Result<()> {
        if path.is_symlink() || path.parent().is_some_and(Path::is_symlink) {
            return self.unmanaged(action, target, path);
        }
        let header = format!("{comment} Managed by {}\n", env!("CARGO_PKG_NAME"));
        match read(path)? {
            None if action != Action::Install => self.report(target, path, "missing"),
            Some(old) if !old.starts_with(&header) => self.unmanaged(action, target, path),
            before => self.change(target, path, before, header + data),
        }
    }

    pub fn apply(mut self) -> Result<Vec<Report>> {
        let mut pending = Vec::new();
        for edit in self.edits {
            let path = edit.path;
            let parent = path.parent().context("missing integration directory")?;
            fs::create_dir_all(parent)?;
            let mut file = NamedTempFile::new_in(parent)?;
            file.write_all(edit.after.as_bytes())?;
            if edit.before.is_some() {
                file.as_file()
                    .set_permissions(path.metadata()?.permissions())?;
            }
            pending.push((path, edit.before, file));
        }
        for (path, before, _) in &pending {
            ensure!(
                !path.is_symlink() && read(path)? == *before,
                "{} changed during installation, retry",
                path.display()
            );
        }
        for (path, before, file) in pending {
            if before.is_none() {
                file.persist_noclobber(&path)
                    .with_context(|| format!("cannot install {}", path.display()))?;
            } else {
                file.persist(&path)
                    .with_context(|| format!("cannot update {}", path.display()))?;
            }
        }
        for report in &mut self.reports {
            report.status = match report.status {
                "install" => "installed",
                "update" => "updated",
                other => other,
            };
        }
        Ok(self.reports)
    }
}

/// Only rewrite an explicitly delimited part of a shared file. Reject broken,
/// duplicated or inverted markers instead of guessing the end of the block.
pub struct Block<'a> {
    before: &'a str,
    pub body: Option<&'a str>,
    after: &'a str,
    marks: [String; 2],
    newline: &'static str,
}

impl<'a> Block<'a> {
    #[cfg(any(target_os = "macos", windows))]
    pub fn user_lines(&self) -> impl Iterator<Item = &str> {
        self.before.lines().chain(self.after.lines())
    }

    pub fn parse(text: &'a str, comment: &str, target: Target) -> Result<Self> {
        let marks = |component: Target| {
            let name = format!("{} {}", env!("CARGO_PKG_NAME"), component.name());
            [
                format!("{comment} >>> {name} >>>"),
                format!("{comment} <<< {name} <<<"),
            ]
        };
        let mut sibling = match target {
            Target::Zsh => Some(marks(Target::ZshVi)),
            Target::ZshVi => Some(marks(Target::Zsh)),
            _ => None,
        };
        let body = text.trim_start_matches('\u{feff}');
        let mut pos = text.len() - body.len();
        // Lua requires a top-level return to be the last statement.
        let (before, after) = match target {
            Target::Rex => text.split_at(pos),
            _ => (text, ""),
        };
        let mut block = Self {
            before,
            body: None,
            after,
            marks: marks(target),
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
        };
        // Check the complete sequence, including unselected siblings. A pair
        // must be adjacent in the marker stream and own the same component.
        let mut markers = body.split_inclusive('\n').filter_map(|line| {
            let start = pos;
            pos += line.len();
            let marker = line.trim();
            let rest = marker.strip_prefix(comment)?.trim_start();
            if !rest.starts_with(">>") && !rest.starts_with("<<") {
                return None;
            }
            let label = rest.trim_start_matches(['<', '>']);
            (label.split_whitespace().next() == Some(env!("CARGO_PKG_NAME")))
                .then_some((start, pos, marker))
        });
        while let Some((start, body_start, first)) = markers.next() {
            let (body_end, end, last) = markers.next().context("unterminated managed block")?;
            if block.body.is_none() && block.marks == [first, last] {
                block.before = &text[..start];
                block.body = Some(&text[body_start..body_end]);
                block.after = &text[end..];
            } else {
                ensure!(
                    sibling.take().is_some_and(|marks| marks == [first, last]),
                    "invalid managed block at {first}"
                );
            }
        }
        Ok(block)
    }

    pub fn replace(&self, body: &str) -> String {
        let eol = self.newline;
        let before = self.before;
        let after = self.after;
        let gap = if before.trim_start_matches('\u{feff}').is_empty() || before.ends_with('\n') {
            ""
        } else {
            eol
        };
        let content = body.trim_end().replace('\n', eol);
        let [start, end] = &self.marks;
        format!("{before}{gap}{start}{eol}{content}{eol}{end}{eol}{after}")
    }
}
