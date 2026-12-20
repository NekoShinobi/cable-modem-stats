use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use log::{debug, info};
use reqwest::blocking::Client;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};

use crate::config::Config;
use crate::modems::Stats;

pub fn write_stats(stats: &Stats, config: &Config) -> Result<()> {
    info!("Sending stats to InfluxDB ({})", config.influx_url);

    let body = line_protocol(stats, timestamp_nanos()?)?;
    debug!("Influx line protocol:\n{body}");

    let url = format!("{}/api/v2/write", config.influx_url.trim_end_matches('/'));
    Client::builder()
        .timeout(std::time::Duration::from_secs(config.request_timeout))
        .tls_danger_accept_invalid_certs(!config.influx_verify_ssl)
        .build()?
        .post(url)
        .query(&[
            ("org", config.influx_org.as_deref().unwrap_or_default()),
            ("bucket", config.influx_bucket.as_str()),
            ("precision", "ns"),
        ])
        .header(
            AUTHORIZATION,
            format!(
                "Token {}",
                config.influx_token.as_deref().unwrap_or_default()
            ),
        )
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(body)
        .send()?
        .error_for_status()?;

    info!("Successfully wrote data to InfluxDB");
    Ok(())
}

pub fn line_protocol(stats: &Stats, timestamp: u128) -> Result<String> {
    let mut lines = Vec::new();

    for channel in &stats.downstream {
        let mut fields = vec![
            int_field("frequency", &channel.frequency)?,
            float_field("power", &channel.power)?,
            float_field("snr", &channel.snr)?,
            int_field("corrected", &channel.corrected)?,
            int_field("uncorrectables", &channel.uncorrectables)?,
        ];
        if let Some(unerrored) = &channel.unerrored {
            fields.push(int_field("unerrored", unerrored)?);
        }

        lines.push(format!(
            "downstream_statistics,channel_id={},modulation={} {} {}",
            escape_tag_value(&channel.channel_id),
            escape_tag_value(&channel.modulation),
            fields.join(","),
            timestamp
        ));
    }

    for channel in &stats.upstream {
        lines.push(format!(
            "upstream_statistics,channel_id={},channel_type={} {},{},{} {}",
            escape_tag_value(&channel.channel_id),
            escape_tag_value(&channel.channel_type),
            int_field("frequency", &channel.frequency)?,
            float_field("power", &channel.power)?,
            int_field("width", &channel.width)?,
            timestamp
        ));
    }

    Ok(lines.join("\n"))
}

fn timestamp_nanos() -> Result<u128> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX_EPOCH")?
        .as_nanos())
}

fn int_field(name: &str, value: &str) -> Result<String> {
    let number = value
        .trim()
        .parse::<f64>()
        .with_context(|| format!("field {name} should be numeric: {value}"))?;
    Ok(format!("{name}={}i", number as i64))
}

fn float_field(name: &str, value: &str) -> Result<String> {
    let number = value
        .trim()
        .parse::<f64>()
        .with_context(|| format!("field {name} should be numeric: {value}"))?;
    Ok(format!("{name}={number}"))
}

fn escape_tag_value(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(' ', "\\ ")
        .replace(',', "\\,")
        .replace('=', "\\=")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modems::{DownstreamChannel, UpstreamChannel};

    #[test]
    fn renders_influx_line_protocol_with_expected_schema() {
        let stats = Stats {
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
        };

        let body = line_protocol(&stats, 123).unwrap();

        assert!(body.contains("downstream_statistics,channel_id=1,modulation=OFDM\\ PLC"));
        assert!(body.contains("frequency=573000000i,power=1.2,snr=40"));
        assert!(body.contains("unerrored=9i 123"));
        assert!(body.contains("upstream_statistics,channel_id=3,channel_type=SC-QAM"));
    }
}
