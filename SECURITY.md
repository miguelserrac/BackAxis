# Security policy

BackAxis is a local desktop application. This document describes what is in
scope, how the application protects your data, and how to report a problem.

## Supported versions

Security fixes are made on the latest release and on `main`. Please update to
the newest version (Settings → Updates) before reporting.

## Scope and design

| Area | How it works |
| --- | --- |
| **Local engine API** | The engine listens only on the loopback interface (`127.0.0.1`); any other `--host` of the console executable is refused at start-up. Cross-origin requests are accepted only from the desktop shell and local development origins (`localhost` / `127.0.0.1`). |
| **MCP server** | Off by default. When enabled it is served on the same loopback port (`/mcp`), rejects non-loopback clients and foreign `Host` / `Origin` headers, and can require a bearer token. Its tools are typed and validated: there is **no arbitrary code execution**, downloads are rate-limited and heavy jobs are bounded. |
| **Strategies** | Built-in strategies and the visual Builder are data, not code. Python strategy plugins are loaded only from your own user strategies folder, by your choice, and run in a separate process with the Python installed on your computer. MCP clients cannot create or change them. |
| **Data at rest** | Market data, snapshots, settings and paper trades live in a local SQLite database in your user profile. Nothing is uploaded. |
| **Webhooks and tokens** | Discord webhook URLs, Telegram bot tokens and chat IDs are stored only in the local database, are sent only to the service you configure (HTTPS, short timeout, background thread), are redacted from every log line and are never included in error messages. Treat them like passwords: anyone holding the URL or token can post to your channel. Full backups exported from Settings include your settings, so keep backup files private. |
| **Diagnostics `.zip`** | Built on demand from Settings. Session and MCP tokens, `Authorization` headers, API keys, secrets, passwords, webhook URLs, bot tokens, chat IDs, e-mail addresses and user names inside paths are redacted before the archive is written. Review it before sharing. |
| **Updates** | In-app updates are downloaded from GitHub Releases and verified with the Tauri updater signature before installation. |
| **Paper trading** | Simulated records only. BackAxis never connects to a broker and never places orders. |

Out of scope: vulnerabilities that require an attacker who already controls
your user account or machine, issues in third-party data providers, and the
financial outcome of any strategy.

## Reporting a vulnerability

Please report privately by e-mail to **miseco.usa@gmail.com** with the subject
`BackAxis security`. Include the version, the operating system, steps to
reproduce and the impact you expect. Do not open a public issue for an
unpatched vulnerability.

You can expect an acknowledgement within a few days. Once a fix is available,
it is published in a release and noted in the [changelog](CHANGELOG.md).
