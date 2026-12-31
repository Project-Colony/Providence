<div align="center">

<img src="assets/icons/icon.png" alt="" width="128">

# Providence

**Encrypted, scheduled backups of personal files.**

</div>

[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Colony app](https://img.shields.io/badge/Colony-System-purple)](https://github.com/Project-Colony/Colony)
[![Platforms](https://img.shields.io/badge/platforms-linux%20%7C%20windows%20%7C%20macOS-lightgrey)](#installation)

<img src="assets/screenshots/main.png" alt="The window: a green banner that says the files are safe, five folders as they were on 12 December, two of them ticked, a dashed card for what is not in the copy. Below them a timeline has one bar for each day.">

Providence copies the folders you choose to another disk or to a server, every
day, encrypted. Its window tells whether your files are safe and when that was
last checked. Below that is the past: move a handle to a date, tick folders and
take them back.

The copies are made by [restic](https://restic.net) and stay plain restic
repositories. Without Providence, restic and the password are enough to open
them.

> **Status:** the engine is tested on Linux against restic 0.17.0, 0.18.1 and
> 0.20.0: copies, full and missing disks, killed copies, damaged repositories,
> files taken back. The window is tested without a display, drawn by the
> processor and by a graphics card. The program built for a release went through
> a whole first run in a sandbox, on a small Wayland server with a real keyring:
> a folder, a place for the copies, the sheet, the first copy and its checks.
> There the copied password was gone from the clipboard after 30 seconds.
> Mounting is tested against a made-up udisks on a private bus. Copies over SFTP
> are tested against an `sshd` of the same computer. Not tried yet: a server
> elsewhere on the network, the hourly timer in a live systemd session, a
> printer, the bin of a real desktop, a real USB disk plugged in or pulled out
> by hand, a home folder with millions of files. On Windows and macOS the
> program builds and its own tests pass. There, nothing starts a copy while the
> window is closed.

## Why Providence

restic already encrypts, stores only what changed and restores well. It is a
command line, though. A script around it fails without a word: the disk was not
plugged in, the password changed, a folder has been empty for months.

- Providence says when a copy is late or failed. It also says when a copy is
  made but lacks files, or when a folder lost more than half of them.
- The last card of the row holds everything that is not in the copies, with the
  reason and the size: folders nobody chose, exclusions, caches, links that lead
  elsewhere, other disks.
- It restores a few files every month and compares them with the ones on the
  computer, so a backup that cannot be read is found before it is needed.
- After each copy it asks the repository which copies it holds. One that
  disappeared is reported, whatever the history of Providence says.
- No copy is made before you have a sheet of paper with the address, the
  password and the commands. You type the password back from it to go on.

What it does not protect from: a disk that is always plugged in can be reached
by malware and by a thief, like the computer itself. A removable disk that stays
in a drawer between two copies cannot. One that stays plugged in is unmounted
after each copy, if Providence mounted it. Copies on a server survive a theft
and a fire. Malware on the computer can use the same key and delete them.

## What it does

### Setting up

- The first run has three steps: which folders, which disk or server, then the
  recovery sheet. You print it or copy it by hand. The button that prints uses
  `lp`, so it is not there on Windows. On a new computer, "I already have a
  copy" asks for the disk and the password, then brings back the list of folders
  and exclusions, which are kept in each copy, next to the folders you chose
  here.
- For copies on a server, the second step takes `user@server`, a port and a
  folder instead of a disk. Providence shows the fingerprint of the server and
  the command that gives the same one over there, then a line for
  `~/.ssh/authorized_keys` that opens SFTP and nothing else. It has a key of its
  own and a list of known servers of its own: `~/.ssh` is neither read nor
  written. A server that does not answer is waited for. It is late after three
  days. One that refuses the key, or shows another fingerprint, is a failure
  with its own words. Trying again never accepts the new fingerprint: that takes
  a comparison and a button of its own. A second folder on a server you already
  use shows the fingerprint it had before. The recovery sheet has the address,
  the port, the fingerprint and how to give a new key to the server. It takes
  OpenSSH on this computer.
- Every two months Providence asks for its password and tries it on the copies.
  A lost sheet can be printed again as long as the keyring has the password.

### Copies

- One set of folders goes to one or several disks. A disk that is always plugged
  in gets a copy once a day. It gets another one when you add a folder.
- On Linux, a systemd user timer starts `providence run` every hour. It does
  what is due and stops. Providence installs the timer, repairs it at each
  launch and removes it when you switch automatic copies off.
- Plugging in a removable disk starts its copy, through a second systemd user
  service that wants the device of its file system. Providence mounts the disk
  through udisks if nobody did, copies, does the checks that are due and
  unmounts it. One notification when it starts, one when the disk can be taken
  away. A disk that was already mounted stays so, unless you choose "Copy and
  eject", which also locks an encrypted disk and switches the drive off when it
  can be. A disk left mounted by a pass that was killed is unmounted by the next
  one. The hourly pass finds what this one misses. A reminder comes after a week
  without the disk. An internal disk that is not mounted has a "Mount" button:
  only that click can ask for the administrator password.
- An automatic copy waits for the end of a game, six hours at most. A game is a
  process that Steam started with a game number, or a running `wineserver`.
  "Copy now" does not wait.
- One card holds the saves of the Windows games that Steam runs: `userdata`,
  plus `pfx/drive_c/users` of each prefix in each Steam library. The list is
  worked out again at each copy, so a new game needs no click. Temporary files
  and shader caches stay out. A game that saves anywhere else is not covered.
- One page lists what is not in the copy: the first level of the home folder
  that nobody chose, the exclusions, the caches, the other disks and the links
  of the chosen folders that lead outside them. "Protect" brings a place into
  the copies, one cache alone too. Sizes are counted when the page opens and
  kept for a week. The same page lists what is copied and could be made again,
  such as `node_modules` next to a lock file or a folder that holds a Python
  environment and nothing else. It leaves these out when you say so. A folder
  removed from the list shows the date of the last copy that has it.
- Folders that programs mark as a cache (`CACHEDIR.TAG`) are not copied. They
  are always listed with their size. One switch copies them all.

### Is it safe?

- A disk is up to date, waiting, late or failed. An exit code of restic that
  Providence does not know counts as a failure. Files that could not be read,
  folders that were not found and chosen folders that gave no file turn the
  banner orange, with the list. So does a folder that lost more than half of its
  files, until they are back or you say that this is normal. Files that could
  not be read are grouped by reason. You can leave them out, accept them or try
  again.
- A click on the sentence opens the banner over the folders. For each disk it
  shows the dates of the last copy, restore test and read check, the free space
  and the last error. Its buttons copy, test or check now.
- Each disk has a symbol under "Copy now" with its state. The timeline shows the
  copies of all of them, or of one after a click on its symbol. The banner says
  "safe on" a disk only when its last copy is recent and nothing is missing from
  it. It names the problem of each other one.
- Every month up to 20 files are restored and compared with the ones on the
  computer: at least one from each chosen folder, two from the oldest copy, the
  others at random, all read from the disk without the cache of restic. A test
  that found no file to restore does not count. A file whose content changed
  while its size and dates did not is named. Its old version can be taken back.
  The test is then made again every day, or within the hour once the file was
  replaced, until the two are the same or you say that the change is normal. A
  file written less than two minutes before its copy is not compared: a program
  may still have been writing to it. Every week 1/26 of the repository is read
  again, also when the disk has no room for another copy.
- When more than half of the files of a folder, 500 at least, have another
  content or another name since the copy before, the banner says so and leads to
  that copy. A program that encrypts files for a ransom does this.
- On Linux, a notification tells you that a copy is late or failed, at most once
  a day. A sudden loss of files is told when it happens, then every week.
  Providence also says when it cannot work at all, because its settings are
  damaged or the disk of the computer is full; in the second case the copies to
  a disk with room go on.

### Room on the disk

- No copy starts with less than 2 GB or 2 percent of the disk free, the larger
  of the two (a tenth of the disk under 20 GB). After 14 days with a copy,
  Providence says how long the space will last at the pace of the last 30. It
  warns once under 60 days. Some servers do not say how much room they have; the
  facts then say so.
- "Make room", among the facts of a disk, shows which old copies could go: their
  bars turn hollow, with the number of copies and the room they take. Every copy
  of the last 30 days stays, then one a week for a year, then one a month for
  ever. The oldest copy, the newest, the last one with no file missing, the last
  one of a folder you no longer copy and a complete copy beside a partial one
  stay too. A click on a hollow bar keeps that day for ever. "Keep for ever" in
  the line about a day does the same. The work is done seven days after you say
  yes, or at once. Only copies you saw and agreed to ever go; those that got old
  enough in the meantime wait for the next time. "Cancel" stands beside the date
  until the last of them is gone, one for each disk. The copies are checked
  before, unless that was done in the last 24 hours. They are checked again
  after. An interrupted cleaning goes on at the next pass. Nothing goes while a
  loss of files, a mass change, a failed check or a copy that disappeared has no
  answer, when the last check is two weeks old, or when a date is in the future.
  The list of copies is read again just before they go, then once more before
  their room is freed. This needs restic 0.20 or newer.

### Looking at the past

- A click on a bar, or `Enter` on the handle, compares that copy with the one
  before it and writes the number of files added, changed and removed under the
  timeline. A click on a number shows these files only, the largest first. A
  folder ticked there stands for the files it shows, so nothing else in it is
  restored. "Leave out from now on" adds what is ticked to the exclusions. For a
  folder that means all of it: Providence first says how many files the copy has
  in there. "Undo" takes the rule away again. Removed files are taken from the
  copy before.
- `H`, with one file ticked, keeps on the timeline only the days when that file
  changed. For a deleted file, its last day is there too. The version under the
  handle is shown next to the file of today: the lines that differ for a text up
  to 1 MB, the two pictures side by side up to 20 MB. For anything else
  Providence says whether the two are the same. Nothing is written to the disk
  for this.
- Typing on the main screen looks for a name in all copies, whatever their date.
  Files that are no longer on the computer come first. The timeline shows on
  which days the chosen one existed. For this Providence keeps the names of all
  copied files, not encrypted, in one SQLite file for each disk. It is brought
  up to date after each copy, for at most 2 minutes on a removable disk and 15
  on another one. A first list that does not fit gets up to four times as long.
  When comparing two copies takes more than two minutes, the list moves to once
  a week. A search in a list that is behind, or without the list of one disk,
  says up to which copy it looked and which disk is missing. "Complete the list"
  makes it now. One switch in Preferences turns the search off and removes the
  list; restoring never reads it.

### Taking files back

- Files come back into a new folder or in their place. restic reads each file
  again after writing it, then Providence counts them. A new folder gets its
  final name at the end.
- In their place, the files arrive in a hidden folder first and are compared
  with what is there. What is missing moves in. What is the same stays. For the
  rest Providence shows both dates and sizes and asks, for each file or for all:
  keep both (the old version gets the date of its copy in its name), replace, or
  skip. A replaced file goes to the bin, in one step with the arrival of the
  other one; on a disk without a bin both are kept. A file that is saved while
  you answer is asked about again. Files that exist only today are not touched.
  "Compare" shows what differs between the two versions of a file before you
  choose. Copies made while the question waits leave the hidden folder out.
- "Undo" sends what was put back to the bin and brings back what it had
  replaced. A file that changed since stays. This works until the next time,
  also after a restart. `Ctrl+Z` does it while the result is on the screen;
  later there is a link under the button, which asks first. Replacing and
  undoing need the bin. They work on Linux only.

<img src="assets/screenshots/proof.png" alt="The banner opened over the folders: for the disk Jeux, the dates of the last copy, restore test and read check, the next copy, 145 GB free, the recovery sheet checked 22 days ago and no error, with five buttons.">

<img src="assets/screenshots/room.png" alt="Room on the disk Jeux: the bars of the days that would go are hollow, from 21 October 2025 to 21 November. On the right, a button removes 338 copies for 41 GB more room, in seven days or right now.">

<img src="assets/screenshots/versions.png" alt="The versions of the file notes de réunion.md: the timeline has four bars. Above it is the text of 9 December, with the lines that are gone since then in red and the new ones in green.">

<img src="assets/screenshots/outside.png" alt="The page of what is not in the copy: dashed cards for the folders never chosen, other disks, links and exclusions, each with its size. The downloads are chosen, with the reason and the size on the right under the button Protect this place.">

<img src="assets/screenshots/recovery-sheet.png" alt="The last step of the setup: a sheet with the password, the address of the copies and four numbered instructions with restic commands. On the right, the password is being typed back and the third group is reported as different.">

### Keys

| Key | What it does |
|---|---|
| `Tab`, `Shift+Tab` | next and previous control |
| `Space` | tick a folder or a file |
| `Enter` | open a folder, or press a control |
| `Backspace` | go up one folder |
| `Left`, `Right` | previous and next copy, or version of a file |
| `Page Up`, `Page Down` | one month back or forward |
| `Home`, `End` | first and last copy |
| `Ctrl+B` | copy now |
| `Ctrl+R` | restore what is ticked |
| `Ctrl+I` | the facts behind the banner: dates, checks, free space, errors |
| letters, `Ctrl+F` | search for a name on any date; after a result is chosen, letters begin a new search |
| `Down` | from the search to its first result |
| `H` | the versions of the file that is ticked; again to go back |
| `Enter` on the handle | what that copy changed |
| `Ctrl+Z` | undo the files just put back in their place, while the result is shown |
| `Ctrl+,` | Preferences, also behind the program's name |
| `F5` | read everything again |
| `Escape` | close what is on top; it never stops a copy |

### Command line

```
providence            opens the window, or calls the one that is open
providence run        makes the copies and the checks that are due, then exits
providence status     prints the state as JSON
providence show PATH  opens the window on the versions of a file, or on a folder
```

`providence show` works from a file manager or a shortcut, also for a file or a
folder that was deleted: a folder opens in the last copy that has it. When no
copy has it, the window says why: a folder nobody chose, an exclusion, a cache,
or a file newer than the last copy. When a disk or a server with copies could
not be read, the window names it.

`providence status` exits with 0 when the copies are up to date, 10 when one is
waiting, 11 when one is late, 12 when one failed, 13 before the setup or 1 when
the state cannot be read. It exits with 14 when the copies are up to date and
something calls for a look: files or folders missing from the last one, older
copies that disappeared from the disk, or a file that changed behind its dates.
Fields may be added to its JSON, not renamed. `last_seen` is the last time the
repository of a disk was opened, `missing_copies` counts the copies that
disappeared from it. `files_changed_behind_their_dates` lists the files whose
content is no longer the one of the copy while their size and dates are.
`copies_to_remove` counts the old copies you agreed to let go and that are still
there. `folders_changed_at_once` lists the folders most of whose files changed
in one copy. `waits_for_game` is true while a copy waits for the end of a game.
What you accepted in the window is in none of these lists. The command reads
what the last pass wrote: it asks for no password and does not start restic.

## Installation

### restic first

Providence needs [restic](https://restic.net) 0.17.0 or newer. On Arch Linux:
`sudo pacman -S restic`. The first screen gives the command for the other
distributions it knows, for macOS and for Windows. Making room on a disk takes
restic 0.20.

### Via Colony (recommended)

Install [Colony](https://github.com/Project-Colony/Colony), open the **System**
category and install Providence. Colony checks the signature of the file before
it installs it. It offers the updates later.

### Direct binary download

Each file of the [latest
release](https://github.com/Project-Colony/Providence/releases/latest) is the
whole program. There is no installer.

| Platform | File |
|---|---|
| Linux (x86_64) | `providence-linux` |
| Windows (x86_64) | `providence-windows.exe` |
| macOS (Apple Silicon) | `providence-macos` |
| macOS (Intel) | `providence-macos-x86` |

- On Linux, put the file where it can stay before you start it: the timer keeps
  its path. Then run `chmod +x providence-linux && ./providence-linux`. It needs
  glibc 2.39 or newer, as in Ubuntu 24.04, Debian 13 and Fedora 40.
- On macOS, make the file executable and take the download mark off before you
  start it. On an Intel Mac, use `providence-macos-x86`.

  ```bash
  chmod +x providence-macos
  xattr -d com.apple.quarantine providence-macos
  ./providence-macos
  ```

- On Windows, start `providence-windows.exe`. If SmartScreen shows "Windows
  protected your PC", click **More info**, then **Run anyway**.

The files have the signatures of Colony, described below. Apple and Microsoft
have not signed them, which is why macOS and Windows warn at the first start.

The window uses Vulkan, Metal or DirectX 12. Without them the processor draws
it, which looks the same and is slower.

### Build from source

```bash
git clone https://github.com/Project-Colony/Providence
cd Providence
cargo build --release
```

Requires Rust 1.100 or newer. The binary is `target/release/providence`
(`providence.exe` on Windows).

You also need a C compiler, for the SQLite that is built into the program. On
Linux gcc or clang will do. It takes no development package: Wayland, X11 and
the graphics drivers are loaded when the program starts. Picking a folder with
the mouse goes through the desktop portal; without one, its address can be
typed.

Before you open a pull request, run what CI runs:

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

On Linux the tests need restic in `PATH`, `dbus-daemon` for the ones about
disks, plus `sshd` with its `sftp-server` for the ones about servers. They draw
the window without a display. This saves every screen as a picture:

```sh
PROVIDENCE_SHOTS=<folder> cargo test --lib -- --ignored draw_every_screen
```

The rest is in the [contributing
guide](https://github.com/Project-Colony/.github/blob/main/CONTRIBUTING.md) that
every Project Colony repository shares.

## Code signing policy

Every file of a release is signed by the Project Colony organisation in CI,
never on a developer machine. It comes with three more files:

| File | What it is |
|---|---|
| `<asset>.sig` | an ed25519 signature over the asset, made with the organisation's release key |
| `<asset>.meta` | three lines binding the asset to its file name, its sha256 and the release version |
| `<asset>.meta.sig` | an ed25519 signature over the `.meta` |

The private key is an organisation secret, used only by the shared
[sign-and-publish
workflow](https://github.com/Project-Colony/Project-Colony-Resources/blob/main/.github/workflows/sign-and-publish.yml)
in a job that builds nothing; the jobs that compile Providence never see it.
Colony checks all three files before it installs or updates Providence. It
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
network code of its own. With copies on a server, restic and the OpenSSH
programs connect to that server and to no other.

| Data | Where | Why |
|---|---|---|
| Your files | encrypted, in the folder you chose on each disk or server | the copies |
| Password of each disk | the system keyring | restic gets it through a pipe, never on a command line or in a file |
| Folders, exclusions, disks | `backup.json` in the config folder and in each copy | what to copy and where, also on a new computer |
| Preferences of the window | `preferences/preferences.json` in the config folder | theme, text size, language |
| History | `history.json` in the data folder | dates, sizes and the names of the files that could not be read |
| Last look at each disk | `seen/` in the data folder | the copies that disappeared |
| Key for the servers and their fingerprints | `ssh/` in the data folder | copies on a server without a password |
| Old copies you agreed to let go | `cleaning/` in the data folder | the work is done seven days later |
| What the last copy met, last pass | `skipped-caches.json` and `heartbeat.json` in the data folder | caches, links and exclusions with their size; proof that the timer works |
| Sizes of what is not copied | `sizes.json` in the data folder | they take minutes to count |
| Names of the copied files | `catalogue/` in the cache folder | the search; it can be deleted or switched off in Preferences |
| What was last put back in place | `put-back.json` in the data folder | to undo it or to clean up after a power cut |
| The icon of Providence | `icon.png` in the data folder | shown with the notifications |
| Logs | `providence.log` and `providence-run.log` in the data folder | warnings and errors; the window starts its file over at each launch, the passes at 1 MB |
| Index of the copies | `restic` in the cache folder | speed; it can be deleted |

These files can be read by your user only. The password reaches the clipboard
only when you ask for it. It is marked as secret, which tells clipboard managers
to leave it out of their history. It is cleared after 30 seconds, or when the
window closes.

| Platform | Config folder | Data folder | Cache folder |
|---|---|---|---|
| Linux | `~/.config/Colony/Providence/` | `~/.local/share/Colony/Providence/` | `~/.cache/Colony/Providence/` |
| Windows | `%LOCALAPPDATA%\Colony\Providence\` | the same | `%LOCALAPPDATA%\Colony\Providence\cache\` |
| macOS | `~/Library/Application Support/Colony/Providence/` | the same | `~/Library/Caches/Colony/Providence/` |

The About category of Preferences gives the full paths. Delete the preferences
file to go back to the defaults.

This program will not transfer any information to other networked systems unless
specifically requested by the user or the person installing or operating it.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
