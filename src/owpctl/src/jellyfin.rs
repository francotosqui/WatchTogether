use std::{fs, path::Path, time::Duration};

use anyhow::{bail, Context};
use reqwest::blocking::Client;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use url::Url;

pub const PLUGIN_ID: &str = "0f2fd0fd-09ff-4f49-9f1c-4a8f421a4b7d";
pub const REPOSITORY_URL: &str =
    "https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json";

#[derive(Clone)]
pub struct JellyfinClient {
    base_url: Url,
    client: Client,
    token: Option<String>,
}

// The token is an administrator credential.
impl std::fmt::Debug for JellyfinClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JellyfinClient")
            .field("base_url", &self.base_url.as_str())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PublicSystemInfo {
    pub version: String,
    pub id: String,
    pub server_name: String,
    pub startup_wizard_completed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthenticationResult {
    pub access_token: String,
    pub user: AuthenticatedUser,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthenticatedUser {
    pub id: String,
    pub name: String,
    pub policy: UserPolicy,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct UserPolicy {
    pub is_administrator: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpenWatchPartyToken {
    pub token: Option<String>,
    pub auth_enabled: bool,
    pub insecure_mode: Option<bool>,
    pub session_server_url: String,
}

// Intentionally not Debug: this contains an administrator credential.
#[derive(Deserialize)]
pub struct AdministratorToken {
    pub token: String,
    /// Empty when the plugin uses same-host detection (see `rooms::session_url`).
    pub session_server_url: String,
    pub protocol_version: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SigningKeyInfo {
    pub issuer: String,
    pub jwk: crate::trust::PublicJwk,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RepositoryInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Url")]
    pub url: String,
    #[serde(rename = "Enabled")]
    pub enabled: bool,
}

impl JellyfinClient {
    pub fn new(mut base_url: Url) -> anyhow::Result<Self> {
        if !base_url.path().ends_with('/') {
            base_url.set_path(&format!("{}/", base_url.path()));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            base_url,
            client,
            token: None,
        })
    }

    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    pub fn token_from_file(path: &Path) -> anyhow::Result<String> {
        let token = fs::read_to_string(path)
            .with_context(|| format!("cannot read token file {}", path.display()))?;
        let token = token.trim().to_string();
        if token.is_empty() {
            bail!("token file is empty");
        }
        Ok(token)
    }

    pub fn public_info(&self) -> anyhow::Result<PublicSystemInfo> {
        self.get("System/Info/Public")
    }

    pub fn authenticate(
        &self,
        username: &str,
        password: &str,
    ) -> anyhow::Result<AuthenticationResult> {
        let response = self
            .client
            .post(self.url("Users/AuthenticateByName")?)
            .header("Authorization", authorization_header(None))
            .json(&serde_json::json!({ "Username": username, "Pw": password }))
            .send()?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            bail!("wrong user name or password");
        }
        let result: AuthenticationResult = checked_json(response)?;
        if !result.user.policy.is_administrator {
            // Do not leave the session this sign-in just opened.
            let _ = self.clone().with_token(&result.access_token).logout();
            bail!("Jellyfin user {} is not an administrator", result.user.name);
        }
        Ok(result)
    }

    /// Ends the session this token belongs to.
    pub fn logout(&self) -> anyhow::Result<()> {
        self.post_empty::<serde_json::Value>("Sessions/Logout", None)
    }

    pub fn plugin_info(&self) -> anyhow::Result<PluginInfo> {
        self.get("OpenWatchParty/Info")
    }

    /// `None` only when Jellyfin says there is no such plugin (404). Any
    /// other failure leaves that unknown, so it is an error.
    pub fn installed_plugin(&self) -> anyhow::Result<Option<PluginInfo>> {
        let mut request = self.client.get(self.url("OpenWatchParty/Info")?);
        if let Some(token) = &self.token {
            request = request.header("Authorization", authorization_header(Some(token)));
        }
        let response = request.send()?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        checked_json(response).map(Some)
    }

    /// Whether `version` is already downloaded and only waits for a restart.
    pub fn plugin_awaiting_restart(&self, version: &str) -> anyhow::Result<bool> {
        let plugins: Vec<serde_json::Value> = self.get("Plugins")?;
        let id = PLUGIN_ID.replace('-', "");
        Ok(plugins.iter().any(|plugin| {
            let field = |name: &str| plugin[name].as_str().unwrap_or_default();
            field("Id").replace('-', "").eq_ignore_ascii_case(&id)
                && field("Status") == "Restart"
                // Jellyfin writes 1.2.3 as 1.2.3.0.
                && (field("Version") == version
                    || field("Version") == format!("{version}.0"))
        }))
    }

    pub fn openwatchparty_token(&self) -> anyhow::Result<OpenWatchPartyToken> {
        self.get("OpenWatchParty/Token")
    }

    pub fn diagnostics_report(&self) -> anyhow::Result<serde_json::Value> {
        let token = self
            .token
            .as_ref()
            .context("Jellyfin admin token is required")?;
        let response = self
            .client
            .post(self.url("OpenWatchParty/Diagnostics/Run")?)
            .header("Authorization", authorization_header(Some(token)))
            .send()?;
        checked_json(response)
    }

    pub fn administrator_token(&self) -> anyhow::Result<AdministratorToken> {
        self.get("OpenWatchParty/AdminToken")
            .context("cannot obtain administrator access; use a signed-in Jellyfin administrator token and an updated plugin with authentication enabled")
    }

    pub fn signing_key(&self) -> anyhow::Result<SigningKeyInfo> {
        self.get("OpenWatchParty/SigningKey")
    }

    pub fn activate_signing_key(&self, kid: &str) -> anyhow::Result<()> {
        self.post_empty(
            "OpenWatchParty/SigningKey/Activate",
            Some(&serde_json::json!({ "kid": kid })),
        )
    }

    pub fn repositories(&self) -> anyhow::Result<Vec<RepositoryInfo>> {
        self.get("Repositories")
    }

    pub fn set_repositories(&self, repositories: &[RepositoryInfo]) -> anyhow::Result<()> {
        self.post_empty("Repositories", Some(repositories))
    }

    pub fn ensure_repository(&self) -> anyhow::Result<bool> {
        let mut repositories = self.repositories()?;
        if repositories
            .iter()
            .any(|repository| repository.url == REPOSITORY_URL)
        {
            return Ok(false);
        }
        repositories.push(RepositoryInfo {
            name: "WatchTogether".to_string(),
            url: REPOSITORY_URL.to_string(),
            enabled: true,
        });
        self.set_repositories(&repositories)?;
        Ok(true)
    }

    pub fn install_plugin(&self, version: &str) -> anyhow::Result<()> {
        let endpoint = format!(
            "Packages/Installed/WatchTogether?assemblyGuid={PLUGIN_ID}&version={version}&repositoryUrl={}",
            url::form_urlencoded::byte_serialize(REPOSITORY_URL.as_bytes()).collect::<String>()
        );
        self.post_empty::<serde_json::Value>(&endpoint, None)
    }

    pub fn uninstall_plugin(&self) -> anyhow::Result<()> {
        let token = self
            .token
            .as_ref()
            .context("Jellyfin admin token is required")?;
        let response = self
            .client
            .delete(self.url(&format!("Plugins/{PLUGIN_ID}"))?)
            .header("Authorization", authorization_header(Some(token)))
            .send()?;
        if !response.status().is_success() {
            bail!(
                "Jellyfin returned HTTP {} while removing plugin",
                response.status()
            );
        }
        Ok(())
    }

    pub fn plugin_configuration<T: DeserializeOwned>(&self) -> anyhow::Result<T> {
        self.get(&format!("Plugins/{PLUGIN_ID}/Configuration"))
    }

    pub fn update_plugin_configuration<T: Serialize>(&self, value: &T) -> anyhow::Result<()> {
        self.post_empty(&format!("Plugins/{PLUGIN_ID}/Configuration"), Some(value))
    }

    pub fn restart(&self) -> anyhow::Result<()> {
        match self.post_empty::<serde_json::Value>("System/Restart", None) {
            Ok(()) => Ok(()),
            Err(error) if error.to_string().contains("connection") => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        let mut request = self.client.get(self.url(path)?);
        if let Some(token) = &self.token {
            request = request.header("Authorization", authorization_header(Some(token)));
        }
        checked_json(request.send()?)
    }

    fn post_empty<T: Serialize + ?Sized>(
        &self,
        path: &str,
        value: Option<&T>,
    ) -> anyhow::Result<()> {
        let token = self
            .token
            .as_ref()
            .context("Jellyfin admin token is required")?;
        let mut request = self
            .client
            .post(self.url(path)?)
            .header("Authorization", authorization_header(Some(token)));
        if let Some(value) = value {
            request = request.json(value);
        }
        let response = request.send()?;
        if !response.status().is_success() {
            bail!("Jellyfin returned HTTP {}", response.status());
        }
        Ok(())
    }

    fn url(&self, path: &str) -> anyhow::Result<Url> {
        self.base_url
            .join(path)
            .with_context(|| format!("cannot append {path} to Jellyfin URL"))
    }
}

fn authorization_header(token: Option<&str>) -> String {
    let mut value = format!("MediaBrowser Client=\"WatchTogether Installer\", Device=\"CLI\", DeviceId=\"owpctl\", Version=\"{}\"", crate::VERSION);
    if let Some(token) = token {
        value.push_str(&format!(", Token=\"{token}\""));
    }
    value
}

fn checked_json<T: DeserializeOwned>(response: reqwest::blocking::Response) -> anyhow::Result<T> {
    if !response.status().is_success() {
        bail!("Jellyfin returned HTTP {}", response.status());
    }
    response.json().context("invalid Jellyfin JSON response")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeServer;
    use std::io::{Read, Write};

    // Records one request and answers 204, as Jellyfin does for an installation.
    fn capture_request(send: impl FnOnce(JellyfinClient)) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            let read = stream.read(&mut buffer).unwrap();
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap();
            String::from_utf8_lossy(&buffer[..read]).into_owned()
        });
        send(
            JellyfinClient::new(Url::parse(&url).unwrap())
                .unwrap()
                .with_token("test-token"),
        );
        server.join().unwrap()
    }

    #[test]
    fn install_asks_the_watchtogether_catalog_for_the_plugin_guid() {
        let request = capture_request(|client| client.install_plugin("0.9.0").unwrap());
        let line = request.lines().next().unwrap();
        assert!(
            line.starts_with("POST /Packages/Installed/WatchTogether?"),
            "{line}"
        );
        // With the GUID, Jellyfin ignores the name, which may still be
        // OpenWatchParty when the previous catalog is configured too.
        assert!(
            line.contains(&format!("assemblyGuid={PLUGIN_ID}")),
            "{line}"
        );
        assert!(line.contains("version=0.9.0"), "{line}");
        assert!(
            line.contains("repositoryUrl=https%3A%2F%2Ffrancotosqui.github.io%2FWatchTogether%2Fjellyfin-plugin-repo%2Fmanifest.json"),
            "{line}"
        );
    }
    #[test]
    fn only_a_404_means_the_plugin_is_not_installed() {
        let info = r#"{"id":"id","name":"WatchTogether","version":"0.9.2"}"#;
        for (status, body, expected) in [
            (200, info, Some(Some("0.9.2"))),
            (404, "", Some(None)),
            (401, "", None),
            (500, "", None),
            (503, "", None),
            (200, "Healthy", None),
        ] {
            let server = FakeServer::start(move |_| (status, body.to_string()));
            let found = JellyfinClient::new(server.url())
                .unwrap()
                .installed_plugin()
                .ok()
                .map(|plugin| plugin.map(|plugin| plugin.version));
            assert_eq!(
                found,
                expected.map(|version| version.map(str::to_string)),
                "{status} {body}"
            );
        }
        // Nothing listening: an error, not an absent plugin.
        let client = JellyfinClient::new(Url::parse("http://127.0.0.1:1/").unwrap()).unwrap();
        assert!(client.installed_plugin().is_err());
    }

    #[test]
    fn base_path_is_preserved_when_building_api_urls() {
        let client =
            JellyfinClient::new(Url::parse("https://media.example/jellyfin").unwrap()).unwrap();
        assert_eq!(
            client.url("System/Info/Public").unwrap().as_str(),
            "https://media.example/jellyfin/System/Info/Public"
        );
    }
}
