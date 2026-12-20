use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use hmac::{Hmac, KeyInit, Mac};
use log::info;
use md5::Md5;
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, COOKIE, HeaderMap, HeaderValue};
use serde_json::{Value, json};

use crate::config::Config;
use crate::modems::{Credential, DownstreamChannel, Stats, UpstreamChannel};

type HmacMd5 = Hmac<Md5>;

pub fn get_credential(config: &Config) -> Result<Credential> {
    info!("Obtaining login session from modem");

    let client = client(config)?;
    let url = format!("https://{}/HNAP1/", config.modem_ip);
    let password = config.modem_password.clone().unwrap_or_default();
    let soap_action = "\"http://purenetworks.com/HNAP1/Login\"";
    let mut payload = json!({
        "Login": {
            "Action": "request",
            "Username": config.modem_username,
            "LoginPassword": "",
            "Captcha": "",
            "PrivateLogin": password,
        }
    });

    let response: Value = client
        .post(&url)
        .headers(hnap_headers(None, soap_action)?)
        .json(&payload)
        .send()?
        .error_for_status()?
        .json()?;

    let login_response = response
        .get("LoginResponse")
        .ok_or_else(|| anyhow!("missing LoginResponse"))?;
    let public_key = login_response
        .get("PublicKey")
        .and_then(Value::as_str)
        .context("missing PublicKey")?;
    let uid = login_response
        .get("Cookie")
        .and_then(Value::as_str)
        .context("missing Cookie")?;
    let challenge = login_response
        .get("Challenge")
        .and_then(Value::as_str)
        .context("missing Challenge")?;

    let private_key = arris_hmac(
        format!("{public_key}{password}").as_bytes(),
        challenge.as_bytes(),
    )?;
    let login_password = arris_hmac(private_key.as_bytes(), challenge.as_bytes())?;
    payload["Login"]["Action"] = json!("login");
    payload["Login"]["LoginPassword"] = json!(login_password);

    let mut headers = hnap_headers(Some(&private_key), soap_action)?;
    headers.insert(
        COOKIE,
        HeaderValue::from_str(&format!(
            "Secure; Secure; uid={uid}; PrivateKey={private_key}"
        ))?,
    );

    let response: Value = client
        .post(&url)
        .headers(headers)
        .json(&payload)
        .send()?
        .error_for_status()?
        .json()?;

    let result = response
        .get("LoginResponse")
        .and_then(|value| value.get("LoginResult"))
        .and_then(Value::as_str)
        .unwrap_or_default();

    if result != "OK" {
        bail!("got {result} login result, expected OK");
    }

    Ok(Credential::S33 {
        uid: uid.to_string(),
        private_key,
    })
}

pub fn get_json(config: &Config, credential: (&str, &str)) -> Result<Value> {
    let (uid, private_key) = credential;
    let client = client(config)?;
    let url = format!("https://{}/HNAP1/", config.modem_ip);
    let soap_action = "\"http://purenetworks.com/HNAP1/GetMultipleHNAPs\"";

    let mut headers = hnap_headers(Some(private_key), soap_action)?;
    headers.insert(
        COOKIE,
        HeaderValue::from_str(&format!(
            "Secure; Secure; uid={uid}; PrivateKey={private_key}"
        ))?,
    );

    let payload = json!({
        "GetMultipleHNAPs": {
            "GetCustomerStatusDownstreamChannelInfo": "",
            "GetCustomerStatusUpstreamChannelInfo": "",
        }
    });

    info!("Retrieving stats from {url}");

    let response: Value = client
        .post(url)
        .headers(headers)
        .json(&payload)
        .send()?
        .error_for_status()?
        .json()?;

    response
        .get("GetMultipleHNAPsResponse")
        .cloned()
        .context("missing GetMultipleHNAPsResponse")
}

pub fn parse_json(json: &Value) -> Result<Stats> {
    info!("Parsing JSON for modem model s33");

    let downstream_raw = json
        .pointer("/GetCustomerStatusDownstreamChannelInfoResponse/CustomerConnDownstreamChannel")
        .and_then(Value::as_str)
        .context("missing downstream channel data")?;
    let upstream_raw = json
        .pointer("/GetCustomerStatusUpstreamChannelInfoResponse/CustomerConnUpstreamChannel")
        .and_then(Value::as_str)
        .context("missing upstream channel data")?;

    let mut downstream = Vec::new();
    for channel in downstream_raw
        .split("|+|")
        .filter(|value| !value.is_empty())
    {
        let fields: Vec<_> = channel.split('^').collect();
        if fields.len() < 9 {
            bail!("invalid downstream S33 channel: {channel}");
        }

        downstream.push(DownstreamChannel {
            channel_id: fields[3].to_string(),
            modulation: fields[2].to_string(),
            frequency: fields[4].to_string(),
            power: fields[5].to_string(),
            snr: fields[6].to_string(),
            corrected: fields[7].to_string(),
            uncorrectables: fields[8].to_string(),
            unerrored: None,
        });
    }

    let mut upstream = Vec::new();
    for channel in upstream_raw.split("|+|").filter(|value| !value.is_empty()) {
        let fields: Vec<_> = channel.split('^').collect();
        if fields.len() < 7 {
            bail!("invalid upstream S33 channel: {channel}");
        }

        upstream.push(UpstreamChannel {
            channel_id: fields[3].to_string(),
            channel_type: fields[2].to_string(),
            width: fields[4].to_string(),
            frequency: fields[5].to_string(),
            power: fields[6].to_string(),
        });
    }

    Ok(Stats {
        downstream,
        upstream,
    })
}

fn client(config: &Config) -> Result<Client> {
    Ok(Client::builder()
        .timeout(std::time::Duration::from_secs(config.request_timeout))
        .tls_danger_accept_invalid_certs(!config.modem_verify_ssl)
        .build()?)
}

fn hnap_headers(private_key: Option<&str>, soap_action: &str) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert("SOAPACTION", HeaderValue::from_str(soap_action)?);
    headers.insert(
        "HNAP_AUTH",
        HeaderValue::from_str(&hnap_auth_header(private_key, soap_action)?)?,
    );
    Ok(headers)
}

pub fn arris_hmac(key: &[u8], msg: &[u8]) -> Result<String> {
    let mut mac = HmacMd5::new_from_slice(key)?;
    mac.update(msg);
    use std::fmt::Write;
    let mut hex = String::with_capacity(32);
    for byte in mac.finalize().into_bytes() {
        write!(hex, "{byte:02X}")?;
    }
    Ok(hex)
}

pub fn hnap_auth_header(private_key: Option<&str>, soap_action: &str) -> Result<String> {
    let millis = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() % 2_000_000_000_000;
    hnap_auth_header_at(private_key, soap_action, millis)
}

fn hnap_auth_header_at(
    private_key: Option<&str>,
    soap_action: &str,
    millis: u128,
) -> Result<String> {
    let key = private_key.unwrap_or("withoutloginkey");
    let auth = arris_hmac(key.as_bytes(), format!("{millis}{soap_action}").as_bytes())?;
    Ok(format!("{auth} {millis}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arris_hmac_is_uppercase_md5_hmac() {
        assert_eq!(
            arris_hmac(b"key", b"message").unwrap(),
            "4E4748E62B463521F6775FBF921234B5"
        );
    }

    #[test]
    fn hnap_auth_uses_without_login_key_fallback() {
        assert_eq!(
            hnap_auth_header_at(None, "\"soap\"", 123).unwrap(),
            "98648A7D1AB0485936CE47C47E0BC597 123"
        );
    }

    #[test]
    fn parses_s33_json_channels() {
        let input = json!({
            "GetCustomerStatusDownstreamChannelInfoResponse": {
                "CustomerConnDownstreamChannel": "1^Locked^QAM256^10^573000000^1.2^40.0^7^8^x"
            },
            "GetCustomerStatusUpstreamChannelInfoResponse": {
                "CustomerConnUpstreamChannel": "1^Locked^SC-QAM^3^6400000^35600000^42.5^x"
            }
        });

        let stats = parse_json(&input).unwrap();

        assert_eq!(stats.downstream[0].channel_id, "10");
        assert_eq!(stats.downstream[0].corrected, "7");
        assert_eq!(stats.upstream[0].channel_type, "SC-QAM");
        assert_eq!(stats.upstream[0].width, "6400000");
    }
}
