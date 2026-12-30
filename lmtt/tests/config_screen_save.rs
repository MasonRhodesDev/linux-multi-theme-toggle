use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
use nix::pty::{openpty, Winsize};
use std::fs::{self, File, Permissions};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const ENTER_ALTERNATE_SCREEN: &str = "\u{1b}[?1049h";
const TOGGLE_SECOND_FIELD_AND_QUIT: &[u8] = b"j q";
const SILENCE_LIMIT_MS: u16 = 20_000;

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

fn sandbox() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lmtt-config-screen-{}", std::process::id()));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(dir.join("config/lmtt")).unwrap();
    fs::create_dir_all(dir.join("bin")).unwrap();
    let theme_switch = dir.join("bin/lmtt");
    fs::write(&theme_switch, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&theme_switch, Permissions::from_mode(0o755)).unwrap();
    dir
}

fn press_in_config_screen(sandbox: &Path, keys: &[u8]) {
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
        .stdin(pty.slave.try_clone().unwrap())
        .stdout(pty.slave.try_clone().unwrap())
        .stderr(pty.slave);
    let mut child = command.spawn().unwrap();
    drop(command);

    let mut terminal = File::from(pty.master);
    let mut shown = String::new();
    let mut pressed = false;
    let mut chunk = [0; 4096];
    loop {
        let mut readable = [PollFd::new(terminal.as_fd(), PollFlags::POLLIN)];
        if poll(&mut readable, PollTimeout::from(SILENCE_LIMIT_MS)).unwrap() == 0 {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the config screen stopped responding: {shown}");
        }
        match terminal.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(length) => shown.push_str(&String::from_utf8_lossy(&chunk[..length])),
        }
        if !pressed && shown.contains(ENTER_ALTERNATE_SCREEN) {
            terminal.write_all(keys).unwrap();
            pressed = true;
        }
    }
    let status = child.wait().unwrap();
    assert!(status.success(), "lmtt config ended with {status}: {shown}");
}

#[test]
fn changing_one_setting_keeps_the_rest_of_the_config() {
    let sandbox = sandbox();
    let config = sandbox.join("config/lmtt/config.toml");
    fs::write(&config, CONFIG).unwrap();

    press_in_config_screen(&sandbox, TOGGLE_SECOND_FIELD_AND_QUIT);

    let saved = fs::read_to_string(&config).unwrap();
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
