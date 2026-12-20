use serde::Deserialize;
use serde_json::Value;

use crate::data_structure::MailManErr;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MasterConfig {
    pub addr: String,
    pub port: u16,
    pub ssl: bool,
    pub trust_ca: bool,
    pub base_path: String,
}

impl Default for MasterConfig {
    fn default() -> Self {
        Self {
            addr: "127.0.0.1".to_owned(),
            port: 8000,
            ssl: false,
            trust_ca: true,
            base_path: "/api".to_owned(),
        }
    }
}

impl MasterConfig {
    pub fn from_value(value: Option<&Value>) -> Result<Self, MailManErr<'static, String>> {
        let value = value.ok_or_else(|| Self::invalid("[master] is required"))?;
        let mut config: Self = serde_json::from_value(value.clone())
            .map_err(|error| Self::invalid(format!("invalid [master]: {error}")))?;
        config.addr = config.addr.trim().to_owned();
        config.base_path = config.base_path.trim().to_owned();
        config.validate()?;
        if config.base_path == "/" {
            config.base_path.clear();
        } else {
            config.base_path = config.base_path.trim_end_matches('/').to_owned();
        }
        Ok(config)
    }

    pub fn base_url(&self) -> String {
        let scheme = if self.ssl { "https" } else { "http" };
        let host = if self.addr.contains(':')
            && !(self.addr.starts_with('[') && self.addr.ends_with(']'))
        {
            format!("[{}]", self.addr)
        } else {
            self.addr.clone()
        };
        format!("{scheme}://{host}:{}{}", self.port, self.base_path)
    }

    fn validate(&self) -> Result<(), MailManErr<'static, String>> {
        if self.addr.is_empty()
            || self.addr.contains("://")
            || self.addr.contains(['/', '?', '#'])
            || self.addr.chars().any(char::is_whitespace)
            || self.addr.starts_with('[') != self.addr.ends_with(']')
        {
            return Err(Self::invalid(
                "master:addr must be a host name or IP address without scheme or path",
            ));
        }
        if self.port == 0 {
            return Err(Self::invalid("master:port must be greater than zero"));
        }
        if !self.base_path.starts_with('/')
            || self.base_path.contains(['?', '#'])
            || self.base_path.chars().any(char::is_whitespace)
        {
            return Err(Self::invalid(
                "master:base_path must be an absolute URL path without query or fragment",
            ));
        }
        Ok(())
    }

    fn invalid(message: impl Into<String>) -> MailManErr<'static, String> {
        MailManErr::new(500, "Config Invalid", Some(message.into()), 1)
    }
}
