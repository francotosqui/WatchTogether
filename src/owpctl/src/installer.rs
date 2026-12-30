use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use anyhow::{bail, Context};
use serde::Serialize;

use crate::{
    command::CommandRunner,
    config::{DesiredConfig, JellyfinRuntime},
    jellyfin::JellyfinClient,
    paths::Paths,
    secrets,
    state::InstallationState,
};

#[derive(Debug, Clone, Serialize)]
pub struct InstallationPlan {
    pub version: String,
    pub image: String,
    pub operations: Vec<&'static str>,
}

/// The plugin settings owpctl owns. Everything else in the plugin
/// configuration belongs to the administrator and is carried over.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ManagedPluginSettings<'a> {
    jwt_secret: &'a str,
    allow_insecure_no_auth: bool,
    jwt_audience: &'a str,
    jwt_issuer: &'a str,
    token_ttl_seconds: u32,
    invite_ttl_seconds: u32,
    session_server_url: String,
    allow_auto_detected_session_server: bool,
}

/// The whole plugin configuration object owpctl writes.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub(crate) struct PluginConfiguration(serde_json::Map<String, serde_json::Value>);

impl std::fmt::Debug for PluginConfiguration {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut map = formatter.debug_map();
        for key in self.0.keys() {
            map.entry(key, &"<redacted>");
        }
        map.finish()
    }
}

pub fn validate_version(version: &str) -> anyhow::Result<()> {
    const MAX_LENGTH: usize = 64;
    if version.is_empty() || version.len() > MAX_LENGTH {
        bail!("--version must be between 1 and {MAX_LENGTH} characters");
    }
    if !version
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-'))
    {
        bail!("--version may only contain ASCII letters, digits, '.', '_' and '-'");
    }
    Ok(())
}

pub fn plan(version: &str) -> anyhow::Result<InstallationPlan> {
    validate_version(version)?;
    Ok(InstallationPlan {
        version: version.to_string(),
        image: format!("ghcr.io/francotosqui/watchtogether-session-server:{version}"),
        operations: vec![
            "validate Docker and Jellyfin",
            "install or update the Jellyfin plugin",
            "generate synchronized authentication configuration",
            "deploy the signed session server image",
            "verify plugin, token and session health",
        ],
    })
}

/// The steps of an installation, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Docker,
    Plugin,
    Secret,
    SessionServer,
    Verify,
}

impl Operation {
    pub const ALL: [Self; 5] = [
        Self::Docker,
        Self::Plugin,
        Self::Secret,
        Self::SessionServer,
        Self::Verify,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Running,
    Done(String),
    Failed(String),
}

/// What an installation runs on, apart from Jellyfin and the files: tests
/// replace the commands and the waits.
pub(crate) struct Host<'a> {
    pub runner: &'a dyn CommandRunner,
    /// How many times to look for the restarted plugin and the new server.
    pub attempts: u32,
    pub delay: Duration,
    /// Write `config` to owpctl.toml, once what was there is backed up.
    pub save_config: bool,
    /// Where the previous installation was backed up, when there was one.
    pub backup: Option<PathBuf>,
}

impl Host<'static> {
    pub fn system() -> Self {
        Self {
            runner: &crate::command::System,
            attempts: 180,
            delay: Duration::from_secs(1),
            save_config: false,
            backup: None,
        }
    }
}

/// Reports each step as it starts and ends, and remembers which one is running
/// so a failure is pinned on it.
struct Steps<'a> {
    report: &'a mut dyn FnMut(Operation, Progress),
    current: Operation,
}

impl Steps<'_> {
    fn start(&mut self, operation: Operation) {
        self.current = operation;
        (self.report)(operation, Progress::Running);
    }

    fn done(&mut self, detail: impl Into<String>) {
        (self.report)(self.current, Progress::Done(detail.into()));
    }
}

pub fn install(
    paths: &Paths,
    config: &DesiredConfig,
    version: &str,
    token: &str,
    progress: &mut dyn FnMut(Operation, Progress),
) -> anyhow::Result<InstallationState> {
    install_with(paths, config, version, token, &mut Host::system(), progress)
}

pub(crate) fn install_with(
    paths: &Paths,
    config: &DesiredConfig,
    version: &str,
    token: &str,
    host: &mut Host<'_>,
    progress: &mut dyn FnMut(Operation, Progress),
) -> anyhow::Result<InstallationState> {
    let mut steps = Steps {
        report: progress,
        current: Operation::Docker,
    };
    let mut state = None;
    let result = run_steps(paths, config, version, token, host, &mut steps, &mut state);
    let error = match (result, state) {
        (Ok(()), Some(mut state)) => {
            state.phase = "ready".to_string();
            crate::storage::write_json(&paths.state_file, &state)?;
            return Ok(state);
        }
        (Ok(()), None) => anyhow::anyhow!("nothing was installed"),
        // Nothing was written yet, so there is no state to mark.
        (Err(error), None) => error,
        (Err(error), Some(mut state)) => {
            state.phase = "failed".to_string();
            let _ = crate::storage::write_json(&paths.state_file, &state);
            error.context("installation did not complete")
        }
    };
    (steps.report)(steps.current, Progress::Failed(format!("{error:#}")));
    Err(error)
}

/// The installation itself. `written` is set once the state file exists.
fn run_steps(
    paths: &Paths,
    config: &DesiredConfig,
    version: &str,
    token: &str,
    host: &mut Host<'_>,
    steps: &mut Steps<'_>,
    written: &mut Option<InstallationState>,
) -> anyhow::Result<()> {
    steps.start(Operation::Docker);
    validate_version(version)?;
    require_command(host.runner, "docker", &["compose", "version"])?;
    let jellyfin = JellyfinClient::new(config.jellyfin.base_url.clone())?.with_token(token);
    let system = jellyfin.public_info()?;

    let previous_state: Option<InstallationState> = paths
        .state_file
        .exists()
        .then(|| crate::storage::read_json(&paths.state_file))
        .transpose()?;
    if let Some(phase) = interrupted_phase(previous_state.as_ref()) {
        eprintln!("resuming interrupted installation (previous phase: \"{phase}\")");
    }
    // Before anything is written: an unreachable plugin is not a missing one.
    let installed_plugin = jellyfin
        .installed_plugin()
        .context("cannot tell whether the plugin is installed")?;
    let plugin_was_absent = installed_plugin.is_none();
    let plugin_needs_install = installed_plugin
        .as_ref()
        .is_none_or(|plugin| plugin.version != version);
    // Jellyfin replaces the whole plugin configuration on update, so keep the
    // settings owpctl does not manage. Snapshot a detected plugin's
    // configuration before any upgrade can touch it.
    let previous_plugin_config: Option<serde_json::Value> = if plugin_was_absent {
        None
    } else {
        let previous = jellyfin.plugin_configuration()?;
        configuration_object(&previous)?;
        Some(previous)
    };

    let existing = previous_state.is_some()
        || !plugin_was_absent
        || paths.secrets_file.exists()
        || (host.save_config && paths.config_file.exists());
    if existing {
        let directory = crate::maintenance::backup(paths, None)?;
        if let Some(plugin) = &previous_plugin_config {
            // It holds the secret.
            crate::storage::atomic_write(
                &directory.join("plugin-configuration.json"),
                &serde_json::to_vec_pretty(plugin)?,
                true,
            )?;
        }
        eprintln!(
            "the previous installation is backed up in {}",
            directory.display()
        );
        host.backup = Some(directory);
    }
    if host.save_config {
        crate::storage::write_toml(&paths.config_file, config)?;
    }
    let mut state = previous_state
        .clone()
        .unwrap_or_else(|| InstallationState::new(version));
    state.phase = "installing".to_string();
    state.installed_version = version.to_string();
    state.plugin_version = version.to_string();
    state.jellyfin_server_id = Some(system.id.clone());
    state.ownership.plugin = plugin_is_owned(plugin_was_absent, previous_state.as_ref());
    crate::storage::write_json(&paths.state_file, &state)?;
    let state = written.insert(state);
    steps.done(format!("Jellyfin {}, Docker Compose", system.version));

    steps.start(Operation::Plugin);
    jellyfin.ensure_repository()?;
    if plugin_needs_install {
        // A retry after a restart that failed only has to restart.
        if !jellyfin.plugin_awaiting_restart(version).unwrap_or(false) {
            jellyfin.install_plugin(version)?;
        }
        restart_jellyfin(&config.jellyfin.runtime, &jellyfin, host.runner)?;
        wait_for_plugin(&jellyfin, version, host.attempts, host.delay)?;
        steps.done(format!(
            "WatchTogether {version} installed; Jellyfin restarted"
        ));
    } else {
        steps.done(format!("WatchTogether {version} was already installed"));
    }

    steps.start(Operation::Secret);
    let secret = if paths.secrets_file.exists() {
        secrets::parse_env_secret(&fs::read_to_string(&paths.secrets_file)?)?
    } else {
        secrets::generate_jwt_secret()
    };
    crate::storage::atomic_write(
        &paths.secrets_file,
        secrets::env_file(&secret).as_bytes(),
        true,
    )?;
    state.ownership.configuration = true;
    state.secret_fingerprint = secrets::fingerprint(&secret);
    crate::storage::write_json(&paths.state_file, state)?;
    if !paths.trust_store.exists() {
        crate::storage::write_json(&paths.trust_store, &crate::trust::TrustStore::empty())?;
    }
    write_installed_plugin_configuration(
        config,
        &secret,
        previous_plugin_config.as_ref(),
        || jellyfin.plugin_configuration(),
        |plugin_config| jellyfin.update_plugin_configuration(plugin_config),
    )?;
    steps.done("The plugin and the session server share the secret");

    steps.start(Operation::SessionServer);
    let image = format!("ghcr.io/francotosqui/watchtogether-session-server:{version}");
    require_command(host.runner, "docker", &["pull", &image])?;
    let digest = image_digest(host.runner, &image)?;
    let pinned_image = digest.clone().unwrap_or(image);
    crate::storage::atomic_write(
        &paths.compose_file,
        crate::compose::render(
            config,
            &pinned_image,
            &paths.secrets_file,
            &paths.trust_store,
        )?
        .as_bytes(),
        false,
    )?;
    let compose_file = paths
        .compose_file
        .to_str()
        .context("the compose file path is not valid UTF-8")?;
    require_command(
        host.runner,
        "docker",
        &[
            "compose",
            "--project-name",
            "openwatchparty",
            "-f",
            compose_file,
            "up",
            "-d",
            "--remove-orphans",
        ],
    )?;
    state.ownership.session_server = true;
    state.image_reference = pinned_image.clone();
    state.image_digest = digest;
    crate::storage::write_json(&paths.state_file, state)?;
    steps.done(format!("Started {pinned_image}"));

    steps.start(Operation::Verify);
    wait_for_health(config, version, host.attempts.min(30), host.delay)?;
    steps.done(format!("Session server {version} is healthy"));
    Ok(())
}

pub fn install_from_token_file(
    paths: &Paths,
    config: &DesiredConfig,
    version: &str,
    api_token_file: &Path,
) -> anyhow::Result<InstallationState> {
    let token = JellyfinClient::token_from_file(api_token_file)?;
    install(paths, config, version, &token, &mut |_, _| {})
}

/// Writes the plugin configuration once the plugin is installed. The installed
/// plugin's own configuration, read now rather than before the upgrade, says
/// which settings this version has and their types; a plugin that was not
/// detected before (including a failed detection) keeps these values.
fn write_installed_plugin_configuration(
    config: &DesiredConfig,
    secret: &str,
    previous: Option<&serde_json::Value>,
    read_installed: impl FnOnce() -> anyhow::Result<serde_json::Value>,
    write: impl FnOnce(&PluginConfiguration) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let installed = read_installed()?;
    write(&plugin_configuration(config, secret, previous, &installed)?)
}

/// Builds the plugin configuration owpctl writes. Jellyfin replaces the whole
/// configuration object on update, so the result starts from `installed`, the
/// configuration the installed plugin reports, takes every setting owpctl does
/// not manage from `previous` (read before an upgrade, when there was one),
/// and writes the managed settings over both.
///
/// Without a schema, JSON cannot prove compatibility for changed composite
/// values or a fractional value replacing an integer. Keep compatible scalars;
/// otherwise retain the installed value. Malformed roots abort the write.
pub(crate) fn plugin_configuration(
    config: &DesiredConfig,
    secret: &str,
    previous: Option<&serde_json::Value>,
    installed: &serde_json::Value,
) -> anyhow::Result<PluginConfiguration> {
    let mut merged = configuration_object(installed)?.clone();
    if let Some(previous) = previous.map(configuration_object).transpose()? {
        for (key, value) in previous {
            if let Some(current) = merged.get_mut(key) {
                if compatible_value(current, value) {
                    *current = value.clone();
                }
            }
        }
    }
    let managed = ManagedPluginSettings {
        jwt_secret: secret,
        allow_insecure_no_auth: false,
        jwt_audience: &config.plugin.jwt_audience,
        jwt_issuer: &config.plugin.jwt_issuer,
        token_ttl_seconds: config.plugin.token_ttl_seconds,
        invite_ttl_seconds: config.plugin.invite_ttl_seconds,
        session_server_url: config.session_server.public_websocket_url.to_string(),
        allow_auto_detected_session_server: false,
    };
    let serde_json::Value::Object(managed) = serde_json::to_value(managed)? else {
        bail!("the managed plugin settings are not a JSON object");
    };
    merged.extend(managed);
    Ok(PluginConfiguration(merged))
}

pub(crate) fn configuration_object(
    value: &serde_json::Value,
) -> anyhow::Result<&serde_json::Map<String, serde_json::Value>> {
    value
        .as_object()
        .context("plugin configuration must be a JSON object; refusing to overwrite it")
}

fn compatible_value(current: &serde_json::Value, value: &serde_json::Value) -> bool {
    use serde_json::Value;
    if current == value {
        return true;
    }
    match (current, value) {
        (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_)) => true,
        // Jellyfin may serialize a whole double as an integer. Treat an integer
        // as the narrower type rather than guessing that fractions are safe.
        (Value::Number(current), Value::Number(value)) if current.is_f64() => {
            value.as_f64().is_some_and(f64::is_finite)
        }
        (Value::Number(current), Value::Number(value)) => {
            if current
                .as_i64()
                .is_some_and(|number| i32::try_from(number).is_ok())
            {
                value
                    .as_i64()
                    .is_some_and(|number| i32::try_from(number).is_ok())
            } else if current.is_i64() {
                value.as_i64().is_some()
            } else {
                value.as_u64().is_some()
            }
        }
        // A JSON object or array does not describe its target .NET schema.
        // A changed composite therefore stays at the installed plugin's value.
        _ => false,
    }
}

pub fn compose(paths: &Paths, arguments: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("docker")
        .args(["compose", "--project-name", "openwatchparty", "-f"])
        .arg(&paths.compose_file)
        .args(arguments)
        .status()?;
    if !status.success() {
        bail!("docker compose failed");
    }
    Ok(())
}

fn image_digest(runner: &dyn CommandRunner, image: &str) -> anyhow::Result<Option<String>> {
    let output = runner.read(
        "docker",
        &[
            "image",
            "inspect",
            "--format",
            "{{index .RepoDigests 0}}",
            image,
        ],
    )?;
    Ok(output
        .map(|digest| digest.trim().to_string())
        .filter(|digest| !digest.is_empty() && digest != "<no value>"))
}

fn restart_jellyfin(
    runtime: &JellyfinRuntime,
    jellyfin: &JellyfinClient,
    runner: &dyn CommandRunner,
) -> anyhow::Result<()> {
    match runtime {
        JellyfinRuntime::Docker { container } => {
            require_command(runner, "docker", &["restart", container])
        }
        JellyfinRuntime::Systemd { unit, .. } => {
            require_command(runner, "systemctl", &["restart", unit])
        }
        JellyfinRuntime::External => jellyfin.restart(),
    }
}

/// Waits until the restarted Jellyfin runs the installed plugin version. Its
/// public API is no sign of that: it also answers just before Jellyfin stops
/// and while it is still starting, when the plugin is not loaded.
fn wait_for_plugin(
    client: &JellyfinClient,
    version: &str,
    attempts: u32,
    delay: Duration,
) -> anyhow::Result<()> {
    for _ in 0..attempts {
        if client
            .plugin_info()
            .is_ok_and(|plugin| plugin.version == version)
        {
            return Ok(());
        }
        thread::sleep(delay);
    }
    bail!("Jellyfin did not start with WatchTogether {version} after the restart")
}

/// Waits for the server just deployed, asked where it listens. Anything may
/// answer 200 there, so the body has to be a session server's, of `version`.
fn wait_for_health(
    config: &DesiredConfig,
    version: &str,
    attempts: u32,
    delay: Duration,
) -> anyhow::Result<()> {
    let url = config.session_server.local_url("health")?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(2))
        .no_proxy()
        .build()?;
    for _ in 0..attempts {
        let health = client
            .get(url.clone())
            .send()
            .and_then(|response| response.error_for_status())
            .and_then(|response| response.json::<serde_json::Value>());
        if health.is_ok_and(|health| {
            health["status"] == "ok"
                && health["protocol_version"].is_u64()
                && health["version"] == version
        }) {
            return Ok(());
        }
        thread::sleep(delay);
    }
    bail!("session server {version} did not become healthy at {url}")
}

fn require_command(
    runner: &dyn CommandRunner,
    command: &str,
    arguments: &[&str],
) -> anyhow::Result<()> {
    let succeeded = runner
        .run(command, arguments)
        .with_context(|| format!("cannot execute {command}"))?;
    if !succeeded {
        // Its own words went to the terminal, which the guided setup's page
        // does not show.
        bail!(
            "{command} {} failed: the terminal running owpctl shows why",
            arguments.join(" ")
        );
    }
    Ok(())
}

fn plugin_is_owned(plugin_was_absent: bool, previous: Option<&InstallationState>) -> bool {
    plugin_was_absent || previous.is_some_and(|state| state.ownership.plugin)
}

/// A persisted phase other than `ready` means the previous install did not finish.
fn interrupted_phase(previous: Option<&InstallationState>) -> Option<&str> {
    previous
        .filter(|state| state.phase != "ready")
        .map(|state| state.phase.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{health_body, FakeServer};

    /// Answers one request with each response, in order.
    fn jellyfin_answering(
        responses: Vec<(&'static str, String)>,
    ) -> (JellyfinClient, thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let read = stream.read(&mut [0; 4096]).unwrap();
                assert!(read > 0);
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let client = JellyfinClient::new(url::Url::parse(&url).unwrap()).unwrap();
        (client, server)
    }

    fn plugin_version(version: &str) -> String {
        format!(r#"{{"id":"id","name":"WatchTogether","version":"{version}"}}"#)
    }

    #[test]
    fn a_restart_ends_when_the_installed_plugin_version_is_running() {
        let (client, server) = jellyfin_answering(vec![
            // Still the old process, then Jellyfin starting, then the new one.
            ("200 OK", plugin_version("0.8.0")),
            ("503 Service Unavailable", String::new()),
            ("404 Not Found", String::new()),
            ("200 OK", plugin_version("0.9.0")),
        ]);
        wait_for_plugin(&client, "0.9.0", 4, Duration::ZERO).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn a_restart_without_the_installed_plugin_is_an_error() {
        let (client, server) = jellyfin_answering(vec![
            ("200 OK", plugin_version("0.8.0")),
            ("200 OK", plugin_version("0.8.0")),
        ]);
        let error = wait_for_plugin(&client, "0.9.0", 2, Duration::ZERO).unwrap_err();
        assert!(error.to_string().contains("WatchTogether 0.9.0"), "{error}");
        server.join().unwrap();
    }

    /// The configuration a freshly installed plugin reports: its defaults.
    fn installed_defaults() -> serde_json::Value {
        serde_json::json!({
            "JwtSecret": "",
            "AllowInsecureNoAuth": false,
            "JwtAudience": "OpenWatchParty",
            "JwtIssuer": "Jellyfin",
            "TokenTtlSeconds": 3600,
            "InviteTtlSeconds": 3600,
            "SessionServerUrl": "",
            "AllowAutoDetectedSessionServer": false,
            "HideNativeSyncPlayButton": false,
            "PanelOpacity": 0.55
        })
    }

    fn configuration(secret: &str) -> PluginConfiguration {
        written(secret, None, &installed_defaults())
    }

    fn written(
        secret: &str,
        previous: Option<&serde_json::Value>,
        installed: &serde_json::Value,
    ) -> PluginConfiguration {
        let config =
            DesiredConfig::local(url::Url::parse("http://localhost:8096").unwrap()).unwrap();
        plugin_configuration(&config, secret, previous, installed).unwrap()
    }

    fn written_json(
        previous: Option<&serde_json::Value>,
        installed: &serde_json::Value,
    ) -> serde_json::Value {
        serde_json::to_value(written("new-secret", previous, installed)).unwrap()
    }

    #[test]
    fn plugin_configuration_keeps_the_settings_owpctl_does_not_manage() {
        let previous = serde_json::json!({
            "JwtSecret": "old-secret",
            "HideNativeSyncPlayButton": true,
            "PanelOpacity": 1
        });
        let written = written_json(Some(&previous), &installed_defaults());
        assert_eq!(written["HideNativeSyncPlayButton"], serde_json::json!(true));
        assert_eq!(written["PanelOpacity"], serde_json::json!(1));

        // With no previous configuration, the installed plugin's values stay.
        let mut installed = installed_defaults();
        installed["HideNativeSyncPlayButton"] = serde_json::json!(true);
        let written = written_json(None, &installed);
        assert_eq!(written["HideNativeSyncPlayButton"], serde_json::json!(true));
        assert_eq!(written["PanelOpacity"], serde_json::json!(0.55));
    }

    #[test]
    fn plugin_configuration_overwrites_the_settings_owpctl_manages() {
        let previous = serde_json::json!({
            "JwtSecret": "old-secret",
            "AllowInsecureNoAuth": true,
            "JwtAudience": "someone-else",
            "JwtIssuer": "someone-else",
            "TokenTtlSeconds": 60,
            "InviteTtlSeconds": 60,
            "SessionServerUrl": "ws://old.example:3000/ws",
            "AllowAutoDetectedSessionServer": true
        });
        let written = written_json(Some(&previous), &previous);
        assert_eq!(written["JwtSecret"], serde_json::json!("new-secret"));
        assert_eq!(written["AllowInsecureNoAuth"], serde_json::json!(false));
        assert_eq!(written["JwtAudience"], serde_json::json!("OpenWatchParty"));
        assert_eq!(written["JwtIssuer"], serde_json::json!("Jellyfin"));
        assert_eq!(written["TokenTtlSeconds"], serde_json::json!(3600));
        assert_eq!(written["InviteTtlSeconds"], serde_json::json!(3600));
        assert_eq!(
            written["SessionServerUrl"],
            serde_json::json!("ws://localhost:3000/ws")
        );
        assert_eq!(
            written["AllowAutoDetectedSessionServer"],
            serde_json::json!(false)
        );
    }

    #[test]
    fn plugin_configuration_falls_back_for_missing_or_wrongly_typed_settings() {
        let previous = serde_json::json!({
            "HideNativeSyncPlayButton": "true",
            "PanelOpacity": null,
            "RemovedSetting": true
        });
        let written = written_json(Some(&previous), &installed_defaults());
        assert_eq!(
            written["HideNativeSyncPlayButton"],
            serde_json::json!(false)
        );
        assert_eq!(written["PanelOpacity"], serde_json::json!(0.55));
        assert!(written.get("RemovedSetting").is_none());
    }

    #[test]
    fn an_upgrade_writes_the_new_plugin_settings_with_the_previous_values() {
        // Before the upgrade: an older plugin with a setting the new one dropped.
        let before = serde_json::json!({
            "JwtSecret": "old-secret",
            "HideNativeSyncPlayButton": true,
            "RemovedSetting": "kept by the old version"
        });
        // After the upgrade: the new plugin reports its own settings, including
        // one the older version did not have.
        let after = installed_defaults();
        let config =
            DesiredConfig::local(url::Url::parse("http://localhost:8096").unwrap()).unwrap();
        let mut posted = None;
        write_installed_plugin_configuration(
            &config,
            "new-secret",
            Some(&before),
            || Ok(after.clone()),
            |plugin_config| {
                posted = Some(serde_json::to_value(plugin_config)?);
                Ok(())
            },
        )
        .unwrap();

        let posted = posted.expect("the configuration is written");
        assert_eq!(posted["HideNativeSyncPlayButton"], serde_json::json!(true));
        assert_eq!(posted["PanelOpacity"], serde_json::json!(0.55));
        assert_eq!(posted["JwtSecret"], serde_json::json!("new-secret"));
        assert!(posted.get("RemovedSetting").is_none());
    }

    #[test]
    fn jellyfin_answering_health_is_not_the_session_server() {
        // Behind the documented proxy, /health on the public address is
        // Jellyfin's, and nothing listens where the server should.
        let jellyfin = FakeServer::start(|_| (200, "Healthy".to_string()));
        let mut config = DesiredConfig::local(jellyfin.url()).unwrap();
        config.session_server.public_websocket_url =
            url::Url::parse(&format!("ws://{}/ws", jellyfin.address)).unwrap();
        config.session_server.published_port = 1;
        assert!(wait_for_health(&config, "0.9.2", 2, Duration::ZERO).is_err());
    }

    #[test]
    fn only_the_deployed_version_of_the_session_server_is_healthy() {
        let server = FakeServer::start(|_| (200, health_body("0.9.2")));
        let mut config =
            DesiredConfig::local(url::Url::parse("https://media.example").unwrap()).unwrap();
        config.session_server.bind_address = "0.0.0.0".parse().unwrap();
        config.session_server.published_port = server.address.port();
        wait_for_health(&config, "0.9.2", 1, Duration::ZERO).unwrap();
        assert!(wait_for_health(&config, "1.0.0", 1, Duration::ZERO).is_err());
    }

    #[test]
    fn preexisting_plugin_is_not_claimed_during_upgrade() {
        assert!(!plugin_is_owned(false, None));
        assert!(plugin_is_owned(true, None));
        let mut state = InstallationState::new("0.3.2");
        state.ownership.plugin = true;
        assert!(plugin_is_owned(false, Some(&state)));
    }

    #[test]
    fn debug_output_redacts_the_jwt_secret() {
        let debug = format!("{:?}", configuration("super-secret-value"));
        assert!(!debug.contains("super-secret-value"));
        assert!(debug.contains("<redacted>"));
        assert!(debug.contains("JwtAudience"));
        assert!(!debug.contains("OpenWatchParty"));
    }

    #[test]
    fn malformed_configuration_roots_never_reach_the_writer() {
        let config =
            DesiredConfig::local(url::Url::parse("http://localhost:8096").unwrap()).unwrap();
        for malformed in [
            serde_json::Value::Null,
            serde_json::json!([]),
            serde_json::json!("corrupt"),
            serde_json::json!(7),
        ] {
            for (previous, installed) in [
                (Some(installed_defaults()), malformed.clone()),
                (Some(malformed.clone()), installed_defaults()),
                (None, malformed.clone()),
            ] {
                let mut posted = false;
                let result = write_installed_plugin_configuration(
                    &config,
                    "new-secret",
                    previous.as_ref(),
                    || Ok(installed),
                    |_| {
                        posted = true;
                        Ok(())
                    },
                );
                assert!(result.is_err());
                assert!(!posted);
            }
        }
    }

    #[test]
    fn numeric_narrowing_keeps_the_installed_value() {
        let installed = serde_json::json!({"Scale": 1});
        for value in [
            serde_json::json!(0.55),
            serde_json::json!(1.0),
            serde_json::json!(2147483648_i64),
            serde_json::json!(-2147483649_i64),
            serde_json::json!(u64::MAX),
        ] {
            let previous = serde_json::json!({"Scale": value});
            assert_eq!(
                written_json(Some(&previous), &installed)["Scale"],
                serde_json::json!(1)
            );
        }
        for value in [
            serde_json::json!(2),
            serde_json::json!(i32::MIN),
            serde_json::json!(i32::MAX),
        ] {
            let previous = serde_json::json!({"Scale": value});
            assert_eq!(written_json(Some(&previous), &installed)["Scale"], value);
        }
        let installed = serde_json::json!({"Scale": 0.55});
        let previous = serde_json::json!({"Scale": 0.75});
        assert_eq!(
            written_json(Some(&previous), &installed)["Scale"],
            serde_json::json!(0.75)
        );
    }

    #[test]
    fn changed_composites_are_not_assumed_to_have_the_same_schema() {
        for (current, previous) in [
            (serde_json::json!([1]), serde_json::json!(["old"])),
            (serde_json::json!([]), serde_json::json!(["unknown schema"])),
            (
                serde_json::json!({"Size": 1}),
                serde_json::json!({"Size": "old"}),
            ),
            (
                serde_json::json!({"Size": 1}),
                serde_json::json!({"Removed": 1}),
            ),
            (
                serde_json::Value::Null,
                serde_json::json!({"unknown": true}),
            ),
        ] {
            let installed = serde_json::json!({"FutureSetting": current});
            let previous = serde_json::json!({"FutureSetting": previous});
            assert_eq!(
                written_json(Some(&previous), &installed)["FutureSetting"],
                current
            );
        }
    }

    #[test]
    fn debug_redacts_future_scalar_and_nested_secrets() {
        let installed = serde_json::json!({
            "FutureApiKey": "private-api-key", "FutureSettings": {"Password": "private-password"},
            "FutureTokens": ["private-token"], "PrivateNumericCode": 123456789
        });
        let debug = format!("{:?}", written("private-jwt", None, &installed));
        for secret in [
            "private-api-key",
            "private-password",
            "private-token",
            "123456789",
            "private-jwt",
        ] {
            assert!(!debug.contains(secret));
        }
        assert!(debug.contains("FutureApiKey"));
    }

    #[test]
    fn interrupted_phase_is_detected_for_resume() {
        assert_eq!(interrupted_phase(None), None);
        let mut state = InstallationState::new("0.3.3");
        state.phase = "installing".to_string();
        assert_eq!(interrupted_phase(Some(&state)), Some("installing"));
        state.phase = "failed".to_string();
        assert_eq!(interrupted_phase(Some(&state)), Some("failed"));
        state.phase = "ready".to_string();
        assert_eq!(interrupted_phase(Some(&state)), None);
    }

    #[test]
    fn version_is_limited_to_a_safe_character_set() {
        assert!(validate_version("0.3.3").is_ok());
        assert!(validate_version("0.3.3-rc.1_build2").is_ok());
        assert!(validate_version("").is_err());
        assert!(validate_version(&"9".repeat(65)).is_err());
        assert!(validate_version("0.3.3\n    privileged: true").is_err());
        assert!(validate_version("0.3.3\"").is_err());
        assert!(plan("0.3.3\n  privileged: true").is_err());
    }
}

#[cfg(test)]
mod install_tests;
