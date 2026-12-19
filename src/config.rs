//! Configuration file loading.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub boiler: Boiler,
    pub mqtt: Mqtt,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boiler {
    pub host: String,
    #[serde(default = "default_boiler_port")]
    pub port: u16,
    /// Slugs, as defined in `neo-hv.json`, of the values to publish.
    pub entries: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mqtt {
    pub host: String,
    #[serde(default = "default_mqtt_port")]
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    /// Values are published to `<topic_prefix>/<slug>`.
    #[serde(default = "default_topic_prefix")]
    pub topic_prefix: String,
    /// Whether the broker keeps the last value of each topic for new subscribers.
    #[serde(default)]
    pub retain: bool,
    /// Slowest publication rate, in seconds between two messages: an unchanged
    /// value is published again after this delay.
    #[serde(default = "default_min_publish_interval")]
    pub min_publish_interval: u64,
    /// Fastest publication rate, in seconds between two messages: a changed
    /// value is held back until this delay has elapsed.
    #[serde(default = "default_max_publish_interval")]
    pub max_publish_interval: u64,
}

impl Mqtt {
    pub fn publish_intervals(&self) -> PublishIntervals {
        PublishIntervals {
            unchanged: Duration::from_secs(self.min_publish_interval),
            changed: Duration::from_secs(self.max_publish_interval),
        }
    }
}

/// Delays since the last publication of a value before publishing it again.
#[derive(Debug, Clone, Copy)]
pub struct PublishIntervals {
    pub unchanged: Duration,
    pub changed: Duration,
}

fn default_boiler_port() -> u16 {
    23
}

fn default_mqtt_port() -> u16 {
    1883
}

fn default_topic_prefix() -> String {
    "hargassner".to_owned()
}

fn default_min_publish_interval() -> u64 {
    60
}

fn default_max_publish_interval() -> u64 {
    3
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid configuration in {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        ensure!(
            config.mqtt.max_publish_interval <= config.mqtt.min_publish_interval,
            "max_publish_interval ({}s, fastest rate) must not be longer than \
             min_publish_interval ({}s, slowest rate)",
            config.mqtt.max_publish_interval,
            config.mqtt.min_publish_interval,
        );
        Ok(config)
    }
}

/// `$XDG_CONFIG_HOME/hargassner-mqtt/config.toml`, falling back to `~/.config`.
pub fn default_path() -> Result<PathBuf> {
    let base = match xdg_dir(std::env::var_os("XDG_CONFIG_HOME")) {
        Some(dir) => dir,
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(".config"),
    };
    Ok(base.join("hargassner-mqtt/config.toml"))
}

/// The XDG Base Directory Specification requires relative paths to be ignored.
/// This also covers an empty value, which must be treated as unset.
fn xdg_dir(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|dir| dir.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
        [boiler]
        host = "192.0.2.1"
        entries = ["buffer_charge"]
        [mqtt]
        host = "broker"
    "#;

    #[test]
    fn applies_defaults() {
        let config = Config::parse(MINIMAL).unwrap();
        assert_eq!(config.boiler.port, 23);
        assert_eq!(config.mqtt.port, 1883);
        assert_eq!(config.mqtt.topic_prefix, "hargassner");
        assert!(config.mqtt.username.is_none());
        assert!(!config.mqtt.retain);
        assert_eq!(config.mqtt.min_publish_interval, 60);
        assert_eq!(config.mqtt.max_publish_interval, 3);
    }

    #[test]
    fn reads_retain() {
        let config = Config::parse(&format!("{MINIMAL}\nretain = true")).unwrap();
        assert!(config.mqtt.retain);
    }

    #[test]
    fn ignores_invalid_xdg_dirs() {
        assert_eq!(xdg_dir(Some("/cfg".into())), Some("/cfg".into()));
        assert_eq!(xdg_dir(Some("cfg".into())), None);
        assert_eq!(xdg_dir(Some("".into())), None);
        assert_eq!(xdg_dir(None), None);
    }

    #[test]
    fn reads_and_checks_publish_intervals() {
        let parse = |min, max| {
            Config::parse(&format!(
                "{MINIMAL}\nmin_publish_interval = {min}\nmax_publish_interval = {max}"
            ))
        };
        let intervals = parse(120, 5).unwrap().mqtt.publish_intervals();
        assert_eq!(intervals.unchanged, Duration::from_secs(120));
        assert_eq!(intervals.changed, Duration::from_secs(5));
        assert!(parse(3, 60).is_err());
    }
}
