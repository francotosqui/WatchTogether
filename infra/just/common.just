# ============================================================================
# Shared variables and settings for all just modules
# ============================================================================

set shell := ["bash", "-euo", "pipefail", "-c"]
set quiet

# -- Project -----------------------------------------------------------------

project_name      := "OpenWatchParty"
compose_file      := "infra/docker/dev/docker-compose.yml"
jellyfin_version  := `jq -er .jellyfinImageVersion version.json`
# JELLYFIN_CURRENT=true runs the newest Jellyfin release instead of the oldest supported one.
compose_current   := if env("JELLYFIN_CURRENT", "") == "true" { " -f infra/docker/dev/docker-compose.current.yml" } else { "" }
compose           := "JELLYFIN_VERSION=" + jellyfin_version + " docker compose -f " + compose_file + compose_current
compose_tools     := "JELLYFIN_VERSION=" + jellyfin_version + " docker compose --profile tools -f " + compose_file
compose_prod_file := "infra/docker/prod/docker-compose.yml"
compose_prod      := "docker compose -f " + compose_prod_file

# -- Directories -------------------------------------------------------------

plugin_dir  := "src/plugins/jellyfin/OpenWatchParty"
client_dir  := "src/clients/jellyfin-web"
server_dir  := "src/server"

# -- Containers --------------------------------------------------------------

jellyfin_ctr := "jellyfin-dev"
session_ctr  := "owp-session-server"

# -- Client JS files (order matters for plugin loading) ----------------------

client_js_files := "state.js utils/time.js utils/url.js utils/i18n.js utils/video.js utils/native-player.js utils/misc.js utils/media.js utils/log.js ui/styles.js ui/indicators.js ui/toasts.js ui/cards.js ui/panel-elements.js ui/avatars.js ui/lobby.js ui/participants.js ui/leave-confirm.js ui/saved-sessions.js ui/room.js ui/home.js ui/queue.js ui/away.js ui/direct-invites.js ui/guest-controls.js ui/render.js ui/header.js playback/play.js playback/bind.js playback/sync.js chat/messages.js chat/typing.js chat/mentions.js chat/timestamps.js chat/alerts.js chat/emoji-data.js chat/emoji-picker.js chat/input.js ws/send.js app/saved-sessions.js ws/auth.js ws/validation.js ws/handlers/room.js ws/handlers/sync.js ws/handlers/playback.js ws/handlers/clock.js ws/connection.js app/invite.js app/direct-invites.js app/queue.js app/tracks.js app/segments.js app/start.js app/lifecycle.js app/cleanup.js"

# -- Colors ------------------------------------------------------------------

GREEN  := '\033[0;32m'
YELLOW := '\033[0;33m'
BLUE   := '\033[0;34m'
CYAN   := '\033[0;36m'
RED    := '\033[0;31m'
BOLD   := '\033[1m'
RESET  := '\033[0m'

# -- File Transformation plugin ------------------------------------------------

ft_version          := `jq -er .fileTransformationVersion version.json`
ft_abi              := `jq -er .fileTransformationAbi version.json`
ft_sha256           := `jq -er .fileTransformationSha256 version.json`
ft_url     := "https://github.com/IAmParadox27/jellyfin-plugin-file-transformation/releases/download/" + ft_version + "/Release-" + ft_abi + ".zip"
ft_dir     := "infra/docker/dev/config-auto/plugins/FileTransformation"
ft_marker  := ft_dir + "/.version"
