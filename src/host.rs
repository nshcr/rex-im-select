//! Only the input desktop owns restore records, including across Rex reconnects.
use crate::{
    engine,
    model::{Operation, Output, Pane, Snapshot},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, DirBuilder, File, TryLockError},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

#[cfg(target_os = "macos")]
use crate::macos::Mac as Keyboard;
#[cfg(windows)]
use crate::windows::Windows as Keyboard;

#[cfg(unix)]
fn home() -> Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let dir = PathBuf::from(env::var_os("HOME").context("HOME is unset")?)
        .join(concat!(".", env!("CARGO_PKG_NAME")));
    ensure!(dir.is_absolute(), "HOME must be absolute");
    match DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "{} must be a private directory owned by you (0700)",
        dir.display()
    );
    Ok(dir)
}

#[cfg(windows)]
fn home() -> Result<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    let base = PathBuf::from(env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unset")?);
    ensure!(base.is_absolute(), "LOCALAPPDATA must be absolute");
    // Inherit the current profile's ACL. Do not follow a redirected state directory.
    let dir = base.join(env!("CARGO_PKG_NAME"));
    match DirBuilder::new().create(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "invalid state directory {}",
        dir.display()
    );
    Ok(dir)
}

fn lock(dir: &Path, confirm: Option<&mut dyn FnMut() -> Result<()>>) -> Result<File> {
    let mut opts = File::options();
    opts.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW).mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(dir.join("lock"))?;
    ensure!(file.metadata()?.is_file(), "invalid input source lock");
    let until = Instant::now() + Duration::from_millis(250);
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) => return Err(err).context("input source lock unavailable"),
        }
    }
    if let Some(confirm) = confirm {
        // The visible pane lives on another server. Never hold the keyboard
        // lock across its RPC or queue behind another switch after approval.
        file.unlock()?;
        confirm()?;
        file.try_lock()
            .context("keyboard busy after pane confirmation")?;
    }
    Ok(file)
}

pub fn current_token() -> Result<String> {
    use engine::Backend;
    let mut backend = Keyboard::default();
    let current = backend.current()?;
    let sources = backend.list()?;
    let source = sources
        .iter()
        .find(|s| s.id == current)
        .context("current input source is not enabled")?;
    Ok(crate::token::encode(source))
}

fn execute(
    backend: &mut dyn engine::Backend,
    op: Operation,
    check: impl Fn() -> Result<()>,
) -> Result<Output> {
    let (plan, _) = engine::plan(backend, None, op)?;
    plan.apply(backend, check)
}

pub fn run(pane: Option<&Pane>, scope: &str, op: Operation) -> Result<Output> {
    run_checked(pane, scope, op, None, || Ok(()))
}

/// Recheck a revocable request after potentially slow lock acquisition,
/// source enumeration and state reads, just before committing the plan.
pub fn run_checked(
    pane: Option<&Pane>,
    scope: &str,
    op: Operation,
    confirm: Option<&mut dyn FnMut() -> Result<()>>,
    check: impl Fn() -> Result<()>,
) -> Result<Output> {
    use Operation::*;
    if pane.is_none() && matches!(op, Get {} | List {}) {
        return execute(&mut Keyboard::default(), op, check);
    }
    let dir = home()?;
    let _lock = lock(&dir, confirm)?;
    let mut keyboard = match pane {
        Some(pane) => Keyboard::for_rex(pane.pid)?,
        None => Keyboard::default(),
    };
    match op {
        Get {} | List {} | Set { .. } | Ascii {} | Toggle { .. } => {
            execute(&mut keyboard, op, check)
        }
        _ => stored(&mut keyboard, &dir, pane, scope, op, check),
    }
}

const LIMIT: usize = 1024;
type Slots = BTreeMap<String, Pending>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    state: Snapshot,
    updated: u64,
}

fn load(path: &Path) -> Result<Slots> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("invalid state in {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Slots::new()),
        Err(e) => Err(e.into()),
    }
}

fn stage(dir: &Path, records: &Slots) -> Result<NamedTempFile> {
    let mut temp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, records)?;
    Ok(temp)
}

fn stored(
    backend: &mut dyn engine::Backend,
    dir: &Path,
    pane: Option<&Pane>,
    scope: &str,
    op: Operation,
    check: impl Fn() -> Result<()>,
) -> Result<Output> {
    // Keep scope names inside JSON so case-insensitive APFS cannot merge them.
    let (path, key) = match pane {
        Some(p) => (
            dir.join(format!("rex-{}.json", p.host)),
            format!("{}/{scope}", p.block),
        ),
        None => (dir.join("local.json"), scope.to_owned()),
    };
    let mut records = load(&path)?;
    let old = records.get(&key).map(|r| &r.state);
    let (plan, next) = engine::plan(backend, old, op)?;
    if next.as_ref() == old {
        return plan.apply(backend, check);
    }
    if let Some(state) = next {
        let updated = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if old.is_none() {
            // Never expire explicit saves.
            let cutoff = updated.saturating_sub(30 * 86400);
            records.retain(|_, r| r.state.forced.is_none() || r.updated >= cutoff);
            ensure!(
                records.len() < LIMIT,
                "too many pending input source restores"
            );
        }
        records.insert(key, Pending { state, updated });
    } else {
        records.remove(&key);
    }
    // Catch creation and write failures before switching. A cancellation or
    // failed selection drops the temporary file and keeps the old record.
    let temp = (!records.is_empty())
        .then(|| stage(dir, &records))
        .transpose()?;
    let out = plan.apply(backend, check)?;
    if let Some(temp) = temp {
        temp.persist(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Source, SourceKind};

    struct Keyboard(String);
    impl engine::Backend for Keyboard {
        fn current(&mut self) -> Result<String> {
            Ok(self.0.clone())
        }
        fn list(&mut self) -> Result<Vec<Source>> {
            Ok(["zh", "abc"]
                .into_iter()
                .map(|id| Source {
                    id: id.into(),
                    name: id.into(),
                    kind: if id == "abc" {
                        SourceKind::AsciiLayout
                    } else {
                        SourceKind::InputMethod
                    },
                    languages: vec![],
                })
                .collect())
        }
        fn select(&mut self, id: &str, _: &dyn Fn() -> Result<()>) -> Result<()> {
            self.0 = id.into();
            Ok(())
        }
    }
    use Operation::*;

    fn stored(
        backend: &mut Keyboard,
        dir: &Path,
        pane: Option<&Pane>,
        scope: &str,
        op: Operation,
    ) -> Result<Output> {
        super::stored(backend, dir, pane, scope, op, || Ok(()))
    }

    #[test]
    fn hosted_confirmation_releases_the_lock_and_never_queues_twice() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut competing = None;
        let attempt = lock(
            dir,
            Some(&mut || {
                competing = Some(lock(dir, None)?);
                Ok(())
            }),
        );
        assert!(competing.is_some(), "confirmation held the keyboard lock");
        assert!(attempt.is_err(), "the confirmed pane lost its turn");
        drop(competing);
        let guard = lock(dir, Some(&mut || Ok(())))?;
        drop(guard);
        Ok(())
    }

    #[test]
    fn cancelled_requests_cannot_switch_or_consume_a_restore() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut kb = Keyboard("zh".into());
        let reject = || anyhow::bail!("disconnected");
        for op in [Ascii {}, Set { id: "abc".into() }] {
            assert!(execute(&mut kb, op, reject).is_err());
            assert_eq!(kb.0, "zh");
        }
        let dir = tmp.path();
        let path = dir.join("local.json");
        assert!(super::stored(&mut kb, dir, None, "s", Normal { id: None }, reject).is_err());
        assert!(!path.exists());
        assert_eq!(kb.0, "zh");
        stored(&mut kb, dir, None, "s", Normal { id: None })?;
        for op in [Insert {}, Forget {}, Finish { id: None }] {
            assert!(super::stored(&mut kb, dir, None, "s", op, reject).is_err());
            assert_eq!(kb.0, "abc");
            assert_eq!(load(&path)?["s"].state.saved, "zh");
        }
        Ok(())
    }

    #[test]
    fn a_failed_snapshot_write_cannot_leave_the_keyboard_switched() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("missing");
        let mut kb = Keyboard("zh".into());
        assert!(stored(&mut kb, &dir, None, "vim", Normal { id: None }).is_err());
        assert_eq!(kb.0, "zh");
        Ok(())
    }

    #[test]
    fn local_scopes_are_case_sensitive() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut kb = Keyboard("zh".into());
        stored(&mut kb, dir, None, "A", Normal { id: None })?;
        stored(&mut kb, dir, None, "a", Save {})?;
        let path = dir.join("local.json");
        assert_eq!(load(&path)?.len(), 2);
        stored(&mut kb, dir, None, "A", Insert {})?;
        assert_eq!(kb.0, "zh");
        stored(&mut kb, dir, None, "a", Restore {})?;
        assert_eq!(kb.0, "abc");
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn finishing_an_editor_leaves_other_scopes_intact() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let mut kb = Keyboard("zh".into());
        stored(&mut kb, dir, None, "shell", Save {})?;
        stored(&mut kb, dir, None, "vim", Normal { id: None })?;
        stored(&mut kb, dir, None, "vim", Finish { id: None })?;
        stored(&mut kb, dir, None, "vim", Insert {})?;
        assert_eq!(kb.0, "abc");
        stored(&mut kb, dir, None, "shell", Restore {})?;
        assert_eq!(kb.0, "zh");
        assert!(!dir.join("local.json").exists());
        Ok(())
    }

    #[test]
    fn rex_restore_is_isolated_by_host_block_and_scope() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let pane = |host: &str, block: &str| Pane {
            pid: 1,
            host: host.into(),
            block: block.into(),
        };
        let a = pane("a", "pane1");
        let mut kb = Keyboard("zh".into());
        stored(&mut kb, dir, Some(&a), "editor", Normal { id: None })?;
        assert_eq!(kb.0, "abc");
        for (other, scope) in [
            (Some(&pane("a", "pane2")), "editor"),
            (Some(&a), "Editor"),
            (Some(&pane("b", "pane1")), "editor"),
            (None, "editor"),
        ] {
            stored(&mut kb, dir, other, scope, Insert {})?;
            assert_eq!(kb.0, "abc");
        }
        stored(&mut kb, dir, Some(&a), "editor", Insert {})?;
        assert_eq!(kb.0, "zh");
        assert_eq!(fs::read_dir(dir)?.count(), 0);
        Ok(())
    }

    #[test]
    fn corrupt_store_blocks_switching_without_overwriting_data() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("local.json");
        let mut kb = Keyboard("zh".into());
        for bad in ["{", r#"{"x":{"state":{"saved":null},"updated":0}}"#] {
            fs::write(&path, bad)?;
            assert!(stored(&mut kb, tmp.path(), None, "x", Normal { id: None }).is_err());
            assert_eq!(kb.0, "zh");
            assert_eq!(fs::read_to_string(&path)?, bad);
        }
        Ok(())
    }

    #[test]
    fn capacity_only_reclaims_stale_automatic_snapshots() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let path = dir.join("local.json");
        let mut kb = Keyboard("zh".into());
        let mut records = (0..LIMIT)
            .map(|i| {
                (
                    i.to_string(),
                    Pending {
                        state: Snapshot {
                            saved: "zh".into(),
                            forced: None,
                        },
                        updated: 0,
                    },
                )
            })
            .collect::<Slots>();
        stage(dir, &records)?.persist(&path)?;
        assert!(stored(&mut kb, dir, None, "new", Normal { id: None }).is_err());
        assert_eq!(kb.0, "zh");
        stored(&mut kb, dir, None, "new", Finish { id: None })?;
        assert_eq!(kb.0, "abc");
        kb.0 = "zh".into();
        let mut direct = Keyboard("abc".into());
        stored(&mut direct, dir, None, "new", Normal { id: None })?;
        assert_eq!(load(&path)?.len(), LIMIT);
        stored(&mut kb, dir, None, "new", Status {})?;
        records.get_mut("0").unwrap().state.forced = Some("abc".into());
        stage(dir, &records)?.persist(&path)?;
        stored(&mut kb, dir, None, "new", Normal { id: None })?;
        assert_eq!(kb.0, "abc");
        let loaded = load(&path)?;
        assert_eq!(loaded.len(), LIMIT);
        assert!(!loaded.contains_key("0"));
        stored(&mut kb, dir, None, "1", Restore {})?;
        assert_eq!(kb.0, "zh");
        Ok(())
    }
}
