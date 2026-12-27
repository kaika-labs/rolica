# Rolica

**English** · [Tiếng Việt](README.vi.md)

A team of AI agents that works on your computer. You say what you need, the leader picks people and makes a plan, you agree once, the team does the work and checks it, and you look at the result.

Any kind of work: writing, research, spreadsheets, tidying folders, translation, and programming.

```
you ─► leader ─► plan ─► [you agree] ─► several agents work side by side
                                                   │
                                    reviewer (sends back what is not good enough)
                                                   │
                               merge + checks ─► [you look] ─► take the result
```

Each agent is an official CLI running on your own account: **Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity**. A team can use one of them or mix several.

**[The complete guide](docs/guide.md)** explains every feature, in the window and in the terminal.

## What it does

- **Works anywhere.** In a project, in an ordinary folder, or without any project. One mission can span several projects, and several missions run at the same time.
- **A conversation for each piece of work.** Many go on side by side in one project. Pin, rename, copy, search or put them away, and send files along.
- **Roles that improve.** 17 roles come with it. The leader creates new ones when the work needs them, and improves them after a mission that did not go smoothly.
- **Carries on when a quota runs out.** The task goes to another CLI in the same role, with a handover note.
- **One toolbox for every CLI.** Install skills, MCP servers and plugins once, from GitHub, npm, PyPI, the web or your disk.
- **Hooks.** Run a command, call a web address or remind an agent when something happens.
- **You stay in charge.** Agents work in copies of their own. Only you approve plans, take results and grant more rights.
- **Encrypted logins.** Logins made through Rolica are kept encrypted on your computer.
- **Window and terminal alike.** Whatever one can do, so can the other. 12 languages, adjustable text size and font.

## Install

Linux and macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex
```

No administrator rights are needed. The script checks the download against its checksum.

You can also take the file for your system from the [releases page](https://github.com/kaika-labs/rolica/releases/latest):

| System | File |
|---|---|
| Linux, Intel/AMD | `rolica-x86_64-unknown-linux-musl.tar.gz` |
| Linux, ARM | `rolica-aarch64-unknown-linux-musl.tar.gz` |
| macOS, Apple silicon | `rolica-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `rolica-x86_64-apple-darwin.tar.gz` |
| Windows, Intel/AMD | `rolica-x86_64-pc-windows-msvc.zip` |
| Windows, ARM | `rolica-aarch64-pc-windows-msvc.zip` |

Unpack it and run `./rolica install` (`.\rolica.exe install` on Windows). The programs are not signed by Apple or Microsoft, so a copy downloaded with a browser may bring up a warning.

To update, press *Update to …* in the window, type `rolica update`, or run the install command again. If the new version does not start, the one from before comes back with its data. To uninstall, press *Settings › Uninstall…* or type `rolica uninstall`; you choose whether your data stays. More in [the guide](docs/guide.md#files-backup-update-removal).

To build it yourself you need Git, Rust 1.90 or later and Node 22 or later:

```bash
./build.sh
```

## Start

1. Open **Rolica** from your list of apps, or type `rolica`.
2. The window installs what is missing and lets you sign in. In a terminal, `rolica setup` does the same.
3. Write what you need, as you would to a helper.
4. Read the plan and press **Agree, start**.
5. Look at the result, ask for changes if you like, and press **Take the result**. You can still undo it.

The window starts in Vietnamese. For English, go to *Cài đặt* (Settings), or type:

```bash
rolica settings set language en
```

## Safety

- Agents work in private copies. Your project changes only when you take the result, and exactly as you saw it.
- When the work is about files on your computer, such as tidying Downloads, the plan names that folder. **Changes there are direct and Rolica cannot undo them.**
- The operating system confines the agents. They can write only in their own copy, and cannot read your keys and passwords. This holds on Linux (kernel 5.13 or later), macOS, and Windows 10 or later. `rolica doctor` shows what your computer can do. If it cannot confine them, the team does not work unless you allow it.
- Rolica does not block the network, because the CLIs need it, and agents can write to their own CLI's folder. Do not use it on source code you do not trust.

More in [Safety](docs/guide.md#safety).

## What has been tested

Changes are tested on Linux, macOS and Windows machines and in containers of 17 Linux distributions, from Ubuntu 20.04 to Arch and Alpine. On all three systems Rolica fetches Claude Code, Codex, OpenCode and GitHub Copilot from their makers and has them finish a whole mission with a simulated model.

Installing, updating while Rolica runs, uninstalling and installing again are tested on all three systems. Going back by itself after a failed update is tested on Linux only.

With real accounts, only Linux has been tried: Claude Code, Codex, GitHub Copilot and Antigravity. Signing in with a real account on Windows and macOS has not been tried yet. The Windows tests run on Windows Server 2025, not on Windows 10 or 11.

## Development

```bash
cargo test
```

The tests use pretend agents and cost no quota. The interface lives in `ui/`; a debug build reads it from `ui/dist`, so `npm run build` there is enough after a change. Architecture, rules for changing the code and all test suites are described in [docs/design.md](docs/design.md) (in Vietnamese).

## License

[MIT](LICENSE)
