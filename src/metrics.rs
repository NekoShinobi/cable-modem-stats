use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use log::{error, info};

use crate::config::Config;
use crate::modems::Stats;

#[derive(Debug, Clone)]
pub struct LastStats {
    pub stats: Stats,
    pub scraped_at_seconds: u64,
}

impl LastStats {
    pub fn now(stats: Stats) -> Result<Self> {
        Ok(Self {
            stats,
            scraped_at_seconds: unix_seconds()?,
        })
    }
}

pub fn start_server(cache: Arc<RwLock<Option<LastStats>>>, config: &Config) -> Result<()> {
    let address = format!("{}:{}", config.prometheus_bind, config.prometheus_port);
    let listener = TcpListener::bind(&address)
        .with_context(|| format!("failed to bind Prometheus metrics endpoint on {address}"))?;

    info!("Prometheus metrics endpoint listening on http://{address}/metrics");

    thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let cache = Arc::clone(&cache);
                    thread::spawn(move || {
                        if let Err(err) = handle_connection(stream, &cache) {
                            error!("failed to handle Prometheus metrics request: {err}");
                        }
                    });
                }
                Err(err) => error!("failed to accept Prometheus metrics connection: {err}"),
            }
        }
    });

    Ok(())
}

fn handle_connection(mut stream: TcpStream, cache: &Arc<RwLock<Option<LastStats>>>) -> Result<()> {
    let mut buffer = [0_u8; 1024];
    let bytes_read = stream.read(&mut buffer)?;
    let request = String::from_utf8_lossy(&buffer[..bytes_read]);
    let request_line = request.lines().next().unwrap_or_default();

    if !request_line.starts_with("GET /metrics ") {
        write_response(
            &mut stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            "not found\n",
        )?;
        return Ok(());
    }

    let snapshot = cache.read().expect("last stats lock poisoned").clone();
    let body = render_metrics(snapshot.as_ref());
    write_response(
        &mut stream,
        "200 OK",
        "text/plain; version=0.0.4; charset=utf-8",
        &body,
    )?;

    Ok(())
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()?;
    Ok(())
}

pub fn render_metrics(last_stats: Option<&LastStats>) -> String {
    let mut output = String::new();

    metric_help(
        &mut output,
        "cable_modem_last_scrape_success",
        "Whether at least one modem scrape has completed successfully.",
        "gauge",
    );
    output.push_str(&format!(
        "cable_modem_last_scrape_success {}\n",
        u8::from(last_stats.is_some())
    ));

    metric_help(
        &mut output,
        "cable_modem_last_scrape_timestamp_seconds",
        "Unix timestamp of the last successful modem scrape.",
        "gauge",
    );

    let Some(last_stats) = last_stats else {
        output.push_str("cable_modem_last_scrape_timestamp_seconds 0\n");
        return output;
    };

    output.push_str(&format!(
        "cable_modem_last_scrape_timestamp_seconds {}\n",
        last_stats.scraped_at_seconds
    ));

    render_downstream(&mut output, &last_stats.stats);
    render_upstream(&mut output, &last_stats.stats);

    output
}

fn render_downstream(output: &mut String, stats: &Stats) {
    metric_help(
        output,
        "cable_modem_downstream_frequency_hz",
        "Downstream channel frequency in Hz.",
        "gauge",
    );
    for channel in &stats.downstream {
        output.push_str(&format!(
            "cable_modem_downstream_frequency_hz{{channel_id=\"{}\",modulation=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.modulation),
            metric_number(&channel.frequency)
        ));
    }

    metric_help(
        output,
        "cable_modem_downstream_power_dbmv",
        "Downstream channel power in dBmV.",
        "gauge",
    );
    for channel in &stats.downstream {
        output.push_str(&format!(
            "cable_modem_downstream_power_dbmv{{channel_id=\"{}\",modulation=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.modulation),
            metric_number(&channel.power)
        ));
    }

    metric_help(
        output,
        "cable_modem_downstream_snr_db",
        "Downstream channel signal-to-noise ratio in dB.",
        "gauge",
    );
    for channel in &stats.downstream {
        output.push_str(&format!(
            "cable_modem_downstream_snr_db{{channel_id=\"{}\",modulation=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.modulation),
            metric_number(&channel.snr)
        ));
    }

    metric_help(
        output,
        "cable_modem_downstream_corrected_total",
        "Downstream corrected codewords reported by the modem.",
        "counter",
    );
    for channel in &stats.downstream {
        output.push_str(&format!(
            "cable_modem_downstream_corrected_total{{channel_id=\"{}\",modulation=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.modulation),
            metric_number(&channel.corrected)
        ));
    }

    metric_help(
        output,
        "cable_modem_downstream_uncorrectables_total",
        "Downstream uncorrectable codewords reported by the modem.",
        "counter",
    );
    for channel in &stats.downstream {
        output.push_str(&format!(
            "cable_modem_downstream_uncorrectables_total{{channel_id=\"{}\",modulation=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.modulation),
            metric_number(&channel.uncorrectables)
        ));
    }

    if stats
        .downstream
        .iter()
        .any(|channel| channel.unerrored.is_some())
    {
        metric_help(
            output,
            "cable_modem_downstream_unerrored_total",
            "Downstream unerrored codewords reported by the modem.",
            "counter",
        );
        for channel in &stats.downstream {
            if let Some(unerrored) = &channel.unerrored {
                output.push_str(&format!(
                    "cable_modem_downstream_unerrored_total{{channel_id=\"{}\",modulation=\"{}\"}} {}\n",
                    escape_label(&channel.channel_id),
                    escape_label(&channel.modulation),
                    metric_number(unerrored)
                ));
            }
        }
    }
}

fn render_upstream(output: &mut String, stats: &Stats) {
    metric_help(
        output,
        "cable_modem_upstream_frequency_hz",
        "Upstream channel frequency in Hz.",
        "gauge",
    );
    for channel in &stats.upstream {
        output.push_str(&format!(
            "cable_modem_upstream_frequency_hz{{channel_id=\"{}\",channel_type=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.channel_type),
            metric_number(&channel.frequency)
        ));
    }

    metric_help(
        output,
        "cable_modem_upstream_power_dbmv",
        "Upstream channel power in dBmV.",
        "gauge",
    );
    for channel in &stats.upstream {
        output.push_str(&format!(
            "cable_modem_upstream_power_dbmv{{channel_id=\"{}\",channel_type=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.channel_type),
            metric_number(&channel.power)
        ));
    }

    metric_help(
        output,
        "cable_modem_upstream_width_hz",
        "Upstream channel width or symbol rate as reported by the modem.",
        "gauge",
    );
    for channel in &stats.upstream {
        output.push_str(&format!(
            "cable_modem_upstream_width_hz{{channel_id=\"{}\",channel_type=\"{}\"}} {}\n",
            escape_label(&channel.channel_id),
            escape_label(&channel.channel_type),
            metric_number(&channel.width)
        ));
    }
}

fn metric_help(output: &mut String, name: &str, help: &str, metric_type: &str) {
    output.push_str(&format!("# HELP {name} {help}\n"));
    output.push_str(&format!("# TYPE {name} {metric_type}\n"));
}

fn metric_number(value: &str) -> String {
    value
        .trim()
        .parse::<f64>()
        .map(|number| number.to_string())
        .unwrap_or_else(|_| "NaN".to_string())
}

fn escape_label(value: &str) -> String {
    value
        .replace('\\', r"\\")
        .replace('\n', r"\n")
        .replace('"', r#"\""#)
}

fn unix_seconds() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX_EPOCH")?
        .as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modems::{DownstreamChannel, UpstreamChannel};

    fn sample_stats() -> Stats {
        Stats {
            downstream: vec![DownstreamChannel {
                channel_id: "1".to_string(),
                modulation: "OFDM PLC".to_string(),
                frequency: "573000000".to_string(),
                power: "1.2".to_string(),
                snr: "40.0".to_string(),
                corrected: "7".to_string(),
                uncorrectables: "8".to_string(),
                unerrored: Some("9".to_string()),
            }],
            upstream: vec![UpstreamChannel {
                channel_id: "3".to_string(),
                channel_type: "SC-QAM".to_string(),
                frequency: "35600000".to_string(),
                width: "6400000".to_string(),
                power: "42.5".to_string(),
            }],
        }
    }

    #[test]
    fn renders_no_scrape_metrics_before_stats_are_available() {
        let output = render_metrics(None);

        assert!(output.contains("cable_modem_last_scrape_success 0"));
        assert!(output.contains("cable_modem_last_scrape_timestamp_seconds 0"));
        assert!(!output.contains("cable_modem_downstream_frequency_hz{"));
    }

    #[test]
    fn renders_last_stats_as_prometheus_text() {
        let last_stats = LastStats {
            stats: sample_stats(),
            scraped_at_seconds: 123,
        };

        let output = render_metrics(Some(&last_stats));

        assert!(output.contains("cable_modem_last_scrape_success 1"));
        assert!(output.contains("cable_modem_last_scrape_timestamp_seconds 123"));
        assert!(output.contains(
            "cable_modem_downstream_frequency_hz{channel_id=\"1\",modulation=\"OFDM PLC\"} 573000000"
        ));
        assert!(output.contains(
            "cable_modem_downstream_unerrored_total{channel_id=\"1\",modulation=\"OFDM PLC\"} 9"
        ));
        assert!(output.contains(
            "cable_modem_upstream_power_dbmv{channel_id=\"3\",channel_type=\"SC-QAM\"} 42.5"
        ));
    }

    #[test]
    fn escapes_prometheus_label_values() {
        assert_eq!(escape_label("a\\b\"c\nd"), r#"a\\b\"c\nd"#);
    }
}
