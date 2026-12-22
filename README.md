<div align="center">

# Providence

**Encrypted, scheduled backups of personal files.**

</div>

[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-linux%20%7C%20windows%20%7C%20macOS-lightgrey)](#installation)

Providence will copy the folders you choose to another disk, a NAS or a
remote server, encrypted and on a schedule. It will also restore them,
whole or file by file, and warn you when a backup did not run.

> **Status:** an empty base. Nothing described above works yet, and there is no
> release. The program opens a window that says so; the only working part is
> Preferences.

## What it does

For now, only this:

- A window with the program's name in the top-left corner. Click the name to
  open or close Preferences; `Esc` closes it too.
- Preferences: the Colony themes and accent colours, text size, high contrast,
  a dyslexia-friendly font, reduced motion, and the interface language
  (English, French or the system's). A change applies and is saved at once.
- `providence --version` and `providence --help`, which print and exit without
  opening a window. Any other argument is an error and exits with code 2.

## Installation

There is nothing to install yet, neither in
[Colony](https://github.com/Project-Colony/Colony) nor on the releases page.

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

Before you open a pull request, run what CI runs:

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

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

| Data | Stored or sent | Where, and why |
|---|---|---|
| Your preferences | stored on this computer | `preferences/preferences.json` in the config folder, written when you change one and read at launch |
| Log | stored on this computer | `providence.log` in the data folder: the version, then warnings and errors from the program and its graphics libraries. Each launch starts the file over |

| Platform | Config folder | Data folder |
|---|---|---|
| Linux | `~/.config/Colony/Providence/` | `~/.local/share/Colony/Providence/` |
| Windows | `%LOCALAPPDATA%\Colony\Providence\` | the same |
| macOS | `~/Library/Application Support/Colony/Providence/` | the same |

The About category of Preferences shows both paths. Delete the preferences file
to go back to the defaults.

This program will not transfer any information to other networked systems
unless specifically requested by the user or the person installing or operating
it.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
