<div align="center">

<img src="assets/aurora.png" alt="" width="112">

# Aurora Agent

A coding agent in a native Windows app. You describe a task, it works in your
project, and you see everything it does.

</div>

![A finished task in Aurora Agent: the answer with a diagram on the left, the changed file on the right](docs/images/chat.png)

Aurora Agent is written in Rust, from the window to the engine. There is no web
page behind the interface. You bring your own model: an API key, a subscription
you already have, or a model that runs on your PC.

## What it does

**Works in your project.** The agent reads, searches and edits files, runs
commands, and uses a terminal the way you would. It has to read a file before it
may change it. A local index of your code (14 languages) helps it find
definitions and usages without sending your code anywhere extra.

**Shows its work.** Every step is one line you can open. Changes appear side by
side in a Review tab. You decide per tool whether it runs on its own, asks first,
or never runs.

**Uses a real browser.** A Chromium tab inside the app, which you and the agent
can both use: open pages, click, fill in forms, take screenshots, read the
console.

**Splits up large tasks.** The agent can start helper agents that work at the same
time and report back. You can watch each one.

**Explains with more than text.** Answers can hold diagrams, tables, charts and
small live pages, drawn right in the chat.

**Stays out of the way.** Mini puts one chat in a small window on top of your
other programs. It is one line while the agent works, and opens for the answer or
a question.

<table>
<tr>
<td width="62%"><img src="docs/images/home.png" alt="The start page: pick a project and describe a task"></td>
<td width="38%"><img src="docs/images/mini.png" alt="Mini: one chat in a small window"></td>
</tr>
</table>

There is more: Plan mode, which writes a plan and changes nothing; a chat without
a project; pictures; MCP servers and skills; dictation and replies read aloud;
control of an Android emulator; and a local count of your tokens and costs.

## Models

![The Providers page](docs/images/providers.png)

| How you connect | Providers |
|---|---|
| API key | Anthropic, OpenAI, DeepSeek, Fireworks, GLM, Meta, MiniMax, Kenari, Ark, Modal, Verda, AgentRouter, and any service that speaks the OpenAI or Anthropic format |
| Your subscription | Claude Code, Codex (ChatGPT), Cursor, OpenCode Go, Command Code, Antigravity |
| On your PC | LM Studio, Ollama |

> [!WARNING]
> Not every company allows its subscription to be used from another program, and
> some have closed accounts for it. Read their terms first. An API key is the safe
> way.

## Install

Windows 10 or 11, 64-bit. Download the installer from
**[Releases](https://github.com/Aurora-LABS-Ai/aurora-agent/releases/latest)** and run
it. It is not signed yet, so Windows may show "Windows protected your PC": choose
**More info**, then **Run anyway**.

First start: open **Providers** and connect a model, add a project folder, then
describe a task.

## Your data

Everything is in one folder, `%USERPROFILE%\.aurora-agent`: chats, settings,
sign-ins and logs. Uninstalling leaves it alone. API keys are stored in the
settings database there, so treat that folder as private.

There is no telemetry. Your messages, and the files the agent reads, go to the
model provider you picked. Aurora also contacts the services you use through it,
such as web search, the pages you open and your MCP servers.

## Build it yourself

You need [Rust](https://rustup.rs), Visual Studio 2022 with the C++ tools,
[CMake](https://cmake.org/download), [Ninja](https://ninja-build.org) and
[Inno Setup 6](https://jrsoftware.org/isdl.php). The right Rust version is picked
automatically. If Chromium is missing, the build downloads it.

```
.\build-installer
```

Or double-click `build-installer.cmd`: its window stays open at the end, so the
result can be read.

The installer is written to `dist\`. The first build compiles everything (about 11
minutes on a 12th generation Core i5) and needs 12 GB of free space. Later builds
only compile what changed.

To put the build files on another disk, write its folder into a file named
`.build-folder`, or use `.\build-installer -BuildFolder D:\aurora-build`.

## From the terminal

Settings can add an `aurora` command.

```
aurora agent "fix the failing test" --follow    give Aurora a task and watch it
aurora --cli                                    chat in the terminal
aurora mcp                                      let another agent send tasks to Aurora
```

## Where things are

| Folder | What is in it |
|---|---|
| `app` | the window that puts the parts together |
| `engine` | chats, model providers, tools, terminal, the `aurora` command |
| `crates` | the parts of the window: transcript, message box, browser, settings and more |
| `assets` | file icons, device frames, the app's picture |
| `installer`, `scripts` | how the installer is made |

`crates/theme` is the only place that names colours, fonts, sizes and motion, and
a test keeps it that way. Run the tests of one part with
`cargo test -p aurora-transcript`.

## Who made it

Aurora Labs, together with AI models that wrote much of the code: Anthropic's
Claude, OpenAI's Astra and Google's Gemini. Settings → About lists them.

It builds on [GPUI](https://www.gpui.rs), [Chromium Embedded Framework](https://bitbucket.org/chromiumembedded/cef),
[ripgrep](https://github.com/BurntSushi/ripgrep) and
[tree-sitter](https://tree-sitter.github.io).

## Licence

Free to use, with the source open to read and change. The terms are in the
[Aurora Agent License](LICENSE); in short:

- **You may** use it at home and at work, change it, and share your version for
  free. What you build with it is yours, and you may sell that.
- **You may not** sell Aurora Agent itself or make it part of a product or a paid
  service, changed or not.

Do you want to make a product from it? Contact
[Aurora Labs](https://github.com/Aurora-LABS-Ai) first, and we can make an
agreement.
