# Security Policy

## Supported Versions

While kurrilo is in `0.x`, security fixes are applied to the **latest minor release** only.

| Version | Supported |
|---|---|
| Latest `0.x` minor | Yes |
| Older `0.x` releases | No |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report privately through **GitHub Security Advisories** ("Report a vulnerability" in the repository's Security tab).

- **First response:** Within **7 days**.
- **What to include:** Release version (from the zip filename or `Cargo.toml`), Windows version, reproduction steps or proof-of-concept input (e.g. escape sequence, config file, or drag-drop scenario), and expected vs actual behaviour.
- **Disclosure:** Once a fix is released, we will publish an advisory crediting the reporter (unless you prefer to remain anonymous).

For details on kurrilo's trust boundaries and security defaults, see [docs/security-model.md](docs/security-model.md).
