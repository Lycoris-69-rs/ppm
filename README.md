# PPM — Powerful Package Manager

A Rust + ratatui TUI for Arch Linux / CachyOS: every package from **all**
configured pacman repositories and from the **AUR** is merged into a single flat
list — no repository grouping. Search, inspect metadata, download packages and
run full pacman operations (install / remove / upgrade / downgrade / clean).

```
██████  ██████  ██    ██
██  ██  ██  ██  ███  ███
██████  ██████  ██ ██ ██
██      ██      ██    ██
██      ██      ██    ██
```
*Powerful Package Manager · pacman + AUR in one flat list*

![Main menu](screenshots/01-main-menu.png)

## Features

- **One flat package list.** `pacman -Sl` (core / extra / multilib / cachyos-* …)
  and the complete AUR name list (127,000+ names) are merged, duplicates are
  collapsed and the result is sorted by name. Repositories are never grouped
  anywhere; the only trace of origin is a small `aur` tag on packages that are
  missing from the sync databases.
- **Search.** Filter-as-you-type with ranking: exact match → prefix → substring.
  Each package shows its state: `installed`, `upgrade`, `newer`, `NOT INSTALLED`.
- **Multi-select.** `Space` toggles the mark, `Tab` marks the package and moves
  the cursor down (`Shift+Tab` — up), so several packages can be queued at once
  for install, upgrade, download or removal. Marked rows carry a `●`.
- **Information pane.** Name, available and installed versions, description,
  sizes, licenses, dependencies, optional dependencies, conflicts, provides,
  packager/build date; for AUR — maintainer, votes, popularity, out-of-date
  date. Metadata is fetched lazily (debounce + cache), so the list stays fast.
- **Downloads.** `Ctrl+D` opens a **multi-select download picker** for the
  current search results: `Space` toggles packages, `a` marks all, `c` clears,
  and `Enter` downloads the chosen set (anything already marked in the browser
  is pre-selected):
  - pacman packages via the URL resolved by `pacman -Spdd` (including `file://`
    copies from the package cache);
  - AUR packages as snapshot tarballs
    (`aur.archlinux.org/cgit/aur.git/snapshot/<pkg>.tar.gz`);
  - a progress bar with percent, bytes, speed and file counter; `Esc` cancels
    and removes the `.part` file.
- **Install and maintenance.** Install / Remove / Update / Downgrade / Clean
  orphans / Clean cache / System tools. Every mutating command is shown in a
  confirmation dialog together with its exact command line; if sudo credentials
  are not cached yet, PPM asks for the account password in a masked prompt
  (used once for `sudo -v`, never stored or logged), then streams the command
  output into an overlay console and reloads the data afterwards. Removal asks
  for the pacman flag to use (`-R`, `-Rn`, `-Rns`, `-Rnc`, `-Rs`, and the
  dangerous `-Rdd`/`-Rddn`). If pacman fails because the database is locked,
  PPM notices the `db.lck` error — and stops helpers such as `yay` that wait for
  the lock forever — then offers to remove the stale lock file and retry the
  failed command. Long operations show a live spinner, elapsed time and the
  real program name; `Esc` aborts the whole process tree (SIGINT, then SIGKILL)
  so no orphaned `pacman`/`sudo` is left running.
- **AUR.** Packages are built and installed through `yay` or `paru`
  (auto-detected); AUR updates are checked for installed foreign packages.
- **Monochrome, minimal UI.** No colours and no background fills: text uses the
  terminal's default foreground/background, hierarchy comes from `bold`/`dim`,
  reverse video and glyphs only. The cursor row is drawn with the terminal's
  own reverse-video attribute, so the terminal theme shows through as-is.
- **Fully asynchronous.** All external calls run in tokio tasks, the UI redraws
  at 8 fps and never blocks; data sources arrive as they become ready.
- **No TTY required.** `ppm-rs --snapshot DIR` renders every screen into
  `.txt`/`.html` files (this is how the screenshots and visual checks are made).

## Screenshots

| | |
|---|---|
| ![Package search](screenshots/02-install-search.png) | ![Updates](screenshots/06-updates.png) |
| ![Confirmation](screenshots/03-confirm.png) | ![Downloading](screenshots/04-download-progress.png) |
| ![Downgrade](screenshots/07-downgrade.png) | ![System tools](screenshots/08-system-tools.png) |
| ![Orphans](screenshots/09-orphans.png) | ![Cache](screenshots/10-cache.png) |
| ![Help](screenshots/11-help.png) | ![Removal modes](screenshots/12-remove-modes.png) |
| ![Download picker](screenshots/13-download-picker.png) | ![Sudo password](screenshots/14-sudo-password.png) |
| ![Locked database](screenshots/15-pacman-lock.png) | ![Waiting for the lock](screenshots/16-lock-wait.png) |
| ![Multi-select](screenshots/17-multi-select.png) | |

All 17 screens live in [`screenshots/`](screenshots) (PNG + text dumps).
They are rendered on a neutral white canvas — the TUI itself defines neither
colours nor background and inherits the terminal theme.

## Build and run

Requirements: an Arch-based Linux with pacman (CachyOS works great), Rust 1.88+.
For AUR operations — `yay` or `paru`.

```bash
cargo build --release
./target/release/ppm-rs
```

The Cargo package and the executable are both called **`ppm-rs`**.
`cargo install --path .` installs the `ppm-rs` command.

In this working copy the toolchain is installed locally and excluded from git:

```bash
source .toolchain/env.sh
cargo build --release
```

Environment variables:

| Variable | Default | Purpose |
|---|---|---|
| `PPM_CACHE_DIR` | `$XDG_CACHE_HOME/ppm` → `~/.cache/ppm` (fallback `./.ppm-cache`) | AUR package list cache |
| `PPM_DOWNLOADS_DIR` | `./downloads` | where packages are downloaded |

> **A note on sudo.** Every package operation that changes the system (install,
> remove, update, downgrade, clean) needs administrator rights. When sudo
> credentials are not cached, PPM asks for your account password in a masked
> prompt: the password is passed to `sudo -v` once to validate it and is never
> stored on disk or printed to the operation log. Commands then run as
> `sudo -n …`; starting PPM as root needs no password at all. The System Tools
> screen shows whether sudo is available and whether its credentials are cached.
> If sudo is unavailable, the error is shown honestly in the operation console.
> The AUR helper (`yay`/`paru`) also needs sudo for `pacman -U`, so PPM asks for
> the password before starting it. Read-only queries (`pacman -Sl/-Q/-Qu/-Si/-Sp`)
> and downloads do not require root.

## Key bindings

### Global

| Key | Action |
|---|---|
| `↑`/`↓`, `j`/`k` | move through the menu |
| `Enter` | select / run |
| `Esc` | go back (in the browser it clears the search first) |
| `F1` / `?` | help |
| `R` | reload data (main menu) |
| `Ctrl+C` | quit |

### Package browser

| Key | Action |
|---|---|
| typing | filter the single package list |
| `Backspace` | delete a character |
| `Ctrl+U` | clear the search |
| `Enter` | install / remove / upgrade / reinstall from cache |
| `Ctrl+D` | open the **download picker** for the current search results |
| `Tab` / `Shift+Tab` | mark the package and move down / up (quick multi-select) |
| `Space` | toggle the mark without moving the cursor |
| `Ctrl+R` | reload data |

### Download picker

`Ctrl+D` opens the picker with the marked packages pre-selected (or the
highlighted one when nothing is marked). It lists the current search results
only, so type a search first to narrow the set.

| Key | Action |
|---|---|
| `↑`/`↓`, `j`/`k`, `PgUp`/`PgDn`, `Home`/`End` | move |
| `Space` | select / unselect the highlighted package |
| `Tab` / `Shift+Tab` | select and move down / up |
| `a` | select every listed package |
| `c` | clear the selection |
| `Enter` | download all selected packages into `downloads/` |
| `Esc` | cancel |

Batches larger than 25 packages ask for a final confirmation before they start.

### Maintenance screens

| Screen | Keys |
|---|---|
| Remove | `Enter` — choose a removal mode, `Space` — mark, `Esc` — back |
| Update / Downgrade | same as the browser (`Enter`, `Space`, `Esc`) |
| Orphans | `Enter` — remove all orphans, `r` — rescan |
| Cache | `Enter` — `pacman -Sc`, `r` — rescan the cache |
| System tools | `↑`/`↓` + `Enter`: refresh DB, full upgrade, update AUR, reload, clear AUR cache |

### Removal modes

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

Pick with `1`–`7` or `↑`/`↓`, then confirm in the usual dialog.

## Troubleshooting

### `unable to lock database` / `could not lock database: File exists`

Pacman found `/var/lib/pacman/db.lck`. Usually another package manager
(pacman, pamac, yay, paru, octopi …) is still running, or a previous operation
was interrupted. After the failed command PPM detects this automatically, shows
a dialog with the exact lock path and offers to run
`sudo rm -f /var/lib/pacman/db.lck` and retry the failed operation.

`yay` and `paru` react differently: they print
`-> /var/lib/pacman/db.lck is present.` and then wait forever. PPM detects that
message, stops the waiting helper (together with its `sudo`/`makepkg` children)
and opens the same lock dialog, so the TUI cannot hang on a stale lock.

Only confirm after you have made sure no package manager is running: deleting
the lock while another transaction is active can corrupt the pacman database.
If you prefer to do it yourself, cancel the dialog and run in a terminal:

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
| version comparison | own port of `alpm_pkg_vercmp` (parseEVR + rpmvercmp + final showdown) |
| downloads | `reqwest` + rustls, streaming, progress and cancellation |

All pacman calls run with `LC_ALL=C` for stable parsing. Commands are executed
without a TTY (`stdin = null`, `kill_on_drop`), so the TUI cannot hang on an
interactive question; confirmations and the sudo password are asked by PPM
itself. The password is written to `sudo -S` through a pipe, never to argv.
Each command runs in its own process group, so cancellation signals the whole
tree, and a small `sudo` shim on the children's `PATH` forces `-n` for nested
sudo calls — a helper can never block on a password prompt and freeze the UI.
While a privileged operation runs, PPM keeps the sudo timestamp alive.

## Tests and checks

```bash
cargo test                 # 45 unit tests: parsers, vercmp, filtering, app state, download picker, sudo prompt, db.lck recovery, process groups, Tab multi-select
cargo clippy --all-targets # clean
cargo fmt --check          # formatting
```

## Structure

```
src/
  main.rs         terminal, event loop, CLI (--snapshot/--help/--version)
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

## Limitations

- An AUR "download" is a **source snapshot** (PKGBUILD and files), not a built
  package; AUR installation goes through `yay`/`paru`.
- AUR updates are only checked for already installed foreign packages.
- Directly downloaded tarballs are not signature-verified (pacman verifies
  signatures/integrity when installing); use `pacman`/the helper to install.
- "Clean cache" runs `pacman -Sc --noconfirm` without interactive questions.
- No mirror selection and no manual pacman config editing.

## License

MIT.
