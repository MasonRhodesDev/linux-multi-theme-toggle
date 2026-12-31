use lmtt_core::config::{default_gtk_theme, default_vscode_theme, expand_path};
use lmtt_core::{Config, ThemeMode};
use serde_json::{json, Value};

struct Field {
    section: String,
    id: String,
    definition: Value,
}

fn fields() -> Vec<Field> {
    let schema: Value = serde_json::from_str(include_str!("../assets/config-schema.json")).unwrap();
    let mut fields = Vec::new();
    for section in schema["sections"].as_array().unwrap() {
        for field in section["fields"].as_array().unwrap() {
            fields.push(Field {
                section: section["id"].as_str().unwrap().to_string(),
                id: field["id"].as_str().unwrap().to_string(),
                definition: field.clone(),
            });
        }
    }
    fields
}

fn setting(config: &Config, field: &Field) -> Option<Value> {
    let mut value = serde_json::to_value(config).unwrap();
    for key in field.section.split('.').chain([field.id.as_str()]) {
        value = value.get(key)?.clone();
    }
    Some(value)
}

fn value_unlike_the_default(field: &Field) -> Value {
    let default = &field.definition["default"];
    match field.definition["type"].as_str().unwrap() {
        "boolean" => json!(!default.as_bool().unwrap()),
        "number" => json!(default.as_i64().unwrap() + 1),
        "float" => json!(0.5),
        "path" => json!("/chosen"),
        "enum" => field.definition["options_source"]["values"]
            .as_array()
            .map_or(json!("chosen"), |options| {
                options.iter().find(|o| *o != default).unwrap().clone()
            }),
        other => panic!(
            "{}.{} has the unknown type {other}",
            field.section, field.id
        ),
    }
}

fn default_in_use(field: &Field) -> Option<Value> {
    let mode = if field.section == "theme_profiles.light" {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    setting(&Config::default(), field).or_else(|| match field.id.as_str() {
        "gtk_theme" => Some(json!(default_gtk_theme(mode))),
        "vscode_theme" => Some(json!(default_vscode_theme(mode))),
        _ => None,
    })
}

fn with_full_path(value: Value) -> Value {
    match value.as_str() {
        Some(path) => json!(expand_path(path)),
        None => value,
    }
}

#[test]
fn every_field_changes_a_setting_that_lmtt_reads() {
    let mut ignored = Vec::new();
    for field in fields() {
        let chosen = value_unlike_the_default(&field);
        let file = format!("[{}]\n{} = {chosen}\n", field.section, field.id);
        let config: Config = toml::from_str(&file).unwrap();
        if setting(&config, &field) != Some(chosen) {
            ignored.push(format!("{}.{}", field.section, field.id));
        }
    }
    assert!(ignored.is_empty(), "lmtt does not read {ignored:#?}");
}

#[test]
fn every_field_shows_the_default_that_lmtt_uses() {
    std::env::remove_var("XDG_CONFIG_HOME");
    std::env::remove_var("XDG_CACHE_HOME");
    let mut wrong = Vec::new();
    for field in fields() {
        let shown = field.definition.get("default").cloned().map(with_full_path);
        let used = default_in_use(&field).map(with_full_path);
        if shown != used {
            wrong.push(format!(
                "{}.{} shows {shown:?}, lmtt uses {used:?}",
                field.section, field.id
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn choosing_one_profile_setting_leaves_the_others_at_their_defaults() {
    let config: Config =
        toml::from_str("[theme_profiles.light]\ngtk_theme = \"chosen\"\n").unwrap();
    for field in fields() {
        if field.section == "theme_profiles.light" && field.id != "gtk_theme" {
            assert_eq!(
                setting(&config, &field),
                setting(&Config::default(), &field),
                "{}",
                field.id
            );
        }
    }
}
