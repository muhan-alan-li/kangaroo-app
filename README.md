# Kangaroo

Kangaroo is a macOS job search and application tracker. The repository is split
into two roots:

- `server/` — the Rust workspace: scan sources, profile-driven filtering,
  SQLite storage, the engine, and the menu-bar server.
- `client/` — the SwiftPM app: SwiftUI dashboard, profile editor, settings,
  socket transport, and release packaging.

Project architecture documentation lives in [Kangaroo on Linear](https://linear.app/muhan-li/project/kangaroo-aa2e85d7852e).
Committed configuration and board lists live in `data/config/`. The workspace
root for profiles, state, and the database is resolved by the server from
`KANGAROO_ROOT`, falling back to the current directory; the app uses
Application Support when no workspace root is found.

## Build from source

Install full Xcode and Rust via `rustup`. The repository pins the Rust toolchain in
[`rust-toolchain.toml`](rust-toolchain.toml). The app targets macOS 14 or later.

From the repository root, run:

```sh
make build
```

If Xcode is installed outside `/Applications/Xcode.app`, pass its developer directory:

```sh
make build DEVELOPER_DIR="/path/to/Xcode.app/Contents/Developer"
```

The build packages the SwiftUI app and its Rust helper in `target/debug/Kangaroo.app`.

Other useful targets:

```sh
make run          # build and launch the app
make run-server   # build and run the menu-bar server in the foreground
make check        # Rust fmt, clippy, Rust tests, and Swift tests
make test-swift   # Swift tests against an isolated Rust server
make alpha-release  # stage a signed private alpha (see client/RELEASING.md)
```

## Environment variables

The Rust constants in `server/crates/kangaroo-core/src/paths.rs` are the source
of truth for these names and defaults. The client mirrors the same interface in
`client/Sources/Kangaroo/App/Workspace.swift`.

| Variable | Used by | Meaning |
| -- | -- | -- |
| `KANGAROO_ROOT` | server, client, tests | Workspace root containing `data/config`, `data/profile`, and `data/state`. Defaults to the current directory on the server; the client falls back to `~/Library/Application Support/Kangaroo`. `make run` sets it to the repository root. |
| `KANGAROO_SOCKET_PATH` | server, client | Unix socket the server listens on and the client connects to. Defaults to `data/state/kangaroo.sock` under the workspace root. |
| `KANGAROO_TEST_SERVER` | Swift tests / `make test-swift` | Path to the built `kangaroo-server` binary used by the Swift integration tests. |

`client/.env.alpha` is an optional, gitignored local shell file read by the
release script; it is not part of the app runtime.
