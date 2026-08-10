mod config;
mod influx;
mod metrics;
mod modems;

use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use log::{error, info};

use crate::config::{Args, Config};
use crate::metrics::LastStats;
use crate::modems::{Credential, Modem};

fn main() -> Result<()> {
    let args = Args::parse()?;
    let config = Config::load(args.env_file.as_deref())?;

    init_logger(args.debug || config.enable_debug);

    let modem = Modem::from_name(&config.modem_model)
        .with_context(|| format!("modem_model '{}' is not supported", config.modem_model))?;

    if config.destination != "influxdb" {
        exit_with_config(
            &format!(
                "Destination {} not supported! Aborting.",
                config.destination
            ),
            None,
            false,
        );
    }

    let last_stats = Arc::new(RwLock::new(None::<LastStats>));
    if config.prometheus_enabled {
        metrics::start_server(Arc::clone(&last_stats), &config)?;
    }

    let mut credential: Option<Credential> = None;
    let mut first = true;

    loop {
        if !first {
            info!("Sleeping for {} seconds", config.sleep_interval);
            thread::sleep(Duration::from_secs(config.sleep_interval));
        }
        first = false;

        if config.modem_auth_required || matches!(modem, Modem::S33 | Modem::Xb8) {
            while credential.is_none() {
                match modem.get_credential(&config) {
                    Ok(value) => credential = Some(value),
                    Err(err) if config.exit_on_auth_error => {
                        exit_with_config(
                            &format!(
                                "Unable to authenticate with modem: {err}. Exiting since exit_on_auth_error is True."
                            ),
                            Some(&config),
                            true,
                        );
                    }
                    Err(err) => {
                        error!(
                            "Unable to obtain valid login session: {err}. Sleeping for {}s",
                            config.sleep_interval
                        );
                        thread::sleep(Duration::from_secs(config.sleep_interval));
                    }
                }
            }
        }

        let data = match modem.fetch_data(&config, credential.as_ref()) {
            Ok(value) => value,
            Err(err) if config.exit_on_html_error => exit_with_config(
                &format!(
                    "No data obtained from modem: {err}. Exiting since exit_on_html_error is True."
                ),
                Some(&config),
                true,
            ),
            Err(err) => {
                error!("No data to parse, giving up until next interval: {err}");
                if config.clear_auth_token_on_html_error {
                    info!("clear_auth_token_on_html_error is true, clearing credential token.");
                    credential = None;
                }
                continue;
            }
        };

        let stats = match modem.parse_data(&data) {
            Ok(stats) => stats,
            Err(err) => {
                error!(
                    "Failed to parse modem data, retrying after the {}s polling backoff: {err}",
                    config.sleep_interval
                );
                if config.clear_auth_token_on_html_error {
                    info!("clear_auth_token_on_html_error is true, clearing credential token.");
                    credential = None;
                }
                continue;
            }
        };
        if stats.downstream.is_empty() && stats.upstream.is_empty() {
            error!("Failed to get any stats, giving up until next interval");
            continue;
        }

        {
            let mut cache = last_stats.write().expect("last stats lock poisoned");
            *cache = Some(LastStats::now(stats.clone())?);
        }

        if let Err(err) = influx::write_stats(&stats, &config) {
            error!("Failed to write to InfluxDB: {err}");
        }
    }
}

fn init_logger(debug: bool) {
    let default_level = if debug { "debug" } else { "info" };
    let env = env_logger::Env::default().default_filter_or(default_level);
    env_logger::Builder::from_env(env)
        .format_timestamp_secs()
        .init();
}

fn exit_with_config(message: &str, config: Option<&Config>, sleep: bool) -> ! {
    error!("{message}");
    if sleep
        && let Some(config) = config
        && config.sleep_before_exit
    {
        info!(
            "Sleeping for {} seconds before exiting since sleep_before_exit is True",
            config.sleep_interval
        );
        thread::sleep(Duration::from_secs(config.sleep_interval));
    }

    std::process::exit(1)
}
