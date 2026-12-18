# Installing Oh My Notes for an AI agent

These instructions are for an AI coding agent (Claude Code, Codex or another)
that a user asked to "install the Oh My Notes skill and CLI". Follow the steps in
order and use the section for the agent you are. Ask the user before changing
their shell profile.

Oh My Notes is a local-first notes app. Its documents are files on the user's
computer, and the `omn` command reads and writes them. The `oh-my-notes` skill
teaches you to use that command. Install both: the skill does nothing without
the command.

## 1. Find or install the `omn` command

Check first:

```sh
omn --version
```

If it prints `omn <version>`, go to step 2. Otherwise the command ships
inside the Oh My Notes app:

- **macOS:** the app is at `/Applications/Oh My Notes.app`. Ask the user to open
  Oh My Notes and click **Settings › Agent › Install Command**
  (设置 › Agent › 安装命令行工具), or link it yourself (no administrator password needed):

  ```sh
  mkdir -p ~/.local/bin
  ln -sf "/Applications/Oh My Notes.app/Contents/MacOS/omn" ~/.local/bin/omn
  ```

  If `~/.local/bin` is not on `PATH`, ask the user before adding
  `export PATH="$HOME/.local/bin:$PATH"` to `~/.zprofile` (or their shell's
  profile), and use `~/.local/bin/omn` in the meantime.
- **Windows:** the installer puts `omn.exe` on the user's `PATH`; open a new
  terminal. It is also at `%LOCALAPPDATA%\Programs\Oh My Notes\omn.exe`.

If Oh My Notes is not installed or its app has no `omn` inside, tell the user to
install the latest Oh My Notes from
https://github.com/retvyn/oh-my-notes/releases (or build from source per
`docs/BUILD_PLATFORMS.md`) and open it once, then continue.

## 2. Install the skill

The skill lives in this repository at `skills/oh-my-notes/`. Install it with the
[skills](https://github.com/vercel-labs/skills) CLI (needs Node.js 22.20 or
later). The flags below install for the user (`-g`) without questions (`-y`);
without `-y` it stops to ask, and without `-g` it installs into the current
folder only. Cloning the repository takes up to a minute or two.

### Claude Code

```sh
npx skills add retvyn/oh-my-notes -g -a claude-code -y
```

This puts the skill in `~/.claude/skills/oh-my-notes/`.

### Codex

```sh
npx skills add retvyn/oh-my-notes -g -a codex -y
```

This puts the skill in `~/.agents/skills/oh-my-notes/`. (Codex's own skill
installer, putting it in `~/.codex/skills/oh-my-notes/`, works too, but
`npx skills update` then leaves it out.)

### Other agents

```sh
npx skills add retvyn/oh-my-notes -g -y
```

Add `-a <agent>` for your agent if the skills CLI knows it
(`npx skills add --help` lists them). Without Node.js, copy the folder
`skills/oh-my-notes/` from this repository into your agent's skills folder.

## 3. Check

```sh
omn --version
omn ls
```

`omn ls` lists the folders Oh My Notes has open. If it says there are none,
the user can name the folder their notes are in and `omn folders add PATH`
puts it in Oh My Notes' sidebar. Then tell the user it is installed, and that a
new session picks up the skill.
