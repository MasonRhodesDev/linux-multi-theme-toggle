use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
use nix::pty::{openpty, Winsize};
use std::fs::{self, File, Permissions};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

const ENTER_ALTERNATE_SCREEN: &str = "\u{1b}[?1049h";
const TOGGLE_SECOND_FIELD_AND_QUIT: &[u8] = b"j q";
const TOGGLE_FIRST_NOTIFICATION_FIELD_AND_QUIT: &[u8] = b"\t\t\t q";
const SHORTEN_CACHE_DIRECTORY_THEN_CANCEL_AND_QUIT: &[u8] = b"\t\t\t\t\tj\r\x7f\x7f\x1bq";
const SET_NOTIFICATION_TIMEOUT_TO_12347_AND_QUIT: &[u8] = b"\t\t\tj\r7\rq";
const SET_NOTIFICATION_TIMEOUT_TO_5000_AND_QUIT: &[u8] = b"\t\t\tj\r\x7f\x7f\x7f\x7f5000\rq";
const ESC: u8 = 0x1b;
const PAUSE_AFTER_ESC: Duration = Duration::from_millis(200);
const TOTAL_LIMIT: Duration = Duration::from_secs(20);

const CONFIG: &str = r##"# my own notes at the top
[general]
default_mode = "light"
use_matugen = true # wallpaper colors

# keep waybar out of it
[modules.waybar]
enabled = false

[modules.gtk]
enabled = true
restart = true
command = "notify-send done"

[colors]
primary = "#9fd491" # brand green

[color_overrides]
secondary = "#edb8cd"

[notifications]
timeout = 1234
"##;

fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lmtt-config-{name}-{}", std::process::id()));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(dir.join("config/lmtt")).unwrap();
    fs::create_dir_all(dir.join("bin")).unwrap();
    symlink(env!("CARGO_BIN_EXE_lmtt"), dir.join("bin/lmtt")).unwrap();
    add_command(&dir, "notify-send", r#"echo "$@" >> "$HOME/notifications""#);
    dir
}

fn add_command(sandbox: &Path, name: &str, script: &str) {
    let path = sandbox.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
}

fn config_after_pressing(sandbox: &Path, config: &str, keys: &[u8]) -> String {
    let path = sandbox.join("config/lmtt/config.toml");
    fs::write(&path, config).unwrap();
    press_in_config_screen(sandbox, keys);
    fs::read_to_string(&path).unwrap()
}

fn notifications(sandbox: &Path) -> String {
    fs::read_to_string(sandbox.join("notifications")).unwrap_or_default()
}

fn press_in_config_screen(sandbox: &Path, keys: &[u8]) {
    let (succeeded, shown) = show_config_screen(sandbox, keys);
    assert!(succeeded, "lmtt config failed: {shown}");
}

fn show_config_screen(sandbox: &Path, keys: &[u8]) -> (bool, String) {
    let size = Winsize {
        ws_row: 40,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let pty = openpty(Some(&size), None).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lmtt"));
    command
        .arg("config")
        .env_clear()
        .env("TERM", "xterm-256color")
        .env("PATH", sandbox.join("bin"))
        .env("HOME", sandbox)
        .env("XDG_CONFIG_HOME", sandbox.join("config"))
        .env("XDG_CACHE_HOME", sandbox.join("cache"))
        .env("XDG_DATA_HOME", sandbox.join("data"))
        .current_dir(sandbox)
        .stdin(pty.slave.try_clone().unwrap())
        .stdout(pty.slave.try_clone().unwrap())
        .stderr(pty.slave);
    let mut child = command.spawn().unwrap();
    drop(command);

    let mut terminal = File::from(pty.master);
    let mut shown = String::new();
    let mut pressed = false;
    let mut chunk = [0; 4096];
    let started = Instant::now();
    loop {
        let mut readable = [PollFd::new(terminal.as_fd(), PollFlags::POLLIN)];
        let silent = poll(&mut readable, PollTimeout::from(1000u16)).unwrap() == 0;
        if started.elapsed() > TOTAL_LIMIT {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the config screen did not close: {shown}");
        }
        if silent {
            continue;
        }
        match terminal.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(length) => shown.push_str(&String::from_utf8_lossy(&chunk[..length])),
        }
        if !pressed && shown.contains(ENTER_ALTERNATE_SCREEN) {
            for part in keys.split_inclusive(|key| *key == ESC) {
                terminal.write_all(part).unwrap();
                sleep(PAUSE_AFTER_ESC);
            }
            pressed = true;
        }
    }
    (child.wait().unwrap().success(), shown)
}

#[test]
fn changing_one_setting_keeps_the_rest_of_the_config() {
    let sandbox = sandbox("save");

    let saved = config_after_pressing(&sandbox, CONFIG, TOGGLE_SECOND_FIELD_AND_QUIT);

    assert!(
        saved.contains("use_matugen = false"),
        "the change was not saved:\n{saved}"
    );
    let expected = CONFIG.replace("use_matugen = true", "use_matugen = false");
    assert!(
        saved == expected,
        "the save changed more than the setting\n===== before =====\n{CONFIG}\n===== after =====\n{saved}"
    );
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn a_changed_notification_timeout_is_used_by_the_next_switch() {
    let sandbox = sandbox("timeout");

    let saved = config_after_pressing(&sandbox, CONFIG, SET_NOTIFICATION_TIMEOUT_TO_12347_AND_QUIT);

    assert_eq!(saved, CONFIG.replace("timeout = 1234", "timeout = 12347"));
    let sent = notifications(&sandbox);
    assert!(sent.contains("--expire-time=12347"), "{sent}");
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn switched_off_notifications_stay_off() {
    let sandbox = sandbox("off");

    config_after_pressing(&sandbox, CONFIG, b"q");
    let sent = notifications(&sandbox);
    assert!(sent.contains("--expire-time=1234"), "{sent}");
    fs::remove_file(sandbox.join("notifications")).unwrap();
    config_after_pressing(&sandbox, CONFIG, TOGGLE_FIRST_NOTIFICATION_FIELD_AND_QUIT);

    assert_eq!(notifications(&sandbox), "");
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn a_setting_saved_under_a_wrong_name_takes_effect() {
    let sandbox = sandbox("moved");

    let saved = config_after_pressing(
        &sandbox,
        "[general]\nuse_matugen = false\nnotification_timeout = 5007\n",
        b"q",
    );

    assert_eq!(
        saved,
        "[general]\nuse_matugen = false\n\n[notifications]\ntimeout = 5007\n"
    );
    let sent = notifications(&sandbox);
    assert!(sent.contains("--expire-time=5007"), "{sent}");
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn a_default_chosen_on_the_screen_outlives_an_old_value() {
    for unloadable_at_first in [false, true] {
        let sandbox = sandbox("chosen-default");
        let path = sandbox.join("config/lmtt/config.toml");
        let broken = "\n[performance]\ntimeout = -1\n";
        let mut config =
            "[general]\nuse_matugen = false\nnotification_timeout = 5007\n\n[notifications]\ntimeout = 3000\n"
                .to_string();
        if unloadable_at_first {
            config.push_str(broken);
        }

        fs::write(&path, config).unwrap();
        let shown = show_config_screen(&sandbox, SET_NOTIFICATION_TIMEOUT_TO_5000_AND_QUIT).1;
        let repaired = fs::read_to_string(&path).unwrap().replace(broken, "");
        fs::write(&path, repaired).unwrap();
        press_in_config_screen(&sandbox, b"q");

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[general]\nuse_matugen = false\n\n[notifications]\ntimeout = 5000\n"
        );
        assert!(
            shown.contains(
                "Removed general.notification_timeout = 5007, because notifications.timeout = 3000 is in use"
            ),
            "{shown}"
        );
        let sent = notifications(&sandbox);
        assert!(sent.contains("--expire-time=5000"), "{sent}");
        assert!(!sent.contains("--expire-time=5007"), "{sent}");
        fs::remove_dir_all(&sandbox).ok();
    }
}

#[test]
fn old_paths_replace_only_the_default_paths_in_effect() {
    let sandbox = sandbox("paths");
    let old = "[general]\nuse_matugen = false\ncache_dir = \"~/old\"\nlog_file = \"~/old.log\"\n";
    let settled = |dir: &str, log_file: &str| {
        format!(
            "[general]\nuse_matugen = false\n\n[cache]\ndir = \"{dir}\"\n\n[logging]\nlog_file = \"{log_file}\"\n"
        )
    };
    let beside = |dir: &str, log_file: &str| {
        settled(dir, log_file).replace("[general]\nuse_matugen = false\n", old)
    };
    let in_effect = sandbox.join("cache/lmtt");
    let in_effect = in_effect.to_str().unwrap();

    assert_eq!(
        config_after_pressing(
            &sandbox,
            &beside(in_effect, &format!("{in_effect}/lmtt.log")),
            b"q"
        ),
        settled("~/old", "~/old.log")
    );
    assert_eq!(
        config_after_pressing(
            &sandbox,
            &beside("~/.cache/lmtt", "~/.cache/lmtt/lmtt.log"),
            b"q"
        ),
        settled("~/.cache/lmtt", "~/.cache/lmtt/lmtt.log")
    );
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn empty_theme_names_are_not_sent_to_the_desktop() {
    let sandbox = sandbox("empty");
    add_command(
        &sandbox,
        "gsettings",
        r#"if [ "$1" = get ]; then echo "'Current'"; else echo "$3=<$4>" >> "$HOME/gsettings"; fi"#,
    );

    config_after_pressing(
        &sandbox,
        r#"[general]
default_mode = "light"
use_matugen = false

[theme_profiles.light]
gtk_theme = ""
gtk_icon_theme = ""
cursor_theme = ""
"#,
        b"q",
    );

    let sent = fs::read_to_string(sandbox.join("gsettings")).unwrap();
    assert!(sent.contains("gtk-theme=<Adwaita>"), "{sent}");
    assert!(!sent.contains("<>"), "{sent}");
    for version in ["3.0", "4.0"] {
        let path = sandbox.join(format!(".config/gtk-{version}/settings.ini"));
        let settings = fs::read_to_string(path).unwrap();
        assert!(
            settings.contains("gtk-icon-theme-name = Current"),
            "{settings}"
        );
        assert!(!settings.contains("gtk-cursor-theme-name"), "{settings}");
    }
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn an_empty_cache_directory_means_the_default_one() {
    let sandbox = sandbox("cache");

    config_after_pressing(
        &sandbox,
        "[general]\nuse_matugen = false\n\n[cache]\ndir = \"\"\n",
        b"q",
    );

    assert!(sandbox.join("cache/lmtt/lmtt.lock").is_file());
    fs::remove_dir_all(&sandbox).ok();
}

#[test]
fn a_cancelled_edit_leaves_the_config_alone() {
    let sandbox = sandbox("cancel");
    let config = format!("{CONFIG}\n[cache]\ndir = \"~/cache\"\n");

    let saved = config_after_pressing(
        &sandbox,
        &config,
        SHORTEN_CACHE_DIRECTORY_THEN_CANCEL_AND_QUIT,
    );

    assert_eq!(saved, config);
    fs::remove_dir_all(&sandbox).ok();
}
