//! Exercise the actual installer with a private, initially empty user profile.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const BIN: &str = env!(concat!("CARGO_BIN_EXE_", env!("CARGO_PKG_NAME")));

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("APPDATA", root.join("Roaming"))
        .env("LOCALAPPDATA", root.join("Local"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("ZDOTDIR", root)
        .env("REX_BLOCK", "invalid")
        .env("REX_SERVER", "unrelated-host")
        .env("SSH_CONNECTION", "remote")
        .env_remove("REX_CONFIG")
        .env_remove("NVIM_APPNAME")
        .output()
        .unwrap()
}
fn success(root: &Path, args: &[&str]) -> String {
    let r = cli(root, args);
    assert!(r.status.success(), "{r:?}");
    String::from_utf8(r.stdout).unwrap()
}

#[test]
fn install_is_opt_in_and_repeated_updates_are_noops() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    assert!(!cli(root, &["integration", "install"]).status.success());
    success(
        root,
        &["integration", "install", "vim", "nvim", "--dry-run"],
    );
    success(root, &["integration", "status"]);
    success(root, &["integration", "update"]);
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    success(root, &["integration", "install", "vim", "nvim"]);
    let vim = root
        .join(if cfg!(windows) { "vimfiles" } else { ".vim" })
        .join("plugin/rex_im_select.vim");
    let nvim = root.join("config/nvim/plugin/rex_im_select.vim");
    assert_eq!(fs::read(&vim).unwrap(), fs::read(&nvim).unwrap());
    let old = fs::metadata(&vim).unwrap().modified().unwrap();
    success(root, &["integration", "update"]);
    assert_eq!(fs::metadata(&vim).unwrap().modified().unwrap(), old);
    fs::write(&nvim, "private plugin").unwrap();
    assert!(
        !cli(root, &["integration", "install", "nvim"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(nvim).unwrap(), "private plugin");
}

#[cfg(unix)]
#[test]
fn shell_config_is_idempotent_and_broken_markers_stop_all_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rc = root.join(".zshrc");
    fs::write(&rc, "# personal setup\n").unwrap();
    let args = ["integration", "install", "zsh", "fish"];
    success(root, &args);
    let content = fs::read_to_string(&rc).unwrap();
    assert!(content.starts_with("# personal setup\n"));
    assert!(content.contains("rex-im-select"));
    success(root, &args);
    assert_eq!(fs::read_to_string(&rc).unwrap(), content);
    let broken = content
        .lines()
        .take(content.lines().count() - 1)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&rc, &broken).unwrap();
    assert!(
        !cli(root, &["integration", "install", "vim", "zsh"])
            .status
            .success()
    );
    assert!(!root.join(".vim").exists());
    assert_eq!(fs::read_to_string(&rc).unwrap(), broken);
}

#[cfg(unix)]
#[test]
fn a_skipped_link_does_not_count_as_a_planned_write() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let plugin = root.join(".vim/plugin/rex_im_select.vim");
    let link = root.join("config/nvim/plugin/rex_im_select.vim");
    fs::create_dir_all(plugin.parent().unwrap()).unwrap();
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    fs::write(&plugin, "\" Managed by rex-im-select\nstale").unwrap();
    std::os::unix::fs::symlink(&plugin, &link).unwrap();
    let report = success(root, &["integration", "update", "nvim", "vim"]);
    assert!(report.contains("nvim\tunmanaged") && report.contains("vim\tupdated"));
    assert!(link.is_symlink());
    assert!(
        fs::read_to_string(plugin)
            .unwrap()
            .ends_with(include_str!("../integrations/vim/plugin/rex_im_select.vim"))
    );
}

#[cfg(unix)]
#[test]
fn unmanaged_plugins_block_install_before_any_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join(".vim/plugin");
    fs::create_dir_all(&dir).unwrap();
    let src = root.join("my-plugin");
    let link = dir.join("rex_im_select.vim");
    fs::write(&src, "local changes").unwrap();
    std::os::unix::fs::symlink(&src, &link).unwrap();
    let result = cli(root, &["integration", "install", "nvim", "vim"]);
    assert!(!result.status.success());
    assert!(!root.join("config").exists());
    for action in ["status", "update"] {
        assert!(success(root, &["integration", action, "vim"]).contains("unmanaged"));
    }
    assert!(link.is_symlink());
    assert_eq!(fs::read_to_string(&src).unwrap(), "local changes");
}

#[cfg(target_os = "macos")]
#[test]
fn rex_install_never_writes_through_a_linked_plugins_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let config = root.join("config/rex");
    let elsewhere = root.join("elsewhere");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, config.join("plugins")).unwrap();
    let result = cli(root, &["integration", "install", "rex"]);
    assert!(!result.status.success());
    assert!(!config.join("init.lua").exists());
    assert_eq!(fs::read_dir(elsewhere).unwrap().count(), 0);
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn explicit_host_changes_require_a_managed_rex_loader() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let config = root
        .join(if cfg!(windows) { "Roaming" } else { "config" })
        .join("rex");
    let result = cli(root, &["integration", "update", "rex", "--host", "dev"]);
    assert!(!result.status.success());
    assert!(!config.exists());
    fs::create_dir_all(&config).unwrap();
    let path = config.join("init.lua");
    let personal = "require('plugins.rex_im_select') {hosts={'personal'}}\n";
    fs::write(&path, personal).unwrap();
    for mode in ["--clear-hosts", "--host=dev"] {
        let result = cli(root, &["integration", "install", "vim", "rex", mode]);
        assert!(!result.status.success());
        assert!(
            !root
                .join(if cfg!(windows) { "vimfiles" } else { ".vim" })
                .exists()
        );
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), personal);
    assert!(success(root, &["integration", "update", "rex"]).contains("unmanaged"));
    assert!(
        !cli(root, &["integration", "install", "rex"])
            .status
            .success()
    );
    fs::write(&path, "").unwrap();
    success(root, &["integration", "install", "rex"]);
    let duplicate = fs::read_to_string(&path).unwrap() + personal;
    fs::write(&path, &duplicate).unwrap();
    assert!(
        !cli(root, &["integration", "update", "rex", "--clear-hosts"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), duplicate);
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn rex_loader_precedes_existing_return_and_preserves_trust_across_updates() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let config = root
        .join(if cfg!(windows) { "Roaming" } else { "config" })
        .join("rex");
    fs::create_dir_all(&config).unwrap();
    let path = config.join("init.lua");
    let personal = "-- custom config\r\nreturn require('personal')\r\n";
    fs::write(&path, personal).unwrap();
    let host = "dev \"quoted\" \\ café";
    let result = success(
        root,
        &[
            "--json",
            "integration",
            "install",
            "rex",
            "--host",
            host,
            "--host",
            host,
            "--host",
            &host.to_uppercase(),
        ],
    );
    let report: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(report["rex_reload_required"], true);
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.ends_with(personal));
    assert!(!saved.replace("\r\n", "").contains('\n'));
    let quoted = serde_json::to_string(host).unwrap();
    assert!(saved.contains(&format!("hosts = {{ {quoted} }},")));
    let receiver = config.join("plugins/rex_im_select/receiver.lua");
    fs::remove_file(&receiver).unwrap();
    success(root, &["integration", "update"]);
    assert!(receiver.is_file());
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    assert!(
        !cli(root, &["integration", "install", "rex", "--host", "a\nb"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    let output = success(root, &["integration", "update", "rex", "--clear-hosts"]);
    assert!(output.contains("unverified"));
    assert!(!output.contains("rex config reload"));
    let updated = fs::read_to_string(&path).unwrap();
    assert!(updated.ends_with(personal));
    assert!(!updated.contains("quoted"));
    assert_eq!(updated.matches("plugins.rex_im_select").count(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn explicit_install_entry_wins_over_an_old_alias_to_the_same_binary() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let old = root.join("old");
    let new = root.join("new bin");
    fs::create_dir(&old).unwrap();
    fs::create_dir(&new).unwrap();
    let entry = new.join("rex-im-select");
    symlink(&entry, old.join("rex-im-select")).unwrap();
    symlink(BIN, &entry).unwrap();
    let run = |exe: &Path, action: &str| {
        let output = Command::new(exe)
            .args(["integration", action, "rex", "vscode"])
            .env_clear()
            .env("HOME", root)
            .env("PATH", std::env::join_paths([&old, &new]).unwrap())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    let check = |expected: &str, rejected: &str| {
        for path in [
            ".config/rex/init.lua",
            "Library/Application Support/Code/User/settings.json",
        ] {
            let content = fs::read_to_string(root.join(path)).unwrap();
            assert!(
                content.contains(&format!("{expected}/rex-im-select")),
                "{content}"
            );
            assert!(
                !content.contains(&format!("{rejected}/rex-im-select")),
                "{content}"
            );
        }
    };
    run(Path::new("rex-im-select"), "install");
    check("old", "new bin");
    run(&entry, "update");
    check("new bin", "old");
    fs::remove_file(&entry).unwrap();
    fs::copy(BIN, &entry).unwrap();
    run(&entry, "update");
    check("new bin", "old");
}

#[cfg(target_os = "macos")]
#[test]
fn rex_checks_the_loaded_configuration_even_after_a_noop_update() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rex = root.join("rex");
    fs::write(
        &rex,
        r#"#!/bin/sh
echo "probe" >> "$HOME/probes"
test "$1" = --autostart=false && test "$2" = --timeout && test "$4 $5 $7" = 'do -e --json' || exit 1
test -z "$REX_CLIENT$REX_BLOCK$REX_SESSION" || exit 1
case "$6" in *server.whoami*input_source_status*) ;; *) exit 1;; esac
test -f "$HOME/reply" || exit 1
pid=$$
test -f "$HOME/forwarded" && pid=0
printf '{"caller":%s,"transport":"unix","plugin":' "$pid"
/bin/cat "$HOME/reply"
echo '}'
"#,
    )
    .unwrap();
    fs::set_permissions(&rex, fs::Permissions::from_mode(0o700)).unwrap();
    let exe = root.join("rex-im-select");
    symlink(BIN, &exe).unwrap();
    let invoke = |args: &[&str], server: &str, json: bool| {
        let mut cmd = Command::new(&exe);
        if json {
            cmd.arg("--json");
        }
        let output = cmd
            .arg("integration")
            .args(args)
            .env_clear()
            .env("PATH", root)
            .env("HOME", root)
            .env("REX_BLOCK", "pane")
            .env("REX_SESSION", "session")
            .env("REX_CLIENT", "client")
            .env("REX_SERVER", server)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let check = |action, server| -> serde_json::Value {
        serde_json::from_str(&invoke(&[action, "rex"], server, true)).unwrap()
    };
    let server = "unix:///tmp/test-rex.sock";
    let reply = root.join("reply");
    let init = root.join(".config/rex/init.lua");
    let installed = check("install", server);
    assert_eq!(installed["rex_runtime"], "unverified");
    let saved = fs::read_to_string(&init).unwrap();
    let config_id = |text: &str| -> String {
        let id = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("config_id = "))
            .unwrap()
            .trim_end_matches(',');
        serde_json::from_str(id).unwrap()
    };
    // Rex re-encodes empty arrays as objects when forwarding an action result.
    let status = |id: &str, available| {
        serde_json::json!({
            "running":false, "hosts":{}, "config_id":id, "tool_available":available
        })
        .to_string()
    };
    let id = config_id(&saved);
    fs::write(&reply, status(&id, true)).unwrap();
    let current = check("status", server);
    assert_eq!(current["rex_runtime"], "current");
    assert_eq!(current["rex_reload_required"], false);
    for stale in [
        status("different", true),
        status(&id, false),
        r#"{"running":false,"hosts":[]}"#.to_owned(),
    ] {
        fs::write(&reply, stale).unwrap();
        for action in ["status", "update"] {
            let report = check(action, server);
            assert_eq!(report["rex_runtime"], "stale");
            assert_eq!(report["rex_reload_required"], true);
            assert_eq!(
                report["rex_next_steps"],
                serde_json::json!(["rex config check", "rex config reload"])
            );
            assert!(
                report["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|f| f["status"] == "current")
            );
            assert!(invoke(&[action, "rex"], server, false).contains("rex config reload"));
            assert_eq!(fs::read_to_string(&init).unwrap(), saved);
        }
    }
    for malformed in [
        "{}",
        "broken",
        r#"{"running":false,"hosts":[],"config_id":"partial"}"#,
    ] {
        fs::write(&reply, malformed).unwrap();
        assert_eq!(check("status", server)["rex_runtime"], "unverified");
    }
    fs::write(&reply, status(&id, true)).unwrap();
    fs::write(root.join("forwarded"), "").unwrap();
    assert_eq!(check("status", server)["rex_runtime"], "unverified");
    let probes = root.join("probes");
    let before = fs::read_to_string(&probes).unwrap();
    for remote in ["dev", "ssh://example", "tcp://localhost:8686"] {
        assert_eq!(check("status", remote)["rex_runtime"], "unverified");
    }
    // A launcher with a minimal PATH must neither erase nor execute a command
    // found only in init.lua.
    let limited = Command::new(&exe)
        .args(["--json", "integration", "update", "rex"])
        .env_clear()
        .env("HOME", root)
        .env("PATH", root.join("empty"))
        .output()
        .unwrap();
    assert!(limited.status.success(), "{limited:?}");
    assert_eq!(fs::read_to_string(&init).unwrap(), saved);
    assert_eq!(fs::read_to_string(&probes).unwrap(), before);

    // A trusted host requires a running manager even with no reported links.
    fs::remove_file(root.join("forwarded")).unwrap();
    invoke(&["update", "rex", "--host", "dev"], server, true);
    let id = config_id(&fs::read_to_string(&init).unwrap());
    fs::write(&reply, status(&id, true)).unwrap();
    let stopped = check("status", server);
    assert_eq!(stopped["rex_runtime"], "stopped");
    assert_eq!(stopped["rex_reload_required"], true);
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn rex_host_limit_counts_characters_before_lua_escaping() {
    let tmp = tempfile::tempdir().unwrap();
    let host = "é".repeat(64);
    success(
        tmp.path(),
        &["integration", "install", "rex", "--host", &host],
    );
    let invalid = format!("{host}A");
    let result = cli(
        tmp.path(),
        &["integration", "update", "rex", "--host", &invalid],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("64"));
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn vscode_requires_explicit_install_to_adopt_or_reset_custom_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let prefs = root
        .join(if cfg!(windows) {
            "Roaming"
        } else {
            "Library/Application Support"
        })
        .join("Code/User");
    fs::create_dir_all(&prefs).unwrap();
    let path = prefs.join("settings.json");
    let original = "{\r\n  // user formatting\r\n  \"vim.autoSwitchInputMethod.defaultIM\": \"custom\",\r\n  \"other\": true,\r\n}\r\n";
    fs::write(&path, original).unwrap();
    success(root, &["integration", "update"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    success(root, &["integration", "install", "vscode"]);
    let new = fs::read_to_string(&path).unwrap();
    assert!(new.contains("--local --token set {im}"));
    assert!(new.contains("// user formatting\r\n"));
    let edited = new.replace("\"ascii\"", "\"personal\"");
    fs::write(&path, &edited).unwrap();
    success(root, &["integration", "update"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
}

#[cfg(unix)]
#[test]
fn independent_zsh_integrations_can_share_one_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rc = root.join(".zshrc");
    let personal = "# > rex-im-select get\nbindkey -v";
    fs::write(&rc, personal).unwrap();
    success(root, &["integration", "install", "zsh", "zsh-vi", "zsh"]);
    let first = fs::read_to_string(&rc).unwrap();
    assert!(first.starts_with(&format!("{personal}\n")));
    for name in ["zsh", "zsh-vi"] {
        assert_eq!(
            first
                .matches(&format!("# >>> rex-im-select {name} >>>"))
                .count(),
            1
        );
    }
    success(root, &["integration", "update"]);
    assert_eq!(fs::read_to_string(&rc).unwrap(), first);
}

#[test]
fn vim_and_neovim_can_share_the_same_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let app = if cfg!(windows) { "vimfiles" } else { ".vim" };
    for (action, first, second) in [
        ("status", "missing", "missing"),
        ("install", "installed", "current"),
        ("update", "current", "current"),
    ] {
        let r = Command::new(BIN)
            .args(["--json", "integration", action, "nvim", "vim"])
            .env("HOME", root)
            .env("USERPROFILE", root)
            .env("XDG_CONFIG_HOME", root)
            .env("NVIM_APPNAME", app)
            .output()
            .unwrap();
        assert!(r.status.success(), "{r:?}");
        let report: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
        let files = &report["files"];
        assert_eq!(files[0]["status"], first);
        assert_eq!(files[1]["status"], second);
        assert_eq!(files[0]["path"], files[1]["path"]);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn rex_loader_cannot_share_a_shell_configuration() {
    let tmp = tempfile::tempdir().unwrap();
    let rc = tmp.path().join(".zshrc");
    for pair in [["zsh", "rex"], ["rex", "zsh-vi"]] {
        let result = Command::new(BIN)
            .args(["integration", "install"])
            .args(pair)
            .env("REX_CONFIG", &rc)
            .env("ZDOTDIR", tmp.path())
            .output()
            .unwrap();
        assert!(!result.status.success(), "{result:?}");
        assert!(!rc.exists() && !tmp.path().join("plugins").exists());
    }
    fs::create_dir(tmp.path().join("sub")).unwrap();
    fs::write(&rc, "export KEEP=1\n").unwrap();
    for alias in ["sub/../.zshrc", ".ZSHRC"] {
        let path = tmp.path().join(alias);
        if !path.exists() {
            continue; // A case-sensitive volume has two separate files.
        }
        let result = Command::new(BIN)
            .args(["integration", "install", "zsh", "rex"])
            .env("REX_CONFIG", path)
            .env("ZDOTDIR", tmp.path())
            .output()
            .unwrap();
        assert_eq!(fs::read_to_string(&rc).unwrap(), "export KEEP=1\n");
        assert!(!result.status.success() && !tmp.path().join("plugins").exists());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn conflicting_new_files_are_rejected_during_planning() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut aliases = vec!["child/../.zshrc"];
    fs::write(root.join("case"), "").unwrap();
    if root.join("CASE").exists() {
        aliases.push(".ZSHRC");
    }
    for alias in aliases {
        for dry in [true, false] {
            let config = root.join("fresh");
            let mut cmd = Command::new(BIN);
            cmd.args(["integration", "install", "zsh", "rex"])
                .env("REX_CONFIG", config.join(alias))
                .env("ZDOTDIR", &config);
            if dry {
                cmd.arg("--dry-run");
            }
            let result = cmd.output().unwrap();
            assert!(!result.status.success(), "{alias}, dry run {dry}");
            assert!(!config.exists(), "{alias} was detected too late");
        }
    }
    // On case-sensitive APFS these are separate directories. On the default
    // volume the second editor must reuse the pending write.
    let result = Command::new(BIN)
        .args(["integration", "install", "vim", "nvim"])
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("NVIM_APPNAME", ".VIM")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    for dir in [".vim", ".VIM"] {
        assert!(root.join(dir).join("plugin/rex_im_select.vim").is_file());
    }
}

#[cfg(unix)]
#[test]
fn ambiguous_zsh_blocks_abort_the_whole_plan_even_for_one_target() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rc = root.join(".zshrc");
    let start = "# >>> rex-im-select zsh >>>";
    let end = "# <<< rex-im-select zsh <<<";
    let vi = "# >>> rex-im-select zsh-vi >>>";
    let vi_end = "# <<< rex-im-select zsh-vi <<<";
    for markers in [
        vec![start, vi, vi_end, end],
        vec![start, vi, end, vi_end],
        vec![start, end, vi],
        vec![vi_end, start, end],
        vec![vi, vi_end, start, end, vi, vi_end],
        vec![start, "# >>> rex-im-select zsh-vi >>", end],
    ] {
        let original = markers.join("\nexport KEEP=1\n");
        for targets in [&["zsh"][..], &["zsh-vi"], &["zsh-vi", "zsh"]] {
            fs::write(&rc, &original).unwrap();
            let args = [&["integration", "install", "vim"][..], targets].concat();
            let result = cli(root, &args);
            assert_eq!(fs::read_to_string(&rc).unwrap(), original, "{targets:?}");
            assert!(!result.status.success(), "{result:?}");
            assert!(!root.join(".vim").exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn zsh_uses_absolute_zdotdir_without_home() {
    let tmp = tempfile::tempdir().unwrap();
    let result = Command::new(BIN)
        .args(["integration", "install", "zsh"])
        .env_remove("HOME")
        .env("ZDOTDIR", tmp.path())
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(tmp.path().join(".zshrc").exists());
}

#[cfg(unix)]
#[test]
fn zsh_preserves_block_order_line_endings_and_interleaved_report_order() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rc = root.join(".zshrc");
    let args = [
        "--json",
        "integration",
        "install",
        "zsh-vi",
        "fish",
        "zsh",
        "zsh-vi",
    ];
    let dry = success(root, &[&args[..], &["--dry-run"]].concat());
    assert!(!rc.exists());
    for (out, statuses) in [
        (dry, ["install", "install", "update"]),
        (success(root, &args), ["installed", "installed", "updated"]),
    ] {
        let report: serde_json::Value = serde_json::from_str(&out).unwrap();
        let files = report["files"].as_array().unwrap();
        assert_eq!(files.len(), 3);
        for ((file, target), status) in files.iter().zip(["zsh-vi", "fish", "zsh"]).zip(statuses) {
            assert_eq!(file["target"], target);
            assert_eq!(file["status"], status);
        }
    }
    let original = fs::read_to_string(&rc).unwrap();
    let expected = format!("\u{feff}{}# user", original.replace('\n', "\r\n"));
    let stale = expected.replace(">>>\r\n", ">>>\r\nstale\r\n");
    fs::write(&rc, &stale).unwrap();
    success(root, &["integration", "update", "zsh-vi"]);
    assert_eq!(
        fs::read_to_string(&rc).unwrap(),
        stale.replacen("stale\r\n", "", 1)
    );
    fs::write(&rc, stale).unwrap();
    success(root, &["integration", "update", "zsh", "zsh-vi"]);
    assert_eq!(fs::read_to_string(rc).unwrap(), expected);
}
