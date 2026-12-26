//! The configuration of the CAPIO server: `RuntimeConfiguration`, the C++ class of the server, for
//! Rust.
//!
//! The class knows the options, resolves the values and checks them. What it reads and writes is
//! YAML: the rest is here.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::native;

/// The directory of the files. The class wants it to exist, but it may be on another machine.
const ROOT: &str = "capio.root";

/// The options that hold a secret.
const SECRETS: [&str; 3] = [".auth_key", ".api_key", ".token"];

/// A configuration as a server resolves it: the defaults, the `CAPIO_*` variables, a file and the
/// overrides.
pub struct RuntimeConfiguration {
    /// The value of every `capio.*` option, and of the `capiocl.*` ones that are set, by key.
    pub values: Map<String, Value>,
}

impl RuntimeConfiguration {
    /// Resolve the content of a file, and `key=value` overrides.
    pub fn new(file: &str, overrides: &[String]) -> Result<Self> {
        let resolved = native::configuration(file, overrides).map_err(|error| {
            // without the override in front, whose value may be a secret
            let message = error.to_string();
            let origins = overrides.iter().map(|o| format!("override '{o}': "));
            let short = origins
                .filter_map(|origin| message.strip_prefix(&origin).map(str::to_string))
                .next();
            anyhow!(short.unwrap_or(message))
        })?;
        Ok(RuntimeConfiguration {
            values: flatten(&resolved)?,
        })
    }

    /// As `new`, for a server that may run on another machine: `capio.root` is not looked for.
    pub fn elsewhere(file: &str, overrides: &[String]) -> Result<Self> {
        let mut overrides = overrides.to_vec();
        overrides.push(format!("{ROOT}="));
        Self::new(file, &overrides)
    }
}

/// The settings of a YAML file by dotted key. As in CAPIO, names may be nested or dotted, and the
/// items of a list are the next part of the key.
fn flatten(yaml: &str) -> Result<Map<String, Value>> {
    fn add(settings: &mut Map<String, Value>, key: &str, value: Value) -> Result<()> {
        match value {
            Value::Object(names) => {
                for (name, value) in names {
                    let dot = if key.is_empty() { "" } else { "." };
                    add(settings, &format!("{key}{dot}{name}"), value)?;
                }
            }
            Value::Array(items) => {
                for item in items {
                    add(settings, key, item)?;
                }
            }
            value if key.is_empty() => {
                if !value.is_null() {
                    bail!("expected a mapping of settings");
                }
            }
            value => {
                settings.insert(key.to_string(), value);
            }
        }
        Ok(())
    }
    let mut settings = Map::new();
    if !yaml.trim().is_empty() {
        let document: Value = serde_norway::from_str(yaml).context("the file is not valid YAML")?;
        add(&mut settings, "", document)?;
    }
    Ok(settings)
}

/// The text of a value, as after the `=` of an override.
fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A line of the template that is a name, or a name with its default: `- mtcl:`, `port: 7600`.
fn setting(line: &str) -> Option<(&str, Option<Value>)> {
    let (name, value) = line.strip_prefix("- ").unwrap_or(line).split_once(':')?;
    let is_name = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if name.is_empty() || !name.chars().all(is_name) {
        return None;
    }
    match value.trim() {
        "" => Some((name, None)),
        // the class writes strings in quotes, which JSON reads
        value => Some((name, Some(serde_json::from_str(value).ok()?))),
    }
}

/// The options of the server, in the order of the template of the class: `key`, `group`, `help`,
/// `default`, `choices` (the names that a `selected` option accepts), `secret` and
/// `chosen_by_server` (the server chooses the value if it is not set).
pub fn options() -> Result<Value> {
    let template = native::configuration_template()?;
    let mut options = Vec::new();
    let (mut group, mut help) = (String::new(), Vec::<&str>::new());
    let mut names: Vec<&str> = Vec::new();
    for line in template.lines() {
        let content = line.trim_start();
        let comment = content.strip_prefix("# ");
        // under the title of a group there is a line of its length
        if let Some(rule) = comment
            && !rule.is_empty()
            && rule.chars().all(|c| c == '-')
        {
            group = help.pop().unwrap_or_default().to_string();
            help.clear();
            continue;
        }
        let Some((name, default)) = setting(comment.unwrap_or(content)) else {
            help.extend(comment);
            continue;
        };
        // an item of a list, `- mtcl:`, is as deep as what its settings would be under a name
        let item = comment.unwrap_or(content).starts_with("- ");
        names.truncate((line.len() - content.len()) / 2 + usize::from(item));
        names.push(name);
        if let Some(default) = default {
            let key = names.join(".");
            let help = help.join(" ");
            options.push(json!({
                "group": group,
                "default": default,
                "choices": choices(&key, &help),
                "secret": SECRETS.iter().any(|end| key.ends_with(end)),
                "chosen_by_server": comment.is_some(),
                "help": help,
                "key": key,
            }));
        }
        help.clear();
    }
    if options.is_empty() {
        bail!("the template of the configuration has no option");
    }
    Ok(Value::Array(options))
}

/// The names in quotes in the help of a `selected` option which the class accepts.
fn choices(key: &str, help: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if key.ends_with(".selected") {
        for name in help.split('\'').skip(1).step_by(2) {
            let known = names.iter().any(|n| n == name);
            if !known && RuntimeConfiguration::new("", &[format!("{key}={name}")]).is_ok() {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// The settings that a file has, and only those, by key. The class checks them.
pub fn settings(file: &str) -> Result<Value> {
    let mut resolved = RuntimeConfiguration::elsewhere(file, &[])?.values;
    let mut settings = flatten(file)?;
    for (key, value) in &mut settings {
        // with the type that the option has
        *value = match resolved.remove(key) {
            Some(typed) if key != ROOT => typed,
            _ => Value::String(text(value)),
        };
    }
    Ok(Value::Object(settings))
}

/// The configuration file with these settings, and no other. The class checks them.
pub fn compose(settings: &BTreeMap<String, String>) -> Result<String> {
    for (key, value) in settings {
        if value.contains(['\0', '\n', '\r']) {
            bail!("'{key}' must be a single line");
        }
    }
    let given: Vec<String> = settings.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut resolved = RuntimeConfiguration::elsewhere("", &given)?.values;
    if let Some(root) = settings.get(ROOT) {
        resolved.insert(ROOT.to_string(), json!(root));
    }

    // In the order of the options, then the keys that only CAPIO-CL knows
    let options = options()?;
    let known = options.as_array().into_iter().flatten();
    let known: Vec<&str> = known.filter_map(|option| option["key"].as_str()).collect();
    let mut keys: Vec<&str> = settings.keys().map(String::as_str).collect();
    keys.sort_by_key(|key| known.iter().position(|k| k == key).unwrap_or(known.len()));

    let mut file = String::new();
    let mut open: Vec<&str> = Vec::new();
    for key in keys {
        let value = resolved
            .get(key)
            .with_context(|| format!("'{key}' is lost"))?;
        let mut names: Vec<&str> = key.split('.').collect();
        let last = names.pop().unwrap_or_default();
        let common = open.iter().zip(&names).take_while(|(a, b)| a == b).count();
        for depth in common..names.len() {
            // what is under `config` is a list, with an item for each name
            let item = depth > 0 && names[depth - 1] == "config";
            let indent = "  ".repeat(if item { depth - 1 } else { depth });
            let dash = if item { "- " } else { "" };
            file += &format!("{indent}{dash}{}:\n", names[depth]);
        }
        // a value in JSON is also one in YAML
        file += &format!("{}{last}: {value}\n", "  ".repeat(names.len()));
        open = names;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(settings: &[(&str, &str)]) -> BTreeMap<String, String> {
        let owned = |(key, value): &(&str, &str)| (key.to_string(), value.to_string());
        settings.iter().map(owned).collect()
    }

    #[test]
    fn the_options_are_those_of_the_class() {
        let options = options().unwrap();
        let options = options.as_array().unwrap();
        let option = |key: &str| options.iter().find(|o| o["key"] == key).unwrap();

        let lines = option("capio.cache.lines");
        assert_eq!(lines["default"], 10);
        assert!(lines["help"].as_str().unwrap().starts_with("Number of "));
        assert!(lines["group"].as_str().unwrap().starts_with("Cache "));
        assert_eq!(
            option("capio.discovery.selected")["choices"],
            json!(["mcast", "fs", "headscale"]) // not 'tailnet', which its help names too
        );
        assert!(
            option("capio.backend.selected")["choices"]
                .to_string()
                .contains("mtcl")
        );
        assert_eq!(option("capio.backend.config.mtcl.port")["default"], 7600);
        assert_eq!(
            option("capio.backend.config.tailnet.auth_key")["secret"],
            true
        );
        assert_eq!(option("capiocl.workflow_name")["chosen_by_server"], true);
        assert_eq!(option("capiocl.config_path")["chosen_by_server"], false);

        // every option that the class resolves, and it takes the default of each
        let resolved = RuntimeConfiguration::new("", &[]).unwrap().values;
        for key in resolved.keys() {
            option(key);
        }
        for option in options {
            let setting = format!(
                "{}={}",
                option["key"].as_str().unwrap(),
                text(&option["default"])
            );
            RuntimeConfiguration::new("", &[setting]).unwrap();
        }
    }

    #[test]
    fn a_file_is_written_and_read_back() {
        let all = given(&[
            ("capiocl.config_path", r#"a "b" \c: #d.yaml"#),
            ("capiocl.new.option", "1"),
            ("capio.backend.config.mtcl.port", "7000"),
            ("capio.backend.config.tailnet.hostname", "007"),
            ("capio.backend.selected", "mtcl"),
            ("capio.continue_on_error", "true"),
            ("capio.root", "/not/on/this/machine"),
        ]);
        let file = compose(&all).unwrap();
        assert!(
            file.starts_with("capio:\n  root: \"/not/on/this/machine\"\n"),
            "{file}"
        );
        assert!(
            file.contains("    config:\n    - mtcl:\n        port: 7000\n    - tailnet:\n"),
            "{file}"
        );
        let read = settings(&file).unwrap();
        assert_eq!(read["capio.backend.config.mtcl.port"], 7000);
        assert_eq!(read["capio.continue_on_error"], true);
        let read = read.as_object().unwrap();
        let read: BTreeMap<_, _> = read.iter().map(|(k, v)| (k.clone(), text(v))).collect();
        assert_eq!(read, all);

        assert_eq!(compose(&given(&[])).unwrap(), "");
        assert_eq!(settings("").unwrap(), json!({}));
        assert_eq!(settings("# nothing\n").unwrap(), json!({}));
        assert_eq!(
            settings("capio.cache.lines: 20\ncapio: {root: }").unwrap(),
            json!({"capio.cache.lines": 20, "capio.root": ""})
        );
    }

    #[test]
    fn a_wrong_setting_tells_why() {
        for (key, value) in [
            ("capio.cache.lines", "0"),
            ("capio.cache.lines", "many"),
            ("capio.nothing", "1"),
            ("capio.root", "a\nb"),
            ("capio.discovery.selected", "secret"),
        ] {
            let error = compose(&given(&[(key, value)])).unwrap_err().to_string();
            assert!(
                error.contains(key) && !error.contains("override"),
                "{error}"
            );
        }
        for file in ["capio:\n  cache: [1", "capio.nothing: 1", "[1, 2]", "text"] {
            let error = settings(file).unwrap_err().to_string();
            assert!(!error.contains("/proc"), "{error}");
        }
    }
}
