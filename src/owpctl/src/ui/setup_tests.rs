use std::{
    net::TcpListener,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use reqwest::{blocking::Client, header, StatusCode};
use serde_json::{json, Value};

use super::*;
use crate::testing::{
    jellyfin, session_server, FakeRunner, FakeServer, JellyfinData, JWT, PASSWORD, TOKEN,
};

/// Docker as the wizard sees it: `compose up` starts the fake session server,
/// and `docker pull` waits while the test holds `gate`.
struct Docker {
    fake: FakeRunner,
    port: Arc<Mutex<u16>>,
    gate: Arc<Mutex<()>>,
    started: Mutex<bool>,
}

impl CommandRunner for Docker {
    fn run(&self, program: &str, arguments: &[&str]) -> std::io::Result<bool> {
        if arguments.first() == Some(&"pull") {
            drop(self.gate.lock().unwrap());
        }
        let succeeded = self.fake.run(program, arguments)?;
        let mut started = self.started.lock().unwrap();
        if succeeded && arguments.contains(&"up") && !*started {
            session_server(TcpListener::bind((
                "127.0.0.1",
                *self.port.lock().unwrap(),
            ))?);
            *started = true;
        }
        Ok(succeeded)
    }

    fn read(&self, program: &str, arguments: &[&str]) -> std::io::Result<Option<String>> {
        self.fake.read(program, arguments)
    }
}

struct Wizard {
    base: String,
    client: Client,
    root: tempfile::TempDir,
    paths: Paths,
    jellyfin: FakeServer,
    data: Arc<Mutex<JellyfinData>>,
    docker: FakeRunner,
    gate: Arc<Mutex<()>>,
    /// The session server's port, free until `compose up`.
    port: u16,
    /// Stands for the public address: the proxy in front of the server.
    proxy: u16,
    coordinator: Arc<SetupCoordinator>,
    /// Every response body, to look for secrets in.
    seen: Mutex<String>,
}

fn wizard_with(dry_run: bool, idle_limit: Duration) -> Wizard {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::resolve(crate::cli::ScopeArg::User, Some(root.path())).unwrap();
    let (jellyfin, data) = jellyfin();
    let port = crate::testing::free_port();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    session_server(proxy);
    let docker = FakeRunner::new(data.clone());
    let gate = Arc::new(Mutex::new(()));
    let runner = Docker {
        fake: docker.clone(),
        port: Arc::new(Mutex::new(port)),
        gate: gate.clone(),
        started: Mutex::new(false),
    };
    let coordinator = Arc::new(SetupCoordinator::new(
        paths.clone(),
        dry_run,
        Machine {
            runner: Arc::new(runner),
            attempts: 2,
            delay: Duration::ZERO,
            idle_limit,
        },
    ));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let app = crate::ui::tests::app(coordinator.clone(), address.port());
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, app).await.unwrap();
            });
    });
    Wizard {
        base: format!("http://{address}"),
        client: Client::new(),
        root,
        paths,
        jellyfin,
        data,
        docker,
        gate,
        port,
        proxy: proxy_port,
        coordinator,
        seen: Mutex::default(),
    }
}

fn wizard() -> Wizard {
    wizard_with(false, IDLE_LIMIT)
}

impl Wizard {
    fn answer(&self, response: reqwest::blocking::Response) -> (StatusCode, Value) {
        let status = response.status();
        let text = response.text().unwrap();
        self.seen.lock().unwrap().push_str(&text);
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn post(&self, route: &str, body: Value) -> (StatusCode, Value) {
        let response = self
            .client
            .post(format!("{}/api/setup/{route}", self.base))
            .header(header::COOKIE, "owp_ui=session-secret")
            .header("x-owp-csrf", "1")
            .header(header::ORIGIN, &self.base)
            .json(&body)
            .send()
            .unwrap();
        self.answer(response)
    }

    fn state(&self) -> Value {
        let response = self
            .client
            .get(format!("{}/api/setup", self.base))
            .header(header::COOKIE, "owp_ui=session-secret")
            .header("x-owp-csrf", "1")
            .send()
            .unwrap();
        let (status, state) = self.answer(response);
        assert_eq!(status, StatusCode::OK);
        state
    }

    fn connect(&self) -> (StatusCode, Value) {
        self.post(
            "connect",
            json!({"url": self.jellyfin.url(), "username": "admin", "password": PASSWORD}),
        )
    }

    fn addresses(&self, session: &str) -> Value {
        json!({
            "public_url": format!("http://127.0.0.1:{}", self.proxy),
            "session": session,
            "proxy_location": "host",
            "runtime": "docker",
            "name": "jellyfin",
            "port": self.port,
            "log_level": "info",
        })
    }

    fn planned(&self, session: &str) {
        assert_eq!(self.connect().0, StatusCode::OK);
        let (status, state) = self.post("addresses", self.addresses(session));
        assert_eq!(status, StatusCode::OK, "{state}");
    }

    fn wait_for_job(&self) -> Value {
        let start = Instant::now();
        loop {
            let state = self.state();
            if state["phase"] != "installing" {
                return state;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{state}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn logged_out(&self) -> usize {
        let requests = self.jellyfin.requests();
        requests
            .iter()
            .filter(|request| request.path == "/Sessions/Logout")
            .count()
    }
}

fn statuses(state: &Value) -> Vec<(&str, &str)> {
    state["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["id"].as_str().unwrap(),
                step["status"].as_str().unwrap(),
            )
        })
        .collect()
}

fn files_under(directory: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| {
            if entry.path().is_dir() {
                files_under(&entry.path())
            } else {
                vec![entry.path()]
            }
        })
        .collect()
}

#[test]
fn a_whole_setup_never_shows_a_secret() {
    let wizard = wizard();
    let state = wizard.state();
    assert_eq!(state["phase"], "disconnected");
    assert_eq!(state["dry_run"], false);
    assert_eq!(state["configured"], false);
    assert_eq!(state["suggested"]["port"], 3000);
    assert_eq!(state["operations"].as_array().unwrap().len(), 5);

    let (status, body) = wizard.post(
        "connect",
        json!({"url": wizard.jellyfin.url(), "username": "admin", "password": "wrong-password"}),
    );
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "wrong user name or password");
    // A mistyped request does not get its values back.
    let (status, _) = wizard.post("connect", json!({"url": 1, "password": PASSWORD}));
    assert!(status.is_client_error());

    let (status, state) = wizard.connect();
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["phase"], "connected");
    assert_eq!(state["jellyfin"]["user"], "admin");
    assert_eq!(state["jellyfin"]["server_name"], "Home");
    assert!(state["jellyfin"].get("plugin_version").is_none());
    assert_eq!(wizard.post("install", json!({})).0, StatusCode::CONFLICT);
    assert_eq!(wizard.post("verify", json!({})).0, StatusCode::CONFLICT);

    let (status, state) = wizard.post("addresses", wizard.addresses("proxy"));
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["phase"], "planned");
    let addresses = &state["addresses"];
    assert_eq!(
        addresses["websocket_url"],
        format!("ws://127.0.0.1:{}/ws", wizard.proxy)
    );
    assert_eq!(addresses["listen"], format!("127.0.0.1:{}", wizard.port));
    assert_eq!(addresses["upstream"], addresses["listen"]);
    assert!(addresses["snippets"]["caddy"].is_string());
    assert!(!wizard.paths.config_file.exists());

    let (status, _) = wizard.post("install", json!({}));
    assert_eq!(status, StatusCode::ACCEPTED);
    let state = wizard.wait_for_job();
    assert_eq!(state["phase"], "installed", "{state}");
    assert!(statuses(&state).iter().all(|(_, status)| *status == "done"));
    assert_eq!(state["jellyfin"]["plugin_version"], crate::VERSION);

    let (status, state) = wizard.post("verify", json!({}));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["phase"], "verified", "{state}");
    assert!(state["verification"]
        .as_array()
        .unwrap()
        .iter()
        .any(|check| check["id"] == "websocket" && check["status"] == "pass"));

    let (_, state) = wizard.post("addresses", wizard.addresses("proxy"));
    assert_eq!(state["phase"], "planned");
    let (status, state) = wizard.post("disconnect", json!({}));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["phase"], "disconnected");
    assert!(state.get("jellyfin").is_none());
    assert_eq!(wizard.logged_out(), 1);

    let secret = crate::secrets::parse_env_secret(
        &std::fs::read_to_string(&wizard.paths.secrets_file).unwrap(),
    )
    .unwrap();
    let (config, installed) = crate::diagnostics::load(&wizard.paths).unwrap();
    let report = crate::diagnostics::run(config.as_ref(), installed.as_ref(), None);
    let bundle =
        crate::diagnostics::bundle(&report, config.as_ref(), installed.as_ref(), None).to_string();
    let mut shown = wizard.seen.lock().unwrap().clone() + &bundle;
    // Every file but the two that exist to hold the secret.
    for file in files_under(wizard.root.path()) {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if name != "secrets.env" && name != "plugin-configuration.json" {
            shown += &std::fs::read_to_string(file).unwrap();
        }
    }
    for value in [PASSWORD, "wrong-password", TOKEN, JWT, &secret] {
        assert!(!shown.contains(value), "{value}");
    }
}

#[test]
fn one_job_at_a_time_and_a_failure_can_be_retried() {
    let wizard = wizard_with(false, Duration::from_secs(1));
    wizard.planned("proxy");
    *wizard.docker.failing.lock().unwrap() = Some("up -d");
    let held = wizard.gate.lock().unwrap();
    assert_eq!(wizard.post("install", json!({})).0, StatusCode::ACCEPTED);
    for route in ["install", "disconnect", "verify"] {
        assert_eq!(
            wizard.post(route, json!({})).0,
            StatusCode::CONFLICT,
            "{route}"
        );
    }
    assert_eq!(wizard.connect().0, StatusCode::CONFLICT);
    // Longer than the idle limit: never while installing.
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(wizard.state()["phase"], "installing");
    drop(held);
    let state = wizard.wait_for_job();
    assert_eq!(state["phase"], "failed");
    assert!(state["error"].as_str().unwrap().contains("docker compose"));
    assert_eq!(
        statuses(&state),
        [
            ("docker", "done"),
            ("plugin", "done"),
            ("secret", "done"),
            ("session_server", "failed"),
            ("verify", "pending"),
        ]
    );

    *wizard.docker.failing.lock().unwrap() = None;
    assert_eq!(wizard.post("install", json!({})).0, StatusCode::ACCEPTED);
    let state = wizard.wait_for_job();
    assert_eq!(state["phase"], "installed", "{state}");
    assert!(state["backup"].is_string());
    assert_eq!(wizard.data.lock().unwrap().downloads, 1);
}

#[test]
fn a_wrong_container_or_unit_name_is_refused_before_installing() {
    let wizard = wizard();
    assert_eq!(wizard.connect().0, StatusCode::OK);
    for (runtime, name, failing, expected) in [
        ("docker", "other", "container inspect other", "no container"),
        ("systemd", "other.service", "cat other.service", "no unit"),
    ] {
        *wizard.docker.failing.lock().unwrap() = Some(failing);
        let mut addresses = wizard.addresses("proxy");
        addresses["runtime"] = json!(runtime);
        addresses["name"] = json!(name);
        let (status, state) = wizard.post("addresses", addresses);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            state["error"].as_str().unwrap().contains(expected),
            "{state}"
        );
        assert_eq!(
            wizard.post("install", json!({})).0,
            StatusCode::CONFLICT,
            "{runtime}"
        );
    }
    assert!(!wizard.paths.config_file.exists());
}

#[test]
fn without_a_proxy_the_installation_ends_by_verifying() {
    let wizard = wizard();
    wizard.planned("direct");
    let state = wizard.state();
    assert!(state["addresses"].get("snippets").is_none());
    assert!(state["addresses"].get("upstream").is_none());
    assert_eq!(wizard.post("install", json!({})).0, StatusCode::ACCEPTED);
    let state = wizard.wait_for_job();
    assert_eq!(state["phase"], "verified", "{state}");
}

#[test]
fn a_dry_run_answers_with_the_plan_and_changes_nothing() {
    let wizard = wizard_with(true, IDLE_LIMIT);
    wizard.planned("proxy");
    let (status, body) = wizard.post("install", json!({}));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["phase"], "planned");
    assert_eq!(body["plan"]["version"], crate::VERSION);
    assert!(files_under(wizard.root.path()).is_empty());
    assert!(wizard
        .jellyfin
        .requests()
        .iter()
        .all(|request| request.method == "GET" || request.path == "/Users/AuthenticateByName"));
}

#[test]
fn an_unused_session_ends_and_signs_out() {
    let wizard = wizard_with(false, Duration::from_secs(1));
    assert_eq!(wizard.connect().0, StatusCode::OK);
    // Polling is not use.
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(100));
        wizard.state();
    }
    assert_eq!(wizard.state()["phase"], "disconnected");
    let start = Instant::now();
    while wizard.logged_out() == 0 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
    let (status, _) = wizard.post("addresses", wizard.addresses("proxy"));
    assert_eq!(status, StatusCode::CONFLICT);
}

#[test]
fn setup_routes_need_the_session_the_csrf_header_and_the_origin() {
    let wizard = wizard();
    let port = wizard.base.rsplit(':').next().unwrap();
    let routes = ["connect", "addresses", "install", "verify", "disconnect"];
    let status = |method: reqwest::Method, path: String, headers: &[(&str, String)]| {
        let mut request = wizard
            .client
            .request(method, format!("{}{path}", wizard.base));
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        request.send().unwrap().status()
    };
    let cookie = ("cookie", "owp_ui=session-secret".to_string());
    let csrf = ("x-owp-csrf", "1".to_string());
    let origin = ("origin", wizard.base.clone());
    for headers in [
        vec![csrf.clone()],
        vec![cookie.clone()],
        vec![("cookie", "owp_ui=wrong".to_string()), csrf.clone()],
    ] {
        assert_eq!(
            status(reqwest::Method::GET, "/api/setup".into(), &headers),
            StatusCode::FORBIDDEN
        );
    }
    for route in routes {
        let path = format!("/api/setup/{route}");
        for headers in [
            vec![csrf.clone(), origin.clone()],
            vec![cookie.clone(), origin.clone()],
            vec![cookie.clone(), csrf.clone()],
            vec![cookie.clone(), csrf.clone(), ("origin", "null".to_string())],
            vec![
                cookie.clone(),
                csrf.clone(),
                ("origin", format!("http://evil.example:{port}")),
            ],
        ] {
            assert_eq!(
                status(reqwest::Method::POST, path.clone(), &headers),
                StatusCode::FORBIDDEN,
                "{route} {headers:?}"
            );
        }
    }
    let localhost = ("origin", format!("http://localhost:{port}"));
    assert_eq!(
        status(
            reqwest::Method::POST,
            "/api/setup/disconnect".into(),
            &[cookie, csrf, localhost]
        ),
        StatusCode::OK
    );
    let (status, _) = wizard.post("connect", json!({"url": "a".repeat(17 * 1024)}));
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[test]
fn the_dashboard_uses_the_signed_in_token_without_showing_it() {
    use crate::ui::{Checks, LiveChecks};

    let wizard = wizard();
    wizard.planned("proxy");
    assert_eq!(wizard.post("install", json!({})).0, StatusCode::ACCEPTED);
    let state = wizard.wait_for_job();
    assert_eq!(state["phase"], "installed");
    assert_eq!(state["configured"], true);
    let dashboard = LiveChecks {
        paths: wizard.paths.clone(),
        api_token_file: None,
        setup: wizard.coordinator.clone(),
    };
    let plugin = || {
        let report = dashboard.snapshot().unwrap().report;
        let text = serde_json::to_string(&dashboard.bundle(&report).unwrap()).unwrap();
        assert!(!text.contains(TOKEN), "{text}");
        report
            .checks
            .into_iter()
            .find(|check| check.id == "plugin")
            .unwrap()
    };
    assert_eq!(plugin().status, CheckStatus::Pass, "{}", plugin().summary);

    assert_eq!(wizard.post("disconnect", json!({})).0, StatusCode::OK);
    assert!(plugin().summary.contains("skipped"));
}
