use lmtt_core::config::expand_path;
use lmtt_core::Config;
use std::path::Path;
use toml_edit::{DocumentMut, Item, Key, Table};

const MISPLACED_IN_GENERAL: [(&str, &str, &str); 10] = [
    ("notifications_enabled", "notifications", "enabled"),
    ("notification_timeout", "notifications", "timeout"),
    (
        "show_module_progress",
        "notifications",
        "show_module_progress",
    ),
    ("timeout", "performance", "timeout"),
    (
        "slow_module_threshold",
        "performance",
        "slow_module_threshold",
    ),
    ("cache_enabled", "cache", "enabled"),
    ("cache_dir", "cache", "dir"),
    ("log_level", "logging", "level"),
    ("log_file", "logging", "log_file"),
    ("max_log_size", "logging", "max_log_size"),
];

pub(crate) fn move_settings_in(config: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(config) else {
        return Vec::new();
    };
    let (text, changes) = move_settings(&text);
    if changes.is_empty() || std::fs::write(config, text).is_err() {
        return Vec::new();
    }
    changes
}

fn move_settings(text: &str) -> (String, Vec<String>) {
    let mut text = text.to_string();
    let mut changes = Vec::new();
    for (old, section, new) in MISPLACED_IN_GENERAL {
        let Some((settled, change)) = with_setting_settled(&text, old, section, new) else {
            continue;
        };
        if settled.parse::<DocumentMut>().is_ok() {
            text = settled;
            changes.push(change);
        }
    }
    (text, changes)
}

fn with_setting_settled(
    text: &str,
    old: &str,
    section: &str,
    new: &str,
) -> Option<(String, String)> {
    let mut document: DocumentMut = text.parse().ok()?;
    let general = document.get_mut("general")?.as_table_mut()?;
    if is_default(general.get(old)?, &shown_default(section, new)) {
        return None;
    }
    let (old_key, value) = general.remove_entry(old)?;
    let chosen = bare(&value)?;
    let target = document
        .entry(section)
        .or_insert_with(|| Item::Table(Table::new()));
    let current = target.as_table_like()?.get(new);
    if let Some(current) = current.filter(|c| !is_default(c, &default_in_effect(section, new))) {
        let change = format!(
            "Removed general.{old} = {chosen}, because {section}.{new} = {} is in use",
            bare(current)?
        );
        return Some((document.to_string(), change));
    }
    if !is_accepted(section, new, &chosen) {
        return None;
    }
    let target = target.as_table_mut()?;
    match target.get_mut(new) {
        Some(current) => *current = value,
        None => {
            let key = Key::new(new).with_leaf_decor(old_key.leaf_decor().clone());
            target.insert_formatted(&key, value);
        }
    }
    let change = format!("Moved general.{old} = {chosen} to {section}.{new}");
    Some((document.to_string(), change))
}

fn bare(item: &Item) -> Option<String> {
    let value = item.as_value()?.clone();
    Some(value.decorated("", "").to_string())
}

fn is_accepted(section: &str, field: &str, value: &str) -> bool {
    toml::from_str::<Config>(&format!("[{section}]\n{field} = {value}\n")).is_ok()
}

fn default_in_effect(section: &str, field: &str) -> serde_json::Value {
    let defaults =
        serde_json::to_value(Config::default()).expect("the default config has a JSON form");
    defaults[section][field].clone()
}

fn shown_default(section: &str, field: &str) -> serde_json::Value {
    let schema: serde_json::Value =
        serde_json::from_str(crate::SCHEMA).expect("the bundled schema is valid JSON");
    schema["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|candidate| candidate["id"] == section)
        .flat_map(|section| section["fields"].as_array().into_iter().flatten())
        .find(|candidate| candidate["id"] == field)
        .map(|field| field["default"].clone())
        .unwrap_or_default()
}

fn is_default(value: &Item, default: &serde_json::Value) -> bool {
    default
        .as_bool()
        .is_some_and(|d| value.as_bool() == Some(d))
        || default
            .as_i64()
            .is_some_and(|d| value.as_integer() == Some(d))
        || default
            .as_str()
            .is_some_and(|d| value.as_str().map(expand_path) == Some(expand_path(d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_values_move_to_the_names_lmtt_reads() {
        let (text, moved) = move_settings(
            "[general]\n# quiet please\nnotifications_enabled = false # yes\nnotification_timeout = 5007\nshow_module_progress = true\ntimeout = 7\nslow_module_threshold = 1\ncache_enabled = false\ncache_dir = \"/c\"\nlog_level = \"debug\"\nlog_file = \"/l\"\nmax_log_size = 3\nuse_matugen = false\n\n[modules.gtk]\nenabled = false\n",
        );
        assert_eq!(moved.len(), 10, "{moved:?}");
        let config: Config = toml::from_str(&text).unwrap();
        assert!(!config.notifications.enabled);
        assert_eq!(config.notifications.timeout, 5007);
        assert!(config.notifications.show_module_progress);
        assert_eq!(config.performance.timeout, 7);
        assert_eq!(config.performance.slow_module_threshold, 1);
        assert!(!config.cache.enabled);
        assert_eq!(config.cache.dir, "/c");
        assert_eq!(config.logging.level, "debug");
        assert_eq!(config.logging.log_file, "/l");
        assert_eq!(config.logging.max_log_size, 3);
        assert!(!config.general.use_matugen);
        assert!(!config.is_module_enabled("gtk"));
        assert!(
            text.contains("# quiet please\nenabled = false # yes\n"),
            "{text}"
        );
        assert_eq!(move_settings(&text), (text.clone(), Vec::new()));
    }

    #[test]
    fn a_default_that_lmtt_wrote_gives_way_to_the_chosen_value() {
        let default_dir = Config::default().cache.dir;
        let (text, moved) = move_settings(&format!(
            "[general]\nnotification_timeout = 5007\ncache_dir = \"/chosen\"\n\n[notifications]\n# how long\ntimeout = 5000\n\n[cache]\ndir = \"{default_dir}\"\n"
        ));
        assert_eq!(
            moved,
            [
                "Moved general.notification_timeout = 5007 to notifications.timeout",
                "Moved general.cache_dir = \"/chosen\" to cache.dir"
            ]
        );
        assert_eq!(
            text,
            "[general]\n\n[notifications]\n# how long\ntimeout = 5007\n\n[cache]\ndir = \"/chosen\"\n"
        );
    }

    #[test]
    fn an_old_value_goes_away_when_another_one_is_in_use() {
        for (notifications, rest) in [
            ("[notifications]\ntimeout = 1234 # mine\n", ""),
            (
                "[notifications]\ntimeout = 1234\n",
                "[performance]\ntimeout = -1\n",
            ),
            (
                "[notifications]\ntimeout = 1234\n[notifications.extra]\na = 1\n",
                "",
            ),
        ] {
            let (text, changes) = move_settings(&format!(
                "[general]\nnotification_timeout = 5007 # old\n{notifications}{rest}"
            ));
            assert_eq!(text, format!("[general]\n{notifications}{rest}"));
            assert_eq!(
                changes,
                ["Removed general.notification_timeout = 5007, because notifications.timeout = 1234 is in use"]
            );
        }
        let (text, _) = move_settings(
            "notifications = { timeout = 1234 }\n[general]\nnotification_timeout = 5007\n",
        );
        assert_eq!(text, "notifications = { timeout = 1234 }\n[general]\n");
    }

    #[test]
    fn values_that_cannot_move_stay_as_they_are() {
        for text in [
            "[general]\ntimeout = -1\nlog_level = 5\nnotifications_enabled = \"no\"\n",
            "[general]\ntimeout = 10\ncache_dir = \"~/.cache/lmtt\"\ncache_enabled = true\n",
            "general = 5\n",
            "not toml [",
            "",
        ] {
            assert_eq!(move_settings(text), (text.to_string(), Vec::new()));
        }
    }
}
