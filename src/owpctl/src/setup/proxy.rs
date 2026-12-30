//! What the person pastes into their reverse proxy: `/ws` and `/invite` only,
//! so everything else on that host stays with whoever answers it today.

use serde::Serialize;
use url::Url;

#[derive(Debug, Clone, Serialize)]
pub struct Snippets {
    pub caddy: String,
    pub nginx: String,
    pub traefik: String,
}

/// `websocket` and `upstream` are already validated: nothing here escapes them.
pub fn snippets(websocket: &Url, upstream: &str) -> Snippets {
    let host = websocket.host_str().unwrap_or_default();
    let tls = websocket.scheme() == "wss";
    let site = format!(
        "{}{host}{}",
        if tls { "" } else { "http://" },
        websocket
            .port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default()
    );
    let prefix = websocket.path().strip_suffix("/ws").unwrap_or_default();
    // (public path, the server's path): they differ on an address of its own
    // that has a prefix.
    let routes = ["/ws", "/invite"].map(|path| (format!("{prefix}{path}"), path));

    let mut caddy = format!("{site} {{\n");
    for (public, path) in &routes {
        let rewrite = if public == path {
            String::new()
        } else {
            format!("        rewrite * {path}\n")
        };
        caddy.push_str(&format!(
            "    handle {public} {{\n{rewrite}        reverse_proxy {upstream}\n    }}\n"
        ));
    }
    caddy.push_str("    # Your other lines for this host stay as they are.\n}\n");

    let [(ws, ws_path), (invite, invite_path)] = &routes;
    let uri = |public: &str, path: &str| {
        if public == path {
            String::new()
        } else {
            path.to_string()
        }
    };
    let (ws_uri, invite_uri) = (uri(ws, ws_path), uri(invite, invite_path));
    let nginx = format!(
        r#"# Inside the server block of {host}
location = {ws} {{
    proxy_pass http://{upstream}{ws_uri};
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_read_timeout 86400s;
    proxy_send_timeout 86400s;
}}
location = {invite} {{
    proxy_pass http://{upstream}{invite_uri};
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}}
"#
    );

    let tls = if tls { "      tls: {}\n" } else { "" };
    let router = |name: &str, rule: String, middleware: Option<&str>| {
        let middleware = middleware
            .map(|name| format!("      middlewares: [{name}]\n"))
            .unwrap_or_default();
        format!("    {name}:\n      rule: \"Host(`{host}`) && {rule}\"\n      service: owp-session\n{middleware}{tls}")
    };
    let (routers, middlewares) = if prefix.is_empty() {
        (
            router(
                "owp-session",
                format!("(Path(`{ws}`) || Path(`{invite}`))"),
                None,
            ),
            String::new(),
        )
    } else {
        (
            router("owp-ws", format!("Path(`{ws}`)"), Some("owp-ws-path"))
                + &router("owp-invite", format!("Path(`{invite}`)"), Some("owp-invite-path")),
            format!(
                "  middlewares:\n    owp-ws-path:\n      replacePath:\n        path: {ws_path}\n    owp-invite-path:\n      replacePath:\n        path: {invite_path}\n"
            ),
        )
    };
    let traefik = format!(
        "http:\n  routers:\n{routers}{middlewares}  services:\n    owp-session:\n      loadBalancer:\n        servers:\n          - url: \"http://{upstream}\"\n"
    );
    Snippets {
        caddy,
        nginx,
        traefik,
    }
}
