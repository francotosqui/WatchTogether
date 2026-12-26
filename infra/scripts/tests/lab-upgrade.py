#!/usr/bin/env python3
"""Exercise the real published -> candidate -> published -> candidate Jellyfin upgrade path.

Python standard library and Docker CLI only. Run with --dist PUBLISH_DIRECTORY;
infra/scripts/test-upgrade.sh builds that directory and runs this.
No production container, existing volume, plugin file or configuration is touched.
--keep preserves the disposable container/volumes and workspace for inspection;
the in-process repository always stops when this program exits.
"""

import argparse
import base64
import copy
import functools
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from datetime import datetime, timezone
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlencode, urlsplit
from urllib.request import ProxyHandler, Request, build_opener
import zipfile


GUID = "0f2fd0fd-09ff-4f49-9f1c-4a8f421a4b7d"
OFFICIAL = "https://francotosqui.github.io/WatchTogether/jellyfin-plugin-repo/manifest.json"
CONFIG = f"/Plugins/{GUID}/Configuration"
# Older versions in the catalog use the previous name, OpenWatchParty.
# /Packages merges both under either, so packages are always matched by GUID.
NAME = "WatchTogether"
CLIENT = ('MediaBrowser Client="OpenWatchParty upgrade lab", Device="lab", '
          'DeviceId="owp-upgrade-lab", Version="1.0"')
WAIT_SECONDS = 60
REPOSITORY = Path(__file__).resolve().parents[3]


class LabError(Exception):
    """A diagnostic safe to print: never include response bodies or credentials."""


def field(obj, name, default=None):
    """Jellyfin JSON casing differs between server versions and DTOs."""
    if not isinstance(obj, dict):
        return default
    return next((v for k, v in obj.items() if k.casefold() == name.casefold()), default)


def version_key(value):
    parts = str(value).split(".")
    if not 2 <= len(parts) <= 4 or any(not p.isdigit() for p in parts):
        raise LabError("versión inválida")
    return tuple(map(int, parts)) + (0,) * (4 - len(parts))


def published_package():
    """The catalog entry of the plugin, as this checkout has it."""
    manifest = json.loads((REPOSITORY / "docs/public/jellyfin-plugin-repo/manifest.json").read_text())
    return next(p for p in manifest if field(p, "guid") == GUID)


def newest_published():
    return max((v["version"] for v in published_package()["versions"]), key=version_key)


def current_jellyfin():
    """The image of the newest Jellyfin release the project tests on."""
    compose = (REPOSITORY / "infra/docker/dev/docker-compose.current.yml").read_text()
    return re.search(r"^\s+image:\s+(\S+)$", compose, re.MULTILINE)[1]


def require(condition, detail):
    if not condition:
        raise LabError(detail)


class RepositoryHandler(http.server.SimpleHTTPRequestHandler):
    """Expose only the two public artifacts, without request/access logging."""

    def log_message(self, *args):
        pass

    def do_GET(self):
        if urlsplit(self.path).path not in ("/manifest.json", "/candidate.zip"):
            self.send_error(404)
            return
        super().do_GET()

    def do_HEAD(self):
        if urlsplit(self.path).path not in ("/manifest.json", "/candidate.zip"):
            self.send_error(404)
            return
        super().do_HEAD()


class Lab:
    def __init__(self, args):
        self.args = args
        self.name = f"owp-upgrade-{os.getpid()}"
        self.root = None
        self.cid = None
        self.httpd = None
        self.http_thread = None
        self.token = ""
        self.server_id = None
        self.failed = 0
        self.step = "inicio"
        self.started = time.monotonic()
        self.hidden = []
        self.password = self.hide(secrets.token_urlsafe(32))
        self.expected = {
            "JwtSecret": self.hide(base64.b64encode(secrets.token_bytes(32)).decode()),
            "SessionServerUrl": "wss://upgrade.example/ws",
            "AppearanceOpacity": 80,
            "AppearanceTextSize": 17,
            "InviteTtlSeconds": 120,
            "HideNativeSyncPlayButton": True,
            "ShowSyncNudgeButton": True,
        }
        self.base = f"http://127.0.0.1:{args.port}"
        # Local API calls must not go through an operator's HTTP proxy.
        self.opener = build_opener(ProxyHandler({}))
        self.local_url = None
        self.package_name = NAME

    def hide(self, value):
        if isinstance(value, str) and value:
            self.hidden.append(value)
        return value

    def redact(self, value):
        text = str(value)
        for secret in self.hidden:
            text = text.replace(secret, "[REDACTADO]")
        text = re.sub(r"[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+",
                      "[JWT REDACTADO]", text)
        # Suppress suspicious log lines, including unknown credentials. Normal
        # check labels such as "JwtSecret idéntico" contain no credential value.
        if ("Jellyfin:" in text and re.search(
                r"(?i)secret|password|authorization|bearer|private.?key|"
                r"(?:access.?token|api.?key|token)\s*[\"']?\s*[:=]", text)):
            return "[línea con credenciales omitida]"
        # Strip terminal control sequences and keep every result on one line.
        return re.sub(r"[\x00-\x1f\x7f-\x9f]", " ", text)[:1400]

    def emit(self, status, detail, step=None):
        print(f"{status} {step or self.step}: {self.redact(detail)}", flush=True)

    def fail(self, detail):
        self.failed += 1
        self.emit("FAIL", detail)
        self.logs()

    def check(self, label, action):
        try:
            value = action()
        except LabError as exc:
            self.fail(f"{label}: {exc}")
            return False, None
        except Exception as exc:
            # Raw exception strings can contain HTTP bodies, tokens or passwords.
            self.fail(f"{label}: {type(exc).__name__} (detalle sensible omitido)")
            return False, None
        self.emit("PASS", label)
        return True, value

    def docker(self, *args, timeout=60):
        result = subprocess.run(["docker", *args], capture_output=True,
                                text=True, timeout=timeout, check=False)
        require(result.returncode == 0,
                f"docker {args[0]} terminó con código {result.returncode}")
        return result.stdout

    def owned_id(self):
        # Never fall back to a name: an existing same-name container is not ours.
        if self.cid is None and self.root:
            cidfile = self.root / "container.cid"
            if cidfile.is_file():
                candidate = cidfile.read_text().strip()
                if re.fullmatch(r"[a-f0-9]{64}", candidate):
                    self.cid = candidate
        return self.cid

    def logs(self):
        if not self.owned_id():
            self.emit("INFO", "no hay contenedor propio con registros")
            return
        try:
            result = subprocess.run(
                ["docker", "logs", "--tail", "2000", self.cid],
                capture_output=True, text=True, timeout=5, check=False)
            lines = [line for line in (result.stdout + result.stderr).splitlines()
                     if "openwatchparty" in line.casefold() or NAME.casefold() in line.casefold()]
            for line in lines[-10:]:
                self.emit("INFO", f"Jellyfin: {line}")
            if not lines:
                self.emit("INFO", "sin líneas del complemento en las últimas 2000 líneas")
        except Exception:
            self.emit("INFO", "no se pudieron leer los registros propios")

    def api(self, path, method="GET", data=None, timeout=10, expected=(200,)):
        headers = {"Authorization": CLIENT + (f', Token="{self.token}"'
                                               if self.token else "")}
        payload = None
        if data is not None:
            payload = json.dumps(data).encode()
            headers["Content-Type"] = "application/json"
        req = Request(self.base + path, data=payload, headers=headers, method=method)
        try:
            with self.opener.open(req, timeout=timeout) as response:
                status, body = response.status, response.read()
        except HTTPError as exc:
            status = exc.code
            exc.close()
            raise LabError(f"{method} {path.split('?')[0]}: HTTP {status}") from None
        except (URLError, OSError, TimeoutError):
            raise LabError(f"{method} {path.split('?')[0]}: API inaccesible") from None
        require(status in expected, f"{method} {path.split('?')[0]}: HTTP {status}")
        if not body or path == "/health":
            return None
        try:
            return json.loads(body)
        except (ValueError, UnicodeError):
            raise LabError(f"{method} {path.split('?')[0]}: JSON inválido") from None

    def wait(self, predicate, detail):
        deadline = time.monotonic() + WAIT_SECONDS
        last = None
        while time.monotonic() < deadline:
            try:
                result = predicate(max(0.05, min(2, deadline - time.monotonic())))
                if result:
                    return result
            except LabError as exc:
                last = exc
            remaining = deadline - time.monotonic()
            if remaining > 0:
                time.sleep(min(0.25, remaining))
        suffix = f"; {last}" if last else ""
        raise LabError(f"{detail}: condición no cumplida en 60 s{suffix}")

    def ready(self):
        def probe(timeout):
            # Share one deadline across health and API, rather than two 60s waits.
            started = time.monotonic()
            self.api("/health", timeout=timeout)
            timeout = max(0.05, timeout - (time.monotonic() - started))
            info = self.api("/System/Info" if self.token else "/System/Info/Public",
                            timeout=timeout)
            server_id = field(info, "Id")
            if not server_id:
                return False
            if self.server_id:
                require(server_id == self.server_id, "la API cambió de servidor")
            else:
                self.server_id = server_id
            return info if (self.token or
                            isinstance(field(info, "StartupWizardCompleted"), bool)) else False
        return self.wait(probe, "/health y API lista")

    def start(self):
        require(shutil.which("docker"), "no se encontró el CLI docker")
        self.root = Path(tempfile.mkdtemp(prefix=f"{self.name}-"))
        self.docker("create", "--name", self.name,
                    "--cidfile", str(self.root / "container.cid"),
                    "--label", f"owp.upgrade.lab={self.root.name}",
                    "--publish", f"127.0.0.1:{self.args.port}:8096",
                    "--volume", "/config", "--volume", "/cache",
                    "--add-host", "host.docker.internal:host-gateway",
                    "--pull=missing", self.args.image)
        require(self.owned_id(), "Docker no escribió el identificador propio")
        self.docker("start", self.cid)
        self.emit("INFO", f"contenedor {self.name}; carpeta {self.root}")
        info = self.ready()
        require(field(info, "StartupWizardCompleted") is False,
                "el contenedor no tiene una configuración inicial vacía")
        # Jellyfin's temporary startup server already answers the public info,
        # but returns 503 here until the real server takes over.
        self.wait(lambda timeout: self.api("/Startup/Configuration", timeout=timeout) or True,
                  "asistente inicial listo")
        for path, method, data in (
                ("/Startup/Configuration", "POST", {
                    "ServerName": self.name, "UICulture": "en-US",
                    "MetadataCountryCode": "US", "PreferredMetadataLanguage": "en"}),
                ("/Startup/User", "GET", None),
                ("/Startup/User", "POST", {"Name": "upgrade-admin", "Password": self.password}),
                ("/Startup/RemoteAccess", "POST", {
                    "EnableRemoteAccess": False, "EnableAutomaticPortMapping": False}),
                ("/Startup/Complete", "POST", {})):
            self.api(path, method, data, expected=(200,) if method == "GET" else (204,))
        auth = self.api("/Users/AuthenticateByName", "POST", {
            "Username": "upgrade-admin", "Pw": self.password})
        self.token = self.hide(field(auth, "AccessToken", ""))
        require(self.token, "la autenticación no devolvió un token")
        self.ready()

    def restart(self):
        require(self.owned_id(), "no hay contenedor propio")
        self.docker("restart", "--time", "3", self.cid)
        self.ready()

    def add_repo(self, url, name):
        repos = self.api("/Repositories")
        require(isinstance(repos, list), "/Repositories no devolvió una lista")
        # In a fresh disposable lab these are the only catalogs under test.
        # Removing the stock catalog avoids unrelated downloads at each startup.
        repos = [repo for repo in repos if field(repo, "Url") in (OFFICIAL, self.local_url)]
        repos = [repo for repo in repos if field(repo, "Url") != url]
        repos.append({"Name": name, "Url": url, "Enabled": True})
        self.api("/Repositories", "POST", repos, expected=(204,))
        actual = self.api("/Repositories")
        require(any(field(r, "Url") == url and field(r, "Enabled") is True for r in actual),
                "el catálogo no quedó agregado y habilitado")

    def offers(self):
        packages = self.api("/Packages", timeout=60)
        require(isinstance(packages, list), "/Packages no devolvió una lista")
        offers = []
        for package in packages:
            if str(field(package, "Guid", field(package, "Id", ""))).replace("-", "").lower() != GUID.replace("-", ""):
                continue
            for item in field(package, "Versions", []):
                offers.append((package, item))
        require(offers, "el GUID no aparece en /Packages")
        return offers

    def plugins(self):
        plugins = self.api("/Plugins")
        require(isinstance(plugins, list), "/Plugins no devolvió una lista")
        return [p for p in plugins if
                str(field(p, "Id", "")).replace("-", "").lower() == GUID.replace("-", "")]

    def active(self, version):
        plugins = self.plugins()
        self.emit("INFO", "versiones instaladas: " + ", ".join(
            f"{field(p, 'Version')} ({field(p, 'Status')})" for p in plugins))
        active = [p for p in plugins if field(p, "Status") in ("Active", 0)]
        require(len(active) == 1, f"se esperaba una versión activa; hay {len(active)}")
        require(version_key(field(active[0], "Version")) == version_key(version),
                f"la única versión activa no es {version}")

    def install(self, version, repository):
        candidates = [(p, v) for p, v in self.offers()
                      if version_key(field(v, "Version")) == version_key(version)
                      and field(v, "RepositoryUrl") == repository]
        require(candidates, f"{version} no está ofrecida por el catálogo seleccionado")
        package, release = candidates[0]
        self.package_name = field(package, "Name", NAME)
        query = urlencode({"assemblyGuid": GUID, "version": field(release, "Version"),
                           "repositoryUrl": repository})
        self.api(f"/Packages/Installed/{quote(self.package_name, safe='')}?{query}",
                 "POST", timeout=60, expected=(204,))
        # Installing an already superseded version may preserve its old status.
        # Explicit Enable is the dashboard/API operation for selecting a version.
        self.enable(version)

    def enable(self, version):
        matches = [p for p in self.plugins()
                   if version_key(field(p, "Version")) == version_key(version)]
        require(len(matches) == 1, "la versión solicitada no está instalada una sola vez")
        actual = field(matches[0], "Version")
        self.api(f"/Plugins/{GUID}/{quote(actual, safe='')}/Enable", "POST", expected=(204,))

    def configure(self):
        config = self.api(CONFIG)
        require(isinstance(config, dict), "configuración inválida")
        # Merge unknown fields too; do not reset preferences from either version.
        for name, value in self.expected.items():
            key = next((k for k in config if k.casefold() == name.casefold()), name)
            config[key] = value
        self.api(CONFIG, "POST", config, expected=(204,))

    def configuration_checks(self):
        ok, actual = self.check("releer configuración", lambda: self.api(CONFIG))
        if not ok:
            return
        for name, value in self.expected.items():
            def compare(name=name, value=value):
                found = field(actual, name)
                require(type(found) is type(value) and found == value,
                        f"{name}: el valor cambió o falta")
            self.check(f"{name} idéntico al valor guardado", compare)

    def token_check(self, number=None):
        body = self.api("/OpenWatchParty/Token", expected=(200,))
        token = self.hide(field(body, "token"))
        require(isinstance(token, str) and token.count(".") == 2,
                "HTTP 200 sin JWT firmado")
        if number is not None:
            try:
                segment = token.split(".")[0]
                header = json.loads(base64.urlsafe_b64decode(segment + "=" * (-len(segment) % 4)))
            except (ValueError, UnicodeError):
                raise LabError("cabecera JWT inválida") from None
            require(field(header, "alg") == "RS256", "el JWT no declara alg RS256")

    def serve(self):
        source = self.args.dist.resolve()
        require(source.is_dir() and (source / "OpenWatchPartyPlugin.dll").is_file(),
                "--dist debe contener OpenWatchPartyPlugin.dll en la raíz")
        package = copy.deepcopy(published_package())
        baseline = next(v for v in package["versions"]
                        if version_key(v["version"]) == version_key(self.args.baseline))
        package["name"] = NAME
        package["owner"] = "francotosqui"
        public = self.root / "repository"
        public.mkdir()
        archive = public / "candidate.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zipped:
            for path in sorted(source.rglob("*")):
                require(not path.is_symlink(), "--dist contiene un enlace simbólico")
                if path.is_file() and path.name.casefold() != "meta.json":
                    zipped.write(path, path.relative_to(source).as_posix())
        with zipfile.ZipFile(archive) as zipped:
            require(all(Path(n).name.casefold() != "meta.json" for n in zipped.namelist()),
                    "el ZIP contiene meta.json")
        handler = functools.partial(RepositoryHandler, directory=str(public))
        self.httpd = http.server.ThreadingHTTPServer(("0.0.0.0", 0), handler)
        port = self.httpd.server_port
        self.local_url = f"http://host.docker.internal:{port}/manifest.json"
        package["versions"] = [{
            "version": self.args.version,
            "changelog": "Disposable local upgrade-path test",
            "targetAbi": baseline["targetAbi"],
            "sourceUrl": f"http://host.docker.internal:{port}/candidate.zip",
            "checksum": hashlib.md5(archive.read_bytes()).hexdigest(),
            "timestamp": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
        }]
        (public / "manifest.json").write_text(json.dumps([package]), encoding="utf-8")
        self.http_thread = threading.Thread(
            target=functools.partial(self.httpd.serve_forever, poll_interval=0.1), daemon=True)
        self.http_thread.start()
        self.add_repo(self.local_url, f"{NAME} upgrade lab")
        # /Packages fetching this manifest proves container -> host reachability.
        self.emit("INFO", f"catálogo {self.local_url}; ABI {baseline['targetAbi']}; ZIP sin meta.json")

    def two_catalogs(self):
        repos = self.api("/Repositories")
        enabled = {field(r, "Url") for r in repos if field(r, "Enabled") is True}
        require(OFFICIAL in enabled and self.local_url in enabled,
                "no están habilitados los dos catálogos")
        offers = self.offers()
        for package, release in offers:
            self.emit("INFO", f"/Packages GUID {GUID}: {field(release, 'Version')}; "
                      f"catálogo {field(release, 'RepositoryUrl', '(sin origen)')}")
        for version, repo in ((self.args.baseline, OFFICIAL), (self.args.version, self.local_url)):
            require(any(version_key(field(v, "Version")) == version_key(version)
                        and field(v, "RepositoryUrl") == repo for _, v in offers),
                    f"falta {version} con su origen en /Packages")

    def update_task(self, timeout=10):
        tasks = self.api("/ScheduledTasks", timeout=timeout)
        task = next((t for t in tasks if field(t, "Key") == "PluginUpdates"), None)
        require(task is not None, "no se encontró la tarea PluginUpdates")
        require(any(field(t, "Type") == "StartupTrigger" for t in field(task, "Triggers", [])),
                "PluginUpdates no tiene disparador de arranque")
        return task

    def automatic_update_check(self):
        before = field(self.update_task(), "LastExecutionResult")
        self.restart()

        def finished(timeout):
            task = self.update_task(timeout)
            result = field(task, "LastExecutionResult")
            if (not result or result == before or field(task, "State") != "Idle"):
                return False
            require(field(result, "Status") == "Completed",
                    "la tarea automática de actualización no terminó correctamente")
            return True
        # Observe the actual startup job, rather than passing before it executes.
        self.check("tarea automática de arranque terminada", lambda: self.wait(
            finished, "PluginUpdates de este arranque"))
        self.check(f"{self.args.baseline} sigue siendo la única versión activa",
                   lambda: self.active(self.args.baseline))
        def no_pending():
            plugins = self.plugins()
            require(all(version_key(field(p, "Version")) == version_key(self.args.baseline)
                        for p in plugins), "se descargó otra versión automáticamente")
        self.check("sin otra versión descargada ni actualización pendiente", no_pending)

    def transition(self, version, repository, rollback=False):
        if rollback:
            installed = self.plugins()
            # A newer Superseded version can be promoted again at startup.
            # Disable it explicitly, using the same per-version API as the UI.
            for plugin in installed:
                actual = field(plugin, "Version")
                if version_key(actual) > version_key(version):
                    self.api(f"/Plugins/{GUID}/{quote(actual, safe='')}/Disable",
                             "POST", expected=(204,))
        # Installing a version that is already on disk lists it twice until the
        # next restart, so select it with Enable instead.
        if any(version_key(field(p, "Version")) == version_key(version)
               for p in self.plugins()):
            self.enable(version)
        else:
            self.install(version, repository)
        self.restart()

    def activate_rsa(self):
        key = self.api("/OpenWatchParty/SigningKey")
        kid = field(field(key, "jwk"), "kid")
        require(isinstance(kid, str) and kid, "SigningKey no devolvió jwk.kid")
        self.api("/OpenWatchParty/SigningKey/Activate", "POST", {"Kid": kid}, expected=(204,))
        active = self.api("/OpenWatchParty/SigningKey")
        require(field(active, "active") is True and field(field(active, "jwk"), "kid") == kid,
                "la clave RSA solicitada no quedó activa")

    def run(self):
        self.step = "1"
        ready, _ = self.check("contenedor aislado, asistente completo y autenticación", self.start)
        if not ready:
            for step in range(2, 9):
                self.emit("INFO", "omitido: no hay una API propia autenticada", str(step))
            return

        self.step = "2"
        self.check("catálogo oficial agregado", lambda: self.add_repo(OFFICIAL, f"{NAME} official"))
        self.check(f"instalar {self.args.baseline} oficial y reiniciar",
                   lambda: self.transition(self.args.baseline, OFFICIAL))
        baseline, _ = self.check(f"{self.args.baseline} es la única versión activa",
                                 lambda: self.active(self.args.baseline))

        self.step = "3"
        if baseline:
            self.check("guardar los valores de prueba", self.configure)
            self.configuration_checks()
            self.check("/OpenWatchParty/Token HTTP 200 con JWT", self.token_check)
        else:
            self.emit("INFO", f"omitido: no está activa la {self.args.baseline} inicial")

        self.step = "4"
        served, _ = self.check("ZIP, manifiesto y catálogo local agregados", self.serve)

        self.step = "5"
        if served:
            self.check("los dos catálogos ofrecen las versiones del GUID", self.two_catalogs)
            self.check("reinicio con los dos catálogos", self.automatic_update_check)
        else:
            self.emit("INFO", "omitido: no está disponible el catálogo local")

        for step, version, repository, rollback in (
                ("6", self.args.version, self.local_url, False),
                ("7", self.args.baseline, OFFICIAL, True),
                ("8", self.args.version, self.local_url, False)):
            self.step = step
            if repository is None:
                self.emit("INFO", "omitido: no está disponible el catálogo local")
                continue
            self.check(f"seleccionar {version} por API y reiniciar", lambda: self.transition(
                version, repository, rollback))
            active, _ = self.check(f"única versión activa: {version}", lambda: self.active(version))
            self.configuration_checks()
            if step != "8":
                self.check("/OpenWatchParty/Token HTTP 200 con JWT", self.token_check)
            elif active:
                activated, _ = self.check("obtener y activar clave RSA", self.activate_rsa)
                if activated:
                    # Never retry a token request: alternating 500s must be visible.
                    for number in range(1, 13):
                        self.check(f"token RSA {number}/12: HTTP 200 y alg RS256",
                                   lambda number=number: self.token_check(number))
                else:
                    self.emit("INFO", "12 tokens RSA omitidos: no se pudo activar la clave")
            else:
                self.emit("INFO", "RSA omitido: no está activa la versión nueva")

    def cleanup(self):
        self.step = "limpieza"
        if self.httpd:
            def close_repository():
                try:
                    # shutdown() deadlocks if serve_forever() never started.
                    if self.http_thread and self.http_thread.is_alive():
                        self.httpd.shutdown()
                        self.http_thread.join(timeout=2)
                finally:
                    self.httpd.server_close()
            self.check("detener el catálogo local propio", close_repository)
        if self.args.keep:
            self.emit("INFO", f"--keep: conservados {self.name} y {self.root}; catálogo detenido")
        else:
            if self.owned_id():
                self.check("eliminar solo el contenedor propio y sus volúmenes anónimos",
                           lambda: self.docker("rm", "--force", "--volumes", self.cid, timeout=15))
            if self.root:
                self.check("eliminar solo la carpeta temporal propia", lambda: shutil.rmtree(self.root))
        self.emit("INFO", f"duración {time.monotonic() - self.started:.1f} s; FAIL {self.failed}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", required=True, type=Path)
    parser.add_argument("--version", required=True, help="assembly version of --dist")
    parser.add_argument("--baseline", default=newest_published(),
                        help="published version to upgrade from (default: the newest one)")
    parser.add_argument("--image", default=current_jellyfin())
    parser.add_argument("--port", type=int, default=18197)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    try:
        require(version_key(args.version) > version_key(args.baseline),
                f"--version debe ser posterior a {args.baseline}")
        require(1 <= args.port <= 65535, "--port fuera de rango")
        require(args.dist.is_dir() and (args.dist / "OpenWatchPartyPlugin.dll").is_file(),
                "--dist debe contener OpenWatchPartyPlugin.dll en la raíz")
    except LabError as exc:
        print(f"FAIL argumentos: {exc}", flush=True)
        return 1

    lab = Lab(args)

    def interrupted(signum, frame):
        raise KeyboardInterrupt

    previous = signal.signal(signal.SIGTERM, interrupted)
    try:
        lab.run()
    except KeyboardInterrupt:
        lab.fail("prueba interrumpida")
    except Exception as exc:
        lab.fail(f"error inesperado: {type(exc).__name__} (detalle sensible omitido)")
    finally:
        # A second interruption must not skip cleanup of our disposable resources.
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        try:
            lab.cleanup()
        except Exception as exc:
            lab.fail(f"limpieza incompleta: {type(exc).__name__}")
        finally:
            signal.signal(signal.SIGTERM, previous)
    return 1 if lab.failed else 0


if __name__ == "__main__":
    sys.exit(main())
