use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::files;
use crate::state::ServerConfig;

fn variable_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\s*([A-Za-z0-9_.]+)\s*\}\}").expect("valid regex"))
}

/// Replace `{{VARIABLE}}` placeholders. Unknown variables are left untouched so
/// egg authors can see exactly what was not provided.
pub fn render(template: &str, env: &BTreeMap<String, String>) -> String {
    variable_regex()
        .replace_all(template, |caps: &regex::Captures<'_>| {
            let key = &caps[1];
            env.get(key).cloned().unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned()
}

/// Environment extended with Pterodactyl's `server.build.*` placeholders so
/// eggs that reference allocation or limit data in config files resolve.
pub fn build_environment(config: &ServerConfig) -> BTreeMap<String, String> {
    let mut env = config.environment.clone();
    env.insert("server.build.default.ip".into(), config.primary_ip());
    env.insert(
        "server.build.default.port".into(),
        config.primary_port().to_string(),
    );
    env.insert(
        "server.build.memory".into(),
        config.limits.memory_mb.to_string(),
    );
    env.insert(
        "server.build.disk".into(),
        config.limits.disk_mb.to_string(),
    );
    env.insert(
        "server.build.cpu".into(),
        config.limits.cpu_percent.to_string(),
    );
    env.insert("server.build.env".into(), String::new());
    for (key, value) in &config.environment {
        env.insert(format!("server.build.env.{key}"), value.clone());
    }
    env
}

/// Render a template with both plain environment variables and `server.build.*`.
pub fn render_build(template: &str, config: &ServerConfig) -> String {
    render(template, &build_environment(config))
}

/// Apply the egg's declarative `config.files` rules. Called before every boot
/// so allocation or variable changes are reflected without reinstalling.
/// Returns human readable log lines for the server activity feed.
pub fn apply_config_files(config: &ServerConfig, server_dir: &Path) -> Vec<String> {
    let mut log = Vec::new();
    let Some(files_config) = config.egg.config.get("files").and_then(Value::as_object) else {
        return log;
    };

    for (name, rules) in files_config {
        let parser = rules
            .get("parser")
            .and_then(Value::as_str)
            .unwrap_or("file")
            .to_string();
        let Some(find) = rules.get("find") else {
            continue;
        };
        let pairs = collect_replacements(find);
        if pairs.is_empty() {
            continue;
        }

        let path = match files::resolve(server_dir, name) {
            Ok(path) => path,
            Err(err) => {
                log.push(format!("skipped {name}: {err}"));
                continue;
            }
        };
        if !path.is_file() {
            continue;
        }
        let relative = path
            .strip_prefix(
                server_dir
                    .canonicalize()
                    .unwrap_or_else(|_| server_dir.to_path_buf()),
            )
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        if files::check_denylist(config, &relative).is_err() {
            log.push(format!("skipped {name}: blocked by file denylist"));
            continue;
        }
        let Ok(original) = std::fs::read_to_string(&path) else {
            log.push(format!("skipped {name}: not readable as text"));
            continue;
        };

        let before = original.clone();
        let mut content = original;
        for (key, raw_value) in pairs {
            let value = render_build(&raw_value, config);
            let result = match parser.as_str() {
                "properties" => set_properties(&content, &key, &value).map(Some),
                "yaml" => set_yaml(&content, &key, &value).map(Some),
                "json" => set_json(&content, &key, &value).map(Some),
                "xml" => set_xml(&content, &key, &value).map(Some),
                _ => Ok(Some(content.replace(&key, &value))),
            };
            match result {
                Ok(Some(updated)) => content = updated,
                Ok(None) => {}
                Err(err) => log.push(format!("{name}: {err}")),
            }
        }

        if content != before {
            match write_preserving_mode(&path, &content) {
                Ok(()) => log.push(format!("updated {name} ({parser})")),
                Err(err) => log.push(format!("failed to write {name}: {err}")),
            }
        }
    }
    log
}

fn collect_replacements(find: &Value) -> Vec<(String, String)> {
    match find {
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.clone(), value_to_string(v)))
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                let key = item.get("find").or_else(|| item.get("key"))?;
                let value = item.get("replace").or_else(|| item.get("value"))?;
                Some((value_to_string(key), value_to_string(value)))
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn write_preserving_mode(path: &Path, content: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).ok().map(|m| m.permissions().mode())
    };
    std::fs::write(path, content)?;
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    Ok(())
}

/// Update a Java `.properties` key, appending it when missing.
pub fn set_properties(content: &str, key: &str, value: &str) -> Result<String, String> {
    let mut found = false;
    let mut output = String::with_capacity(content.len() + key.len() + value.len() + 2);
    let trailing_newline = content.ends_with('\n');

    for line in content.lines() {
        let trimmed = line.trim_start();
        if !found && !trimmed.starts_with('#') && !trimmed.starts_with('!') {
            let candidate = trimmed
                .split_once('=')
                .or_else(|| trimmed.split_once(':'))
                .map(|(k, _)| k.trim());
            if candidate == Some(key) {
                output.push_str(&format!("{key}={value}"));
                output.push('\n');
                found = true;
                continue;
            }
        }
        output.push_str(line);
        output.push('\n');
    }

    if !found {
        output.push_str(&format!("{key}={value}\n"));
    }
    if !trailing_newline && output.ends_with('\n') {
        output.pop();
    }
    Ok(output)
}

pub fn set_json(content: &str, path: &str, value: &str) -> Result<String, String> {
    let mut root: Value =
        serde_json::from_str(content).map_err(|e| format!("invalid JSON: {e}"))?;
    let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("empty JSON path".into());
    }
    let parsed = if value.eq_ignore_ascii_case("true") {
        Value::Bool(true)
    } else if value.eq_ignore_ascii_case("false") {
        Value::Bool(false)
    } else if let Ok(number) = value.parse::<i64>() {
        Value::Number(number.into())
    } else {
        Value::String(value.to_string())
    };
    set_json_path(&mut root, &parts, parsed)?;
    serde_json::to_string_pretty(&root).map_err(|e| e.to_string())
}

fn set_json_path(root: &mut Value, parts: &[&str], value: Value) -> Result<(), String> {
    let mut current = root;
    for (index, part) in parts.iter().enumerate() {
        if index == parts.len() - 1 {
            match current {
                Value::Object(map) => {
                    map.insert((*part).to_string(), value);
                    return Ok(());
                }
                _ => return Err(format!("path segment {part} is not an object")),
            }
        }
        if !current.is_object() {
            *current = Value::Object(serde_json::Map::new());
        }
        current = current
            .as_object_mut()
            .expect("object")
            .entry((*part).to_string())
            .or_insert(Value::Object(serde_json::Map::new()));
    }
    Ok(())
}

pub fn set_yaml(content: &str, path: &str, value: &str) -> Result<String, String> {
    let mut root: serde_yaml::Value =
        serde_yaml::from_str(content).map_err(|e| format!("invalid YAML: {e}"))?;
    if root.is_null() {
        root = serde_yaml::Value::Mapping(Default::default());
    }
    let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("empty YAML path".into());
    }
    let parsed = parse_scalar(value);
    set_yaml_path(&mut root, &parts, parsed)?;
    serde_yaml::to_string(&root).map_err(|e| e.to_string())
}

fn parse_scalar(value: &str) -> serde_yaml::Value {
    if value.eq_ignore_ascii_case("true") {
        serde_yaml::Value::Bool(true)
    } else if value.eq_ignore_ascii_case("false") {
        serde_yaml::Value::Bool(false)
    } else if let Ok(number) = value.parse::<i64>() {
        serde_yaml::Value::Number(number.into())
    } else {
        serde_yaml::Value::String(value.to_string())
    }
}

fn set_yaml_path(
    root: &mut serde_yaml::Value,
    parts: &[&str],
    value: serde_yaml::Value,
) -> Result<(), String> {
    if !root.is_mapping() {
        *root = serde_yaml::Value::Mapping(Default::default());
    }
    let mut current = root;
    for (index, part) in parts.iter().enumerate() {
        if index == parts.len() - 1 {
            let mapping = current.as_mapping_mut().ok_or("parent is not a mapping")?;
            mapping.insert(serde_yaml::Value::String((*part).to_string()), value);
            return Ok(());
        }
        let mapping = current.as_mapping_mut().ok_or("parent is not a mapping")?;
        let key = serde_yaml::Value::String((*part).to_string());
        if !mapping.contains_key(&key) {
            mapping.insert(key.clone(), serde_yaml::Value::Mapping(Default::default()));
        }
        current = mapping.get_mut(&key).expect("inserted key");
    }
    Ok(())
}

/// Rewrite the text of an XML element path (dot separated) without touching
/// comments, attributes or the rest of the document.
pub fn set_xml(content: &str, path: &str, value: &str) -> Result<String, String> {
    use quick_xml::events::{BytesText, Event};
    use quick_xml::{Reader, Writer};

    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Vec::new());
    let mut stack: Vec<String> = Vec::new();
    let mut replaced = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                stack.push(String::from_utf8_lossy(event.local_name().as_ref()).to_string());
                writer
                    .write_event(Event::Start(event))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Empty(event)) => {
                writer
                    .write_event(Event::Empty(event))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::End(event)) => {
                stack.pop();
                writer
                    .write_event(Event::End(event))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Text(text)) => {
                let current = stack.join(".");
                if current == path
                    || (!paths_differ(path) && stack.last().map(String::as_str) == Some(path))
                {
                    writer
                        .write_event(Event::Text(BytesText::new(value)))
                        .map_err(|e| e.to_string())?;
                    replaced = true;
                } else {
                    writer
                        .write_event(Event::Text(text))
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok(Event::CData(data)) => {
                writer
                    .write_event(Event::CData(data))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Decl(decl)) => {
                writer
                    .write_event(Event::Decl(decl))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Comment(comment)) => {
                writer
                    .write_event(Event::Comment(comment))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::PI(pi)) => {
                writer
                    .write_event(Event::PI(pi))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::DocType(dt)) => {
                writer
                    .write_event(Event::DocType(dt))
                    .map_err(|e| e.to_string())?;
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("invalid XML: {err}")),
        }
    }

    if !replaced {
        return Ok(content.to_string());
    }
    String::from_utf8(writer.into_inner()).map_err(|e| e.to_string())
}

fn paths_differ(path: &str) -> bool {
    path.contains('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("SERVER_PORT".to_string(), "25565".to_string()),
            ("MOTD".to_string(), "Blooming".to_string()),
            ("NUMBER".to_string(), "7".to_string()),
        ])
    }

    #[test]
    fn renders_placeholders() {
        assert_eq!(
            render(
                "java -jar {{ SERVER_JARFILE }} --port {{SERVER_PORT}}",
                &env()
            ),
            "java -jar {{ SERVER_JARFILE }} --port 25565"
        );
    }

    #[test]
    fn renders_server_build_placeholders() {
        let config = ServerConfig {
            uuid: "00000000-0000-0000-0000-000000000000".into(),
            uuid_short: "deadbeef".into(),
            name: "Test".into(),
            suspended: false,
            image: "image".into(),
            startup: "run".into(),
            environment: BTreeMap::from([("WORLD".to_string(), "earth".to_string())]),
            limits: crate::state::Limits {
                memory_mb: 2048,
                disk_mb: 4096,
                cpu_percent: 150,
                ..Default::default()
            },
            allocations: vec![crate::state::AllocationSpec {
                ip: "10.0.0.5".into(),
                port: 25565,
            }],
            backup_limit: 3,
            egg: Default::default(),
        };
        assert_eq!(
            render_build(
                "{{server.build.default.ip}}:{{ server.build.default.port }} mem={{server.build.memory}} cpu={{server.build.cpu}} world={{server.build.env.WORLD}}",
                &config
            ),
            "10.0.0.5:25565 mem=2048 cpu=150 world=earth"
        );
    }

    #[test]
    fn properties_update_and_append() {
        let input = "# comment\nserver-port=25565\nmotd=old\n";
        let out = set_properties(input, "motd", "Blooming").unwrap();
        assert!(out.contains("motd=Blooming"));
        assert!(out.contains("# comment"));
        let out = set_properties(&out, "online-mode", "false").unwrap();
        assert!(out.contains("online-mode=false"));
    }

    #[test]
    fn json_sets_nested_path() {
        let input = r#"{"server":{"port":25565,"motd":"old"}}"#;
        let out = set_json(input, "server.motd", "Blooming").unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["server"]["motd"], "Blooming");
        assert_eq!(parsed["server"]["port"], 25565);
    }

    #[test]
    fn yaml_sets_nested_path() {
        let input = "server:\n  port: 25565\n";
        let out = set_yaml(input, "server.motd", "Blooming").unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&out).unwrap();
        assert_eq!(parsed["server"]["motd"].as_str(), Some("Blooming"));
        assert_eq!(parsed["server"]["port"].as_i64(), Some(25565));
    }

    #[test]
    fn xml_sets_element_text() {
        let input = r#"<server><port>25565</port><motd>old</motd></server>"#;
        let out = set_xml(input, "server.motd", "Blooming & Friends").unwrap();
        assert!(out.contains("<motd>Blooming &amp; Friends</motd>"));
        assert!(out.contains("<port>25565</port>"));
    }

    #[test]
    fn properties_ignore_comments() {
        let out = set_properties("#motd=no\n", "motd", "yes").unwrap();
        assert!(out.starts_with("#motd=no"));
        assert!(out.contains("\nmotd=yes") || out.contains("motd=yes\n"));
    }
}
