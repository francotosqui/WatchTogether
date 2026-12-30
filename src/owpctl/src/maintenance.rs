use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{bail, Context};
use chrono::Utc;

use crate::{
    config::DesiredConfig, jellyfin::JellyfinClient, paths::Paths, secrets,
    state::InstallationState,
};

/// A number in the range the session server starts with.
fn in_range(key: &str, value: &str, low: u32, high: u32) -> anyhow::Result<u32> {
    value
        .parse()
        .ok()
        .filter(|number| (low..=high).contains(number))
        .with_context(|| format!("{key} must be an integer from {low} to {high}"))
}

pub fn apply_values(config: &mut DesiredConfig, values: &[String]) -> anyhow::Result<()> {
    for value in values {
        let (key, value) = value
            .split_once('=')
            .with_context(|| format!("expected key=value, got {value}"))?;
        match key {
            "session.public-url" => {
                config.session_server.public_websocket_url = url::Url::parse(value)?
            }
            "session.log-level" => {
                crate::compose::validate_log_level(value)?;
                config.session_server.log_level = value.to_string()
            }
            "session.published-port" => {
                let previous = config.session_server.published_port;
                let next = value.parse()?;
                if config
                    .session_server
                    .public_websocket_url
                    .port_or_known_default()
                    == Some(previous)
                {
                    config
                        .session_server
                        .public_websocket_url
                        .set_port(Some(next))
                        .map_err(|_| anyhow::anyhow!("cannot update WebSocket port"))?;
                }
                config.session_server.published_port = next;
            }
            "session.max-connections" => config.session_server.max_connections = value.parse()?,
            "session.max-connections-per-ip" => {
                config.session_server.max_connections_per_ip = value.parse()?
            }
            "session.max-participants-per-room" => {
                config.session_server.max_participants_per_room = in_range(key, value, 2, 100)?
            }
            "session.max-queue-items" => {
                config.session_server.max_queue_items = in_range(key, value, 1, 100)?
            }
            "session.max-rooms" => config.session_server.max_rooms = in_range(key, value, 0, 1000)?,
            "session.max-rooms-per-user" => {
                config.session_server.max_rooms_per_user = in_range(key, value, 0, 100)?
            }
            "session.room-idle-timeout-minutes" => {
                config.session_server.room_idle_timeout_minutes = value
                    .parse()
                    .ok()
                    .filter(|minutes| *minutes == 0 || (5..=1440).contains(minutes))
                    .with_context(|| format!("{key} must be 0 or an integer from 5 to 1440"))?
            }
            "session.auth-mode" if matches!(value, "hs256" | "hybrid" | "asymmetric") => {
                config.session_server.auth_mode = value.to_string()
            }
            "jellyfin.base-url" => config.jellyfin.base_url = url::Url::parse(value)?,
            "jellyfin.public-origin" => config.jellyfin.public_origin = url::Url::parse(value)?,
            "plugin.token-ttl" => config.plugin.token_ttl_seconds = value.parse()?,
            "plugin.invite-ttl" => config.plugin.invite_ttl_seconds = value.parse()?,
            _ => bail!("unsupported configuration key: {key}"),
        }
    }
    Ok(())
}

pub fn configure(
    paths: &Paths,
    values: &[String],
    rotate_secret: bool,
    token_file: Option<&Path>,
    dry_run: bool,
) -> anyhow::Result<DesiredConfig> {
    let original_config: DesiredConfig = crate::storage::read_toml(&paths.config_file)?;
    let mut config = original_config.clone();
    apply_values(&mut config, values)?;
    if dry_run {
        return Ok(config);
    }
    let installed = paths.state_file.exists();
    if !installed {
        crate::storage::write_toml(&paths.config_file, &config)?;
        return Ok(config);
    }
    let original_secret_file = fs::read(&paths.secrets_file)?;
    let original_compose = fs::read(&paths.compose_file)?;
    let state: InstallationState = crate::storage::read_json(&paths.state_file)?;
    let token = if rotate_secret || !values.is_empty() {
        Some(JellyfinClient::token_from_file(token_file.context(
            "--api-token-file is required to configure the plugin",
        )?)?)
    } else {
        None
    };
    let client = token
        .map(|token| {
            JellyfinClient::new(config.jellyfin.base_url.clone())
                .map(|client| client.with_token(token))
        })
        .transpose()?;
    let original_plugin: Option<serde_json::Value> = client
        .as_ref()
        .map(JellyfinClient::plugin_configuration)
        .transpose()?;
    // Validate before local mutations or rollback: a corrupt root must never
    // be posted back to Jellyfin, even as the rollback payload.
    if let Some(plugin) = &original_plugin {
        crate::installer::configuration_object(plugin)?;
    }

    let operation = (|| -> anyhow::Result<()> {
        crate::storage::write_toml(&paths.config_file, &config)?;
        let secret = if rotate_secret {
            let secret = secrets::generate_jwt_secret();
            crate::storage::atomic_write(
                &paths.secrets_file,
                secrets::env_file(&secret).as_bytes(),
                true,
            )?;
            secret
        } else {
            secrets::parse_env_secret(&fs::read_to_string(&paths.secrets_file)?)?
        };
        crate::storage::atomic_write(
            &paths.compose_file,
            crate::compose::render(
                &config,
                &state.image_reference,
                &paths.secrets_file,
                &paths.trust_store,
            )?
            .as_bytes(),
            false,
        )?;
        if let (Some(client), Some(current)) = (&client, &original_plugin) {
            client.update_plugin_configuration(&crate::installer::plugin_configuration(
                &config,
                &secret,
                Some(current),
                current,
            )?)?;
        }
        crate::installer::compose(paths, &["up", "-d", "--remove-orphans"])?;
        Ok(())
    })();
    if let Err(error) = operation {
        let _ = crate::storage::write_toml(&paths.config_file, &original_config);
        let _ = crate::storage::atomic_write(&paths.secrets_file, &original_secret_file, true);
        let _ = crate::storage::atomic_write(&paths.compose_file, &original_compose, false);
        if let (Some(client), Some(plugin)) = (&client, &original_plugin) {
            let _ = client.update_plugin_configuration(plugin);
        }
        let _ = crate::installer::compose(paths, &["up", "-d", "--remove-orphans"]);
        return Err(error.context("configuration failed and rollback was attempted"));
    }
    Ok(config)
}

/// Copies owpctl's files. The copies hold the secret, so only their owner can
/// read them, whatever the originals allow.
pub fn backup(paths: &Paths, output: Option<&Path>) -> anyhow::Result<PathBuf> {
    let directory = match output {
        Some(directory) => {
            // A folder the person already has keeps its permissions.
            if !directory.exists() {
                fs::create_dir_all(directory)?;
                restrict(directory, 0o700)?;
            }
            directory.to_path_buf()
        }
        None => new_backup_directory(&paths.backup_dir)?,
    };
    for source in [
        &paths.config_file,
        &paths.secrets_file,
        &paths.state_file,
        &paths.compose_file,
        &paths.trust_store,
    ] {
        if source.exists() {
            let contents =
                fs::read(source).with_context(|| format!("cannot read {}", source.display()))?;
            crate::storage::atomic_write(
                &directory.join(source.file_name().unwrap()),
                &contents,
                true,
            )?;
        }
    }
    Ok(directory)
}

/// A folder named after the time, never one that already holds a backup.
fn new_backup_directory(parent: &Path) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    for number in 1.. {
        let directory = parent.join(match number {
            1 => stamp.clone(),
            _ => format!("{stamp}-{number}"),
        });
        match fs::create_dir(&directory) {
            Ok(()) => {
                restrict(&directory, 0o700)?;
                return Ok(directory);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    unreachable!("the numbers do not run out")
}

fn restrict(path: &Path, mode: u32) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

pub fn uninstall(
    paths: &Paths,
    config: &DesiredConfig,
    token_file: Option<&Path>,
    keep_config: bool,
) -> anyhow::Result<()> {
    let state: InstallationState = crate::storage::read_json(&paths.state_file)?;
    if state.ownership.session_server && paths.compose_file.exists() {
        crate::installer::compose(paths, &["down", "--remove-orphans"])?;
    }
    if state.ownership.plugin {
        let token_file = token_file.context("--api-token-file is required to remove the plugin")?;
        let token = JellyfinClient::token_from_file(token_file)?;
        JellyfinClient::new(config.jellyfin.base_url.clone())?
            .with_token(token)
            .uninstall_plugin()?;
    }
    for path in [&paths.state_file, &paths.compose_file] {
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    if !keep_config {
        for path in [&paths.config_file, &paths.secrets_file] {
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_plugin_configuration_aborts_before_mutation_or_rollback_post() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            sync::{
                atomic::{AtomicBool, Ordering},
                Arc,
            },
            thread,
            time::Duration,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let finished = Arc::new(AtomicBool::new(false));
        let server_finished = finished.clone();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            while !server_finished.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut request = String::new();
                        BufReader::new(&mut stream).read_line(&mut request).unwrap();
                        requests.push(request);
                        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnull").unwrap();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("mock server failed: {error}"),
                }
            }
            requests
        });

        let root = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(crate::cli::ScopeArg::User, Some(root.path())).unwrap();
        let config =
            DesiredConfig::local(url::Url::parse(&format!("http://{address}")).unwrap()).unwrap();
        crate::storage::write_toml(&paths.config_file, &config).unwrap();
        crate::storage::write_json(&paths.state_file, &InstallationState::new("0.6.0")).unwrap();
        crate::storage::atomic_write(
            &paths.secrets_file,
            secrets::env_file(&secrets::generate_jwt_secret()).as_bytes(),
            true,
        )
        .unwrap();
        crate::storage::atomic_write(&paths.compose_file, b"original compose", false).unwrap();
        let token_file = root.path().join("token");
        fs::write(&token_file, "test-token").unwrap();
        let files = [&paths.config_file, &paths.secrets_file, &paths.compose_file];
        let before: Vec<_> = files.iter().map(|file| fs::read(file).unwrap()).collect();

        let result = configure(
            &paths,
            &["plugin.token-ttl=7200".to_string()],
            true,
            Some(&token_file),
            false,
        );
        finished.store(true, Ordering::SeqCst);
        let requests = server.join().unwrap();
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("plugin configuration must be a JSON object"));
        assert_eq!(requests.len(), 1);
        assert!(requests[0].starts_with("GET /Plugins/"));
        for (file, original) in files.iter().zip(before) {
            assert_eq!(fs::read(file).unwrap(), original);
        }
    }

    #[test]
    fn configuration_keys_are_allowlisted() {
        let mut config =
            DesiredConfig::local(url::Url::parse("http://localhost:8096").unwrap()).unwrap();
        apply_values(
            &mut config,
            &[
                "session.max-connections=512".to_string(),
                "session.published-port=39010".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(config.session_server.max_connections, 512);
        assert_eq!(
            config.session_server.public_websocket_url.port(),
            Some(39010)
        );
        assert!(apply_values(&mut config, &["jwt.secret=leak".to_string()]).is_err());
    }

    #[test]
    fn room_limits_are_set_within_the_server_ranges() {
        let mut config =
            DesiredConfig::local(url::Url::parse("http://localhost:8096").unwrap()).unwrap();
        for (key, accepted, refused, message) in [
            (
                "session.max-participants-per-room",
                [2, 100],
                vec!["1", "101"],
                "must be an integer from 2 to 100",
            ),
            (
                "session.max-queue-items",
                [1, 100],
                vec!["0", "101"],
                "must be an integer from 1 to 100",
            ),
            (
                "session.max-rooms",
                [0, 1000],
                vec!["1001", "-1"],
                "must be an integer from 0 to 1000",
            ),
            (
                "session.max-rooms-per-user",
                [0, 100],
                vec!["101", "many"],
                "must be an integer from 0 to 100",
            ),
            (
                "session.room-idle-timeout-minutes",
                [5, 1440],
                vec!["4", "1441", ""],
                "must be 0 or an integer from 5 to 1440",
            ),
        ] {
            for value in accepted {
                apply_values(&mut config, &[format!("{key}={value}")]).unwrap();
            }
            for value in refused {
                let error = apply_values(&mut config, &[format!("{key}={value}")]).unwrap_err();
                assert_eq!(error.to_string(), format!("{key} {message}"), "{value:?}");
            }
        }
        apply_values(
            &mut config,
            &["session.room-idle-timeout-minutes=0".to_string()],
        )
        .unwrap();
        let server = &config.session_server;
        assert_eq!(
            (
                server.max_participants_per_room,
                server.max_queue_items,
                server.max_rooms,
                server.max_rooms_per_user,
                server.room_idle_timeout_minutes,
            ),
            (100, 100, 1000, 100, 0)
        );
    }
}
