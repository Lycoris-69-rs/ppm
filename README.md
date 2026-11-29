# PPM

**Powerful Package Manager** — an interactive terminal UI for **pacman** and the **AUR**.

Every package from all configured pacman repositories and from the AUR is merged
into one flat, searchable list. Inspect metadata, download packages, and run
install / remove / upgrade / downgrade / cleanup operations without leaving the
terminal.

This is a **Rust** binary. It shells out to `pacman` on your `PATH`, and to
`yay` or `paru` when an AUR package has to be built. The Cargo package and the
executable are both called **`ppm`**; the repository is `ppm-rs`.

[![CI](https://github.com/Lycoris-69-rs/ppm-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Lycoris-69-rs/ppm-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Lycoris-69-rs/ppm-rs?sort=semver)](https://github.com/Lycoris-69-rs/ppm-rs/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)

![PPM main menu](screenshots/01-main-menu.png)

## Features

- **One flat package list.** `pacman -Sl` (core / extra / multilib / cachyos-* …)
  and the complete AUR name list (127,000+ names) are merged, duplicates are
  collapsed, and the result is sorted by name. Repositories are never grouped;
  the only trace of origin is a small `aur` tag on packages that are missing
  from the sync databases.
- **Search as you type.** Ranking is exact match → prefix → substring. Each row
  shows its state: `installed`, `upgrade`, `newer`, or `NOT INSTALLED`.
- **Multi-select.** `Tab` marks a package and moves down (`Shift+Tab` moves up);
  `Space` toggles the mark without moving. Queue several packages for install,
  upgrade, download, or removal in one pass. Marked rows carry a `●`.
- **Metadata pane.** Name, available and installed versions, description, sizes,
  licenses, dependencies, optional dependencies, conflicts, provides, packager
  and build date. AUR packages additionally show maintainer, votes, popularity,
  and the out-of-date date. Metadata is fetched lazily with a debounce and cache,
  so the list stays responsive.
- **Downloads.** `Ctrl+D` opens a multi-select download picker for the current
  results (`Space` toggle, `a` all, `c` clear, `Enter` download). pacman
  packages are fetched from the URL resolved by `pacman -Spdd` (including
  `file://` cache copies); AUR packages are fetched as snapshot tarballs from
  `aur.archlinux.org`. A progress bar shows percent, bytes, speed, and file
  count. `Esc` cancels and removes the `.part` file.
- **Full maintenance workflow.** Install, remove, update, downgrade, clean
  orphans, clean the package cache, and system tools. Every mutating command is
  shown with its exact command line in a confirmation dialog before it runs.
- **Safe sudo handling.** If sudo credentials are not cached, PPM asks for the
  account password once in a masked prompt and validates it with `sudo -v`. The
  password is never stored on disk and never written to the operation log.
  Commands then run as `sudo -n …`; read-only queries and downloads need no root.
- **Removal modes.** Choose the exact pacman flag: `-R`, `-Rn`, `-Rns`, `-Rnc`,
  `-Rs`, and the dangerous `-Rdd` / `-Rddn`.
- **Stale pacman lock recovery.** When pacman reports `db.lck`, PPM explains the
  problem and offers to remove the stale lock and retry. It also detects `yay`
  and `paru` waiting forever on `/var/lib/pacman/db.lck`, stops the waiting
  helper and its children, and opens the same dialog.
- **Live operation console.** Long operations show a spinner, elapsed time, and
  the real program name. `Esc` aborts the whole process tree (SIGINT, then
  SIGKILL), so no orphaned `pacman`, `sudo`, or `makepkg` is left running.
- **AUR through `yay` / `paru`.** The helper is auto-detected; installed foreign
  packages are checked for AUR updates.
- **Monochrome, terminal-native UI.** No colours and no background fills:
  hierarchy comes from `bold`, `dim`, reverse video, and glyphs. The cursor row
  uses the terminal's own reverse-video attribute, so your theme shows through.
- **Fully asynchronous.** External calls run in tokio tasks; the UI redraws at
  8 fps and never blocks on a subprocess.
- **Headless snapshots.** `ppm --snapshot DIR` renders every screen to
  `.txt` / `.html` files without a TTY. This is how the screenshots are made.

## Screenshots

| | |
|---|---|
| ![Package search](screenshots/02-install-search.png) | ![Updates](screenshots/06-updates.png) |
| ![Confirmation](screenshots/03-confirm.png) | ![Download progress](screenshots/04-download-progress.png) |
| ![Removal modes](screenshots/12-remove-modes.png) | ![Multi-select](screenshots/17-multi-select.png) |

All 17 screens live in [`screenshots/`](screenshots) as PNG plus text dumps.
They are rendered on a neutral white canvas; the TUI itself defines neither
colours nor a background and inherits the terminal theme.

## Requirements

- **Arch Linux or an Arch-based distribution** (CachyOS, EndeavourOS, Manjaro,
  …) with `pacman`
- **`sudo`** for system-changing operations
- **`yay` or `paru`** on `PATH` for AUR installs and AUR updates
- **Rust 1.88+** only when building from source
- A UTF-8 terminal of at least roughly 80×24

## Install

### Prebuilt binary (recommended)

Download the latest `ppm-linux-x86_64` release asset, verify it, and install it:

```bash
curl -fLO https://github.com/Lycoris-69-rs/ppm-rs/releases/latest/download/ppm-linux-x86_64
curl -fLO https://github.com/Lycoris-69-rs/ppm-rs/releases/latest/download/SHA256SUMS
sha256sum -c SHA256SUMS

install -Dm755 ppm-linux-x86_64 ~/.local/bin/ppm
# or system-wide:
sudo install -Dm755 ppm-linux-x86_64 /usr/local/bin/ppm
```

Make sure the target directory is on your `PATH`. The asset is built for
x86_64 Linux on Arch and links against the system glibc.

### With Cargo (from git)

```bash
cargo install --git https://github.com/Lycoris-69-rs/ppm-rs
```

This installs the `ppm` command into `~/.cargo/bin`.

### From source

```bash
git clone https://github.com/Lycoris-69-rs/ppm-rs.git
cd ppm-rs
cargo build --release --locked
install -Dm755 target/release/ppm ~/.local/bin/ppm
```

### Updating

Replace the binary with the newest release asset, or rebuild from git:

```bash
cargo install --git https://github.com/Lycoris-69-rs/ppm-rs --force
```

Check the installed version with `ppm --version`. Updating PPM itself is
separate from updating the packages it manages.

## Usage

```bash
ppm                        # start the interactive TUI
ppm --snapshot DIR         # render every screen to DIR as .txt / .html
ppm --help                 # list options, environment variables, and keys
ppm --version              # print the version
```

PPM needs a real terminal. If stdin or stdout is not a TTY it prints a hint and
exits; use `--snapshot` for non-interactive rendering.

### Configuration

| Variable | Default | Purpose |
|---|---|---|
| `PPM_CACHE_DIR` | `$XDG_CACHE_HOME/ppm` → `~/.cache/ppm` (fallback `./.ppm-cache`) | AUR package list cache |
| `PPM_DOWNLOADS_DIR` | `./downloads` | Where packages are downloaded |

The AUR name list is cached for 6 hours and refreshed automatically. If the
network is unavailable, PPM falls back to a stale cache and says so.

### Controls

#### Global

| Key | Action |
|---|---|
| `↑` / `↓`, `j` / `k` | move through the menu or list |
| `Enter` | select / run |
| `Esc` | go back (in the browser it clears the search first) |
| `F1` / `?` | help |
| `R` | reload data (main menu) |
| `Ctrl+C` | quit |

#### Package browser

| Key | Action |
|---|---|
| typing | filter the single package list |
| `Backspace` | delete a character |
| `Ctrl+U` | clear the search |
| `Enter` | install / remove / upgrade / reinstall from cache |
| `Ctrl+D` | open the download picker for the current results |
| `Tab` / `Shift+Tab` | mark the package and move down / up |
| `Space` | toggle the mark without moving the cursor |
| `Ctrl+R` | reload data |

#### Download picker

`Ctrl+D` opens the picker with marked packages pre-selected (or the highlighted
one when nothing is marked). It lists the current search results only, so type a
search first to narrow the set.

| Key | Action |
|---|---|
| `↑` / `↓`, `j` / `k`, `PgUp` / `PgDn`, `Home` / `End` | move |
| `Space` | select / unselect the highlighted package |
| `Tab` / `Shift+Tab` | select and move down / up |
| `a` | select every listed package |
| `c` | clear the selection |
| `Enter` | download all selected packages into `downloads/` |
| `Esc` | cancel |

Batches larger than 25 packages ask for a final confirmation before they start.

#### Maintenance screens

| Screen | Keys |
|---|---|
| Remove | `Enter` — choose a removal mode, `Space` — mark, `Esc` — back |
| Update / Downgrade | same as the browser (`Enter`, `Space`, `Esc`) |
| Orphans | `Enter` — remove all orphans, `r` — rescan |
| Cache | `Enter` — `pacman -Sc`, `r` — rescan the cache |
| System tools | `↑` / `↓` + `Enter`: refresh DB, full upgrade, update AUR, reload, clear AUR cache |

#### Removal modes

Pressing `Enter` on the Remove screen opens a picker (PPM asks for the sudo
password when needed):

| # | pacman flag | Meaning |
|---|---|---|
| 1 | `-Rnc` | full removal: package, deps, configs, and reverse deps |
| 2 | `-Rns` | standard removal: package, deps, and configs |
| 3 | `-Rn` | remove package and configs only |
| 4 | `-Rs` | remove package and dependencies |
| 5 | `-R` | remove package only |
| 6 | `-Rdd` | force removal ignoring dependencies — **dangerous** |
| 7 | `-Rddn` | force removal with configs — **dangerous** |

Pick with `1`–`7` or `↑` / `↓`, then confirm in the usual dialog.

## A note on sudo

Every package operation that changes the system (install, remove, update,
downgrade, clean) needs administrator rights. When sudo credentials are not
cached, PPM asks for your account password in a masked prompt: the password is
passed to `sudo -v` once to validate it and is never stored on disk or printed
to the operation log. Commands then run as `sudo -n …`; starting PPM as root
needs no password at all. The System Tools screen shows whether sudo is
available and whether its credentials are cached. If sudo is unavailable, the
error is shown honestly in the operation console.

The AUR helper (`yay` / `paru`) also needs sudo for `pacman -U`, so PPM asks for
the password before starting it. Read-only queries (`pacman -Sl`, `-Q`, `-Qu`,
`-Si`, `-Sp`) and downloads do not require root.

## Troubleshooting

### `unable to lock database` / `could not lock database: File exists`

Pacman found `/var/lib/pacman/db.lck`. Usually another package manager
(pacman, pamac, yay, paru, octopi …) is still running, or a previous operation
was interrupted. After the failed command PPM detects this automatically, shows
a dialog with the exact lock path, and offers to run
`sudo rm -f /var/lib/pacman/db.lck` and retry the failed operation.

`yay` and `paru` react differently: they print
`-> /var/lib/pacman/db.lck is present.` and then wait forever. PPM detects that
message, stops the waiting helper (together with its `sudo` / `makepkg`
children), and opens the same lock dialog, so the TUI cannot hang on a stale
lock.

Only confirm after you have made sure no package manager is running: deleting
the lock while another transaction is active can corrupt the pacman database.
If you prefer to do it yourself, cancel the dialog and run:

```bash
sudo rm -f /var/lib/pacman/db.lck
```

## How it works

| Part | Data source |
|---|---|
| package list | `pacman -Sl` (all repos), `pacman -Q`, `pacman -Qm`, `pacman -Qu` |
| pacman metadata | `pacman -Si`, fallback `pacman -Qi` for local packages |
| download URL | `pacman -Spdd --print-format %n\|%v\|%l\|%s <pkg>` |
| AUR list | `https://aur.archlinux.org/packages.gz` (6 h cache, stale-cache fallback) |
| AUR metadata | `https://aur.archlinux.org/rpc/v5/info` in batches of 50 |
| version comparison | own port of `alpm_pkg_vercmp` (`parseEVR` + `rpmvercmp` + final showdown) |
| downloads | `reqwest` + rustls, streaming, progress and cancellation |

All pacman calls run with `LC_ALL=C` for stable parsing. Commands are executed
without a TTY (`stdin = null`, `kill_on_drop`), so the TUI cannot hang on an
interactive question; confirmations and the sudo password are asked by PPM
itself. The password is written to `sudo -S` through a pipe, never to argv.
Each command runs in its own process group, so cancellation signals the whole
tree, and a small `sudo` shim on the children's `PATH` forces `-n` for nested
sudo calls — a helper can never block on a password prompt and freeze the UI.
While a privileged operation runs, PPM keeps the sudo timestamp alive.

## Development

```bash
cargo build
cargo run
cargo test
```

Checks used by CI:

```bash
cargo test --all-targets     # 45 unit tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo build --release --locked
```

The tests cover pacman/AUR parsers, the vercmp port, filtering, app state,
the download picker, the sudo prompt, `db.lck` recovery, process groups, and
Tab multi-select.

To regenerate the screenshots after a UI change:

```bash
cargo run -- --snapshot screenshots
```

### Project layout

```
src/
  main.rs         terminal, event loop, CLI (--snapshot / --help / --version)
  app.rs          state, screens, actions, confirmations, data loading
  event.rs        background task events
  model.rs        packages, statuses, PkgInfo, vercmp port, formatting
  exec.rs         command execution, log streaming, sudo password validation
  download.rs     HTTP/file downloads with progress and cancellation
  snapshot.rs     headless screen rendering to txt/html
  repo/
    pacman.rs     pacman queries, parsers, cache scanning
    aur.rs        AUR list, RPC, snapshot URLs
  ui/
    mod.rs        theme helpers, footer, shared widgets
    menu.rs       main menu
    browse.rs     browser: search, list, scrollbar
    info.rs       "Package Information" pane
    simple.rs     orphans / cache / system tools
    overlay.rs    confirm / operation console / help
```

## Releases and GitHub Actions

- **CI** (`.github/workflows/ci.yml`) runs formatting, clippy, tests, and a
  locked release build on every push to `main` and on pull requests.
- **Release** (`.github/workflows/release.yml`) runs when a `v*` tag is pushed.
  It builds the binary on Ubuntu 22.04, renames it to `ppm-linux-x86_64`,
  writes `SHA256SUMS`, and attaches both files to a generated GitHub Release.
- **Release notes** (`.github/workflows/release-notes.yml`) applies
  `.github/release-notes/<tag>.md` to a published release: the first heading
  becomes the title and the whole file becomes the body. Push the notes file or
  run the workflow manually with a tag.

To cut a release, bump the version in `Cargo.toml`, update `Cargo.lock`, commit,
then tag and push:

```bash
git tag -a v0.1.0 -m "PPM 0.1.0"
git push origin main
git push origin v0.1.0
```

The tag must match the version in `Cargo.toml`. The release workflow creates
the GitHub Release from that tag; no manual asset upload is needed. Add a file
under `.github/release-notes/` and run the release-notes workflow to replace
the generated changelog with curated notes.

## Limitations

- An AUR "download" is a **source snapshot** (PKGBUILD and files), not a built
  package; AUR installation goes through `yay` / `paru`.
- AUR updates are only checked for already installed foreign packages.
- Directly downloaded tarballs are not signature-verified (pacman verifies
  signatures and integrity when installing); use pacman or the helper to
  install.
- "Clean cache" runs `pacman -Sc --noconfirm` without interactive questions.
- No mirror selection and no manual pacman configuration editing.
- The prebuilt asset targets x86_64 Arch-based systems; other distributions
  require building from source.

## License

MIT — see [LICENSE](LICENSE).
