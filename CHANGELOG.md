# Changelog

All notable changes to SquadTalk are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.5] - 2026-12-28

## [0.3.3] - 2026-12-28
### Added
- Windows NSIS installer (`SquadTalk-setup-x64.exe`) alongside the portable build and `.sha256` checksums.
- EN/PL localization keys (`update.*`) for update checks, errors, and `404` handling in `client-gui`.
- Pre-build version verification in `.github/workflows/main.yml` aligned with `[workspace.package]` in `Cargo.toml`.

### Changed
- Rebased `main` and updated tag `v0.3.3` to `652fc72` after fixing release workflow and installer packaging.

## [0.3.2] - 2026-12-28
### Changed
- Release version bump and workflow adjustments.

## [0.3.1] - 2026-12-28
### Added
- GitHub release-based auto-update support for the Debian relay server and Windows client.
