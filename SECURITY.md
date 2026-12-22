# Security Policy

Providence has no network code. It starts `restic` for the copies, `systemctl`
for its timer, `lp` to print the recovery sheet and `xdg-open` to show a folder.
It keeps one password for each destination in the system keyring.

In scope, among others: a password that ends in a file, a log, a command line or
a clipboard history; a restore that writes over an existing file or outside its
new folder; a repository or a settings file made by someone else that does more
than fail; a copy reported as good that is not.

## Supported versions

There is no release yet: report against the `main` branch. Once releases
exist, only the **latest release** receives security fixes. The fix for a
vulnerability is the next release, not a patch to an older one.

## Reporting a vulnerability

Please report vulnerabilities **privately** via
[GitHub Security Advisories](https://github.com/Project-Colony/Providence/security/advisories/new)
("Report a vulnerability"). Do not open a public issue for exploitable bugs.

Include the version (`providence --version`) or the commit, the platform, and the
steps or the file that reproduce it. The report stays private until a fix is
out.
