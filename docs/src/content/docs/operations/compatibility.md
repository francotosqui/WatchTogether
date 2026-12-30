---
title: "Compatibility Matrix"
---

<span id="compatibility-matrix" class="legacy-anchor"></span>

This page summarizes the compatibility encoded by the repository's canonical version files.

## Official Matrix

| WatchTogether | Jellyfin packages | Jellyfin target ABI | Jellyfin image | File Transformation | Status |
|----------------|-------------------|---------------------|-----------------|---------------------|--------|
| `1.1.0` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Supported |
| `1.0.0` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Superseded |
| `0.9.2` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Superseded |
| `0.9.1` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Superseded |
| `0.9.0` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Superseded |
| `0.8.0` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Superseded |
| `0.7.0` | `12.0.0` | `12.0.0.0` | `12.1` | `3.0.1.0` | Superseded |
| `0.3.4` | `10.11.3` | `10.11.0.0` | `10.11.3` | `2.5.3.0` | Last for 10.11 |

"Jellyfin image" is the oldest version each release was tested on. Releases before `0.9.0` are OpenWatchParty's. The [security policy](https://github.com/francotosqui/WatchTogether/blob/main/SECURITY.md#supported-versions) says which releases get fixes.

## Devices and apps

Rooms are part of Jellyfin Web, so an app has to run it to show them.

| Device or app | Rooms |
|---------------|-------|
| Jellyfin Web in a computer browser | Yes |
| Jellium Desktop and Jellyfin Desktop | Yes |
| Jellyfin's official Android app | Yes, with the web player: in the app's own settings, choose **Web player** under **Video player type** |
| Jellyfin's official iPhone and iPad app | Yes, with the web player: the native video player option must stay off |
| TV apps and other native clients without Jellyfin Web (Android TV, Roku, Apple TV and similar) | No |
| Phone browsers | Not tested yet |

A device where rooms do not work can still use Jellyfin as usual.

## Tested Jellyfin versions

Every change runs the browser tests on Jellyfin **12.1**, the oldest supported version, and on **12.4**, the newest one tested. Versions in between are expected to work. A newer Jellyfin 12 will usually install the plugin too, because the target ABI `12.0.0.0` allows it, but that is not a promise until it is listed here.

## Notes

- OpenWatchParty `0.3.4` is the last release for the Jellyfin 10.11 line. It targets ABI `10.11.0.0` and is built against packages `10.11.3`. The Jellyfin 12 plugin does not run there.
- The plugin catalog also lists older packages. Being listed, or having a matching target ABI, does not make a release supported.
- Automatic client injection uses File Transformation `3.0.1.0` (archive ABI `12.0.0`). Native injection is preferred; see [installation](/operations/installation/#client-injection-compatibility-fallbacks) for fallbacks.
- WebSocket protocol version `1` is separate from the Jellyfin plugin ABI. Session server and `owpctl` source builds require Rust `1.100.1` or newer.

## How to Verify Locally

1. Check Jellyfin version in **Dashboard -> Server -> General**.
2. Check installed WatchTogether version in **Dashboard -> Plugins -> WatchTogether**.
3. Compare against the matrix above.

## Related Files

- Plugin repository manifest: `docs/public/jellyfin-plugin-repo/manifest.json`
- Plugin project references: `src/plugins/jellyfin/OpenWatchParty/OpenWatchPartyPlugin.csproj`
- Build metadata output: `src/plugins/jellyfin/OpenWatchParty/dist/meta.json`
