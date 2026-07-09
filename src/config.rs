use std::collections::HashMap;
use std::env;
use std::fs;

use anyhow::{Context, Result, anyhow, bail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub env_file: Option<String>,
    pub debug: bool,
}

impl Args {
    pub fn parse() -> Result<Self> {
        let mut env_file = None;
        let mut debug = false;
        let mut args = env::args().skip(1);

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--env-file" => {
                    env_file = Some(
                        args.next()
                            .context("--env-file requires an env file path")?,
                    );
                }
                "--debug" => debug = true,
                "-h" | "--help" => {
                    println!("Usage: cable-modem-stats [--env-file <env_file_path>] [--debug]");
                    std::process::exit(0);
                }
                _ => bail!("unknown argument: {arg}"),
            }
        }

        Ok(Self { env_file, debug })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub enable_debug: bool,
    pub destination: String,
    pub sleep_interval: u64,
    pub modem_ip: String,
    pub modem_verify_ssl: bool,
    pub modem_username: String,
    pub modem_password: Option<String>,
    pub modem_model: String,
    pub exit_on_auth_error: bool,
    pub exit_on_html_error: bool,
    pub clear_auth_token_on_html_error: bool,
    pub sleep_before_exit: bool,
    pub request_timeout: u64,
    pub modem_ssl: bool,
    pub modem_auth_required: bool,
    pub modem_new_auth: bool,
    pub influx_url: String,
    pub influx_bucket: String,
    pub influx_org: Option<String>,
    pub influx_token: Option<String>,
    pub influx_verify_ssl: bool,
    pub prometheus_enabled: bool,
    pub prometheus_bind: String,
    pub prometheus_port: u16,
}

impl Config {
    pub fn load(env_file: Option<&str>) -> Result<Self> {
        let mut values = default_values();
        let env_file = env_file.unwrap_or(".env");

        if fs::metadata(env_file).is_ok() {
            let file_values = parse_env_file(env_file)
                .with_context(|| format!("failed to read env file '{env_file}'"))?;
            values.extend(file_values);
        }

        for key in default_values().keys() {
            if let Ok(value) = env::var(key)
                && !value.is_empty()
            {
                values.insert((*key).to_string(), value);
            }
        }

        Self::from_values(&values)
    }

    fn from_values(values: &HashMap<String, String>) -> Result<Self> {
        Ok(Self {
            enable_debug: get_bool(values, "ENABLE_DEBUG")?,
            destination: get_string(values, "DESTINATION")?,
            sleep_interval: get_u64(values, "SLEEP_INTERVAL")?,
            modem_ip: get_string(values, "MODEM_IP")?,
            modem_verify_ssl: get_bool(values, "MODEM_VERIFY_SSL")?,
            modem_username: get_string(values, "MODEM_USERNAME")?,
            modem_password: get_optional(values, "MODEM_PASSWORD")?,
            modem_model: get_string(values, "MODEM_MODEL")?,
            exit_on_auth_error: get_bool(values, "EXIT_ON_AUTH_ERROR")?,
            exit_on_html_error: get_bool(values, "EXIT_ON_HTML_ERROR")?,
            clear_auth_token_on_html_error: get_bool(values, "CLEAR_AUTH_TOKEN_ON_HTML_ERROR")?,
            sleep_before_exit: get_bool(values, "SLEEP_BEFORE_EXIT")?,
            request_timeout: get_u64(values, "REQUEST_TIMEOUT")?,
            modem_ssl: get_bool(values, "MODEM_SSL")?,
            modem_auth_required: get_bool(values, "MODEM_AUTH_REQUIRED")?,
            modem_new_auth: get_bool(values, "MODEM_NEW_AUTH")?,
            influx_url: get_string(values, "INFLUX_URL")?,
            influx_bucket: get_string(values, "INFLUX_BUCKET")?,
            influx_org: get_optional(values, "INFLUX_ORG")?,
            influx_token: get_optional(values, "INFLUX_TOKEN")?,
            influx_verify_ssl: get_bool(values, "INFLUX_VERIFY_SSL")?,
            prometheus_enabled: get_bool(values, "PROMETHEUS_ENABLED")?,
            prometheus_bind: get_string(values, "PROMETHEUS_BIND")?,
            prometheus_port: get_u16(values, "PROMETHEUS_PORT")?,
        })
    }
}

fn default_values() -> HashMap<String, String> {
    HashMap::from([
        ("ENABLE_DEBUG".to_string(), "False".to_string()),
        ("DESTINATION".to_string(), "influxdb".to_string()),
        ("SLEEP_INTERVAL".to_string(), "120".to_string()),
        ("MODEM_IP".to_string(), "192.168.100.1".to_string()),
        ("MODEM_VERIFY_SSL".to_string(), "False".to_string()),
        ("MODEM_USERNAME".to_string(), "admin".to_string()),
        ("MODEM_PASSWORD".to_string(), "None".to_string()),
        ("MODEM_MODEL".to_string(), "s33".to_string()),
        ("EXIT_ON_AUTH_ERROR".to_string(), "True".to_string()),
        ("EXIT_ON_HTML_ERROR".to_string(), "True".to_string()),
        (
            "CLEAR_AUTH_TOKEN_ON_HTML_ERROR".to_string(),
            "True".to_string(),
        ),
        ("SLEEP_BEFORE_EXIT".to_string(), "True".to_string()),
        ("REQUEST_TIMEOUT".to_string(), "30".to_string()),
        ("MODEM_SSL".to_string(), "False".to_string()),
        ("MODEM_AUTH_REQUIRED".to_string(), "False".to_string()),
        ("MODEM_NEW_AUTH".to_string(), "False".to_string()),
        (
            "INFLUX_URL".to_string(),
            "http://localhost:8086".to_string(),
        ),
        ("INFLUX_BUCKET".to_string(), "cable_modem_stats".to_string()),
        ("INFLUX_ORG".to_string(), "None".to_string()),
        ("INFLUX_TOKEN".to_string(), "None".to_string()),
        ("INFLUX_VERIFY_SSL".to_string(), "True".to_string()),
        ("PROMETHEUS_ENABLED".to_string(), "True".to_string()),
        ("PROMETHEUS_BIND".to_string(), "0.0.0.0".to_string()),
        ("PROMETHEUS_PORT".to_string(), "9090".to_string()),
    ])
}

fn parse_env_file(path: &str) -> Result<HashMap<String, String>> {
    let contents = fs::read_to_string(path)?;
    let mut values = HashMap::new();

    for (index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            bail!("invalid env file line {}: expected key=value", index + 1);
        };

        let value = value
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        values.insert(key.trim().to_ascii_uppercase(), value);
    }

    Ok(values)
}

fn get_string(values: &HashMap<String, String>, key: &str) -> Result<String> {
    values
        .get(key)
        .cloned()
        .ok_or_else(|| anyhow!("missing config key {key}"))
}

fn get_optional(values: &HashMap<String, String>, key: &str) -> Result<Option<String>> {
    let value = get_string(values, key)?;
    if value == "None" {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

fn get_bool(values: &HashMap<String, String>, key: &str) -> Result<bool> {
    match get_string(values, key)?.to_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => bail!("config parameter {key} should be boolean \"true\" or \"false\""),
    }
}

fn get_u64(values: &HashMap<String, String>, key: &str) -> Result<u64> {
    get_string(values, key)?
        .parse()
        .with_context(|| format!("config parameter {key} should be an integer"))
}

fn get_u16(values: &HashMap<String, String>, key: &str) -> Result<u16> {
    get_string(values, key)?
        .parse()
        .with_context(|| format!("config parameter {key} should be an integer from 0 to 65535"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_none_and_booleans_from_env_values() {
        let mut values = default_values();
        values.insert("ENABLE_DEBUG".to_string(), "true".to_string());
        values.insert("MODEM_PASSWORD".to_string(), "None".to_string());

        let config = Config::from_values(&values).unwrap();

        assert!(config.enable_debug);
        assert_eq!(config.modem_password, None);
    }

    #[test]
    fn rejects_non_boolean_values() {
        let mut values = default_values();
        values.insert("ENABLE_DEBUG".to_string(), "yes".to_string());

        let err = Config::from_values(&values).unwrap_err();

        assert!(err.to_string().contains("ENABLE_DEBUG"));
    }
}

#[cfg(test)]
mod env_file_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_dotenv_style_file() {
        let path =
            std::env::temp_dir().join(format!("cable-modem-stats-{}.env", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "# comment").unwrap();
        writeln!(file, "MODEM_MODEL=xb8").unwrap();
        writeln!(file, "MODEM_PASSWORD='secret'").unwrap();
        writeln!(file, "PROMETHEUS_PORT=9191").unwrap();

        let values = parse_env_file(path.to_str().unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();

        assert_eq!(values.get("MODEM_MODEL").unwrap(), "xb8");
        assert_eq!(values.get("MODEM_PASSWORD").unwrap(), "secret");
        assert_eq!(values.get("PROMETHEUS_PORT").unwrap(), "9191");
    }
}
