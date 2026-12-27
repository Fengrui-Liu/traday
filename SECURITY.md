# Security policy

## Private reporting

Please avoid public issues for security reports. Contact the maintainer at [liu.fr@outlook.com](mailto:liu.fr@outlook.com) or use GitHub private vulnerability reporting if enabled. Include the affected version, component, impact and a minimal reproduction using synthetic data. Remove API keys, local paths, personal records, URLs containing secrets and account details. Never attach a full workspace or configuration file.

## Scope and trust boundaries

- The main window receives explicit Tauri command grants. Rust validates requests and owns storage, connection approval and network access. Board and assistant queries use constrained read-only warehouse connections. Importers write to a separate data store.
- Custom feeds, public JSON and MCP sources use the network policies in `net.rs`. Loopback endpoints are allowed for local services where specified. Treat content returned by every service as untrusted.
- MCP discovery checks an affirmative read-only annotation and excludes recognized mutating actions. The user selects each tool. Calls compare the advertised definition with the approved version. A remote server can change its implementation without changing its definition. Use a trusted service with credentials that enforce read-only access server-side.
- The desktop app reads model API keys and MCP tokens from process variables or a private, plaintext `connection.env` file. Keep configuration files and databases out of version control. See [data and privacy](docs/PRIVACY.md) for context sent to models, existing configurations and storage.
- Local CLI adapters can use external providers and maintain independent sessions. The loopback MCP bridge uses a per-turn token. Review the CLI's permissions and account settings separately.
- User review is required to save assistant proposals for boards, methods and the journal. Derived calculations run in the bounded QuickJS worker.

See [release verification](docs/RELEASE.md) for package checks.
