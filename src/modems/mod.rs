pub mod s33;
pub mod sb8200;
pub mod xb8;

use anyhow::{Result, anyhow};

use crate::config::Config;

#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub downstream: Vec<DownstreamChannel>,
    pub upstream: Vec<UpstreamChannel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DownstreamChannel {
    pub channel_id: String,
    pub modulation: String,
    pub frequency: String,
    pub power: String,
    pub snr: String,
    pub corrected: String,
    pub uncorrectables: String,
    pub unerrored: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpstreamChannel {
    pub channel_id: String,
    pub channel_type: String,
    pub frequency: String,
    pub width: String,
    pub power: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    S33 {
        uid: String,
        private_key: String,
    },
    Sb8200 {
        token: String,
        cookie: Option<String>,
    },
    Xb8 {
        cookie_header: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modem {
    S33,
    Sb8200,
    Xb8,
}

#[derive(Debug, Clone)]
pub enum ModemData {
    Json(serde_json::Value),
    Html(String),
}

impl Modem {
    pub fn from_name(name: &str) -> Result<Self> {
        match name {
            "s33" => Ok(Self::S33),
            "sb8200" => Ok(Self::Sb8200),
            "xb8" => Ok(Self::Xb8),
            _ => Err(anyhow!("unsupported modem model")),
        }
    }

    pub fn get_credential(self, config: &Config) -> Result<Credential> {
        match self {
            Self::S33 => s33::get_credential(config),
            Self::Sb8200 => sb8200::get_credential(config),
            Self::Xb8 => xb8::get_credential(config),
        }
    }

    pub fn fetch_data(self, config: &Config, credential: Option<&Credential>) -> Result<ModemData> {
        match self {
            Self::S33 => s33::get_json(config, expect_s33(credential)?).map(ModemData::Json),
            Self::Sb8200 => {
                sb8200::get_html(config, expect_sb8200(credential)).map(ModemData::Html)
            }
            Self::Xb8 => xb8::get_html(config, expect_xb8(credential)?).map(ModemData::Html),
        }
    }

    pub fn parse_data(self, data: &ModemData) -> Result<Stats> {
        match (self, data) {
            (Self::S33, ModemData::Json(value)) => s33::parse_json(value),
            (Self::Sb8200, ModemData::Html(value)) => sb8200::parse_html(value),
            (Self::Xb8, ModemData::Html(value)) => xb8::parse_html(value),
            _ => Err(anyhow!("modem data type mismatch")),
        }
    }
}

fn expect_s33(credential: Option<&Credential>) -> Result<(&str, &str)> {
    match credential {
        Some(Credential::S33 { uid, private_key }) => Ok((uid, private_key)),
        _ => Err(anyhow!("missing S33 credential")),
    }
}

fn expect_sb8200(credential: Option<&Credential>) -> Option<(&str, Option<&str>)> {
    match credential {
        Some(Credential::Sb8200 { token, cookie }) => Some((token, cookie.as_deref())),
        _ => None,
    }
}

fn expect_xb8(credential: Option<&Credential>) -> Result<&str> {
    match credential {
        Some(Credential::Xb8 { cookie_header }) => Ok(cookie_header),
        _ => Err(anyhow!("missing XB8 credential")),
    }
}

pub fn text_cells(row: scraper::ElementRef<'_>) -> Vec<String> {
    let selector = scraper::Selector::parse("td").unwrap();
    row.select(&selector)
        .map(|cell| cell.text().collect::<String>().trim().to_string())
        .collect()
}

pub fn has_header(row: scraper::ElementRef<'_>) -> bool {
    let selector = scraper::Selector::parse("th").unwrap();
    row.select(&selector).next().is_some()
}
