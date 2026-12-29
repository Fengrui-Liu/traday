# Changelog

## Unreleased

### Added

- SEC issuer lookup and multi-company quarterly comparisons by ticker.
- SEC contact configuration in `connection.env`, shared rate-limit cooldowns and retrieval timestamps on cached filings used after failed refreshes.
- Per-tool MCP permissions and reapproval when definitions change.
- Bundled third-party notices and an Open Source Licenses menu item.
- Automated packaging of a universal macOS DMG and SHA-256 checksum without an Apple developer certificate.

### Changed

- New journals open empty and invite you to write your first entry. Existing records are unchanged.
- The debug build uses a separate development workspace. Local release builds still share data with the installed release.
- Model API keys and MCP tokens now come from the process environment or `connection.env`. See [credential setup for existing connections](docs/PRIVACY.md#credentials).
- Existing MCP connections need review. Refresh tools before granting access. Servers must explicitly mark eligible queries as read-only.
- The website drops the previous claim about model context. Journal and news access behave as before.
