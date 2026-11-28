<div align="center">

# nobusy

**Address already in use? See who holds the port and close it.**

A terminal app that shows which process listens on each port, with its program, folder, user
and live CPU/RAM, and lets you close it safely. It reads `/proc` directly: no `ss`, no `lsof`,
no root required.

[![crates.io](https://img.shields.io/crates/v/nobusy-tui?logo=rust&color=a78bfa&label=crates.io)](https://crates.io/crates/nobusy-tui)
[![CI](https://github.com/AngheloBR/nobusy-tui/actions/workflows/ci.yml/badge.svg)](https://github.com/AngheloBR/nobusy-tui/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-22d3ee)](#license)

[Español](README.es.md) · English

![nobusy TUI at 140×40: node holding port 3000, with CPU and RAM history](docs/tui.svg)

</div>

The interface text is in Spanish. A Spanish version of this README is in
[README.es.md](README.es.md).

## Highlights

- **Who holds the port.** Every listening TCP/UDP socket with its program, command, folder,
  user, start time and open connections. Services are named (`SSH`, `PostgreSQL`, `Vite`…).
- **Close it safely.** `k` asks, sends SIGTERM and waits up to 5 s; only if the process
  ignores it does it offer SIGKILL, again with confirmation. It never touches PID 1 or itself.
- **Knows services and containers.** If the port belongs to a systemd service
  (`nginx.service`) or to a Docker/Podman container, nobusy says so and suggests the right
  command (`sudo systemctl stop nginx.service`, `docker stop 3f2a1b9c0d4e`…). Killing it by
  hand would not help: systemd may just start it again.
- **Live CPU and RAM** of the selected process, as sparklines.
- **Local or exposed at a glance.** `● LOCAL` for loopback, `▲ RED` for sockets reachable from
  the network, and a map of all 65 535 ports with the busy ones marked.
- **Filters and search.** All · yours · system · exposed, and `/` to search by port or program.
- **Wait until free.** `w` watches a port and tells you (also with a desktop notification)
  when it is released.
- **A CLI for scripts.** `nobusy kill 3000` frees a port without opening the TUI;
  `nobusy 3000` exits 0 if the port is free and 1 if it is busy; `nobusy --json` lists
  everything.
- **A single static binary.** No Rust, `ss` or `lsof` needed at run time. Linux only.

## Install

### Prebuilt binary (recommended)

Download one file and you're done. No Rust or extra packages needed:

```sh
curl -fsSL https://github.com/AngheloBR/nobusy-tui/releases/latest/download/nobusy-x86_64-unknown-linux-musl.tar.gz \
  | tar xz --strip-components=1 -C ~/.local/bin nobusy-x86_64-unknown-linux-musl/nobusy
```

On ARM (Raspberry Pi, ARM laptops) use `aarch64-unknown-linux-musl`.
Every release also ships a `.sha256` checksum.

### Fedora / RHEL / openSUSE (.rpm) · Debian / Ubuntu / Mint (.deb)

Download the package for your system from the
[latest release](https://github.com/AngheloBR/nobusy-tui/releases/latest) and install it with
your package manager:

```sh
sudo dnf install ./nobusy-tui-*.x86_64.rpm     # Fedora, RHEL
sudo apt install ./nobusy-tui_*_amd64.deb      # Debian, Ubuntu, Mint
```

The binary inside is static, so the same package works on old and new releases. To uninstall:
`sudo dnf remove nobusy-tui` / `sudo apt remove nobusy-tui`.

### With Cargo (crates.io)

If you already have Rust (1.88+):

```sh
cargo install nobusy-tui --locked     # installs the `nobusy` command
```

Run the same command again to update; `cargo uninstall nobusy-tui` to remove it. Cargo puts
the binary in `~/.cargo/bin`; if your shell can't find `nobusy`, add that folder to your
`PATH`.

### Requirements

- Linux and a colour terminal (truecolor to see the gradient). Minimum size 60×15.
- Optional: `notify-send` (the `libnotify` package) for the "port is free" desktop notice.

## The TUI

```sh
nobusy
```

The list shows every listening port, sorted by number. The top panels follow the selection:
the big port number with its protocol, scope and CPU/RAM history, and a card with the
program, command, folder, pid, user, start time and connections.

| Column | What it shows |
|--------|---------------|
| **PUERTO** | Port number. |
| **SERVICIO** | Well-known service for that port (`SSH`, `PostgreSQL`, `dev server`…). |
| **PROGRAMA** | Program that listens. `de sistema 🔒` when its owner isn't visible to you (see [Permissions](#permissions)). |
| **PID** | Process id; `—` if not visible. |
| **ALCANCE** | `● LOCAL` (loopback only) or `▲ RED` (reachable from the network). |
| **DESDE** | When the process started. |

The filter in the list title cycles with `tab`: **todos** (all), **tuyos** (yours),
**sistema** (system) and **expuestos** (exposed to the network).

### Keys

| Key | Action |
|-----|--------|
| `↑` `↓` | move the selection |
| `PgUp` `PgDn` | jump 10 rows |
| `Home` `End` | first · last |
| `⏎` | process details (full command, folder, ports it holds) |
| `/` | search by port or program (`⏎` keeps it, `esc` clears it) |
| `tab` | next filter: todos · tuyos · sistema · expuestos |
| `k` | close the process (asks first) |
| `K` | force it with SIGKILL (asks first) |
| `w` | watch the port and notify when it is free |
| `?` | help |
| `q` / `esc` | quit |
| `Ctrl+C` | quit now |

`j` and `k` are intentionally **not** navigation: `k` closes, so moving with it would be a
trap. Use the arrow keys.

![Closing node: SIGTERM sent, 2 s of 5 s](docs/tui-cerrar.svg)

![The compact layout at 70×18](docs/tui-compacto.svg)

From 80×24 you get everything: cards, list, port map and CPU/RAM graphs. Below that the map
and the graphs go away, and under 20 rows only the list is left. Minimum 60×15.

## The CLI

```sh
nobusy                          # the TUI
nobusy 3000                     # is port 3000 free? exit 0 free · 1 busy
nobusy 3000 && npm run dev      # start only if the port is free
nobusy kill 3000                # close whatever holds port 3000 (asks first)
nobusy kill 3000 --yes --force  # no question; SIGKILL if it ignores SIGTERM
nobusy --json | jq              # every listening port as JSON
nobusy --help | --version
```

![nobusy 3000 and nobusy 3001 in a terminal](docs/cli.svg)

![nobusy kill 3000 --yes closing node and freeing the port](docs/cli-kill.svg)

- `nobusy <port>` prints one line and exits **0** if nothing listens on the port, **1** if it
  is busy. An invalid port (0 or above 65535) exits with code 2.
- Exit codes: **0** free (or all good), **1** busy, **2** wrong usage (including `nobusy 3000
  --json`, which can't be combined), **3** error (the message goes to stderr). An error never
  exits with 1, so `nobusy 3000 && …` can't mistake a failure for a busy port.
- `nobusy kill <port>` shows who holds the port, asks `¿Cerrarlo? [s/N]`, sends SIGTERM and
  waits up to 5 s. `--yes` (`-y`) skips the question (required when there's no terminal to
  ask), and `--force` (`-f`) sends SIGKILL if the process ignores SIGTERM. Exit codes: **0**
  the port ends up free (or already was), **1** still busy, no permission or cancelled,
  **2** wrong usage, **3** error.
- `nobusy --json` prints a list of objects with `proto`, `address`, `port`, `scope`
  (`local` or `network`), `service`, `pid`, `program`, `command`, `cwd`, `user`, `uid` and
  `origin` (`{"kind": "service", "unit": "nginx.service", "user": false}`,
  `{"kind": "container", "engine": "docker", "id": "…"}`, `{"kind": "published", "engine":
  "docker"}` for `docker-proxy`, or `null`). What nobusy can't see is `null`:

  ```sh
  nobusy --json | jq -r '.[] | select(.scope == "network") | "\(.port)\t\(.program)"'
  ```

- The TUI needs an interactive terminal; `nobusy <port>` and `--json` do not.

## How closing works

1. `k` shows who will be closed and which ports it frees: `¿Cerrar node (pid 4242)? Libera: 3000`.
2. On `⏎`, nobusy sends **SIGTERM** and shows a 5 s progress bar while the process exits.
3. If it is still alive after **5 s**, nobusy offers **SIGKILL**. Nothing is forced without
   your confirmation; `K` skips straight to that confirmation.
4. Before each signal it checks that the pid is **still the same process** you saw (same
   start time) and sends the signal through a **pidfd**, a handle to that exact process, so
   a pid reused by something else after the original exited is never hit.
5. It never signals **PID 1** or **itself**.
6. If the process belongs to a **systemd service** or a **container**, the confirmation
   warns you and shows the better command.

If several processes share the socket (inherited through a fork, or socket activation),
nobusy shows the one with the lowest PID, and the confirmation dialog always says which
process and PID will be closed.

When it ends, the footer tells you what was freed, or that a port is still busy (another
process may hold it too).

## Permissions

Linux only lets you inspect the file descriptors of your own processes. A socket owned by
another user (`sshd`, `postgres`…) still appears, because the kernel lists every socket in
`/proc/net`, but nobusy can't tell which process holds it and shows it as **de sistema 🔒**
(system) with the user name. The footer then hints `sudo nobusy para ver todo`.

```sh
sudo nobusy        # also shows the processes of other users
```

If you installed the prebuilt binary in `~/.local/bin`, `sudo nobusy` answers
`command not found`: sudo only looks in the system folders. Use the full path, or copy the
binary to `/usr/local/bin` once (the `.deb` and `.rpm` packages already install it in
`/usr/bin`):

```sh
sudo ~/.local/bin/nobusy
sudo install -m 755 ~/.local/bin/nobusy /usr/local/bin/nobusy
```

nobusy never escalates privileges by itself: it won't call `sudo`, and you can only close
the processes your user is allowed to signal.

## How it works

- Reads `/proc` directly (`/proc/net/tcp*`, `/proc/net/udp*`, `/proc/<pid>/…`). It never runs
  `ss`, `lsof`, `netstat`, `fuser`, `systemctl` or `docker`: services and containers come
  from `/proc/<pid>/cgroup`.
- Refreshes every second; the selection follows the port, not the row.
- CPU is derived from the difference in clock ticks between two samples, RAM is the resident
  set; each series keeps the last 60 points.
- Terminal always restored: on normal exit, `Ctrl+C`, SIGTERM/SIGHUP/SIGINT and panics.
- Desktop notice with `notify-send` using separate arguments, never through a shell. Without
  it, the on-screen notice is enough.

## Limitations

Linux only (it needs `/proc`). Without `sudo` you won't see which process holds the sockets of
other users. Developed and tested on Linux (Fedora, X11).

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo test snapshots -- --ignored   # regenerates the screenshots in docs/
```

Screenshots are drawn by the same code as the TUI, with made-up data, so they are
regenerated from the same code.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
