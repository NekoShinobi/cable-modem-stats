# Cable Modem Stats

A Rust service that polls Arris S33, Arris SB8200, and Comcast XB8 cable modems and writes channel statistics to InfluxDB 2.x.

Configuration is environment-first using uppercase variable names. The app loads defaults, then an optional `.env` file, then real environment variables. Shell or Docker Compose environment values override `.env`.

## Docker

The published-image compose example reads values from your shell environment or a local `.env` file:

```bash
cp .env.example .env
# edit .env
docker compose -f compose.yml up -d
```

For local development, build the image from this checkout:

```bash
docker compose -f compose.dev.yml up --build
```

Both compose files use `network_mode: host` so the container can reach modem management addresses and host-local InfluxDB endpoints such as `http://localhost:8086`.

The container runs `/app/cable-modem-stats` directly. Compose passes the values from `.env` into the container environment.

## Local Run

```bash
cp .env.example .env
# edit .env
cargo run
```

Use `--debug` or set `ENABLE_DEBUG=true` for debug logging. Use `--env-file <path>` to load a file other than `.env`.

## Modem Setup

Set `MODEM_MODEL` to one of:

| Model | Value | Notes |
| --- | --- | --- |
| Arris S33 | `s33` | Default. Requires modem authentication. |
| Arris SB8200 | `sb8200` | Set `MODEM_SSL=true` if the modem uses HTTPS. Set `MODEM_AUTH_REQUIRED=true` when firmware requires login. |
| Comcast XB8 | `xb8` | Requires modem authentication. |

For SB8200 firmware using the newer login flow, set `MODEM_NEW_AUTH=true`.

## Configuration

| Option | Default | Notes |
| --- | --- | --- |
| `ENABLE_DEBUG` | `False` | Enables debug logging. |
| `DESTINATION` | `influxdb` | Only `influxdb` is supported. |
| `SLEEP_INTERVAL` | `120` | Seconds between polling attempts. |
| `MODEM_IP` | `192.168.100.1` | Modem management IP address. |
| `MODEM_VERIFY_SSL` | `False` | Verify modem TLS certificates. |
| `MODEM_USERNAME` | `admin` | Modem username. |
| `MODEM_PASSWORD` | `None` | Modem password. |
| `MODEM_MODEL` | `s33` | `s33`, `sb8200`, or `xb8`. |
| `EXIT_ON_AUTH_ERROR` | `True` | Exit after authentication errors. |
| `EXIT_ON_HTML_ERROR` | `True` | Exit after modem fetch errors. |
| `CLEAR_AUTH_TOKEN_ON_HTML_ERROR` | `True` | Drop cached modem credentials after fetch errors. |
| `SLEEP_BEFORE_EXIT` | `True` | Sleep one interval before exiting on configured fatal errors. |
| `REQUEST_TIMEOUT` | `30` | HTTP timeout in seconds. |
| `MODEM_SSL` | `False` | SB8200-only HTTPS toggle. |
| `MODEM_AUTH_REQUIRED` | `False` | SB8200-only authentication toggle. |
| `MODEM_NEW_AUTH` | `False` | SB8200-only newer authentication flow. |
| `INFLUX_URL` | `http://localhost:8086` | InfluxDB base URL. |
| `INFLUX_BUCKET` | `cable_modem_stats` | InfluxDB bucket. |
| `INFLUX_ORG` | `None` | InfluxDB organization. |
| `INFLUX_TOKEN` | `None` | InfluxDB API token. |
| `INFLUX_VERIFY_SSL` | `True` | Verify InfluxDB TLS certificates. |
| `PROMETHEUS_ENABLED` | `True` | Enable the Prometheus `/metrics` endpoint. |
| `PROMETHEUS_BIND` | `0.0.0.0` | Address for the Prometheus endpoint. |
| `PROMETHEUS_PORT` | `9090` | Port for the Prometheus endpoint. |

Boolean values intentionally accept only `true` or `false`, case-insensitive, matching the old application behavior.

## Prometheus

The service exposes the last successful modem scrape as Prometheus text at `/metrics`. By default it listens on `0.0.0.0:9090`; set `PROMETHEUS_ENABLED=false` to disable the endpoint.

The endpoint returns `cable_modem_last_scrape_success 0` until the first successful modem scrape completes. Channel metrics use `channel_id` plus `modulation` or `channel_type` labels.

## InfluxDB Schema

The writer uses InfluxDB 2.x line protocol and preserves the previous measurements:

| Measurement | Tags | Fields |
| --- | --- | --- |
| `downstream_statistics` | `channel_id`, `modulation` | `frequency`, `power`, `snr`, `corrected`, `uncorrectables`, optional `unerrored` |
| `upstream_statistics` | `channel_id`, `channel_type` | `frequency`, `power`, `width` |

## Development

Common workflows are available through `just`:

```bash
just check
just run
just compose-config
just compose-dev
```

Equivalent raw Cargo commands:

```bash
cargo fmt
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```
