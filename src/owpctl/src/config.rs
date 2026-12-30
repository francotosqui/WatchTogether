use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::CONFIG_SCHEMA_VERSION;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DesiredConfig {
    pub schema_version: u32,
    pub channel: ReleaseChannel,
    pub jellyfin: JellyfinConfig,
    pub session_server: SessionServerConfig,
    pub plugin: PluginConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseChannel {
    Stable,
    Beta,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JellyfinConfig {
    pub base_url: Url,
    pub public_origin: Url,
    pub runtime: JellyfinRuntime,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JellyfinRuntime {
    Docker {
        container: String,
    },
    Systemd {
        unit: String,
        plugin_directory: String,
    },
    External,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionServerConfig {
    pub bind_address: IpAddr,
    pub published_port: u16,
    pub public_websocket_url: Url,
    pub allowed_origins: Vec<String>,
    pub log_level: String,
    pub max_connections: u32,
    pub max_connections_per_ip: u32,
    pub auth_timeout_seconds: u32,
    pub auth_mode: String,
    // A config.toml written before the room limits has none of these.
    #[serde(default = "default_room_size")]
    pub max_participants_per_room: u32,
    #[serde(default = "default_queue_items")]
    pub max_queue_items: u32,
    /// 0 is no limit, here and per user.
    #[serde(default)]
    pub max_rooms: u32,
    #[serde(default)]
    pub max_rooms_per_user: u32,
    /// 0 never closes an unused room.
    #[serde(default)]
    pub room_idle_timeout_minutes: u32,
}

fn default_room_size() -> u32 {
    20
}

fn default_queue_items() -> u32 {
    20
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginConfig {
    pub token_ttl_seconds: u32,
    pub invite_ttl_seconds: u32,
    pub jwt_audience: String,
    pub jwt_issuer: String,
}

impl SessionServerConfig {
    /// `path` on a server owpctl runs, asked where it listens: behind a proxy,
    /// `/health` on the public address is Jellyfin's.
    pub fn local_url(&self, path: &str) -> anyhow::Result<Url> {
        let address = match self.bind_address {
            IpAddr::V4(address) if address.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(address) if address.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
            address => address,
        };
        let address = SocketAddr::new(address, self.published_port);
        Ok(Url::parse(&format!("http://{address}/{path}"))?)
    }
}

impl DesiredConfig {
    pub fn local(jellyfin_url: Url) -> anyhow::Result<Self> {
        let host = jellyfin_url
            .host_str()
            .ok_or_else(|| anyhow::anyhow!("Jellyfin URL has no host"))?;
        let websocket = Url::parse(&format!(
            "{}://{host}:3000/ws",
            if jellyfin_url.scheme() == "https" {
                "wss"
            } else {
                "ws"
            }
        ))?;
        Ok(Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            channel: ReleaseChannel::Stable,
            jellyfin: JellyfinConfig {
                public_origin: jellyfin_url.clone(),
                base_url: jellyfin_url,
                runtime: JellyfinRuntime::External,
            },
            session_server: SessionServerConfig {
                bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                published_port: 3000,
                public_websocket_url: websocket,
                allowed_origins: vec![],
                log_level: "info".to_string(),
                max_connections: 256,
                max_connections_per_ip: 32,
                auth_timeout_seconds: 10,
                auth_mode: "hybrid".to_string(),
                max_participants_per_room: default_room_size(),
                max_queue_items: default_queue_items(),
                max_rooms: 0,
                max_rooms_per_user: 0,
                room_idle_timeout_minutes: 0,
            },
            plugin: PluginConfig {
                token_ttl_seconds: 3600,
                invite_ttl_seconds: 3600,
                jwt_audience: "OpenWatchParty".to_string(),
                jwt_issuer: "Jellyfin".to_string(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `config.toml` as owpctl 0.9.2 wrote it.
    const FROM_0_9_2: &str = r#"schema_version = 1
channel = "stable"

[jellyfin]
base_url = "http://localhost:8096/"
public_origin = "http://localhost:8096/"

[jellyfin.runtime]
type = "external"

[session_server]
bind_address = "127.0.0.1"
published_port = 3000
public_websocket_url = "ws://localhost:3000/ws"
allowed_origins = []
log_level = "info"
max_connections = 256
max_connections_per_ip = 32
auth_timeout_seconds = 10
auth_mode = "hybrid"

[plugin]
token_ttl_seconds = 3600
invite_ttl_seconds = 3600
jwt_audience = "OpenWatchParty"
jwt_issuer = "Jellyfin"
"#;

    #[test]
    fn a_config_without_room_limits_opens_with_the_values_it_had() {
        let config: DesiredConfig = toml::from_str(FROM_0_9_2).unwrap();
        let server = &config.session_server;
        assert_eq!(
            (
                server.max_participants_per_room,
                server.max_queue_items,
                server.max_rooms,
                server.max_rooms_per_user,
                server.room_idle_timeout_minutes,
            ),
            (20, 20, 0, 0, 0)
        );
    }
}
