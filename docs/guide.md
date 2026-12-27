# Rolica guide

**English** · [Tiếng Việt](guide.vi.md)

Everything Rolica can do, in the window and in the terminal. New here? Read [First start](#first-start) and [Your first mission](#your-first-mission); look up the rest when you need it.

1. [First start](#first-start)
2. [Your first mission](#your-first-mission)
3. [While the team works](#while-the-team-works)
4. [Results](#results)
5. [Projects and conversations](#projects-and-conversations)
6. [AI accounts and quotas](#ai-accounts-and-quotas)
7. [Roles](#roles)
8. [Toolbox: skills, MCP servers, plugins](#toolbox-skills-mcp-servers-plugins)
9. [Hooks: automatic actions](#hooks-automatic-actions)
10. [Suggestions and rules](#suggestions-and-rules)
11. [Language, text size, font](#language-text-size-font)
12. [Terminal](#terminal)
13. [Claude Code as the leader](#claude-code-as-the-leader)
14. [All settings](#all-settings)
15. [Safety](#safety)
16. [Files, backup, update, removal](#files-backup-update-removal)
17. [When something is wrong](#when-something-is-wrong)

## Words used here

| Word | Meaning |
|---|---|
| **CLI** | The official program of an AI maker: Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity |
| **Agent** | One CLI at work on one task |
| **Role** | What an agent is good at, how it works, and what it may do |
| **Leader** | The agent that talks with you, plans, and hands out tasks |
| **Conversation** | Where you ask for something and talk about it. Each has a leader of its own, and several run at once in one project |
| **Mission** | One piece of work you hand over, from plan to result |
| **Task** | One step of a mission, done by one agent |

## First start

Open **Rolica** from your list of apps, or type `rolica`. It runs in the background and opens a page in your browser. Closing the page does not stop the team.

The page takes you through three steps:

1. **Choose assistants.** Tick the AI accounts you have. Rolica fetches each CLI from its maker and checks it before use.
2. **Sign in.** Press *Sign in*. A window opens with the maker's own program, and you sign in there. Rolica never sees your password.
3. **Start using Rolica.**

No account? OpenCode can be tried without one, on its free models, which have a small limit.

In a terminal:

```bash
rolica setup              # asks step by step
rolica setup --yes        # installs everything without asking
rolica setup status       # what is there and what is missing
rolica setup install claude node
rolica login claude       # claude, codex, agy, copilot or opencode
```

What `setup install` knows: `git`, `claude`, `codex`, `agy` (Antigravity), `copilot`, `opencode`, `node` and `uv` (needed by many MCP servers), `app` (the icon in your list of apps).

## Your first mission

On **Home**, write what you need as you would to a helper, choose where under *Work in*, and press **Hand over**. *No project* is fine for everyday things. The more the leader knows about the goal, the reader and the format, the better the plan.

If something is unclear, the leader asks. Choose one of the answers or write your own.

Then you get a **plan**: the tasks, who does each one, and in what order. Under *When you agree, the team may* you see anything out of the ordinary:

- work in other projects as well
- change a folder on this computer directly
- use certain connections or plugins
- hand over the result without anybody checking it

Three answers are possible: **Agree, start**, **Change it** (say what, and the leader revises the plan), or **Drop**. The team stays within what you agreed to. The leader may add a few tasks afterwards, but not new rights.

Before you agree, you can click a task and choose *Who does it*: the role, how difficult it is, the CLI, the model with its version, and how hard to think. The card shows this for every task.

In a terminal:

```bash
rolica chat send "Write a one-page letter inviting parents to a school meeting"
rolica question list
rolica question answer QUESTION_ID "Friday at 5 pm"
rolica mission show last
rolica mission approve last
rolica mission reject last "Shorter, and without the second reviewer"
rolica mission assign last TASK --cli codex --role writer
rolica mission assign last TASK --difficulty hard
rolica mission assign last TASK --cli claude --model claude-opus-5-5 --effort xhigh
```

`last` stands for the newest mission. `rolica mission show` prints the ids and keys the other commands ask for.

## While the team works

A mission can be seen as a **Diagram**, a **List**, over **Time**, or as **Talk in the team**. Click a task to see:

- *What it is doing*: every step of the agent as it happens
- *Report*: what it did, with evidence
- *Changes*: what it changed
- *Request*: what it was asked to do

You can step in at any time:

| You want to | In the window | In the terminal |
|---|---|---|
| Hold everything, then go on | *Pause*, *Go on* | `rolica mission pause last`, `resume` |
| Give up the mission | *Cancel* | `rolica mission cancel last` |
| Stop one agent; its task is handed out again | *Stop* in the task | `rolica run stop RUN` |
| Have a stuck task done again | *Do it again*, with guidance | `rolica task retry TASK "Use the second file"` |
| See what an agent did | click the task | `rolica run log RUN`, `rolica task diff TASK` |
| Say something to the leader | the conversation | `rolica chat send --chat last "…"` |

How the team works together:

- Tasks that do not depend on each other run at the same time. Tasks that touch the same files wait for each other.
- Agents leave each other messages and ask each other questions.
- Work that changes something is checked by somebody else, if possible on another CLI. When it is not good enough it goes back, up to three rounds, and then the leader decides.
- When you must decide something, a notification appears.

## Results

When the team is done, open **See the result**. You find how to try it, every file with a *Look*, the changes line by line, the automatic checks and what each member did.

- **Take the result** puts it into your project.
- **Ask for changes**: in your own words, or by commenting on single lines in *Changes*.
- **Undo** brings everything back as it was, also after you took it.
- *Save a copy* saves one file elsewhere.

A check marked *failed before* was already broken before this mission. *has new failures* means that it shows new ones.

```bash
rolica mission diff last
rolica mission preview last report.html
rolica mission changes last "Make the introduction shorter"
rolica mission accept last
rolica mission undo last
```

If the project has changed in the meantime, the team merges and checks again and you are asked once more.

## Projects and conversations

You do not need one. Work without a project is under **General work**, in the folder `Rolica/Chung` in your home folder.

A project keeps work together, and the team remembers what it learned about it. Press **Add a project** and either create a new one or choose a folder you have. Git is not required; Rolica then keeps the history elsewhere and puts nothing into your folder but its notes.

```bash
rolica project new "Family trip"
rolica project new Shop --git
rolica project add ~/Documents/Thesis
rolica project list
rolica project open "Family trip"
rolica chat send --project "Family trip" "Plan three days in Da Lat"
```

A mission can work in several projects; tell the leader which ones. Several projects can be busy at once.

**Notes.** After each mission, what the team learned is checked and written to `.rolica/context/` in the project. Read it under *Notes* or with `rolica project notes --project Shop`.

**For software projects**, in *Project settings*:

| Setting | Purpose |
|---|---|
| Checks | Commands that must pass before work is merged. Left empty, the leader finds them |
| Preparation | Runs once in each fresh copy, for example `npm ci` |
| Shared folders | Folders outside Git the team may read, for example `node_modules` |

```bash
rolica project edit Shop --checks "npm test" "npm run lint"
rolica project edit Shop --setup "npm ci" --links node_modules
rolica project edit Shop --pinned       # keeps it at the top
rolica project edit Shop --archived     # hides it; your files stay
```

### Conversations

Give each piece of work a conversation of its own. Its leader then remembers just that, answers more to the point and uses less of your quota. What the team learns about the project is shared by all of its conversations.

**Begin one:** press *New conversation* (Ctrl Shift O), or the **+** beside a project. Rolica names it after what you ask for.

The sidebar lists conversations under their projects. The dot tells how each one stands:

| Dot | Meaning |
|---|---|
| amber | waits for your answer, approval or a look at the result |
| pulsing | the team is working |
| bold, another colour | something new you have not read |
| empty ring | quiet |

The button beside *Projects* changes how they are put together (by project, date, how they stand, or not at all) and their order.

The **⋯** of each conversation:

| To | Press | Terminal |
|---|---|---|
| Rename it | *Rename*, or the title at the top of the page. Empty lets Rolica choose | `rolica chat edit ID --title "Guests"` |
| Keep it at the top | *Keep at the top* | `rolica chat edit ID --pinned` |
| Read it later | *Mark as new* | `rolica chat edit ID --unread` |
| Try another way and leave the first alone | *Go on in a copy* | `rolica chat fork ID` |
| Tidy it away | *Put away*. Writing into it brings it back | `rolica chat archive ID`, `rolica chat restore ID` |
| Delete it for good | *Delete*. Results you took stay in the project | `rolica chat delete ID` |

If work is unfinished, Rolica asks before it cancels it; in the terminal add `--cancel`.

**Send files along:** press the paper clip, drop files on the window, or paste a picture. The team reads a copy, so your own file is not touched; the copy goes when you delete the conversation. A file may have up to 500 MB. A message you have not sent is still there after you close the window.

**Find one again:** press Ctrl K and type a few letters; it looks through titles and everything that was said, and runs every other command too. The page *All conversations* also has those put away and hidden projects.

```bash
rolica chat list                  # --archived for those put away
rolica chat search "parents"
rolica chat send "Please check this table" --files wages.xlsx
rolica chat --chat ID             # go on with this one
rolica chat --continue            # go on with the last one
```

Rolica can tidy up by itself: see `archive_when_taken` and `archive_after_days` under [settings](#all-settings). Pinned ones and those with unfinished work stay.

## AI accounts and quotas

The page **AI accounts** shows each CLI: whether it is ready, how much is left, when it is full again, and what the team used. Some makers do not say how much is left; Rolica then notices when it runs out.

**When a quota runs out**, the unfinished task goes to another CLI in the same role, with notes on how far it got. If there is none, the work waits and goes on by itself when the quota opens again.

**With or without an account, by subscription or by use.** The page says which kind of account each CLI has, where the CLI tells:

| CLI | Ways to use it |
|---|---|
| OpenCode | Without an account, on its free models. OpenCode Go, a monthly subscription. OpenCode Zen, which costs money for each use. An OpenCode Console account in the browser. Or a key or login of another provider |
| Claude Code | A Claude subscription, a company's own sign-in (SSO), or the Anthropic Console, which costs money for each use. It does not work without signing in |
| Codex | A ChatGPT account, free or with a subscription, or an OpenAI API key, which costs money for each use |
| GitHub Copilot | A GitHub account, with the free or a paid Copilot plan |
| Antigravity | A Google account, free or with a subscription |

*Sign in* and *Change account* let you choose where there are several ways. In the terminal the way comes after the name: `rolica login opencode go`. An account that costs money for each use has no number of turns, so none is shown; when its balance is used up, the work goes to another CLI.

**OpenCode can have several of these at once.** Each model says whether it is *free*, *in your subscription* or *pays for each use*. When the free models or the subscription have no turns left, only those rest, and the others go on. Rolica never suggests a model that costs money for each use; it is used only when you put it on the list or choose it for a task.

For each account you can choose:

- *Keep this account back*: only for work that names it in the plan, never as a stand-in. Good for accounts with few turns.
- *Do not use for now*
- *AI models by difficulty*: see [below](#models-versions-and-thinking-levels)
- *People who may use it at the same time*

```bash
rolica cli list
rolica cli check                                        # ask the makers again now
rolica cli retry claude                                 # use one again that was set aside
rolica login claude console                             # sign in another way: plan, sso, console
rolica login codex key                                  # plan, code, key
rolica login opencode go                                # go, zen, console, other
rolica cli forget codex                                 # take its login away from Rolica
rolica settings set harness.codex.on_request true       # keep back
rolica settings set harness.copilot.enabled false
rolica settings set harness.claude.max_parallel 2
rolica settings set harness.agy.max_access read         # only reads and checks
```

### Models, versions and thinking levels

The leader rates every task as *easy*, *normal*, *hard* or *hardest*. Each CLI has a list that says which model does that work and how hard it thinks. Until you change a line, Rolica suggests the list, and a usual model that you set earlier stays the one for normal work.

Each line has a model, a version and a level. Rolica asks the CLI itself what there is, and shows only the levels that this version has.

**The list is always the newest.** Makers add and withdraw models all the time. Rolica asks again every few minutes, whenever you open a choice of models, and at once when a model is turned down. Below the list you see when that was. Claude Code brings its list along with the program, so a new model there may need a new version of it; Rolica tells you when there is one.

- **Version.** With Claude you can choose *Always the newest*, which also says which one that is now, or one version that stays. The other CLIs only have fixed versions.
- **A version that is not on the list.** For Claude and Codex, choose *Another one, by its name…* and type it. It says *not confirmed yet* until somebody has worked with it.
- **Two lines of the same difficulty.** The second steps in when the first has no turns left.
- **A version is withdrawn.** You are told, a version of the same line works in its place, and your choice stays as it is.
- **A level the model does not have.** The nearest one is used, and you are told.

The leader can only use what is on your lists. You can choose anything for a single task before you agree to the plan, and a role can have a model or level of its own on *Team*.

**Ultracode** is a switch for the newer Claude models. Claude Code then plans the work and has many helpers do it at once. It is thorough and uses up your turns many times faster, so it is off until you switch it on in a line or for a task. The helpers stay within the limits of the task, and stopping the task stops them too.

```bash
rolica cli models claude                                # what there is, and who does which work
rolica cli models claude --picks "easy haiku low" --picks "normal opus" --picks "hard claude-opus-5-5 high" --picks "hardest opus max"
rolica cli models claude --picks "hard opus high ultracode"   # this one line does all the work
rolica cli models claude --picks ""                     # back to the suggestion
```

**New versions of the CLIs.** Rolica asks the makers every few hours. If there is a new one, a button *Update to …* appears; if you have the newest, nothing is fetched again. In the terminal `rolica setup install claude` does the same, and `rolica cli check` asks at once.

**Only genuine programs.** Rolica compares each CLI with what its maker released and does not run one that was altered or is of unknown origin. The button *Install the genuine version* repairs that.

**Logins** made through Rolica are kept encrypted. The key is in the Keychain on macOS, protected by your Windows account on Windows, and in the password store on Linux. If you signed in to a CLI before, it works as it is; sign in once more through Rolica to have that login encrypted too. On macOS and Windows, Copilot keeps its login in the system's own store.

## Roles

The page **Team** shows everybody and how well they do. These come with Rolica:

| For | Roles |
|---|---|
| Any work | Assistant, Writer, Researcher, Data analyst, Translator, Computer operator |
| Software | Analyst, Architect, Developer, Documentation writer |
| Checking | Reviewer, Fact checker, Tester (QA), Technical reviewer (TQA), Verifier |
| The team itself | Leader, Memory keeper |

**Getting a new role.** Say on *Team* who you need and press **Have it made**; the leader chooses rights, skills and connections. Or press **Write it yourself**. The leader also creates roles when a mission needs them. They are kept for next time.

**Getting better.** After a mission that did not go smoothly, the leader improves the role. Every earlier version is kept; *Use again* brings one back.

**More rights need your consent.** When the leader wants to give an existing role more than it had, you get a suggestion to decide on.

What a role can define:

| Field | Meaning |
|---|---|
| `access` | `read`: look only. `verify`: try things in a copy that is thrown away. `write`: may change files |
| `gate` | It judges the work of others and may send it back |
| `harnesses` | CLIs in order of preference. Another one takes over when these have no quota |
| `difficulty` | How difficult its work usually is: `easy`, `normal`, `hard`, `hardest`. Counts where the leader does not rate the work |
| `models`, `efforts`, `effort` | Only if this role always needs the same: model for each CLI, thinking level for each CLI or for all of them |
| `skills`, `mcps`, `plugins` | What it gets from the toolbox |
| `tools` | Only these tools may be used |
| `deny` | These tools may not be used |
| `paths` | Only these files may be changed: `report.md`, `docs/`, `**/*.md` |

**Tool rules** are written the same way for every CLI: `shell`, `shell(git *)`, `edit`, `edit(docs/*)`, `read`, `web`, `skill`, `mcp:SERVER`, `mcp:SERVER/TOOL`.

```bash
rolica role list
rolica role show writer
rolica role save writer --difficulty hard --deny web
rolica role save writer --models claude=opus --efforts claude=high
rolica role history writer
rolica role revert writer 1
rolica role remove lesson-planner
```

A role is a file in the `roles` folder of the [settings folder](#files-backup-update-removal), so you can write or share one as text:

```markdown
+++
name = "lesson-planner"
title = "Lesson planner"
description = "Plans school lessons for one class hour, step by step. Not for grading or translating."
access = "write"
harnesses = ["claude", "codex"]
skills = ["lesson-format"]
deny = ["shell(*)"]
paths = ["**/*.md"]

[models]
claude = "opus"
+++

## Mission
Plan lessons that a new teacher can follow without help.

## Method
1. Read what the class has done so far.
2. Write the plan, with a time for every step.

## Quality bar
- Every step has a goal and a time.

## Limits
- No grading.
```

The description matters most, because the leader chooses by it: say when to use the role and when not to.

## Toolbox: skills, MCP servers, plugins

| Kind | What it is |
|---|---|
| **Skill** | Written instructions for doing something your way |
| **MCP server** (*connection*) | A link to an app or service: browser, Notion, GitHub, files… |
| **Plugin** (*extension*) | A package that can bring skills, commands, agents and MCP servers |

Install once; every CLI can use it. On the page **Toolbox**, search, or paste a source:

| Source | Example |
|---|---|
| GitHub | `anthropics/skills`, or the address of a folder in a repository |
| npm, PyPI | `npm:@playwright/mcp`, `pypi:mcp-server-fetch` |
| MCP server on the web | `https://mcp.notion.com/mcp` |
| MCP registry | `mcp:NAME`, as the search shows it |
| A command from a manual | `npx -y PACKAGE`, `uvx PACKAGE`, `claude mcp add NAME -- …` |
| On your computer | a folder, a file or a zip |
| Configuration | the JSON that most server pages show |

Before anything is installed, you see what it contains and what it will run. Only install what comes from places you trust.

**Tried right after installing.** Rolica fetches missing programs (Node.js, uv) and the libraries a plugin lists, then starts the thing once within the safety limits. Its card shows the result:

| Result | What you do |
|---|---|
| It works | Give it to the roles that need it |
| One more step for you | Enter the key |
| Needs you to sign in | Press sign in; the page of the service opens. This includes servers inside a plugin |
| A repair waits for your yes | Compare the command before and after, then choose *Repair and try again* or *No* |
| Does not work | Read the reason. The leader gives it to nobody |

"It works" does not mean "it is safe".

**An AI reads the instructions.** Before installing, press *Let an AI read the instructions* to learn what the thing does, which keys it needs, where to get them, and what to be careful about. When a server does not start, an AI reads the error and suggests a repair, twice at most. It only reads: it runs nothing, does not see your keys, and cannot switch to another program or package. This uses a little of your AI account's quota. Switch it off with `rolica settings set read_guides false`.

**How it was installed.** When something works after installing, Rolica writes down the steps: version, programs needed, names of the keys, what was repaired and what went wrong. The next installation goes by them. See the button *How it was installed*. Keys are never written there, only their names.

```bash
rolica store search notion
rolica store look anthropics/skills                     # look, install nothing
rolica store add anthropics/skills --names pdf xlsx     # only these
rolica store add npm:@playwright/mcp
rolica store read npm:@playwright/mcp                   # let an AI read the instructions, install nothing
rolica store check playwright-mcp                       # see again whether it works
rolica store fix playwright-mcp                         # agree to the repair; --no declines it
rolica store recipes                                    # how things were installed
rolica store forget playwright-mcp                      # forget that
rolica store try playwright-mcp                         # start it and list its tools
rolica store tune playwright-mcp --tools browser_navigate browser_click
rolica store set github GITHUB_TOKEN=…                  # a key it needs
rolica store login notion                               # sign in on the web
rolica store update                                     # everything, or one name
rolica store remove playwright-mcp
rolica store list
```

**Who gets it.** An installed thing is used only by roles that have it. Use *Give to…* on its page, let the leader decide, or:

```bash
rolica role save researcher --mcps playwright-mcp
```

The list replaces the one the role had, so name everything it should have.

**Keys** stay on this computer. Agents use the server through Rolica and do not see the key.

**Your own skill:** *Write a skill* in the window, or:

```bash
rolica skill save quote-format "When drafting a quotation for a customer" "Use A4. Put the date at the top and the total at the end, and always state how long the offer is valid."
rolica skill show quote-format
```

**Update all** asks each place where things came from, and fetches only what did change.

`store search` looks through the lists in the setting `marketplaces` as well; add your own team's repository there.

## Hooks: automatic actions

A hook does something when an event happens. It works the same for every CLI. In the window: *Toolbox*, *Automatic actions*. Each hook does exactly one of three things:

- `--run`: runs a command on this computer. It gets the event as JSON on its input
- `--url`: sends the event as JSON to a web address
- `--text`: gives the agent a reminder (only for `task.before` and `tool.after`)

| Event | When | May refuse |
|---|---|---|
| `mission.proposed` | a plan waits for you | |
| `mission.approved` | you approved a plan | |
| `mission.review` | the team is done | |
| `merge.before` | before a result goes into the project | yes |
| `mission.merged` | a result went into the project | |
| `mission.undone` | you undid a result | |
| `mission.cancelled` | a mission was cancelled | |
| `task.before` | before a task goes to an agent | yes |
| `task.done` | a task is done | |
| `task.blocked` | a task is stuck | |
| `tool.before` | before each use of a tool | yes |
| `tool.after` | after each use of a tool | |
| `question` | the leader asks you something | |
| `quota` | a CLI has used up its quota | |

Where refusing is possible, a command refuses with exit code 2, and what it writes to the error output is the reason the agent hears.

```bash
# Nobody deletes files
rolica hook save tool.before --name no-delete --tool 'shell(rm *)' --run "echo 'Deleting is not allowed' >&2; exit 2"

# Tell another app when a result is ready
rolica hook save mission.review --name tell-me --url https://example.com/hook

# Remind the writer before each task
rolica hook save task.before --name polite --role writer --text "Always address the reader politely."

rolica hook list
rolica hook test no-delete
rolica hook remove no-delete
```

Narrow a hook with `--tool`, `--role`, `--project` and `--cli`, and limit it with `--timeout` in seconds. Saving again under the same name replaces it. To switch one off in the terminal, save it again in full and add `--off`.

The JSON contains `event`, `project`, `role` and `cli`, and for tools `tool`, `on` (the command or file) and `input`.

## Suggestions and rules

**Suggestions.** The leader cannot give itself more power. When it wants to install a tool, give a role more rights, add a hook or a rule for everybody, you get a suggestion on *Home* and decide:

```bash
rolica proposal list
rolica proposal accept ID
rolica proposal decline ID
```

**Rules** are read by everybody before they start, in *Settings*, *Rules for the whole team*:

```bash
rolica rules set "Always be polite. Deliver documents in Word format."
rolica rules show
```

`rules set` replaces all the rules.

## Language, text size, font

The page, the notifications and the terminal speak Vietnamese (the default), English, Chinese, Spanish, Hindi, French, Portuguese, Russian, Japanese, German, Korean and Indonesian.

Agents always work in English among themselves, which uses the fewest tokens. The leader talks with you in your language. Reports and notes have a translate icon; *Translate what the team writes* shows them translated from the start. A small model on one of your accounts does the translating, and nothing is translated twice.

```bash
rolica settings set language en          # vi en zh es hi pt ru ja fr de ko id
rolica settings set text_size 140        # 70 to 250 percent
rolica settings fonts                    # fonts on this computer that suit your language
rolica settings set font "Noto Sans"     # or standard, system, serif, mono
rolica settings set auto_translate true
rolica text translate "Xin chào" --to en
```

Light or dark background is chosen under *Settings*, *Display*. At 100% ordinary text is 14 pixels high and the smallest 12.

## Panels and keyboard shortcuts

Drag the edge of a panel to change its size: the sidebar, the conversation beside the map, the details of a task, *Time* and *Talk in the team* at the bottom, the list of files of a result. Rolica remembers it for the next time. Press the edge twice for the usual size. A sidebar dragged very narrow shrinks to its symbols.

| Keys | What they do |
|---|---|
| Ctrl K | Find a conversation, or type what you want to do |
| Ctrl Shift O | New conversation |
| Alt ↑, Alt ↓ | Previous, next conversation |
| Ctrl B | Shrink or show the sidebar |
| Ctrl , | Settings |
| Ctrl / | The list of shortcuts |
| Esc | Close what lies on top |
| Enter, Shift Enter | Send, new line |
| ↑ in an empty field | Take up your last message |

On macOS use Cmd for Ctrl. Press the right mouse button on a conversation for what can be done with it, or press it twice to rename it.

## Terminal

Installing adds `rolica` and its completions to the shells you have: bash, zsh, fish, Nushell, tcsh, ksh, elvish, xonsh, PowerShell and cmd. Open a new terminal window afterwards.

Everything the window does is a command: `rolica GROUP ACTION`. `--help` explains each one, and `--json` prints the result for scripts.

| Command | For |
|---|---|
| `rolica`, `rolica up` | Start in the background and open the window. `up --no-open` only prints the link |
| `rolica status`, `rolica doctor` | How things are; check this computer |
| `rolica stop` | Switch Rolica off |
| `rolica serve` | Run it in this terminal window instead of the background |
| `rolica setup`, `rolica login` | Install and sign in |
| `rolica chat` | Talk with the leader |
| `rolica question`, `mission`, `task`, `run` | Follow and steer the work |
| `rolica project`, `files` | Projects; look through folders |
| `rolica role`, `store`, `skill`, `hook` | The team and its equipment |
| `rolica cli` | CLIs, quotas, models |
| `rolica proposal`, `rules`, `settings`, `text` | Decisions, rules, settings, translation |
| `rolica backup now`, `rolica restore` | Save and recover the data |
| `rolica update`, `rolica uninstall` | Bring the newest version; take Rolica off this computer |
| `rolica mcp` | The bridge for Claude Code |
| `rolica completions SHELL` | Print completions for a shell |

**A conversation in the terminal:** `rolica chat` begins a new one, `rolica chat --continue` goes on with the last; add `--project Shop` to choose the project. Questions, plans and results appear there. Type `approve` or `drop` for a plan, `take` for a result, a number to choose an answer, or write what should change. `/exit` leaves; the team keeps working.

## Claude Code as the leader

You can lead the team from your own Claude Code session:

```bash
claude mcp add --scope user rolica -- rolica mcp
```

Then tell Claude Code: "lead this project with Rolica". It plans and hands out tasks. Approving plans and taking results is still up to you, in the window or with `rolica mission`.

It works in a conversation of its own; the others in the project keep the built-in leader. To give that conversation back to the built-in leader, press *Take back* in the conversation or type `rolica chat release --project Shop`. It also happens by itself after ten quiet minutes.

## All settings

In the window under *Settings*, or:

```bash
rolica settings show
rolica settings set max_agents 6
rolica settings set max_agents            # without a value: back to the default
rolica settings set marketplaces '["anthropics/skills","my-team/skills"]'
```

| Setting | Default | Meaning |
|---|---|---|
| `language` | `vi` | Language of the window and terminal |
| `text_size`, `font` | `100`, `standard` | Size in percent, font |
| `auto_translate`, `translator` | `false`, automatic | Translate the team's texts; who does it, for example `claude:haiku` |
| `notify` | `true` | Notifications when you need to decide |
| `max_agents` | `4` | Agents at the same time, all missions together |
| `leader_harnesses` | claude, codex, copilot, opencode, agy | CLIs for the leader, in order |
| `archive_when_taken` | `false` | Put a conversation away once you took its result |
| `archive_after_days` | `0` | Put it away after this many days without a word; `0` is never |
| `quota_reserve_percent` | `95` | No new work for an account once this much is used |
| `learn_roles` | `true` | Improve roles after difficult missions |
| `max_attempts` | `3` | Tries for a task that fails |
| `max_review_rounds` | `3` | Rounds of changes before the leader is asked |
| `max_extra_tasks` | `8` | Tasks the leader may add to an approved plan |
| `run_timeout_minutes` | `90` | Longest turn of one agent |
| `idle_timeout_minutes` | `20` | Longest silence of an agent |
| `check_timeout_minutes` | `20` | Longest automatic check |
| `external_leader_timeout_minutes` | `10` | When a quiet outside leader is replaced |
| `min_free_mb` | `500` | No work is handed out with less disk space |
| `home_folder` | `Rolica` | Where new projects and general work go |
| `marketplaces` | two lists by Anthropic | Lists the toolbox searches |
| `read_guides` | `true` | Let an AI read instructions in the toolbox and suggest repairs for what does not start |
| `official_only` | `true` | Run only unaltered CLIs |
| `hidden_paths` | keys, browsers, password stores… | What agents may never read. Setting it replaces the list |
| `cache_dirs` | package caches | Further folders agents may write to |
| `pass_env` | none | Variables passed on although they look like keys |
| `allow_unsandboxed` | `false` | Work even if the computer cannot confine agents. **Less safe** |
| `key_in_file` | `false` | Keep the key to the logins in a file. **Less safe** |
| `port` | `4747` | Port of the page; takes effect after a restart |
| `harness.NAME.…` | | `enabled`, `picks`, `model`, `max_parallel`, `on_request`, `max_access` and more for each CLI |

## Safety

**What you decide.** Plans, results, answers, and every extension of rights. No agent can do this for you, not even the leader.

**What the computer enforces**

| | Writes only in its own copy | Cannot read keys and passwords |
|---|---|---|
| Linux, kernel 5.13 or later | yes | yes |
| macOS | yes | yes |
| Windows 10 or later | yes | yes |

`rolica doctor` tests this on your computer. If it is not possible there, the team does not work unless you switch on `allow_unsandboxed`.

**What to know**

- Folders that a plan lists as changed directly really are changed at once, and Rolica cannot undo that. Make a copy of anything important first.
- The network is not blocked. An agent can send out what it is able to read, so do not use Rolica on source code you do not trust.
- Agents can write to the folder of their own CLI, because the CLI must renew its login.
- Tool rules and hooks are working rules, not a wall. The wall is the operating system.

**On Windows as well**

- Rolica keeps a copy of Git for the agents, about 300 MB.
- While an agent works directly in one of your folders, other agents running at that time can reach that folder too.
- Agents can see the names of the files at the top of the original project folder, but not read them.

The page can only be opened on this computer, through a link that works once.

## Files, backup, update, removal

`rolica doctor` prints both folders on your computer.

| | Settings | Data |
|---|---|---|
| Linux | `~/.config/rolica` | `~/.local/share/rolica` |
| macOS | `~/Library/Application Support/rolica` | the same folder |
| Windows | `%APPDATA%\rolica` | `%LOCALAPPDATA%\rolica` |

| In the settings folder | Contents |
|---|---|
| `config.toml` | Settings |
| `roles/` | Your roles, and your versions of the built-in ones |
| `skills/`, `mcps.toml`, `store.toml` | Toolbox |
| `hooks.toml` | Hooks |
| `context.md` | Rules for every agent |

Set the variable `ROLICA_HOME` to keep everything in one folder of your choice, and `ROLICA_PORT` for another port.

**Backup.** Rolica backs up its data every hour and when it stops. `rolica backup now` does it at once. If the data is damaged, type `rolica stop` and then `rolica restore`; the damaged file is kept.

Before each change of the version Rolica also keeps a copy of the program, the data and the settings; the last two stay. `rolica restore --list` shows them, and `rolica restore NAME` brings the data and settings of one back. Add `--program` for the program of that time as well. Sign-ins are left out of these copies and stay as they are now.

**Update.** When there is a newer version, *Update to …* appears at the bottom of the sidebar and in *Settings*. You can also type `rolica update`, or run the install command again: all three do the same.

- Rolica closes for a moment and opens again by itself. Agents at work pause and go on afterwards; the button says how many. The window loads the new version, and the message you are writing stays.
- If the download is damaged, the disk is full or the new version does not start, the version from before comes back with its data, and you are told why. After a power cut, the next start finishes the update or goes back.
- If you have the newest version, nothing is fetched. `rolica update --again` installs it afresh. An older version never replaces a newer one.

A window that was opened with version 1.0.1 has to be loaded again by hand after the update.

**Removal.** Press *Settings › Uninstall…*, or type `rolica uninstall`. On Windows you also find Rolica in *Settings › Apps*. First you see the results you have not taken yet and the work that is not finished. Then you choose:

| | Keep my data | Delete everything |
|---|---|---|
| Program, icon, the lines in your shells' files, completions | removed | removed |
| Conversations, settings, sign-ins, undo, the assistants Rolica fetched | stay; install Rolica again and go on | deleted, with all backups |
| Rolica's working copies in your projects | stay | removed |
| Your projects, the folder `~/Rolica`, the assistants' own sign-ins | untouched | untouched |

Branches named `rolica/…` that hold work you have not merged stay in your projects, and Rolica names them.

In scripts: `rolica uninstall --yes --keep-data` or `--delete-data`. `--dry-run` only shows what would go away.

## When something is wrong

Start with `rolica doctor`; it says what is missing and which command helps.

| What you see | What to do |
|---|---|
| `rolica` is not found | Open a new terminal window. On Linux and macOS, try `~/.local/bin/rolica` |
| *Open Rolica from its icon* | The page is not signed in. Type `rolica`, or press the icon |
| A CLI asks you to sign in | *AI accounts*, *Sign in*, or `rolica login NAME` |
| *No turns left for now* | Wait for the time shown, or sign in to another CLI. *Try again now* asks once more |
| A CLI is refused as not genuine | *Install the genuine version*, or `rolica setup install NAME` |
| *This computer cannot keep the team inside its work folder* | Update the system. As a last resort `rolica settings set allow_unsandboxed true`, which is less safe |
| A task is stuck | Read why, add guidance, press *Do it again*, or ask the leader |
| Nothing new starts | Look for *Pause*, a plan or question waiting for you, a full disk, or used-up quotas |
| The port is taken | `ROLICA_PORT=4800 rolica`, or change `port` in `config.toml` |
| macOS or Windows warns about the program | It is not signed. Installing with the command from the README avoids the browser's mark |

Still stuck? Open an [issue](https://github.com/kaika-labs/rolica/issues) with the output of `rolica doctor`. Remove anything private first.
