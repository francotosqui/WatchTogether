---
title: "Continuous Integration and Delivery"
---

<span id="continuous-integration-and-delivery" class="legacy-anchor"></span>

GitHub Actions validates code, audits dependencies and builds release artifacts. The workflow definitions under `.github/workflows/` are authoritative for triggers, tool versions, and pinned actions.

## One verdict per change (`checks.yml`)

Runs on pushes and pull requests targeting `main` or `dev`. It calls the workflows below and ends with the **Verdict** job, which answers one question: does this change work?

- ✅ **Works**: every check that applies to the change passed.
- ❌ **Does not work**: something broke. The verdict says what a person would notice and names the failing tests.
- ⚠️ **Could not be checked**: GitHub or the network failed before the check started. Run the failed jobs again.

The answer is in the run's summary. A pull request that does not work also gets one comment, which is updated once it works. While `main` does not work, an issue stays open with the reason; it closes by itself. Pull requests from forks get a read-only token, so they only have the summary. `infra/scripts/verdict.mjs` maps each check to its explanation: add an entry there when you add a job.

Pull requests run the end-to-end and upgrade checks only when they touch the app (`infra/scripts/changed-areas.sh`); a push to `dev` or `main` always does.

### CI (`ci.yml`)

| Job | Checks |
|---|---|
| Rust Tests | Rust `1.100.1` formatting, locked Clippy and tests for the session server and `owpctl` |
| .NET Tests | .NET SDK 10.0.401 locked restore, build, and tests; verifies locked restore rejects dependency drift |
| JavaScript Lint & Tests | Node 20.20.2 install, recursive ESLint, syntax check, and client unit tests |
| Release Script Tests | shellcheck, workflow lint and repository release/script/contract regression checks |
| Build Server | Release server image: builds, starts, answers and stops cleanly |
| Documentation Build | Site build and links |

### End-to-end and upgrade (`e2e.yml`)

The Playwright suite runs with Chrome on the oldest supported Jellyfin (`version.json`) and on the newest release (`infra/docker/dev/docker-compose.current.yml`, which Dependabot updates), split in three parts each. Every part starts its own development stack in authenticated mode with a temporary JWT secret and saved rooms enabled, and restarts the session server to check that they survive. Failed parts upload the Playwright report and print the server's log.

The upgrade job (`infra/scripts/test-upgrade.sh`) installs the last published plugin from its catalog, updates to this code, goes back and updates again, and checks the settings and sign-in each time. It also saves a room with the published server image and resumes it with this one.

### Security (`security.yml`)

Gitleaks and JavaScript CodeQL analysis run on every change. When a lock file changes, `infra/scripts/advisories.mjs` fails only for known vulnerabilities that the change adds; when the server Dockerfile changes, Trivy compares the new image with the published one the same way (critical and high, with a fix available).

### Server hardening (`server-hardening.yml`)

It fuzzes the real WebSocket ingress with a 30-second campaign on regular runs and a 300-second weekly campaign, replays the committed corpus, and runs a bounded 10-room load smoke against a disposable server. Campaigns have explicit time/resource bounds; they do not prove that defects, leaks, excessive RSS, or OOM conditions are absent or occur in production.

## Known vulnerabilities (`advisories.yml`)

A vulnerability published today in a dependency we already had is not the fault of the next change, so it does not block it. This workflow runs every day on `main`, audits every lock file and the published server image, and keeps one issue open while there is something to update. `ACCEPTED` in `infra/scripts/advisories.mjs` lists the few advisories that do not apply, and why.

## Publish (`publish.yml`)

Changes to server/image build inputs on `main` publish a `beta` image. Publishing a GitHub Release verifies version mirrors and the tag, scans the release image, and publishes the multi-platform versioned server image. The release workflow signs and attests the server image, Jellyfin plugin archive, and cross-platform `owpctl` binaries; it generates SBOMs and checksums, verifies the outputs, attaches them to the release, and updates the self-hosted plugin manifest on `main`.

The macOS programs are built in a job of their own that nothing else waits for, because GitHub often has no Mac free and cancels the job after 15 minutes. When that happens, `retry-macos.yml` runs only that job again, every 4 hours for up to 3 days, and adds the files to the release. It does not repeat a build that failed.

For WatchTogether `0.9.2`, the source release tag is `v0.9.2`; CI documents its release image marker as `watchtogether-session-server:v1.1.0`. The publish workflow removes the leading `v` for the GHCR semver tag, so the published image reference is `ghcr.io/francotosqui/watchtogether-session-server:0.9.2`; its source attestation identifies the tagged release source commit. The plugin targets Jellyfin package `Version="12.0.0"` and ABI `12.0.0.0`, resolved from the version properties in `Directory.Build.props`.

After the release image has been published, the current maintainer must update the production Compose image to the new digest and run `infra/scripts/verify-pins.sh`. The publish workflow does not update production Compose. The production pin is a follow-up to image publication because the digest is only known after the build completes. Follow [the release process](/development/release/) for the sequence and verification details.

## Restart failed pull request checks

An allowlisted author can comment `/rerun` on a pull request they opened. The `rerun.yml` workflow restarts the failed or timed out jobs of Checks for the current commit, and the verdict with them. A run that has not finished, and the publish workflow, are left alone. The command does not grant repository write access.

## Run checks locally

```bash
just fmt
just lint
just test
just e2e
```

`just test` includes Rust server, plugin, client, `owpctl`, and release-script checks. `just e2e` starts and provisions the development stack before running Playwright. See [Testing](/development/testing/) for prerequisites and authentication settings.

## Troubleshooting

- Rust formatting: run `just fmt`, then check with `cargo fmt --check` from the affected Rust crate.
- Clippy errors: run `just lint server` and address the warning before retrying CI.
- JavaScript failures: from `src/clients/jellyfin-web`, run `npm ci`, `npm run lint`, `npm run check:syntax`, and `npm test`.
- Plugin build or test failures: run `just test plugin`; it uses the pinned .NET 10.0.401 SDK container and locked restore.
- Docker image build failures: run `just build image`, then inspect the output from `just logs server` after recreating the service.
- Workflow validation failures: install both `actionlint` and `shellcheck`, or use Docker as described in [Contributing](/development/contributing/).

When a change adds a known vulnerability, update the affected dependency, or add the advisory to `ACCEPTED` with the reason it does not apply.

The project-site build uses Node.js 24 and locked npm dependencies in `docs/`. `npm run build` runs Astro diagnostics, creates the static site and search index, and checks generated links, headings, existing public routes and required assets. The deployment workflow publishes `docs/dist/` to GitHub Pages.
