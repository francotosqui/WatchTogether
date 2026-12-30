use super::*;
use crate::testing::FakeServer;

pub(crate) fn session(url: &str) -> AdminSession {
    AdminSession {
        url: Url::parse(url).unwrap(),
        token: "admin-token-value".to_string(),
        info: PublicSystemInfo {
            version: "12.1.0".into(),
            id: "server-id".into(),
            server_name: "Home".into(),
            startup_wizard_completed: true,
        },
        user: "admin".into(),
        plugin: None,
        plugin_session_url: None,
    }
}

fn network() -> Network {
    Network {
        docker_gateway: Some("172.17.0.1".parse().unwrap()),
        docker_desktop: false,
        lan_ip: Some("192.168.1.10".parse().unwrap()),
    }
}

/// A port nothing listens on, so `plan` never finds it busy.
fn free_port() -> u16 {
    std::net::TcpListener::bind("0.0.0.0:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The addresses of the recommended setup, on a free port, with `changes`.
fn addresses(changes: serde_json::Value) -> anyhow::Result<Addresses> {
    let mut value = serde_json::json!({
        "public_url": "https://media.example.com",
        "session": "proxy",
        "proxy_location": "host",
        "runtime": "docker",
        "name": "jellyfin",
        "port": free_port(),
        "log_level": "info",
    });
    value
        .as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    Ok(serde_json::from_value(value)?)
}

fn draft_with(
    changes: serde_json::Value,
    existing: Option<&DesiredConfig>,
    state: Option<&InstallationState>,
    network: &Network,
) -> anyhow::Result<Draft> {
    plan(
        existing,
        &session("http://localhost:8096"),
        &addresses(changes)?,
        network,
        state,
    )
}

fn draft(changes: serde_json::Value) -> anyhow::Result<Draft> {
    draft_with(changes, None, None, &network())
}

fn refusal(changes: serde_json::Value) -> String {
    match draft(changes.clone()) {
        Ok(_) => panic!("accepted: {changes}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_suggested_public_address_can_be_opened_by_others() {
    let lan = Some("192.168.1.10".parse().unwrap());
    let suggest = |url: &str, lan| reachable(&Url::parse(url).unwrap(), lan).to_string();
    for (url, expected) in [
        ("http://localhost:8096", "http://192.168.1.10:8096/"),
        ("http://127.0.1.1:8096/jf", "http://192.168.1.10:8096/jf"),
        ("https://[::1]:8920", "https://192.168.1.10:8920/"),
        ("http://nas.local:8096", "http://nas.local:8096/"),
        ("http://192.168.1.20:8096", "http://192.168.1.20:8096/"),
    ] {
        assert_eq!(suggest(url, lan), expected, "{url}");
    }
    assert_eq!(
        suggest("http://localhost:8096", None),
        "http://localhost:8096/"
    );
}

#[test]
fn the_websocket_address_follows_the_choice() {
    let websocket = |changes| {
        draft(changes)
            .unwrap()
            .config
            .session_server
            .public_websocket_url
            .to_string()
    };
    // At the root of the public origin, whatever Jellyfin's base path is.
    assert_eq!(
        websocket(serde_json::json!({"public_url": "https://media.example.com:8443/jellyfin"})),
        "wss://media.example.com:8443/ws"
    );
    assert_eq!(
        websocket(serde_json::json!({"public_url": "http://media.example.com"})),
        "ws://media.example.com/ws"
    );
    let port = free_port();
    assert_eq!(
        websocket(serde_json::json!({
            "public_url": "http://192.168.1.10:8096", "session": "direct", "port": port
        })),
        format!("ws://192.168.1.10:{port}/ws")
    );
    assert_eq!(
        websocket(serde_json::json!({
            "session": "own", "own_url": "wss://watch.example.com/owp/ws"
        })),
        "wss://watch.example.com/owp/ws"
    );
}

#[test]
fn an_https_jellyfin_never_gets_a_plain_websocket() {
    assert!(refusal(serde_json::json!({"session": "direct"})).contains("https"));
    assert!(refusal(serde_json::json!({
        "session": "own", "own_url": "ws://watch.example.com/ws"
    }))
    .contains("https"));
}

#[test]
fn unsafe_addresses_names_and_values_are_refused() {
    for url in [
        "ftp://media.example.com",
        "media.example.com",
        "https://user:pw@media.example.com",
        "https://media.example.com/?a=1",
        "https://media.example.com/#a",
        "https://media`.example.com",
        "https://a{b}.example.com",
        "https://a;b.example.com",
    ] {
        assert!(
            draft(serde_json::json!({"public_url": url})).is_err(),
            "{url}"
        );
    }
    for own in [
        "https://watch.example.com/ws",
        "wss://watch.example.com/",
        "wss://watch.example.com/ws?x=1",
        "wss://watch.example.com/a;return 200/ws",
        "wss://watch.example.com/$uri/ws",
        "",
    ] {
        assert!(
            draft(serde_json::json!({"session": "own", "own_url": own})).is_err(),
            "{own}"
        );
    }
    for (runtime, name) in [
        ("docker", "-it"),
        ("docker", "a b"),
        ("docker", "jelly;rm"),
        ("docker", "a:b"),
        ("docker", ""),
        ("systemd", "--now"),
        ("systemd", "a/b"),
    ] {
        assert!(
            draft(serde_json::json!({"runtime": runtime, "name": name})).is_err(),
            "{runtime} {name:?}"
        );
    }
    assert!(draft(serde_json::json!({"name": "a".repeat(129)})).is_err());
    draft(serde_json::json!({"name": "my_jellyfin.1-a"})).unwrap();
    draft(serde_json::json!({"runtime": "systemd", "name": "jellyfin@home:1.service"})).unwrap();
    assert!(refusal(serde_json::json!({"port": 0})).contains("port"));
    assert!(refusal(serde_json::json!({"log_level": "loud"})).contains("log-level"));
    assert!(addresses(serde_json::json!({"port": 65536})).is_err());
    assert!(addresses(serde_json::json!({"extra": 1})).is_err());
}

#[test]
fn the_listening_address_follows_where_the_proxy_runs() {
    let desktop = Network {
        docker_desktop: true,
        ..network()
    };
    for (session, location, network, listen, upstream) in [
        ("proxy", "host", network(), "127.0.0.1", "127.0.0.1"),
        ("proxy", "docker", network(), "172.17.0.1", "172.17.0.1"),
        (
            "proxy",
            "docker",
            desktop,
            "127.0.0.1",
            "host.docker.internal",
        ),
        ("proxy", "other", network(), "0.0.0.0", "192.168.1.10"),
        ("own", "host", network(), "127.0.0.1", "127.0.0.1"),
        ("own", "docker", network(), "172.17.0.1", "172.17.0.1"),
    ] {
        // Asked without `plan`: the bridge gateway need not exist here.
        let addresses = addresses(serde_json::json!({
            "session": session, "proxy_location": location, "port": 3000,
        }))
        .unwrap();
        let address = listening_address(&addresses, &network).unwrap();
        assert_eq!(address.to_string(), listen, "{session} {location}");
        assert_eq!(
            super::upstream(address, &addresses, &network)
                .unwrap()
                .unwrap(),
            format!("{upstream}:3000"),
            "{session} {location}"
        );
    }
    let direct = draft(serde_json::json!({
        "public_url": "http://192.168.1.10:8096", "session": "direct"
    }))
    .unwrap();
    assert_eq!(
        direct.config.session_server.bind_address.to_string(),
        "0.0.0.0"
    );
    assert!(direct.snippets.is_none());
    assert!(direct.upstream.is_none());
}

#[test]
fn an_explicit_listening_address_has_to_work_with_the_choice() {
    let port = free_port();
    let explicit = draft(serde_json::json!({"listen": "0.0.0.0", "port": port})).unwrap();
    assert_eq!(
        explicit.config.session_server.bind_address.to_string(),
        "0.0.0.0"
    );
    assert_eq!(explicit.upstream.unwrap(), format!("127.0.0.1:{port}"));
    for changes in [
        serde_json::json!({"listen": "127.0.0.1", "proxy_location": "docker"}),
        serde_json::json!({"listen": "127.0.0.1", "proxy_location": "other"}),
        serde_json::json!({"listen": "::1", "session": "direct", "public_url": "http://nas:8096"}),
        serde_json::json!({"listen": "172.17.0.1", "proxy_location": "other"}),
        serde_json::json!({"listen": "localhost"}),
        // TEST-NET: no machine has it.
        serde_json::json!({"listen": "192.0.2.7"}),
    ] {
        assert!(draft(changes.clone()).is_err(), "{changes}");
    }
    let desktop = Network {
        docker_desktop: true,
        ..network()
    };
    draft_with(
        serde_json::json!({"listen": "127.0.0.1", "proxy_location": "docker"}),
        None,
        None,
        &desktop,
    )
    .unwrap();
}

#[test]
fn what_is_not_asked_is_kept() {
    let mut existing =
        DesiredConfig::local(Url::parse("https://old.example.com").unwrap()).unwrap();
    existing.session_server.allowed_origins = vec![
        "https://old.example.com".into(),
        "https://extra.example.com".into(),
    ];
    existing.session_server.max_rooms = 7;
    existing.plugin.token_ttl_seconds = 60;
    let draft = draft_with(serde_json::json!({}), Some(&existing), None, &network()).unwrap();
    assert_eq!(
        draft.config.session_server.allowed_origins,
        [
            "https://extra.example.com",
            "https://media.example.com",
            "http://localhost:8096",
            "http://192.168.1.10:8096"
        ]
    );
    assert_eq!(draft.config.session_server.max_rooms, 7);
    assert_eq!(draft.config.plugin.token_ttl_seconds, 60);
    assert_eq!(
        draft.config.jellyfin.base_url.as_str(),
        "http://localhost:8096/"
    );
    assert_eq!(
        draft.config.jellyfin.runtime,
        JellyfinRuntime::Docker {
            container: "jellyfin".into()
        }
    );
    let summaries: Vec<_> = draft.checks.iter().map(|check| check.id).collect();
    assert_eq!(summaries, ["websocket", "origins", "listen"]);
}

#[test]
fn jellyfin_s_own_address_is_accepted_too() {
    let origins = |url: &str, public: &str, existing: Option<&DesiredConfig>| {
        plan(
            existing,
            &session(url),
            &addresses(serde_json::json!({"public_url": public})).unwrap(),
            &network(),
            None,
        )
        .unwrap()
    };
    let draft = origins(
        "http://192.168.1.20:8096/jellyfin",
        "https://media.example.com",
        None,
    );
    let accepted = ["https://media.example.com", "http://192.168.1.20:8096"];
    assert_eq!(draft.config.session_server.allowed_origins, accepted);
    assert!(draft.checks[1].summary.ends_with(&accepted.join(", ")));
    // Each address once, also when running it again.
    let again = origins("http://192.168.1.10:8096", "http://192.168.1.10:8096", None);
    assert_eq!(
        again.config.session_server.allowed_origins,
        ["http://192.168.1.10:8096"]
    );
    let again = origins(
        "http://192.168.1.20:8096",
        "https://media.example.com",
        Some(&draft.config),
    );
    assert_eq!(again.config.session_server.allowed_origins, accepted);
}

#[test]
fn an_installation_managed_another_way_is_not_taken_over() {
    let mut existing = DesiredConfig::local(Url::parse("http://localhost:8096").unwrap()).unwrap();
    existing.session_server.auth_mode = "asymmetric".into();
    let error = draft_with(serde_json::json!({}), Some(&existing), None, &network())
        .unwrap_err()
        .to_string();
    assert!(error.contains("manual steps"), "{error}");

    let mut pointed = session("http://localhost:8096");
    pointed.plugin_session_url = Some("wss://elsewhere.example/ws".into());
    let take = |state: Option<&InstallationState>| {
        plan(
            None,
            &pointed,
            &addresses(serde_json::json!({})).unwrap(),
            &network(),
            state,
        )
    };
    assert!(take(None).unwrap_err().to_string().contains("manual steps"));
    let mut state = InstallationState::new("0.9.2");
    assert!(take(Some(&state)).is_err());
    // owpctl wrote that address itself, even if the server never started.
    state.ownership.configuration = true;
    take(Some(&state)).unwrap();
}

#[test]
fn a_busy_port_is_refused_unless_it_is_owpctl_s_server() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let changes = serde_json::json!({"port": port});
    assert!(refusal(changes.clone()).contains(&port.to_string()));

    let mut existing = DesiredConfig::local(Url::parse("http://localhost:8096").unwrap()).unwrap();
    existing.session_server.published_port = port;
    let mut state = InstallationState::new("0.9.2");
    state.ownership.session_server = true;
    draft_with(changes, Some(&existing), Some(&state), &network()).unwrap();
}

#[test]
fn snippets_route_only_ws_and_invite() {
    let port = free_port();
    let up = format!("127.0.0.1:{port}");
    let snippets = draft(serde_json::json!({"port": port}))
        .unwrap()
        .snippets
        .unwrap();
    assert!(snippets.caddy.starts_with("media.example.com {\n"));
    assert!(snippets.caddy.contains("handle /ws {"));
    assert!(snippets.caddy.contains("handle /invite {"));
    assert!(snippets.nginx.contains("location = /ws {"));
    assert!(snippets.nginx.contains("location = /invite {"));
    assert!(snippets
        .nginx
        .contains("proxy_set_header Upgrade $http_upgrade;"));
    assert!(snippets
        .nginx
        .contains(&format!("proxy_pass http://{up};\n")));
    assert!(snippets
        .traefik
        .contains(r#"rule: "Host(`media.example.com`) && (Path(`/ws`) || Path(`/invite`))""#));
    assert!(snippets.traefik.contains("tls: {}"));
    for text in [&snippets.caddy, &snippets.nginx, &snippets.traefik] {
        assert!(text.contains(&up), "{text}");
        for path in ["/health", "/ready", "location /ws"] {
            assert!(!text.contains(path), "{path}: {text}");
        }
    }

    // Its own host, with its real path, over http.
    let snippets = draft(serde_json::json!({
        "public_url": "http://media.example.com", "session": "own",
        "own_url": "ws://watch.example.com:8080/owp/ws", "port": port
    }))
    .unwrap()
    .snippets
    .unwrap();
    assert!(snippets
        .caddy
        .starts_with("http://watch.example.com:8080 {\n"));
    assert!(snippets
        .caddy
        .contains("handle /owp/ws {\n        rewrite * /ws\n"));
    assert!(snippets.nginx.contains("location = /owp/invite {"));
    assert!(snippets
        .nginx
        .contains(&format!("proxy_pass http://{up}/invite;")));
    assert!(snippets
        .traefik
        .contains("Host(`watch.example.com`) && Path(`/owp/ws`)"));
    assert!(snippets.traefik.contains("replacePath"));
    assert!(!snippets.traefik.contains("tls"));
}

/// A Jellyfin that signs `admin`/`pw` in; `user` is its other account.
fn jellyfin(version: &'static str, wizard: bool, plugin_url: &'static str) -> FakeServer {
    FakeServer::start(move |request| {
        let path = request.path.as_str();
        match path {
            "/System/Info/Public" => (
                200,
                format!(
                    r#"{{"Version":"{version}","Id":"id","ServerName":"Home","StartupWizardCompleted":{wizard}}}"#
                ),
            ),
            "/Users/AuthenticateByName" => {
                if !request.body.contains(r#""Pw":"pw""#) {
                    return (401, String::new());
                }
                let admin = request.body.contains(r#""Username":"admin""#);
                (
                    200,
                    format!(
                        r#"{{"AccessToken":"admin-token-value","User":{{"Id":"u","Name":"{}","Policy":{{"IsAdministrator":{admin}}}}}}}"#,
                        if admin { "admin" } else { "user" }
                    ),
                )
            }
            "/OpenWatchParty/Info" if !plugin_url.is_empty() => (
                200,
                r#"{"id":"id","name":"WatchTogether","version":"0.9.2"}"#.to_string(),
            ),
            path if path.ends_with("/Configuration") => {
                (200, format!(r#"{{"SessionServerUrl":"{plugin_url}"}}"#))
            }
            "/Sessions/Logout" => (204, String::new()),
            _ => (404, String::new()),
        }
    })
}

#[test]
fn connecting_keeps_the_token_and_not_the_password() {
    let server = jellyfin("12.1.0", true, "ws://somewhere/ws");
    let session = connect(server.url().as_str(), "admin", "pw").unwrap();
    assert_eq!(session.user, "admin");
    assert_eq!(session.plugin.as_ref().unwrap().version, "0.9.2");
    assert_eq!(
        session.plugin_session_url.as_deref(),
        Some("ws://somewhere/ws")
    );
    let debug = format!("{session:?} {:?}", session.client().unwrap());
    assert!(!debug.contains("admin-token-value"), "{debug}");
    session.client().unwrap().logout().unwrap();
    let last = server.requests().pop().unwrap();
    assert_eq!(last.path, "/Sessions/Logout");
    assert!(last.authorization.contains("Token=\"admin-token-value\""));
}

#[test]
fn a_connection_that_cannot_work_says_why() {
    let message = |url: &str, user: &str, password: &str| {
        connect(url, user, password).unwrap_err().to_string()
    };
    assert!(message("http://127.0.0.1:1", "admin", "pw").contains("cannot reach"));
    let server = jellyfin("12.1.0", true, "");
    let url = server.url();
    assert!(message(url.as_str(), "admin", "no").contains("wrong user name or password"));
    assert!(message(url.as_str(), "user", "pw").contains("not an administrator"));
    // The session a non-administrator got is not left open.
    assert_eq!(server.requests().pop().unwrap().path, "/Sessions/Logout");
    for old in ["10.11.9", "10.9.0"] {
        let server = jellyfin(old, true, "");
        assert!(message(server.url().as_str(), "admin", "pw").contains("too old"));
    }
    let server = jellyfin("12.1.0", false, "");
    assert!(message(server.url().as_str(), "admin", "pw").contains("startup wizard"));
    for url in [
        "ftp://x",
        "http://admin:pw@localhost",
        "http://localhost/?k=1",
    ] {
        assert!(connect(url, "admin", "pw").is_err(), "{url}");
    }
}

#[test]
fn the_network_is_read_from_docker() {
    struct Docker;
    impl CommandRunner for Docker {
        fn run(&self, _: &str, _: &[&str]) -> std::io::Result<bool> {
            unreachable!("detection only reads")
        }
        fn read(&self, _: &str, arguments: &[&str]) -> std::io::Result<Option<String>> {
            Ok(Some(match arguments[0] {
                "network" => "fd00::1 172.18.0.1 \n".to_string(),
                _ => "Docker Desktop\n".to_string(),
            }))
        }
    }
    let network = Network::detect(&Docker);
    assert_eq!(network.docker_gateway, Some("172.18.0.1".parse().unwrap()));
    assert!(network.docker_desktop);
}
