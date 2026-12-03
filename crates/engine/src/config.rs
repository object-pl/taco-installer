//! `taco.installconfig`: the workloads, the single packages and the channel of a machine, as JSON, like `.vsconfig`.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallConfig {
    pub format: u32,
    pub channel: String,
    #[serde(default)]
    pub workloads: Vec<String>,
    /// Packages that were chosen one by one, not through a workload. Dependencies are not listed.
    #[serde(default)]
    pub packages: Vec<String>,
    /// The server and model of the Kilo agent, when it is installed. The key is never exported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kilo: Option<crate::agents::KiloChoice>,
    /// The provider, endpoint and model of Taco's agent, when it is installed. The key is never exported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taco_agent: Option<crate::agents::TacoChoice>,
}

impl InstallConfig {
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a config always serializes");
        s.push('\n');
        s
    }

    pub fn parse(text: &str) -> Result<InstallConfig> {
        let c: InstallConfig =
            serde_json::from_str(text).map_err(|e| Error::Other(format!("invalid installconfig: {e}")))?;
        if c.format != 1 {
            return Err(Error::Other(format!(
                "installconfig format {} is not supported (this installer reads format 1)",
                c.format
            )));
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let c = InstallConfig {
            format: 1,
            channel: "stable".into(),
            workloads: vec!["editor".into()],
            packages: vec!["agent-kilo".into()],
            kilo: Some(crate::agents::KiloChoice::new("http://192.0.2.10:8000/v1", "demo").unwrap()),
            taco_agent: Some(
                crate::agents::TacoChoice::new("openai", "http://192.0.2.11:8000/v1", "demo", Some(65536)).unwrap(),
            ),
        };
        assert_eq!(InstallConfig::parse(&c.to_json()).unwrap(), c);
    }

    #[test]
    fn other_formats_and_garbage_are_refused() {
        assert!(InstallConfig::parse("{\"format\":2,\"channel\":\"stable\"}").is_err());
        assert!(InstallConfig::parse("nope").is_err());
    }
}
