# aurora-link

A Claude Code mod that lets Claude Code drive Aurora, the coding agent running on the same PC, and hear back from it.

## What Claude gets

Six tools, each a thin layer over the `aurora` command:

| Tool | What it does |
| --- | --- |
| `fan_out` | Sends tasks to Aurora, which runs them in parallel in its Agent Window. Each task starts a new conversation, or continues one: pass an earlier task's id as `conversation` (Aurora keeps what it read and did there), `"latest"` for the project's most recent conversation, or a conversation id. `delivery` says what happens when that conversation is running a turn; `model` and `mode` (`plan`) are optional. |
| `progress` | Where a task is: state, checklist, last words, changed files, pending question, and the files holding a finished task's whole answer and Canvas documents. With no task it lists the tasks this session follows. |
| `answer` | Answers the question a task is paused on. |
| `stop` | Stops a task. |
| `conversations` | Lists a project's conversations, to continue one this session did not start. |
| `models` | Lists the models Aurora can run, as `provider:model`. |

## What Claude hears

For the whole session the mod runs `aurora events`. Nothing polls.

- A task this session sent ends, fails or asks a question: Claude is started on its own with the result or the question, and with how to continue that conversation.
- A follow-up Aurora handed to a turn that was already running is not reported as an ending; the turn it joined is followed instead.
- Someone else's turn in a conversation this session sent work to (the person typing in Aurora's window, another agent) wakes Claude when it ends, because the work moved on. It never wakes Claude to answer that turn's question.

Also: "Aurora 2 running · 1 asking" in the status line, a desktop notification when a task ends, and `/aurora` for a pane listing this session's tasks.

## Install

From Aurora: Settings → Agent → Claude Code → Install (or Update). Aurora ships this folder and installs it with `claude plugin install aurora-link --marketplace <folder>`. It needs an `aurora` command new enough to have `aurora events`.

## Working on it

`claude plugin validate <this folder>` and `claude plugin test <this folder>` (the tests in `hooks/register.test.ts` fake the `aurora` command). The test file is not shipped: Aurora embeds only the files listed in `src-tauri/src/commands/claude_code_link.rs`. Raise `version` in `.claude-plugin/plugin.json` with every change, or Aurora will not offer the update.
