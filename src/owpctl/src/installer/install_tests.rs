use std::{os::unix::fs::PermissionsExt, path::PathBuf};

use super::*;
use crate::testing::{health_body, jellyfin, FakeRunner, FakeServer, JellyfinData, TOKEN};
use std::sync::{Arc, Mutex};

struct Machine {
    root: tempfile::TempDir,
    paths: Paths,
    config: DesiredConfig,
    jellyfin: FakeServer,
    data: Arc<Mutex<JellyfinData>>,
    runner: FakeRunner,
    _session: FakeServer,
}

fn machine() -> Machine {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::resolve(crate::cli::ScopeArg::User, Some(root.path())).unwrap();
    let (jellyfin, data) = jellyfin();
    let session = FakeServer::start(|_| (200, health_body(crate::VERSION)));
    let mut config = DesiredConfig::local(jellyfin.url()).unwrap();
    config.session_server.published_port = session.address.port();
    config.jellyfin.runtime = JellyfinRuntime::Docker {
        container: "jellyfin".into(),
    };
    let runner = FakeRunner::new(data.clone());
    Machine {
        root,
        paths,
        config,
        jellyfin,
        data,
        runner,
        _session: session,
    }
}

/// Runs an installation; returns its events and where it backed up.
fn run(
    machine: &Machine,
    save_config: bool,
) -> (
    anyhow::Result<InstallationState>,
    Vec<(Operation, Progress)>,
    Option<PathBuf>,
) {
    let mut events = Vec::new();
    let mut host = Host {
        runner: &machine.runner,
        attempts: 2,
        delay: Duration::ZERO,
        save_config,
        backup: None,
    };
    let result = install_with(
        &machine.paths,
        &machine.config,
        crate::VERSION,
        TOKEN,
        &mut host,
        &mut |operation, progress| events.push((operation, progress)),
    );
    (result, events, host.backup)
}

fn secret(paths: &Paths) -> String {
    secrets::parse_env_secret(&fs::read_to_string(&paths.secrets_file).unwrap()).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn commands(machine: &Machine, part: &str) -> usize {
    let commands = machine.runner.commands.lock().unwrap();
    commands.iter().filter(|line| line.contains(part)).count()
}

#[test]
fn a_new_installation_reports_each_step_as_it_runs() {
    let machine = machine();
    let (result, events, backup) = run(&machine, true);
    assert_eq!(result.unwrap().phase, "ready");
    assert!(backup.is_none());
    let steps: Vec<_> = events
        .iter()
        .map(|(operation, progress)| (*operation, matches!(progress, Progress::Done(_))))
        .collect();
    let expected: Vec<_> = Operation::ALL
        .into_iter()
        .flat_map(|operation| [(operation, false), (operation, true)])
        .collect();
    assert_eq!(steps, expected);
    assert!(events
        .iter()
        .all(|(_, progress)| !matches!(progress, Progress::Failed(_))));
    assert_eq!(
        machine.data.lock().unwrap().configuration["JwtSecret"],
        secret(&machine.paths)
    );
    assert_eq!(commands(&machine, "docker restart jellyfin"), 1);
    assert_eq!(commands(&machine, "up -d"), 1);
    assert_eq!(mode(&machine.paths.secrets_file), 0o600);
    assert!(machine.paths.config_file.exists());
}

#[test]
fn an_existing_installation_is_backed_up_before_anything_changes() {
    let machine = machine();
    {
        let mut data = machine.data.lock().unwrap();
        data.plugin = Some(crate::VERSION.into());
        data.configuration["JwtSecret"] = "the-old-secret".into();
    }
    fs::create_dir_all(&machine.paths.config_dir).unwrap();
    fs::write(&machine.paths.config_file, "# the old configuration\n").unwrap();
    // Wider than it should be: the copy must not be.
    fs::write(
        &machine.paths.secrets_file,
        secrets::env_file("the-old-secret"),
    )
    .unwrap();
    fs::set_permissions(
        &machine.paths.secrets_file,
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();

    let (result, _, backup) = run(&machine, true);
    result.unwrap();
    let backup = backup.unwrap();
    assert!(backup.starts_with(&machine.paths.backup_dir));
    assert_eq!(mode(&backup), 0o700);
    for file in ["owpctl.toml", "secrets.env", "plugin-configuration.json"] {
        assert_eq!(mode(&backup.join(file)), 0o600, "{file}");
    }
    assert_eq!(
        fs::read_to_string(backup.join("owpctl.toml")).unwrap(),
        "# the old configuration\n"
    );
    assert!(fs::read_to_string(backup.join("plugin-configuration.json"))
        .unwrap()
        .contains("the-old-secret"));
    // The same secret, and no second download of the same version.
    assert_eq!(secret(&machine.paths), "the-old-secret");
    assert_eq!(machine.data.lock().unwrap().downloads, 0);
    drop(machine.root);
}

#[test]
fn a_failure_names_its_step_and_a_retry_resumes() {
    let machine = machine();
    *machine.runner.failing.lock().unwrap() = Some("up -d");
    let (result, events, _) = run(&machine, true);
    assert!(result.is_err());
    let (operation, progress) = events.last().unwrap();
    assert_eq!(*operation, Operation::SessionServer);
    assert!(matches!(progress, Progress::Failed(error) if error.contains("docker compose")));
    let state: InstallationState = crate::storage::read_json(&machine.paths.state_file).unwrap();
    assert_eq!(state.phase, "failed");
    let first = secret(&machine.paths);

    *machine.runner.failing.lock().unwrap() = None;
    let (result, _, backup) = run(&machine, true);
    result.unwrap();
    assert!(backup.is_some());
    assert_eq!(secret(&machine.paths), first);
    assert_eq!(machine.data.lock().unwrap().downloads, 1);
}

#[test]
fn a_retry_after_a_failed_restart_only_restarts() {
    let machine = machine();
    *machine.runner.failing.lock().unwrap() = Some("restart");
    let (result, events, _) = run(&machine, true);
    assert!(result.is_err());
    assert_eq!(events.last().unwrap().0, Operation::Plugin);
    *machine.runner.failing.lock().unwrap() = None;
    run(&machine, true).0.unwrap();
    assert_eq!(machine.data.lock().unwrap().downloads, 1);
    assert_eq!(commands(&machine, "docker restart jellyfin"), 2);
}

#[test]
fn an_unreachable_plugin_stops_the_installation_before_any_write() {
    let machine = machine();
    machine.data.lock().unwrap().info_status = Some(500);
    let (result, events, _) = run(&machine, true);
    assert!(format!("{:#}", result.unwrap_err()).contains("HTTP 500"));
    assert_eq!(events.last().unwrap().0, Operation::Docker);
    for path in [&machine.paths.state_file, &machine.paths.config_file] {
        assert!(!path.exists());
    }
    assert!(machine
        .jellyfin
        .requests()
        .iter()
        .all(|request| request.method == "GET"));
}

#[test]
fn backups_taken_in_the_same_second_do_not_overwrite_each_other() {
    let machine = machine();
    crate::storage::atomic_write(&machine.paths.secrets_file, b"one", true).unwrap();
    let first = crate::maintenance::backup(&machine.paths, None).unwrap();
    crate::storage::atomic_write(&machine.paths.secrets_file, b"two", true).unwrap();
    let second = crate::maintenance::backup(&machine.paths, None).unwrap();
    assert_ne!(first, second);
    assert_eq!(fs::read(first.join("secrets.env")).unwrap(), b"one");
}
