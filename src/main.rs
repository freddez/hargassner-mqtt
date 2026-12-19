//! Publishes the values broadcast by a Hargassner Neo-HV boiler to MQTT.

mod config;
mod frame;

use std::io::{BufRead, BufReader};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::{debug, info, warn};
use rumqttc::{Client, Connection, Event, MqttOptions, Packet, QoS};

use config::{Boiler, Config, Mqtt, PublishIntervals};
use frame::Field;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The boiler sends a frame every second: a longer silence means a dead link.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_secs(10);

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let config = Config::load(&config_path()?)?;
    let fields = frame::select_fields(&config.boiler.entries)?;

    let (client, connection) = mqtt_client(&config.mqtt, fields.len());
    thread::spawn(move || run_mqtt(connection));

    let mut publisher = Publisher::new(client, &config.mqtt, fields);
    loop {
        if let Err(error) = read_boiler(&config.boiler, &mut publisher) {
            warn!("boiler: {error:#}, retrying in {}s", RETRY_DELAY.as_secs());
        }
        thread::sleep(RETRY_DELAY);
    }
}

/// The only supported argument is an optional configuration file path.
fn config_path() -> Result<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, _) => config::default_path(),
        (Some(path), None) if !path.to_string_lossy().starts_with('-') => Ok(path.into()),
        _ => bail!("usage: hargassner-mqtt [CONFIG_FILE]"),
    }
}

fn mqtt_client(config: &Mqtt, field_count: usize) -> (Client, Connection) {
    let mut options = MqttOptions::new("hargassner-mqtt", &config.host, config.port);
    options.set_keep_alive(Duration::from_secs(30));
    if let Some(username) = &config.username {
        options.set_credentials(username, config.password.as_deref().unwrap_or_default());
    }
    // Room for two full frames.
    Client::new(options, field_count * 2)
}

/// Drives the MQTT connection. rumqttc reconnects when polled after an error.
fn run_mqtt(mut connection: Connection) {
    for event in connection.iter() {
        match event {
            Ok(Event::Incoming(Packet::ConnAck(_))) => info!("mqtt: connected"),
            Ok(_) => {}
            Err(error) => {
                warn!("mqtt: {error}, retrying in {}s", RETRY_DELAY.as_secs());
                thread::sleep(RETRY_DELAY);
            }
        }
    }
}

/// Publishes incoming frames until the connection fails.
fn read_boiler(config: &Boiler, publisher: &mut Publisher) -> Result<()> {
    let stream = connect(&config.host, config.port)
        .with_context(|| format!("cannot connect to {}:{}", config.host, config.port))?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    info!("boiler: connected to {}:{}", config.host, config.port);

    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        reader.read_until(b'\n', &mut line).context("read failed")?;
        if line.last() != Some(&b'\n') {
            bail!("connection closed");
        }
        let text = String::from_utf8_lossy(&line);
        match frame::parse(&text) {
            Some(values) => publisher.publish(&values),
            None => debug!("boiler: ignored line: {}", text.trim_end()),
        }
    }
}

fn connect(host: &str, port: u16) -> Result<TcpStream> {
    let mut last_error = None;
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.context("host has no address")?.into())
}

struct Publisher {
    client: Client,
    intervals: PublishIntervals,
    retain: bool,
    entries: Vec<Entry>,
}

struct Entry {
    index: usize,
    topic: String,
    last: Option<(String, Instant)>,
    missing: bool,
}

impl Publisher {
    fn new(client: Client, config: &Mqtt, fields: Vec<Field>) -> Self {
        let entries = fields
            .into_iter()
            .map(|field| Entry {
                index: field.index,
                topic: format!("{}/{}", config.topic_prefix, field.slug),
                last: None,
                missing: false,
            })
            .collect();
        Self {
            client,
            intervals: config.publish_intervals(),
            retain: config.retain,
            entries,
        }
    }

    /// Publishes the values that changed or are due for a refresh.
    fn publish(&mut self, values: &[&str]) {
        let now = Instant::now();
        for entry in &mut self.entries {
            let Some(&value) = values.get(entry.index) else {
                if !entry.missing {
                    warn!("{}: no value at index {}", entry.topic, entry.index);
                    entry.missing = true;
                }
                continue;
            };
            entry.missing = false;
            if !entry.is_due(value, now, self.intervals) {
                continue;
            }
            // Never block on the broker: an unsent value is retried with the next frame.
            match self
                .client
                .try_publish(&entry.topic, QoS::AtMostOnce, self.retain, value)
            {
                Ok(()) => {
                    debug!("{} = {value}", entry.topic);
                    entry.last = Some((value.to_owned(), now));
                }
                Err(error) => debug!("{}: not published: {error}", entry.topic),
            }
        }
    }
}

impl Entry {
    fn is_due(&self, value: &str, now: Instant, intervals: PublishIntervals) -> bool {
        self.last.as_ref().is_none_or(|(last, published_at)| {
            let interval = if last == value {
                intervals.unchanged
            } else {
                intervals.changed
            };
            now.duration_since(*published_at) >= interval
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honours_publish_intervals() {
        let intervals = PublishIntervals {
            unchanged: Duration::from_secs(60),
            changed: Duration::from_secs(3),
        };
        let start = Instant::now();
        let mut entry = Entry {
            index: 0,
            topic: String::new(),
            last: None,
            missing: false,
        };
        assert!(entry.is_due("31.0", start, intervals));

        entry.last = Some(("31.0".to_owned(), start));
        let due = |value, secs| entry.is_due(value, start + Duration::from_secs(secs), intervals);
        assert!(!due("30.0", 2));
        assert!(due("30.0", 3));
        assert!(!due("31.0", 59));
        assert!(due("31.0", 60));
    }
}
