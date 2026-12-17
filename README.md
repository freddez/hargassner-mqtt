# hargassner-mqtt

Daemon that reads the frames broadcast by a Hargassner Neo-HV boiler on its
telnet port and publishes selected values to MQTT. It only listens: nothing is
ever sent to the boiler.

## Configuration

`~/.config/hargassner-mqtt/config.toml`, or the path given as argument:

```toml
[boiler]
host = "192.168.1.23"
# port = 23
entries = ["buffer_charge", "outdoor_temp"]

[mqtt]
host = "broker.local"
# port = 1883
# username = "user"
# password = "secret"
# topic_prefix = "hargassner"
# min_publish_interval = 60
# max_publish_interval = 3
```

`entries` lists slugs defined in [neo-hv.json](neo-hv.json), which is embedded
at build time: rebuild after editing it.

Each value is published as plain text to `<topic_prefix>/<slug>`, for example
`hargassner/buffer_charge`. Messages are not retained.

A value is published when it changes. Two settings, in seconds, bound the rate:

- `max_publish_interval` sets the fastest rate: a value that keeps changing is
  published at most once per interval (0 to publish every change).
- `min_publish_interval` sets the slowest rate: a value that does not change is
  still published once per interval.

## Installation

```sh
cargo install --path .
mkdir -p ~/.config/systemd/user
cp hargassner-mqtt.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now hargassner-mqtt
loginctl enable-linger   # start at boot, without an open session
```

Logs: `journalctl --user -u hargassner-mqtt`. Set `RUST_LOG=debug` to log every
published value.

### Cross-compiling for a Raspberry Pi

For a 64-bit system (`dpkg --print-architecture` prints `arm64`) with glibc 2.34
or later, such as Raspberry Pi OS Bookworm. On Debian or Ubuntu:

```sh
sudo apt install gcc-aarch64-linux-gnu
rustup target add aarch64-unknown-linux-gnu
cargo build --release --target aarch64-unknown-linux-gnu
```

Copy `target/aarch64-unknown-linux-gnu/release/hargassner-mqtt` to
`~/.cargo/bin/` on the Pi, where the systemd unit expects it, then follow the
steps above without `cargo install`.

## License

Copyright (C) 2026 fredz

This program is free software: you can redistribute it and/or modify it under
the terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later
version. See [LICENSE](LICENSE).
