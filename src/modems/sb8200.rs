use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use log::{debug, info, warn};
use reqwest::blocking::Client;
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, HeaderValue};
use scraper::{Html, Selector};

use crate::config::Config;
use crate::modems::{
    Credential, DownstreamChannel, Stats, UpstreamChannel, has_header, text_cells,
};

pub fn get_credential(config: &Config) -> Result<Credential> {
    info!("Obtaining login session from modem");

    let url = status_url(config);
    let auth_hash = BASE64.encode(format!(
        "{}:{}",
        config.modem_username,
        config.modem_password.clone().unwrap_or_default()
    ));
    let auth_url = if config.modem_new_auth {
        format!("{url}?login_{auth_hash}")
    } else {
        format!("{url}?{auth_hash}")
    };

    debug!("auth_hash: {auth_hash}");
    debug!("auth_url: {auth_url}");

    let client = client(config)?;
    let mut request = client.get(auth_url);
    if config.modem_new_auth {
        request = request.header(AUTHORIZATION, format!("Basic {auth_hash}"));
    } else {
        request = request.basic_auth(
            &config.modem_username,
            Some(config.modem_password.clone().unwrap_or_default()),
        );
    }

    let response = request.send()?.error_for_status()?;
    let cookie = if config.modem_new_auth {
        response
            .cookies()
            .find(|cookie| cookie.name() == "sessionId")
            .map(|cookie| cookie.value().to_string())
    } else {
        None
    };
    let token = response.text()?;

    if token.contains("Password:") {
        bail!("authentication error, received login page");
    }

    Ok(Credential::Sb8200 { token, cookie })
}

pub fn get_html(config: &Config, credential: Option<(&str, Option<&str>)>) -> Result<String> {
    let init_url = status_url(config);
    let mut url = init_url.clone();
    let mut headers = HeaderMap::new();

    if config.modem_auth_required && config.modem_new_auth {
        let (token, cookie) = credential.context("missing SB8200 credential")?;
        url = format!("{init_url}?ct_{token}");
        if let Some(cookie) = cookie {
            headers.insert(
                COOKIE,
                HeaderValue::from_str(&format!("sessionId={cookie}"))?,
            );
        }
    } else if config.modem_auth_required {
        let (token, _) = credential.context("missing SB8200 credential")?;
        headers.insert(
            COOKIE,
            HeaderValue::from_str(&format!("credential={token}"))?,
        );
    }

    info!("Retrieving stats from {init_url}");

    let html = client(config)?
        .get(url)
        .headers(headers)
        .send()?
        .error_for_status()?
        .text()?;

    if html.contains("Password:") {
        if !config.modem_auth_required {
            warn!("modem_auth_required is False, but a login page was detected");
        }
        bail!("authentication error, received login page");
    }

    Ok(html)
}

pub fn parse_html(html: &str) -> Result<Stats> {
    info!("Parsing HTML for modem model sb8200");

    let html = html.replace(
        "Bonded Channels</strong></th></tr>",
        "Bonded Channels</strong></th>",
    );
    let document = Html::parse_document(&html);
    let table_selector = Selector::parse("table").unwrap();
    let row_selector = Selector::parse("tr").unwrap();
    let tables: Vec<_> = document.select(&table_selector).collect();

    let downstream_table = tables.get(1).context("missing downstream table")?;
    let upstream_table = tables.get(2).context("missing upstream table")?;

    let mut downstream = Vec::new();
    for row in downstream_table.select(&row_selector) {
        if has_header(row) {
            continue;
        }

        let cells = text_cells(row);
        if cells.len() < 8 || !cells[0].chars().all(|char| char.is_ascii_digit()) {
            continue;
        }

        downstream.push(DownstreamChannel {
            channel_id: cells[0].clone(),
            modulation: cells[2].replace("Other", "OFDM PLC").trim().to_string(),
            frequency: cells[3].replace(" Hz", "").trim().to_string(),
            power: cells[4].replace(" dBmV", "").trim().to_string(),
            snr: cells[5].replace(" dB", "").trim().to_string(),
            corrected: cells[6].clone(),
            uncorrectables: cells[7].clone(),
            unerrored: None,
        });
    }

    let mut upstream = Vec::new();
    for row in upstream_table.select(&row_selector) {
        if has_header(row) {
            continue;
        }

        let cells = text_cells(row);
        if cells.len() < 7 || !cells[1].chars().all(|char| char.is_ascii_digit()) {
            continue;
        }

        upstream.push(UpstreamChannel {
            channel_id: cells[1].clone(),
            channel_type: cells[3]
                .replace(" Upstream", "")
                .replace("OFDM", "OFDMA")
                .trim()
                .to_string(),
            frequency: cells[4].replace(" Hz", "").trim().to_string(),
            width: cells[5].replace(" Hz", "").trim().to_string(),
            power: cells[6].replace(" dBmV", "").trim().to_string(),
        });
    }

    Ok(Stats {
        downstream,
        upstream,
    })
}

fn status_url(config: &Config) -> String {
    let scheme = if config.modem_ssl { "https" } else { "http" };
    format!("{scheme}://{}/cmconnectionstatus.html", config.modem_ip)
}

fn client(config: &Config) -> Result<Client> {
    Ok(Client::builder()
        .timeout(std::time::Duration::from_secs(config.request_timeout))
        .tls_danger_accept_invalid_certs(!config.modem_verify_ssl)
        .build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sb8200_html_tables() {
        let html = r#"
            <html><body>
            <table></table>
            <table>
              <tr><th>Downstream Bonded Channels</th></tr>
              <tr><td>Channel</td><td>Lock</td><td>Mod</td><td>Freq</td><td>Power</td><td>SNR</td><td>Corr</td><td>Uncorr</td></tr>
              <tr><td>1</td><td>Locked</td><td>Other</td><td>573000000 Hz</td><td>1.2 dBmV</td><td>40.0 dB</td><td>7</td><td>8</td></tr>
            </table>
            <table>
              <tr><th>Upstream Bonded Channels</th></tr>
              <tr><td>1</td><td>3</td><td>Locked</td><td>OFDM Upstream</td><td>35600000 Hz</td><td>6400000 Hz</td><td>42.5 dBmV</td></tr>
            </table>
            </body></html>
        "#;

        let stats = parse_html(html).unwrap();

        assert_eq!(stats.downstream[0].modulation, "OFDM PLC");
        assert_eq!(stats.downstream[0].frequency, "573000000");
        assert_eq!(stats.upstream[0].channel_type, "OFDMA");
        assert_eq!(stats.upstream[0].power, "42.5");
    }
}
