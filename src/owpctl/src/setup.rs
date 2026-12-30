//! The guided setup without its web server: signing in to Jellyfin, and
//! turning the person's choices into a configuration and proxy snippets.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};

use anyhow::{anyhow, bail, Context};
use serde::Deserialize;
use url::Url;

use crate::{
    command::CommandRunner,
    config::{DesiredConfig, JellyfinRuntime},
    diagnostics::{jellyfin_support, pass, warning, DiagnosticCheck, JellyfinSupport},
    jellyfin::{JellyfinClient, PluginInfo, PublicSystemInfo},
    state::InstallationState,
};

pub mod proxy;

/// A signed-in Jellyfin administrator. Kept in memory only: the password is
/// gone once this exists, and there is no `Serialize`.
pub struct AdminSession {
    url: Url,
    token: String,
    info: PublicSystemInfo,
    user: String,
    plugin: Option<PluginInfo>,
    /// The session server the installed plugin points to, if any.
    plugin_session_url: Option<String>,
}

impl std::fmt::Debug for AdminSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdminSession")
            .field("url", &self.url.as_str())
            .field("user", &self.user)
            .field("token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl AdminSession {
    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn info(&self) -> &PublicSystemInfo {
        &self.info
    }

    pub fn plugin(&self) -> Option<&PluginInfo> {
        self.plugin.as_ref()
    }

    pub fn client(&self) -> anyhow::Result<JellyfinClient> {
        Ok(JellyfinClient::new(self.url.clone())?.with_token(&self.token))
    }

    /// What connecting found, one line each; `plugin` is the installed
    /// version, which an installation changes.
    pub fn checks(&self, plugin: Option<&str>) -> Vec<DiagnosticCheck> {
        let version = &self.info.version;
        let supported = format!(
            "Jellyfin {version} supports WatchTogether {}",
            crate::VERSION
        );
        vec![
            pass(
                "jellyfin",
                format!("Jellyfin {version} ({})", self.info.server_name),
            ),
            pass("administrator", format!("Signed in as {}", self.user)),
            match jellyfin_support(version, crate::VERSION) {
                JellyfinSupport::Supported => pass("versions", supported),
                _ => warning(
                    "versions",
                    format!("Jellyfin {version} is not in the compatibility matrix"),
                ),
            },
            match plugin {
                Some(version) => pass("plugin", format!("WatchTogether {version} is installed")),
                None => warning("plugin", "Not installed yet: the Install step adds it"),
            },
        ]
    }
}

/// An http(s) or ws(s) address safe to copy into a configuration file.
fn parse_address(value: &str, what: &str, schemes: [&str; 2]) -> anyhow::Result<Url> {
    let [plain, secure] = schemes;
    let url = Url::parse(value.trim()).map_err(|_| anyhow!("{what} is not a valid URL"))?;
    if url.scheme() != plain && url.scheme() != secure {
        bail!("{what} must start with {plain}:// or {secure}://");
    }
    // The URL standard lets `;`, `$` or backticks into a host name.
    let host_is_plain = url.domain().is_none_or(|domain| {
        domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    });
    if url.host_str().is_none_or(str::is_empty) || !host_is_plain {
        bail!("{what} needs a host name or address");
    }
    if !url.username().is_empty() || url.password().is_some() {
        bail!("{what} must not contain a user name or password");
    }
    if url.query().is_some() || url.fragment().is_some() {
        bail!("{what} must not contain a query or fragment");
    }
    Ok(url)
}

/// Signs in to Jellyfin and reads what the setup needs. Writes nothing.
pub fn connect(url: &str, username: &str, password: &str) -> anyhow::Result<AdminSession> {
    let url = parse_address(url, "the Jellyfin URL", ["http", "https"])?;
    let client = JellyfinClient::new(url.clone())?;
    let info = client
        .public_info()
        .with_context(|| format!("cannot reach Jellyfin at {url}"))?;
    if !info.startup_wizard_completed {
        bail!("finish Jellyfin's startup wizard first");
    }
    let signed_in = client.authenticate(username, password)?;
    let client = client.with_token(&signed_in.access_token);
    let found = (|| -> anyhow::Result<_> {
        let version = &info.version;
        match jellyfin_support(version, crate::VERSION) {
            JellyfinSupport::Needs(need) => bail!(
                "Jellyfin {version} is too old for WatchTogether {}: it {need}",
                crate::VERSION
            ),
            JellyfinSupport::Unlisted { older: true } => bail!(
                "Jellyfin {version} is too old for WatchTogether {}",
                crate::VERSION
            ),
            _ => {}
        }
        let plugin = client
            .installed_plugin()
            .context("cannot tell whether the plugin is installed")?;
        let mut session_url = None;
        if plugin.is_some() {
            let configuration: serde_json::Value = client
                .plugin_configuration()
                .context("cannot read the plugin's configuration")?;
            session_url = configuration["SessionServerUrl"]
                .as_str()
                .filter(|url| !url.trim().is_empty())
                .map(str::to_string);
        }
        Ok((plugin, session_url))
    })();
    match found {
        Ok((plugin, plugin_session_url)) => Ok(AdminSession {
            url,
            token: signed_in.access_token,
            info,
            user: signed_in.user.name,
            plugin,
            plugin_session_url,
        }),
        Err(error) => {
            let _ = client.logout();
            Err(error)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlacement {
    /// Behind the reverse proxy, at `/ws` on Jellyfin's public origin.
    Proxy,
    /// No proxy: viewers reach the published port.
    Direct,
    /// An address of its own.
    Own,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyLocation {
    #[default]
    Host,
    Docker,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Docker,
    Systemd,
    External,
}

/// What the Addresses step sends.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Addresses {
    pub public_url: String,
    pub session: SessionPlacement,
    pub own_url: Option<String>,
    #[serde(default)]
    pub proxy_location: ProxyLocation,
    pub runtime: RuntimeKind,
    /// Container or unit name.
    pub name: Option<String>,
    pub port: u16,
    pub listen: Option<String>,
    pub log_level: String,
}

/// What `plan` needs to know about this machine.
#[derive(Debug, Clone, Default)]
pub struct Network {
    pub docker_gateway: Option<IpAddr>,
    pub docker_desktop: bool,
    pub lan_ip: Option<IpAddr>,
}

impl Network {
    pub fn detect(runner: &dyn CommandRunner) -> Self {
        let docker = |arguments: &[&str]| runner.read("docker", arguments).ok().flatten();
        let gateways: Vec<IpAddr> = docker(&[
            "network",
            "inspect",
            "bridge",
            "--format",
            "{{range .IPAM.Config}}{{.Gateway}} {{end}}",
        ])
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|address| address.parse().ok())
        .collect();
        Self {
            docker_gateway: gateways
                .iter()
                .find(|address| address.is_ipv4())
                .or(gateways.first())
                .copied(),
            docker_desktop: docker(&["info", "--format", "{{.OperatingSystem}}"])
                .is_some_and(|system| system.contains("Docker Desktop")),
            lan_ip: lan_ip(),
        }
    }
}

/// The address this machine would use towards another network. Connecting a
/// UDP socket only picks a route: nothing is sent.
pub(crate) fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// `url` as other people can open it: a loopback host means this machine only
/// to this machine, so it gives way to its network address.
pub(crate) fn reachable(url: &Url, lan_ip: Option<IpAddr>) -> Url {
    let mut reachable = url.clone();
    match lan_ip {
        Some(address) if is_loopback(url) && reachable.set_ip_host(address).is_ok() => reachable,
        _ => url.clone(),
    }
}

/// The configuration the choices lead to, before anything is written.
#[derive(Debug, Clone)]
pub struct Draft {
    pub config: DesiredConfig,
    /// Where the proxy sends `/ws` and `/invite`; none without a proxy.
    pub upstream: Option<String>,
    pub checks: Vec<DiagnosticCheck>,
    pub snippets: Option<proxy::Snippets>,
}

/// Container and unit names become command arguments, so they never start
/// with `-` and hold only what Docker or systemd accept.
fn validate_name(name: &str, what: &str, punctuation: &str) -> anyhow::Result<String> {
    let valid = name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || punctuation.contains(c));
    if !valid {
        bail!("the {what} name is not valid");
    }
    Ok(name.to_string())
}

fn websocket_url(public: &Url, addresses: &Addresses) -> anyhow::Result<Url> {
    let https = public.scheme() == "https";
    let websocket = match addresses.session {
        SessionPlacement::Proxy => {
            let mut url = public.clone();
            url.set_path("/ws");
            url.set_scheme(if https { "wss" } else { "ws" })
                .map_err(|()| anyhow!("cannot derive the WebSocket address"))?;
            url
        }
        SessionPlacement::Direct => {
            if https {
                bail!("without a proxy the session server is plain ws://, which browsers block from an https page: put it behind your proxy");
            }
            let mut url = public.clone();
            url.set_path("/ws");
            url.set_scheme("ws")
                .and_then(|()| url.set_port(Some(addresses.port)))
                .map_err(|()| anyhow!("cannot derive the WebSocket address"))?;
            url
        }
        SessionPlacement::Own => {
            let own = addresses
                .own_url
                .as_deref()
                .filter(|url| !url.trim().is_empty())
                .context("enter the session server's address")?;
            let url = parse_address(own, "the session server address", ["ws", "wss"])?;
            // The path goes into the proxy's configuration.
            let plain = url
                .path()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._~/-".contains(c));
            if !plain || !url.path().ends_with("/ws") {
                bail!("the session server address must end in /ws");
            }
            if https && url.scheme() == "ws" {
                bail!("browsers block ws:// from an https page: use wss://");
            }
            url
        }
    };
    Ok(websocket)
}

/// Where the server listens: chosen from where the proxy runs, unless the
/// person says otherwise and that can work.
fn listening_address(addresses: &Addresses, network: &Network) -> anyhow::Result<IpAddr> {
    let direct = addresses.session == SessionPlacement::Direct;
    let location = addresses.proxy_location;
    let explicit = addresses
        .listen
        .as_deref()
        .map(str::trim)
        .filter(|listen| !listen.is_empty());
    let listen = match explicit {
        Some(listen) => listen
            .parse::<IpAddr>()
            .map_err(|_| anyhow!("\"Listens on\" must be an IP address"))?,
        None if direct || location == ProxyLocation::Other => Ipv4Addr::UNSPECIFIED.into(),
        None if location == ProxyLocation::Host || network.docker_desktop => {
            Ipv4Addr::LOCALHOST.into()
        }
        None => network
            .docker_gateway
            .context("cannot find Docker's bridge gateway: set \"Listens on\" under Advanced")?,
    };
    let from_outside = direct || location == ProxyLocation::Other;
    let from_container = location == ProxyLocation::Docker && !network.docker_desktop;
    if listen.is_loopback() && (from_outside || from_container) {
        bail!(
            "{listen} only accepts connections from this machine itself, so {} could not reach it",
            if direct { "viewers" } else { "the proxy" }
        );
    }
    if from_outside && network.docker_gateway == Some(listen) {
        bail!("{listen} is only reachable from this machine and its containers");
    }
    Ok(listen)
}

fn upstream(
    listen: IpAddr,
    addresses: &Addresses,
    network: &Network,
) -> anyhow::Result<Option<String>> {
    if addresses.session == SessionPlacement::Direct {
        return Ok(None);
    }
    let location = addresses.proxy_location;
    let port = addresses.port;
    if location == ProxyLocation::Docker
        && network.docker_desktop
        && (listen.is_loopback() || listen.is_unspecified())
    {
        return Ok(Some(format!("host.docker.internal:{port}")));
    }
    let address = if !listen.is_unspecified() {
        listen
    } else {
        match location {
            ProxyLocation::Host => Ipv4Addr::LOCALHOST.into(),
            ProxyLocation::Docker => network
                .docker_gateway
                .context("cannot find Docker's bridge gateway")?,
            ProxyLocation::Other => network
                .lan_ip
                .context("cannot find this machine's network address")?,
        }
    };
    Ok(Some(SocketAddr::new(address, port).to_string()))
}

/// Whether what has to be restarted exists. A wrong name would otherwise stop
/// the installation halfway, with the plugin already downloaded.
pub fn check_runtime(runtime: &JellyfinRuntime, runner: &dyn CommandRunner) -> anyhow::Result<()> {
    let found = |program: &str, arguments: &[&str]| {
        runner
            .read(program, arguments)
            .map(|output| output.is_some())
            .with_context(|| format!("cannot execute {program}"))
    };
    match runtime {
        JellyfinRuntime::Docker { container } => {
            if !found("docker", &["container", "inspect", container])? {
                bail!("Docker shows owpctl no container named \"{container}\": look for its name with docker ps");
            }
        }
        JellyfinRuntime::Systemd { unit, .. } => {
            if !found("systemctl", &["cat", unit])? {
                bail!("systemd has no unit named \"{unit}\"");
            }
        }
        JellyfinRuntime::External => {}
    }
    Ok(())
}

/// Checks the choices and derives the configuration, keeping everything they
/// do not ask about. `state` says what owpctl already installed here.
pub fn plan(
    existing: Option<&DesiredConfig>,
    session: &AdminSession,
    addresses: &Addresses,
    network: &Network,
    state: Option<&InstallationState>,
) -> anyhow::Result<Draft> {
    const ELSEWHERE: &str =
        "this installation is managed another way: follow the guide's manual steps";
    if existing.is_some_and(|config| config.session_server.auth_mode == "asymmetric") {
        bail!("{ELSEWHERE} (it uses asymmetric keys)");
    }
    // `configuration`: owpctl wrote the secret, and maybe the plugin's address,
    // even if its server never started.
    let owned =
        state.is_some_and(|state| state.ownership.session_server || state.ownership.configuration);
    if session.plugin_session_url.is_some() && !owned {
        bail!("{ELSEWHERE} (the plugin already points to a session server)");
    }
    let public = parse_address(
        &addresses.public_url,
        "the Jellyfin address",
        ["http", "https"],
    )?;
    if addresses.port == 0 {
        bail!("the port must be from 1 to 65535");
    }
    crate::compose::validate_log_level(&addresses.log_level)?;
    let name = addresses.name.as_deref().unwrap_or_default();
    let runtime = match addresses.runtime {
        RuntimeKind::Docker => JellyfinRuntime::Docker {
            container: validate_name(name, "container", "_.-")?,
        },
        RuntimeKind::Systemd => JellyfinRuntime::Systemd {
            unit: validate_name(name, "unit", ":_.@-")?,
            plugin_directory: match existing.map(|config| &config.jellyfin.runtime) {
                Some(JellyfinRuntime::Systemd {
                    plugin_directory, ..
                }) => plugin_directory.clone(),
                _ => "/var/lib/jellyfin/plugins".to_string(),
            },
        },
        RuntimeKind::External => JellyfinRuntime::External,
    };
    let websocket = websocket_url(&public, addresses)?;
    let listen = listening_address(addresses, network)?;

    let ours = state.is_some_and(|state| state.ownership.session_server)
        && existing.is_some_and(|config| config.session_server.published_port == addresses.port);
    if !ours {
        match TcpListener::bind((listen, addresses.port)).map_err(|error| error.kind()) {
            Err(std::io::ErrorKind::AddrInUse) => bail!(
                "port {} is already in use on {listen}: choose another port",
                addresses.port
            ),
            Err(std::io::ErrorKind::AddrNotAvailable) => {
                bail!("this machine has no address {listen}: change \"Listens on\"")
            }
            _ => {}
        }
    }
    let upstream = upstream(listen, addresses, network)?;

    let mut config = match existing {
        Some(config) => config.clone(),
        None => {
            let mut config = DesiredConfig::local(session.url.clone())?;
            config.session_server.allowed_origins.clear();
            config
        }
    };
    let origin = public.origin().ascii_serialization();
    let previous =
        existing.map(|config| config.jellyfin.public_origin.origin().ascii_serialization());
    let origins = &mut config.session_server.allowed_origins;
    origins.retain(|other| previous.as_ref() != Some(other) || *other == origin);
    // People also open Jellyfin by its own address, such as the one used in
    // the house, and the session server must accept that page too.
    let mut also = vec![session.url.clone()];
    if is_loopback(&session.url) {
        also.push(reachable(&session.url, network.lan_ip));
    }
    for accepted in
        std::iter::once(origin).chain(also.iter().map(|url| url.origin().ascii_serialization()))
    {
        if !origins.contains(&accepted) {
            origins.push(accepted);
        }
    }
    config.jellyfin.base_url = session.url.clone();
    config.jellyfin.public_origin = public.clone();
    config.jellyfin.runtime = runtime;
    config.session_server.bind_address = listen;
    config.session_server.published_port = addresses.port;
    config.session_server.public_websocket_url = websocket.clone();
    config.session_server.log_level = addresses.log_level.clone();

    let (secure, scheme) = (websocket.scheme(), public.scheme());
    let reach = if listen.is_loopback() {
        "only this machine can reach it"
    } else if listen.is_unspecified() {
        "any machine in your network can reach it"
    } else if network.docker_gateway == Some(listen) {
        "this machine and its containers can reach it"
    } else {
        "machines that can reach that address can use it"
    };
    let checks = vec![
        pass(
            "websocket",
            format!("{scheme} Jellyfin with a {secure} session server: browsers allow it"),
        ),
        pass(
            "origins",
            format!(
                "The session server will accept {}",
                config.session_server.allowed_origins.join(", ")
            ),
        ),
        pass(
            "listen",
            format!("{}: {reach}", SocketAddr::new(listen, addresses.port)),
        ),
    ];
    let snippets = upstream
        .as_deref()
        .map(|upstream| proxy::snippets(&websocket, upstream));
    Ok(Draft {
        config,
        upstream,
        checks,
        snippets,
    })
}

#[cfg(test)]
mod tests;
