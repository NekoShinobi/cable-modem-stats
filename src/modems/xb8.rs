use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use log::info;
use reqwest::blocking::Client;
use reqwest::header::{COOKIE, HeaderMap, HeaderValue};
use scraper::{Html, Selector};

use crate::config::Config;
use crate::modems::{Credential, DownstreamChannel, Stats, UpstreamChannel, text_cells};

pub fn get_credential(config: &Config) -> Result<Credential> {
    info!("Obtaining login session from modem");

    let url = format!("http://{}/check.jst", config.modem_ip);
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(config.request_timeout))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client
        .post(url)
        .form(&[
            ("username", config.modem_username.as_str()),
            (
                "password",
                config.modem_password.as_deref().unwrap_or_default(),
            ),
            ("locale", "false"),
        ])
        .send()?;

    if response.status() != reqwest::StatusCode::FOUND {
        bail!("expected XB8 login status 302, got {}", response.status());
    }

    let cookie_header = response
        .cookies()
        .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
        .collect::<Vec<_>>()
        .join("; ");

    Ok(Credential::Xb8 { cookie_header })
}

pub fn get_html(config: &Config, cookie_header: &str) -> Result<String> {
    let url = format!("http://{}/network_setup.jst", config.modem_ip);
    let mut headers = HeaderMap::new();
    headers.insert(COOKIE, HeaderValue::from_str(cookie_header)?);

    info!("Retrieving stats from {url}");

    Ok(Client::builder()
        .timeout(std::time::Duration::from_secs(config.request_timeout))
        .build()?
        .get(url)
        .headers(headers)
        .send()?
        .error_for_status()?
        .text()?)
}

pub fn parse_html(html: &str) -> Result<Stats> {
    info!("Parsing HTML for modem model xb8");

    let document = Html::parse_document(html);
    let table_selector = Selector::parse("table").unwrap();
    let tbody_row_selector = Selector::parse("tbody tr").unwrap();
    let tables: Vec<_> = document.select(&table_selector).collect();

    let downstream_rows: Vec<Vec<String>> = tables
        .first()
        .context("missing XB8 downstream table")?
        .select(&tbody_row_selector)
        .map(text_cells)
        .collect();
    let upstream_rows: Vec<Vec<String>> = tables
        .get(1)
        .context("missing XB8 upstream table")?
        .select(&tbody_row_selector)
        .map(text_cells)
        .collect();
    let codeword_rows: Vec<Vec<String>> = tables
        .get(2)
        .context("missing XB8 codeword table")?
        .select(&tbody_row_selector)
        .map(text_cells)
        .collect();

    let mut downstream = Vec::new();
    let mut downstream_index = HashMap::new();
    let downstream_channels = downstream_rows
        .first()
        .map(Vec::len)
        .context("missing XB8 downstream channel row")?;
    for index in 0..downstream_channels {
        let channel_id = value_at(&downstream_rows, 0, index)?;
        let modulation = match value_at(&downstream_rows, 5, index)?.as_str() {
            "OFDM" => "OFDM PLC".to_string(),
            "256 QAM" => "QAM256".to_string(),
            value => value.to_string(),
        };
        let frequency = value_at(&downstream_rows, 2, index)?;
        let frequency = if frequency.contains("MHz") {
            format!("{}000000", frequency.replace(" MHz", "").trim())
        } else {
            frequency
        };

        downstream_index.insert(channel_id.clone(), downstream.len());
        downstream.push(DownstreamChannel {
            channel_id,
            snr: value_at(&downstream_rows, 3, index)?
                .replace(" dB", "")
                .trim()
                .to_string(),
            power: value_at(&downstream_rows, 4, index)?
                .replace(" dBmV", "")
                .trim()
                .to_string(),
            modulation,
            frequency,
            corrected: String::new(),
            uncorrectables: String::new(),
            unerrored: None,
        });
    }

    for index in 0..codeword_rows.first().map(Vec::len).unwrap_or_default() {
        let channel_id = value_at(&codeword_rows, 0, index)?;
        let Some(channel_index) = downstream_index.get(&channel_id) else {
            continue;
        };
        let channel = &mut downstream[*channel_index];
        channel.unerrored = Some(value_at(&codeword_rows, 1, index)?);
        channel.corrected = value_at(&codeword_rows, 2, index)?;
        channel.uncorrectables = value_at(&codeword_rows, 3, index)?;
    }

    let upstream_channels = upstream_rows
        .first()
        .map(Vec::len)
        .context("missing XB8 upstream channel row")?;
    let mut upstream = Vec::new();
    for index in 0..upstream_channels {
        let channel_type = format!(
            "{}-{}",
            value_at(&upstream_rows, 5, index)?,
            value_at(&upstream_rows, 6, index)?
        );
        let channel_type = match channel_type.as_str() {
            "OFDMA-TDMA" => "OFDMA".to_string(),
            "QAM-ATDMA" => "SC-QAM".to_string(),
            value => value.to_string(),
        };

        upstream.push(UpstreamChannel {
            channel_id: value_at(&upstream_rows, 0, index)?,
            frequency: format!(
                "{}000000",
                value_at(&upstream_rows, 2, index)?
                    .replace(" MHz", "")
                    .trim()
            ),
            width: value_at(&upstream_rows, 3, index)?,
            power: value_at(&upstream_rows, 4, index)?
                .replace(" dBmV", "")
                .trim()
                .to_string(),
            channel_type,
        });
    }

    Ok(Stats {
        downstream,
        upstream,
    })
}

fn value_at(rows: &[Vec<String>], row: usize, column: usize) -> Result<String> {
    rows.get(row)
        .and_then(|row| row.get(column))
        .cloned()
        .with_context(|| format!("missing table value at row {row}, column {column}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xb8_transposed_tables_and_codewords() {
        let html = r#"
            <html><body>
            <table><tbody>
              <tr><td>1</td><td>2</td></tr>
              <tr><td>Locked</td><td>Locked</td></tr>
              <tr><td>573 MHz</td><td>579 MHz</td></tr>
              <tr><td>40.0 dB</td><td>41.0 dB</td></tr>
              <tr><td>1.2 dBmV</td><td>1.4 dBmV</td></tr>
              <tr><td>OFDM</td><td>256 QAM</td></tr>
            </tbody></table>
            <table><tbody>
              <tr><td>3</td></tr>
              <tr><td>Locked</td></tr>
              <tr><td>35.6 MHz</td></tr>
              <tr><td>5120</td></tr>
              <tr><td>42.5 dBmV</td></tr>
              <tr><td>QAM</td></tr>
              <tr><td>ATDMA</td></tr>
            </tbody></table>
            <table><tbody>
              <tr><td>2</td><td>1</td></tr>
              <tr><td>100</td><td>200</td></tr>
              <tr><td>7</td><td>8</td></tr>
              <tr><td>9</td><td>10</td></tr>
            </tbody></table>
            </body></html>
        "#;

        let stats = parse_html(html).unwrap();

        assert_eq!(stats.downstream[0].channel_id, "1");
        assert_eq!(stats.downstream[0].frequency, "573000000");
        assert_eq!(stats.downstream[0].modulation, "OFDM PLC");
        assert_eq!(stats.downstream[0].unerrored.as_deref(), Some("200"));
        assert_eq!(stats.downstream[1].modulation, "QAM256");
        assert_eq!(stats.upstream[0].channel_type, "SC-QAM");
    }
}
