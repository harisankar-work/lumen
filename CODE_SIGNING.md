# Code signing policy

**Today, Lumen's files are not signed.** We plan to apply for free code signing for open source projects from [SignPath.io](https://signpath.io), with a certificate by [SignPath Foundation](https://signpath.org). This page says how signing will work if the project is accepted, and will be updated then.

## Rules

- Only `Lumen.exe` built by [GitHub Actions](.github/workflows/build.yml) from the source in this repository is signed. Files built on somebody's own computer are not.
- Only tagged versions are signed, and each one is approved by hand.
- Everybody with a role below uses two-factor authentication for GitHub and SignPath.

## Roles

| Role | Who |
|---|---|
| Authors | [harisankar-work](https://github.com/harisankar-work) |
| Reviewers | [harisankar-work](https://github.com/harisankar-work) |
| Approvers | [harisankar-work](https://github.com/harisankar-work) |

Changes from other people are reviewed before they are merged.

## Privacy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Lumen has no accounts, no statistics and no update check. If you choose "Search the web" in Search, your browser opens a Google search with the words you typed, and [Google's privacy policy](https://policies.google.com/privacy) applies.

Settings and battery history are kept on your computer, in `%LOCALAPPDATA%\Lumen`.

## What Lumen changes on your computer

- While it runs, it hides the Windows taskbar and sets it to hide automatically. Both are put back when Lumen quits or crashes.
- If you turn on **Start Lumen with Windows**, it adds a sign-in task called `Lumen`. Turning it off removes the task.

[How to remove Lumen](README.md#remove)

## Report a problem

If you think a file is not genuine or does something it should not, [open an issue](https://github.com/harisankar-work/lumen/issues).
