<div align="center">

# Providence

**Encrypted, scheduled backups of personal files.**

</div>

[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-linux%20%7C%20windows%20%7C%20macOS-lightgrey)](#installation)

<img src="assets/screenshot.png" alt="The window: a green banner that says the files are safe, five folders as they were on 12 December, two of them ticked, and a timeline with one bar for each day.">

Providence copies the folders you choose to another disk, every day, encrypted.
Its window answers one question first: are my files safe, and when was that last
checked? The rest of it is the past: move a handle to a date, tick folders, and
take them back.

The copies are made by [restic](https://restic.net) and stay plain restic
repositories. If Providence disappears, restic and the password are enough to
open them.

> **Status:** 0.1.0 is not released yet. The engine and the window are written
> and tested on Linux, with restic 0.17.0, 0.18.1 and 0.20.0. Not yet tried on a real
> desktop: the hourly timer in a live systemd session, a printer, a disk that
> is pulled out by hand. On Windows and macOS the program builds, and nothing
> starts the copies on its own there.

## What it does

- **First run.** Three steps: which folders, which disk, and a recovery
  sheet. The sheet holds the address of the copies, their password and the
  restic commands to type. You print it or copy it by hand, then type the
  password back; no copy is made before that.
- **Copies.** One set of folders, one or several disks. A disk that is always
  plugged in is copied once a day, and again when a folder is added. A removable disk is copied when it is there,
  with a reminder after a week. restic stores only what changed.
- **Automatic copies.** A systemd user timer starts `providence run` every hour.
  It does what is due and stops. Providence installs the timer, repairs it at
  each launch and removes it when you switch automatic copies off.
- **Honest states.** Up to date, waiting, late or failed. An exit code of restic
  that Providence does not know counts as a failure. Files that could not be
  read, folders that were not found and chosen folders that gave no file turn the
  banner orange, with the list. So does a folder that lost more than half of its
  files, until they are back or you say that they were meant to go.
- **Notifications.** Late or failed: at most once a day. A sudden loss of files:
  when it happens, then every week. Providence also says when it cannot work at
  all, because its settings are damaged or the disk of the computer is full; in
  the second case the copies to a disk with room go on.
- **Checks.** Every month up to 20 files are restored and compared with the ones
  on the computer. A test that found no file to restore does not count. Every week 1/26 of the repository is read again.
- **Taking files back.** Into a new folder, never over existing files. restic
  reads each file again after writing it, Providence counts them, and the folder
  gets its final name at the end.
- **Nothing left out in silence.** Folders that programs mark as a cache
  (`CACHEDIR.TAG`) are skipped, and always listed with their size. One switch
  copies them too.

There is no copy to a server, and no removal of old copies: a disk that fills up
has to be replaced or completed by another one.

What it does not protect from: a disk that is always plugged in can be reached
by malware and by a thief, like the computer itself. A removable disk that stays
in a drawer between two copies cannot.

### Keys

| Key | What it does |
|---|---|
| `Tab`, `Shift+Tab` | next and previous control |
| `Space` | tick a folder or a file |
| `Enter` | open a folder, or press a control |
| `Backspace` | go up one folder |
| `Left`, `Right` | previous and next copy |
| `Page Up`, `Page Down` | one month back or forward |
| `Home`, `End` | first and last copy |
| `Ctrl+B` | copy now |
| `Ctrl+R` | restore what is ticked |
| `Ctrl+I` | the facts behind the banner: dates, checks, free space, errors |
| `Ctrl+,` | Preferences, also behind the program's name |
| `F5` | read everything again |
| `Escape` | close what is on top; it never stops a copy |

### Command line

```
providence            opens the window, or calls the one that is open
providence run        makes the copies and the checks that are due, then exits
providence status     prints the state as JSON
```

`providence status` exits with 0 when the copies are up to date, 10 when one is
waiting, 11 when one is late, 12 when one failed, 13 before the setup, and 1
when the state cannot be read. Fields may be added to its JSON, not renamed.

## Installation

There is no release yet, neither in
[Colony](https://github.com/Project-Colony/Colony) nor on the releases page.

Providence needs restic 0.17.0 or newer. On Arch Linux: `sudo pacman -S restic`.
The first screen gives the command for the other distributions it knows.

### Build from source

```bash
git clone https://github.com/Project-Colony/Providence
cd Providence
cargo build --release
```

Requires Rust 1.100 or newer. The binary is `target/release/providence`
(`providence.exe` on Windows).

On Linux you also need a C compiler (gcc or clang), and no development package:
Wayland, X11 and the graphics drivers are loaded when the program starts.
Picking a folder with the mouse goes through the desktop portal; without one,
its address can be typed.

Before you open a pull request, run what CI runs:

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The tests need restic in `PATH` on Linux. They draw the window without a
display; `PROVIDENCE_SHOTS=<folder> cargo test --lib -- --ignored
draw_every_screen` saves every screen as a picture.

The rest is in the
[contributing guide](https://github.com/Project-Colony/.github/blob/main/CONTRIBUTING.md)
that every Project Colony repository shares.

## Code signing policy

No release exists yet. When one does, every asset on its page is signed by the
Project Colony organisation in CI, never on a developer machine, and comes with
three more files:

| File | What it is |
|---|---|
| `<asset>.sig` | an ed25519 signature over the asset, made with the organisation's release key |
| `<asset>.meta` | three lines binding the asset to its file name, its sha256 and the release version |
| `<asset>.meta.sig` | an ed25519 signature over the `.meta` |

The private key is an organisation secret, used only by the shared
[sign-and-publish workflow](https://github.com/Project-Colony/Project-Colony-Resources/blob/main/.github/workflows/sign-and-publish.yml)
in a job that builds nothing; the jobs that compile Providence never see it.
Colony checks all three files before it installs or updates Providence, and
refuses a release older than the one installed. To check a download yourself
with OpenSSL 3 (the same commands work for every asset):

```bash
cat > colony-release.pub <<'EOF'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEARNjg3Nn8H6/aBg1unwGjkUTcrdTxERNefVaqU8cFu0s=
-----END PUBLIC KEY-----
EOF
a=providence-linux
openssl pkeyutl -verify -pubin -inkey colony-release.pub -rawin -in "$a" -sigfile "$a.sig"
openssl pkeyutl -verify -pubin -inkey colony-release.pub -rawin -in "$a.meta" -sigfile "$a.meta.sig"
cat "$a.meta"     # version=<tag>, asset=<file name>, sha256=<digest>
sha256sum "$a"    # the digest must equal the sha256 line
```

How releases are built, signed and published:
[design/releases.md](https://github.com/Project-Colony/Project-Colony-Resources/blob/main/design/releases.md#5-signing).

## Privacy

Providence sends no telemetry, no analytics and no crash reports. It has no
network code and connects to no server.

| Data | Where | Why |
|---|---|---|
| Your files | encrypted, in the folder you chose on each disk | the copies |
| Password of each disk | the system keyring | restic gets it through a pipe, never on a command line or in a file |
| Folders, exclusions, disks | `backup.json` in the config folder | what to copy and where |
| Preferences of the window | `preferences/preferences.json` in the config folder | theme, text size, language |
| History | `history.json` in the data folder | dates, sizes, and the names of the files that could not be read |
| Skipped caches, last pass | `skipped-caches.json` and `heartbeat.json` in the data folder | the list of what is left out, and proof that the timer works |
| Logs | `providence.log` and `providence-run.log` in the data folder | warnings and errors; the window starts its file over at each launch, the passes at 1 MB |
| Index of the copies | `restic` in the cache folder | speed; it can be deleted |

These files can be read by your user only. The password reaches
the clipboard only when you ask for it. It is marked as secret, so clipboard
managers leave it out of their history, and it is cleared after 30 seconds.

| Platform | Config folder | Data folder | Cache folder |
|---|---|---|---|
| Linux | `~/.config/Colony/Providence/` | `~/.local/share/Colony/Providence/` | `~/.cache/Colony/Providence/` |
| Windows | `%LOCALAPPDATA%\Colony\Providence\` | the same | `%LOCALAPPDATA%\Colony\Providence\cache\` |
| macOS | `~/Library/Application Support/Colony/Providence/` | the same | `~/Library/Caches/Colony/Providence/` |

The About category of Preferences gives the full paths. Delete the preferences
file to go back to the defaults.

This program will not transfer any information to other networked systems
unless specifically requested by the user or the person installing or operating
it.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
