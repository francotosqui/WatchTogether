//! The guided setup over HTTP: one administrator session held in memory, and
//! at most one job at a time. Blocking work runs on its own threads, never
//! while the lock is held.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Request, State},
    http::{header, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::UiState;
use crate::{
    command::CommandRunner,
    config::{DesiredConfig, JellyfinRuntime},
    diagnostics::{CheckStatus, DiagnosticCheck},
    installer::{self, Host, Operation, Progress},
    paths::Paths,
    setup::{Addresses, AdminSession, Draft, Network, SessionPlacement},
};

pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);
const BODY_LIMIT: usize = 16 * 1024;

/// What the setup runs on, which tests replace.
pub(crate) struct Machine {
    pub runner: Arc<dyn CommandRunner>,
    pub attempts: u32,
    pub delay: Duration,
    /// How long a session lasts without a `POST`.
    pub idle_limit: Duration,
}

impl Machine {
    pub fn system() -> Self {
        Self {
            runner: Arc::new(crate::command::System),
            attempts: 180,
            delay: Duration::from_secs(1),
            idle_limit: IDLE_LIMIT,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    #[default]
    Disconnected,
    Connected,
    Planned,
    Installing,
    Failed,
    Installed,
    Verified,
}

#[derive(Debug, Clone, Serialize)]
struct Step {
    id: Operation,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

fn pending_steps() -> Vec<Step> {
    Operation::ALL
        .into_iter()
        .map(|id| Step {
            id,
            status: "pending",
            detail: None,
        })
        .collect()
}

struct Inner {
    session: Option<Arc<AdminSession>>,
    draft: Option<Draft>,
    phase: Phase,
    steps: Vec<Step>,
    verification: Vec<DiagnosticCheck>,
    /// The plugin version this setup installed, newer than what connecting saw.
    installed: Option<String>,
    backup: Option<PathBuf>,
    error: Option<String>,
    busy: bool,
    /// Moves when the session is dropped, so a job that outlived it is ignored.
    generation: u64,
    used: Instant,
}

impl Inner {
    fn new() -> Self {
        Self {
            session: None,
            draft: None,
            phase: Phase::Disconnected,
            steps: pending_steps(),
            verification: Vec::new(),
            installed: None,
            backup: None,
            error: None,
            busy: false,
            generation: 0,
            used: Instant::now(),
        }
    }

    /// Forgets the session and everything learned with it.
    fn reset(&mut self) -> Option<Arc<AdminSession>> {
        let session = self.session.take();
        *self = Self {
            generation: self.generation + 1,
            ..Self::new()
        };
        session
    }
}

pub(crate) struct SetupCoordinator {
    paths: Paths,
    dry_run: bool,
    machine: Machine,
    inner: Mutex<Inner>,
}

/// A request the coordinator turns down, with the status that says why.
struct Refused(StatusCode, String);

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn conflict(message: &str) -> Refused {
    Refused(StatusCode::CONFLICT, message.to_string())
}

fn bad_request(error: anyhow::Error) -> Refused {
    Refused(StatusCode::BAD_REQUEST, format!("{error:#}"))
}

const BUSY: &str = "another step is still running";
const NOT_CONNECTED: &str = "not connected to Jellyfin";

/// Ends the Jellyfin session; best effort, it expires there anyway.
fn sign_out(session: &AdminSession) {
    let _ = session.client().and_then(|client| client.logout());
}

impl SetupCoordinator {
    pub fn new(paths: Paths, dry_run: bool, machine: Machine) -> Self {
        Self {
            paths,
            dry_run,
            machine,
            inner: Mutex::new(Inner::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A job that panicked left plain data behind.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The signed-in token, for the dashboard's deep checks of that same
    /// server. Reading it does not keep the session alive.
    pub(super) fn token_for(&self, jellyfin: &url::Url) -> Option<String> {
        let inner = self.lock();
        let unused = !inner.busy && inner.used.elapsed() >= self.machine.idle_limit;
        inner
            .session
            .as_ref()
            .filter(|session| !unused && session.url() == jellyfin)
            .map(|session| session.token().to_string())
    }

    /// Drops an unused session, and returns it to be signed out. Never while
    /// a job runs.
    pub(super) fn expire(&self) -> Option<Arc<AdminSession>> {
        let mut inner = self.lock();
        if inner.busy || inner.used.elapsed() < self.machine.idle_limit {
            return None;
        }
        inner.session.as_ref()?;
        inner.reset()
    }

    /// The session, when there is one to sign out before leaving.
    pub(super) fn take_session(&self) -> Option<Arc<AdminSession>> {
        self.lock().reset()
    }

    pub(super) fn end(session: Option<Arc<AdminSession>>) {
        if let Some(session) = session {
            sign_out(&session);
        }
    }

    /// Claims the one job slot; returns the generation the job belongs to.
    fn begin(&self, inner: &mut Inner) -> Result<u64, Refused> {
        if inner.busy {
            return Err(conflict(BUSY));
        }
        inner.busy = true;
        Ok(inner.generation)
    }

    /// Frees the job slot and applies the result, unless the session it was
    /// for is gone; then returns `false`.
    fn finish(&self, generation: u64, apply: impl FnOnce(&mut Inner)) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation {
            return false;
        }
        inner.busy = false;
        inner.used = Instant::now();
        apply(&mut inner);
        true
    }

    fn connect(&self, request: &ConnectRequest) -> Result<Value, Refused> {
        let generation = self.begin(&mut self.lock())?;
        let connected = crate::setup::connect(&request.url, &request.username, &request.password);
        let session = match connected {
            Ok(session) => Arc::new(session),
            Err(error) => {
                self.finish(generation, |_| {});
                return Err(bad_request(error));
            }
        };
        let mut previous = None;
        let current = self.finish(generation, |inner| {
            previous = inner.session.replace(session.clone());
            inner.draft = None;
            inner.phase = Phase::Connected;
            inner.steps = pending_steps();
            inner.verification.clear();
            inner.installed = None;
            inner.error = None;
        });
        if !current {
            sign_out(&session);
        }
        // Jellyfin may hand the same token to the same device again.
        if let Some(previous) = previous.filter(|previous| previous.token() != session.token()) {
            sign_out(&previous);
        }
        Ok(self.state())
    }

    fn addresses(&self, addresses: &Addresses) -> Result<Value, Refused> {
        let (generation, session) = {
            let mut inner = self.lock();
            let session = inner
                .session
                .clone()
                .ok_or_else(|| conflict(NOT_CONNECTED))?;
            (self.begin(&mut inner)?, session)
        };
        let draft = crate::diagnostics::load(&self.paths).and_then(|(config, state)| {
            crate::setup::plan(
                config.as_ref(),
                &session,
                addresses,
                &Network::detect(self.machine.runner.as_ref()),
                state.as_ref(),
            )
        });
        let draft = draft.and_then(|draft| {
            crate::setup::check_runtime(
                &draft.config.jellyfin.runtime,
                self.machine.runner.as_ref(),
            )?;
            Ok(draft)
        });
        match draft {
            Ok(draft) => {
                self.finish(generation, |inner| {
                    inner.draft = Some(draft);
                    inner.phase = Phase::Planned;
                    inner.steps = pending_steps();
                    inner.verification.clear();
                    inner.error = None;
                });
                Ok(self.state())
            }
            Err(error) => {
                self.finish(generation, |_| {});
                Err(bad_request(error))
            }
        }
    }

    /// Answers with the status and state right away; the installation goes on
    /// in its own thread.
    fn install(self: &Arc<Self>) -> Result<(StatusCode, Value), Refused> {
        let (generation, session, config, direct) = {
            let mut inner = self.lock();
            if inner.busy {
                return Err(conflict(BUSY));
            }
            let session = inner
                .session
                .clone()
                .ok_or_else(|| conflict(NOT_CONNECTED))?;
            let draft = inner
                .draft
                .as_ref()
                .ok_or_else(|| conflict("enter the addresses first"))?;
            let config = draft.config.clone();
            let direct = draft.upstream.is_none();
            if self.dry_run {
                drop(inner);
                let plan = installer::plan(crate::VERSION).map_err(bad_request)?;
                let mut state = self.state();
                state["plan"] = json!(plan);
                return Ok((StatusCode::OK, state));
            }
            let generation = self.begin(&mut inner)?;
            inner.phase = Phase::Installing;
            inner.steps = pending_steps();
            inner.verification.clear();
            inner.error = None;
            (generation, session, config, direct)
        };
        let coordinator = self.clone();
        let job = tokio::task::spawn_blocking(move || {
            coordinator.run_installation(generation, &session, &config, direct);
        });
        let coordinator = self.clone();
        tokio::spawn(async move {
            if job.await.is_err() {
                coordinator.finish(generation, |inner| {
                    inner.phase = Phase::Failed;
                    inner.error = Some("the installation stopped unexpectedly".to_string());
                });
            }
        });
        Ok((StatusCode::ACCEPTED, self.state()))
    }

    fn run_installation(
        &self,
        generation: u64,
        session: &AdminSession,
        config: &DesiredConfig,
        direct: bool,
    ) {
        let mut host = Host {
            runner: self.machine.runner.as_ref(),
            attempts: self.machine.attempts,
            delay: self.machine.delay,
            save_config: true,
            backup: None,
        };
        let result = installer::install_with(
            &self.paths,
            config,
            crate::VERSION,
            session.token(),
            &mut host,
            &mut |operation, progress| {
                let (status, detail) = match progress {
                    Progress::Running => ("running", None),
                    Progress::Done(detail) => ("done", Some(detail)),
                    Progress::Failed(error) => ("failed", Some(error)),
                };
                if let Some(step) = self.lock().steps.iter_mut().find(|s| s.id == operation) {
                    step.status = status;
                    step.detail = detail;
                }
            },
        );
        // Without a proxy nothing is left to do by hand: check right away.
        let verification = match &result {
            Ok(_) if direct => verify_public(config, session),
            _ => Vec::new(),
        };
        self.finish(generation, |inner| {
            // Keep the oldest backup while retrying: it is the one from before.
            if inner.backup.is_none() || inner.installed.is_some() {
                inner.backup = host.backup.clone().or(inner.backup.take());
            }
            match result {
                Ok(_) => {
                    inner.installed = Some(crate::VERSION.to_string());
                    inner.phase = if passes(&verification) {
                        Phase::Verified
                    } else {
                        Phase::Installed
                    };
                    inner.verification = verification;
                }
                Err(error) => {
                    inner.phase = Phase::Failed;
                    inner.error = Some(format!("{error:#}"));
                }
            }
        });
    }

    fn verify(&self) -> Result<Value, Refused> {
        let (generation, session, config) = {
            let mut inner = self.lock();
            if !matches!(inner.phase, Phase::Installed | Phase::Verified) {
                return Err(conflict(if inner.busy { BUSY } else { "install first" }));
            }
            let session = inner
                .session
                .clone()
                .ok_or_else(|| conflict(NOT_CONNECTED))?;
            let config = inner
                .draft
                .as_ref()
                .map(|draft| draft.config.clone())
                .ok_or_else(|| conflict("enter the addresses first"))?;
            (self.begin(&mut inner)?, session, config)
        };
        let checks = verify_public(&config, &session);
        self.finish(generation, |inner| {
            inner.phase = if passes(&checks) {
                Phase::Verified
            } else {
                Phase::Installed
            };
            inner.verification = checks;
        });
        Ok(self.state())
    }

    fn disconnect(&self) -> Result<Value, Refused> {
        let session = {
            let mut inner = self.lock();
            if inner.phase == Phase::Installing {
                return Err(conflict("wait for the installation to finish"));
            }
            inner.reset()
        };
        Self::end(session);
        Ok(self.state())
    }

    /// What the page polls. Holds no password, token or secret.
    fn state(&self) -> Value {
        let suggested = self.suggested();
        let inner = self.lock();
        let mut state = json!({
            "phase": inner.phase,
            "owpctl_version": crate::VERSION,
            "operations": inner.steps,
            "verification": inner.verification,
            "dry_run": self.dry_run,
            // A first run opens the page on the setup.
            "configured": self.paths.config_file.exists(),
            "suggested": suggested,
        });
        if let Some(session) = &inner.session {
            let plugin = inner
                .installed
                .as_deref()
                .or_else(|| session.plugin().map(|plugin| plugin.version.as_str()));
            let info = session.info();
            let mut jellyfin = json!({
                "url": session.url().as_str().trim_end_matches('/'),
                "version": info.version,
                "server_name": info.server_name,
                "user": session.user(),
                "checks": session.checks(plugin),
            });
            if let Some(plugin) = plugin {
                jellyfin["plugin_version"] = json!(plugin);
            }
            state["jellyfin"] = jellyfin;
        }
        if let Some(draft) = &inner.draft {
            let server = &draft.config.session_server;
            let mut addresses = json!({
                "websocket_url": server.public_websocket_url,
                "listen": std::net::SocketAddr::new(server.bind_address, server.published_port).to_string(),
                "allowed_origins": server.allowed_origins,
                "checks": draft.checks,
            });
            if let Some(upstream) = &draft.upstream {
                addresses["upstream"] = json!(upstream);
            }
            if let Some(snippets) = &draft.snippets {
                addresses["snippets"] = json!(snippets);
            }
            state["addresses"] = addresses;
        }
        if let Some(backup) = &inner.backup {
            state["backup"] = json!(backup.display().to_string());
        }
        if let Some(error) = &inner.error {
            state["error"] = json!(error);
        }
        state
    }

    /// What to fill the form with: the existing configuration, else the usual.
    fn suggested(&self) -> Value {
        let config = crate::diagnostics::load(&self.paths)
            .ok()
            .and_then(|(config, _)| config);
        let Some(config) = config else {
            let url = self
                .lock()
                .session
                .as_ref()
                .map(|session| session.url().as_str().trim_end_matches('/').to_string())
                .unwrap_or_else(|| "http://localhost:8096".to_string());
            let public = url::Url::parse(&url).map_or_else(
                |_| url.clone(),
                |url| {
                    crate::setup::reachable(&url, crate::setup::lan_ip())
                        .as_str()
                        .trim_end_matches('/')
                        .to_string()
                },
            );
            return json!({
                "jellyfin_url": url, "public_url": public, "session": "proxy",
                "proxy_location": "host", "runtime": "docker", "name": "jellyfin",
                "port": 3000, "log_level": "info",
            });
        };
        let server = &config.session_server;
        let public = &config.jellyfin.public_origin;
        let websocket = &server.public_websocket_url;
        let same_host = websocket.host_str() == public.host_str();
        let session = if same_host
            && websocket.path() == "/ws"
            && websocket.port_or_known_default() == public.port_or_known_default()
        {
            SessionPlacement::Proxy
        } else if same_host
            && websocket.scheme() == "ws"
            && websocket.port_or_known_default() == Some(server.published_port)
        {
            SessionPlacement::Direct
        } else {
            SessionPlacement::Own
        };
        let location = if server.bind_address.is_loopback() {
            "host"
        } else if server.bind_address.is_unspecified() {
            "other"
        } else {
            "docker"
        };
        let (runtime, name) = match &config.jellyfin.runtime {
            JellyfinRuntime::Docker { container } => ("docker", Some(container)),
            JellyfinRuntime::Systemd { unit, .. } => ("systemd", Some(unit)),
            JellyfinRuntime::External => ("external", None),
        };
        let mut suggested = json!({
            "jellyfin_url": config.jellyfin.base_url.as_str().trim_end_matches('/'),
            "public_url": public.as_str().trim_end_matches('/'),
            "session": match session {
                SessionPlacement::Proxy => "proxy",
                SessionPlacement::Direct => "direct",
                SessionPlacement::Own => "own",
            },
            "proxy_location": location,
            "runtime": runtime,
            "port": server.published_port,
            "listen": server.bind_address,
            "log_level": server.log_level,
        });
        if let Some(name) = name {
            suggested["name"] = json!(name);
        }
        if session == SessionPlacement::Own {
            suggested["own_url"] = json!(websocket);
        }
        suggested
    }
}

/// The doctor's authenticated check through the public address.
fn verify_public(config: &DesiredConfig, session: &AdminSession) -> Vec<DiagnosticCheck> {
    crate::diagnostics::public_checks(config, session.token())
}

fn passes(checks: &[DiagnosticCheck]) -> bool {
    checks
        .iter()
        .any(|check| check.id == "websocket" && check.status == CheckStatus::Pass)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectRequest {
    url: String,
    username: String,
    password: String,
}

pub(super) fn routes(state: UiState) -> Router<UiState> {
    Router::new()
        .route("/api/setup", get(read))
        .route("/api/setup/connect", post(connect))
        .route("/api/setup/addresses", post(addresses))
        .route("/api/setup/install", post(install))
        .route("/api/setup/verify", post(verify))
        .route("/api/setup/disconnect", post(disconnect))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .route_layer(middleware::from_fn_with_state(state, guard))
}

/// Session cookie and CSRF header, plus this page's origin for anything that
/// changes something. A `POST` is also what keeps the session alive.
async fn guard(State(state): State<UiState>, request: Request, next: Next) -> Response {
    let post = request.method() == Method::POST;
    let own_origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .and_then(|origin| origin.strip_prefix("http://"))
        .is_some_and(|host| state.allowed_hosts.iter().any(|allowed| allowed == host));
    if !super::api_authorized(&state, request.headers()) || (post && !own_origin) {
        return Refused(StatusCode::FORBIDDEN, "invalid setup session".to_string()).into_response();
    }
    let coordinator = state.setup.clone();
    if let Some(session) = coordinator.expire() {
        tokio::task::spawn_blocking(move || sign_out(&session));
    }
    if post {
        coordinator.lock().used = Instant::now();
    }
    next.run(request).await
}

/// Runs a blocking coordinator call and answers with what it returns.
async fn blocking(
    state: UiState,
    work: impl FnOnce(&SetupCoordinator) -> Result<Value, Refused> + Send + 'static,
) -> Response {
    let coordinator = state.setup;
    match tokio::task::spawn_blocking(move || work(&coordinator)).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(refused)) => refused.into_response(),
        Err(_) => Refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "that step stopped unexpectedly".to_string(),
        )
        .into_response(),
    }
}

async fn read(State(state): State<UiState>) -> Response {
    blocking(state, |coordinator| Ok(coordinator.state())).await
}

async fn connect(
    State(state): State<UiState>,
    request: Result<Json<ConnectRequest>, JsonRejection>,
) -> Response {
    match request {
        Ok(Json(request)) => {
            blocking(state, move |coordinator| coordinator.connect(&request)).await
        }
        // The parser's message can quote what was sent: the password.
        Err(rejection) => {
            Refused(rejection.status(), "invalid request body".to_string()).into_response()
        }
    }
}

async fn addresses(
    State(state): State<UiState>,
    request: Result<Json<Addresses>, JsonRejection>,
) -> Response {
    match request {
        Ok(Json(request)) => {
            blocking(state, move |coordinator| coordinator.addresses(&request)).await
        }
        Err(rejection) => Refused(rejection.status(), rejection.body_text()).into_response(),
    }
}

async fn install(State(state): State<UiState>) -> Response {
    match state.setup.install() {
        Ok((status, value)) => (status, Json(value)).into_response(),
        Err(refused) => refused.into_response(),
    }
}

async fn verify(State(state): State<UiState>) -> Response {
    blocking(state, SetupCoordinator::verify).await
}

async fn disconnect(State(state): State<UiState>) -> Response {
    blocking(state, SetupCoordinator::disconnect).await
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
