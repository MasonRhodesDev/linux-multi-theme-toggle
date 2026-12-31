use lmtt_core::config::expand_path;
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
    let (text, moved) = move_settings(&text);
    if moved.is_empty() || std::fs::write(config, text).is_err() {
        return Vec::new();
    }
    moved
}

fn move_settings(text: &str) -> (String, Vec<String>) {
    let mut text = text.to_string();
    let mut moved = Vec::new();
    for (old, section, new) in MISPLACED_IN_GENERAL {
        let Some(candidate) = with_setting_moved(&text, old, section, new) else {
            continue;
        };
        if toml::from_str::<lmtt_core::Config>(&candidate).is_ok() {
            text = candidate;
            moved.push(format!("{section}.{new}"));
        }
    }
    (text, moved)
}

fn with_setting_moved(text: &str, old: &str, section: &str, new: &str) -> Option<String> {
    let mut document: DocumentMut = text.parse().ok()?;
    let general = document.get_mut("general")?.as_table_mut()?;
    if is_shown_default(general.get(old)?, section, new) {
        return None;
    }
    let (old_key, value) = general.remove_entry(old)?;
    let target = document
        .entry(section)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()?;
    if let Some(current) = target.get_mut(new) {
        if !is_shown_default(current, section, new) {
            return None;
        }
        *current = value;
        return Some(document.to_string());
    }
    let key = Key::new(new).with_leaf_decor(old_key.leaf_decor().clone());
    target.insert_formatted(&key, value);
    Some(document.to_string())
}

fn is_shown_default(value: &Item, section: &str, field: &str) -> bool {
    let schema: serde_json::Value =
        serde_json::from_str(crate::SCHEMA).expect("the bundled schema is valid JSON");
    let default = schema["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|candidate| candidate["id"] == section)
        .flat_map(|section| section["fields"].as_array().into_iter().flatten())
        .find(|candidate| candidate["id"] == field)
        .map(|field| &field["default"]);
    let Some(default) = default else {
        return false;
    };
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
        let config: lmtt_core::Config = toml::from_str(&text).unwrap();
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
        let default_dir = lmtt_core::config::expand_path("~/.cache/lmtt");
        let (text, moved) = move_settings(&format!(
            "[general]\nnotification_timeout = 5007\ncache_dir = \"/chosen\"\n\n[notifications]\n# how long\ntimeout = 5000\n\n[cache]\ndir = \"{default_dir}\"\n"
        ));
        assert_eq!(moved, ["notifications.timeout", "cache.dir"]);
        assert_eq!(
            text,
            "[general]\n\n[notifications]\n# how long\ntimeout = 5007\n\n[cache]\ndir = \"/chosen\"\n"
        );
    }

    #[test]
    fn values_that_cannot_move_stay_as_they_are() {
        for text in [
            "[general]\nnotification_timeout = 5007\n[notifications]\ntimeout = 1234\n",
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
