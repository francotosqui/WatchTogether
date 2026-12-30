//! Fakes shared by the unit tests: nothing here leaves 127.0.0.1.
// Not every test looks at every part of a request.
#![allow(dead_code)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        atomic::{AtomicU16, Ordering},
        Arc, Mutex,
    },
    thread,
};

/// A port nobody uses. Below the ones systems hand out on their own, so another
/// test's connection cannot take it before it is listened on.
pub fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(20_000);
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        if TcpListener::bind(("0.0.0.0", port)).is_ok() {
            return port;
        }
    }
}

/// One request as the fake server received it.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// Path with its query.
    pub path: String,
    /// The Authorization header, or empty.
    pub authorization: String,
    pub body: String,
}

/// An HTTP server that answers with what `handler` returns, for as long as
/// the test runs.
pub struct FakeServer {
    pub address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl FakeServer {
    pub fn start(handler: impl Fn(&Request) -> (u16, String) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let handler = Arc::new(handler);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (handler, seen) = (handler.clone(), seen.clone());
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_string();
                    let path = parts.next().unwrap_or_default().to_string();
                    let (mut authorization, mut length) = (String::new(), 0);
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                            break;
                        }
                        let Some((name, value)) = header.split_once(':') else {
                            continue;
                        };
                        if name.eq_ignore_ascii_case("authorization") {
                            authorization = value.trim().to_string();
                        }
                        if name.eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0; length];
                    let _ = reader.read_exact(&mut body);
                    let request = Request {
                        method,
                        path,
                        authorization,
                        body: String::from_utf8_lossy(&body).into_owned(),
                    };
                    seen.lock().unwrap().push(request.clone());
                    let (status, body) = handler(&request);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} Fake\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        Self { address, requests }
    }

    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.address)).unwrap()
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

/// What a healthy session server answers on `/health`.
pub fn health_body(version: &str) -> String {
    format!(r#"{{"status":"ok","auth_enabled":true,"version":"{version}","protocol_version":1}}"#)
}

/// What the fake Jellyfin holds. Tests read and set it directly.
#[derive(Default)]
pub struct JellyfinData {
    /// The loaded plugin's version.
    pub plugin: Option<String>,
    /// Downloaded, waiting for a restart.
    pub pending: Option<String>,
    pub configuration: serde_json::Value,
    pub downloads: u32,
    /// Status `/OpenWatchParty/Info` fails with, if any.
    pub info_status: Option<u16>,
}

impl JellyfinData {
    pub fn restart(&mut self) {
        if let Some(version) = self.pending.take() {
            self.plugin = Some(version);
        }
    }
}

pub const PASSWORD: &str = "the-admin-password";
pub const TOKEN: &str = "admin-token-value";
/// The session token the plugin issues.
pub const JWT: &str = "session-jwt-value";

/// Enough of Jellyfin 12 to install the plugin on. `admin` signs in with
/// [`PASSWORD`].
pub fn jellyfin() -> (FakeServer, Arc<Mutex<JellyfinData>>) {
    let data = Arc::new(Mutex::new(JellyfinData {
        configuration: serde_json::json!({
            "JwtSecret": "", "SessionServerUrl": "", "PanelOpacity": 0.55
        }),
        ..JellyfinData::default()
    }));
    let shared = data.clone();
    let server = FakeServer::start(move |request| {
        let mut data = shared.lock().unwrap();
        let path = request.path.split('?').next().unwrap_or_default();
        let ok = |body: serde_json::Value| (200, body.to_string());
        let done = (204, String::new());
        match (request.method.as_str(), path) {
            ("GET", "/System/Info/Public") => ok(serde_json::json!({
                "Version": "12.1.0", "Id": "server-id", "ServerName": "Home",
                "StartupWizardCompleted": true
            })),
            ("POST", "/Users/AuthenticateByName") => {
                if !request.body.contains(PASSWORD) {
                    return (401, String::new());
                }
                ok(serde_json::json!({
                    "AccessToken": TOKEN,
                    "User": {"Id": "u", "Name": "admin", "Policy": {"IsAdministrator": true}}
                }))
            }
            ("POST", "/Sessions/Logout") => done,
            ("GET", "/OpenWatchParty/Token") => ok(serde_json::json!({
                "token": JWT, "auth_enabled": true, "insecure_mode": false,
                "session_server_url": ""
            })),
            ("GET", "/OpenWatchParty/Info") => match (data.info_status, &data.plugin) {
                (Some(status), _) => (status, String::new()),
                (None, Some(version)) => ok(serde_json::json!({
                    "id": "id", "name": "WatchTogether", "version": version
                })),
                (None, None) => (404, String::new()),
            },
            ("GET", "/Plugins") => ok(match &data.pending {
                Some(version) => serde_json::json!([{
                    "Id": crate::jellyfin::PLUGIN_ID.replace('-', ""),
                    "Version": format!("{version}.0"), "Status": "Restart"
                }]),
                None => serde_json::json!([]),
            }),
            ("GET", "/Repositories") => ok(serde_json::json!([])),
            ("POST", "/Repositories") => done,
            ("POST", path) if path.starts_with("/Packages/Installed/") => {
                data.downloads += 1;
                data.pending = Some(crate::VERSION.to_string());
                done
            }
            ("POST", "/System/Restart") => {
                data.restart();
                done
            }
            (method, path) if path.ends_with("/Configuration") => {
                if method == "POST" {
                    data.configuration = serde_json::from_str(&request.body).unwrap();
                    done
                } else if data.plugin.is_some() {
                    ok(data.configuration.clone())
                } else {
                    (404, String::new())
                }
            }
            _ => (404, String::new()),
        }
    });
    (server, data)
}

/// Stands in for Docker and systemd: records the commands, fails the ones that
/// contain `failing`, and restarts the fake Jellyfin when asked to.
#[derive(Clone)]
pub struct FakeRunner {
    pub jellyfin: Arc<Mutex<JellyfinData>>,
    pub commands: Arc<Mutex<Vec<String>>>,
    pub failing: Arc<Mutex<Option<&'static str>>>,
}

impl FakeRunner {
    pub fn new(jellyfin: Arc<Mutex<JellyfinData>>) -> Self {
        Self {
            jellyfin,
            commands: Arc::default(),
            failing: Arc::default(),
        }
    }

    fn record(&self, program: &str, arguments: &[&str]) -> bool {
        let command = format!("{program} {}", arguments.join(" "));
        let failing = self
            .failing
            .lock()
            .unwrap()
            .is_some_and(|part| command.contains(part));
        self.commands.lock().unwrap().push(command);
        !failing
    }
}

impl crate::command::CommandRunner for FakeRunner {
    fn run(&self, program: &str, arguments: &[&str]) -> std::io::Result<bool> {
        let succeeded = self.record(program, arguments);
        if succeeded && arguments.first() == Some(&"restart") {
            self.jellyfin.lock().unwrap().restart();
        }
        Ok(succeeded)
    }

    fn read(&self, program: &str, arguments: &[&str]) -> std::io::Result<Option<String>> {
        Ok(self
            .record(program, arguments)
            .then(|| match arguments.first() {
                Some(&"image") => format!(
                    "ghcr.io/francotosqui/watchtogether-session-server@sha256:{}\n",
                    "a".repeat(64)
                ),
                Some(&"network") => "172.17.0.1 \n".to_string(),
                _ => "Ubuntu\n".to_string(),
            }))
    }
}

/// A session server on `listener`: `/health`, and the WebSocket exchange the
/// doctor makes.
pub fn session_server(listener: TcpListener) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            thread::spawn(move || {
                let mut start = [0; 2048];
                let read = stream.peek(&mut start).unwrap_or(0);
                if !String::from_utf8_lossy(&start[..read]).starts_with("GET /ws") {
                    let _ = stream.read(&mut start);
                    let body = health_body(crate::VERSION);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    return;
                }
                let Ok(mut socket) = tungstenite::accept(stream) else {
                    return;
                };
                while let Ok(message) = socket.read() {
                    let Ok(text) = message.to_text() else {
                        continue;
                    };
                    let value: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
                    let reply = match value["type"].as_str() {
                        Some("auth") => serde_json::json!({"type": "auth_success"}),
                        Some("ping") => serde_json::json!({
                            "type": "pong", "payload": value["payload"], "server_ts": value["ts"]
                        }),
                        _ => continue,
                    };
                    if socket.send(reply.to_string().into()).is_err() {
                        break;
                    }
                }
            });
        }
    });
}
