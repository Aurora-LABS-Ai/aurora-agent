/**
 * aurora-link: Claude Code drives Aurora, and hears back.
 *
 * Claude → Aurora, six tools over the `aurora` command (`tools.ts`):
 *   fan_out        send tasks, each into a new conversation or continuing one
 *                  (an earlier task's, the project's latest, or one by id)
 *   progress       where a task is, or the list of tasks this session follows
 *   answer         answer the question a task is paused on
 *   stop           stop a task
 *   conversations  a project's conversations, to continue one
 *   models         the models Aurora can run
 * A dispatch made through Aurora's own MCP tool is followed too.
 *
 * Aurora → Claude (`events.ts`): for the session's life the mod runs
 * `aurora events`. When a task this session sent ends or asks a question, the
 * mod starts a turn ("Aurora task … ended …"), so nothing has to be polled and
 * nobody has to type "check Aurora". A turn someone else starts in a
 * conversation this session sent work to (the person typing in Aurora's
 * window, another agent) is followed as well, and wakes Claude when it ends:
 * the work moved on, and Claude should not build on the old result.
 *
 * Also: a status line ("Aurora 2 running · 1 asking"), a desktop notification
 * when one ends, and `/aurora`, a pane listing this session's tasks.
 *
 * Shipped inside Aurora (`src-tauri/resources/claude-code-plugin/`) and
 * installed from Settings → Agent → Claude Code. Every file here is embedded
 * by name in `commands/claude_code_link.rs`: a new file must be added there.
 */

import type { Register } from 'claude-code'

import { aurora, said } from './aurora-cli'
import { runStream } from './events'
import { send } from './send'
import type { Job, Sent } from './send'
import { followedTasks, listTasks, streamTrouble, track } from './tasks'
import { TOOLS } from './tools'
import { cut, projectName } from './words'

const PANE = 'aurora-tasks'

/**
 * What Claude reads when one of these tools threw. Nothing beneath the mod
 * answers for its own tools, so without this the call would end with no word.
 */
function failure(next: { error?: { message?: string } }): string {
  const why = next.error?.message ? ` (${next.error.message})` : ''
  return `aurora-link failed inside this tool${why}. Whether Aurora acted is not known: look with the progress tool before sending anything again.`
}

/** `aurora threads --json` as lines Claude can pick an id from. */
function conversationLines(stdout: string, all: boolean): string | undefined {
  type Row = {
    id?: string
    title?: string
    messageCount?: number
    workspaceRoot?: string
    model?: string | null
    updatedAt?: string
  }
  let rows: Row[]
  try {
    rows = JSON.parse(stdout) as Row[]
  } catch {
    return undefined
  }
  if (!Array.isArray(rows)) return undefined
  if (rows.length === 0) return 'No conversations there yet.'
  const lines = rows.map(r => {
    const when = (r.updatedAt ?? '').slice(0, 16).replace('T', ' ')
    const where = all && r.workspaceRoot ? `  ${r.workspaceRoot}` : ''
    return `${r.id}  ${when}  ${r.messageCount ?? 0} messages  ${r.model ?? 'no model'}  ${
      r.title || '(untitled)'
    }${where}`
  })
  return `${lines.join('\n')}\n\nTimes are UTC. To continue one, pass its id to fan_out as \`conversation\`, with its project.`
}

export const register: Register = (on, options) => {
  // aurora.exe's full path, set by Aurora at install. A `.cmd` shim on PATH
  // does not start without a shell on Windows, so the bare name is the fallback.
  const exe = String((options as { auroraPath?: unknown }).auroraPath || 'aurora')

  on('session.start', async ($, e, next) => {
    const started = await next(e)
    await $.tool.register({ name: 'fan_out', ...TOOLS.fan_out })
    await $.tool.register({ name: 'progress', ...TOOLS.progress })
    await $.tool.register({ name: 'answer', ...TOOLS.answer })
    await $.tool.register({ name: 'stop', ...TOOLS.stop })
    await $.tool.register({ name: 'conversations', ...TOOLS.conversations })
    await $.tool.register({ name: 'models', ...TOOLS.models })
    await $.command.register({ name: 'aurora', description: 'Show the Aurora tasks this session sent' })
    // Runs until the mod unloads; its calls reject then, which ends the loop.
    void runStream($, exe).catch(() => undefined)
    return started
  })

  on('tool.run', { tool: 'mcp__aurora-link__fan_out' }, async ($, e) => {
    const jobs = (e as unknown as { tasks?: Job[] }).tasks ?? []
    if (jobs.length === 0) return { result: 'Nothing sent: `tasks` is empty.' }
    // One after another: two follow-ups into one conversation arrive in order.
    const sent: Sent[] = []
    for (const job of jobs) sent.push(await send($, exe, job))
    const lines = await Promise.all(
      sent.map(async s => (s.receipt ? `${s.line} ${await s.receipt}` : s.line)),
    )
    const err = await streamTrouble($)
    const any = sent.some(s => s.ok)
    return {
      result:
        lines.join('\n') +
        (any ? '\n\nYou are woken as each one ends or asks something; do not poll.' : '') +
        (any && err ? `\nWarning: the Aurora event stream is down (${err}), so the wake-up may not come.` : ''),
    }
  }).catch(($, e, next) => ({ result: failure(next) }))

  on('tool.run', { tool: 'mcp__aurora-link__progress' }, async ($, e) => {
    const input = e as unknown as { task?: string; changes?: boolean }
    const task = (input.task ?? '').trim()
    if (!task) return { result: await followedTasks($) }
    const argv = ['progress', '--color', 'never']
    if (input.changes) argv.push('--changes')
    argv.push('--', task)
    return { result: said(await aurora($, exe, argv), 'Aurora printed nothing for that task.') }
  }).catch(($, e, next) => ({ result: failure(next) }))

  on('tool.run', { tool: 'mcp__aurora-link__answer' }, async ($, e) => {
    const input = e as unknown as {
      task?: string
      choices?: string[]
      text?: string
      question?: string
      skip?: boolean
    }
    const task = (input.task ?? '').trim()
    if (!task) return { result: 'Not answered: `task` is needed.' }
    const choices = (input.choices ?? []).map(c => String(c).trim()).filter(Boolean)
    const text = (input.text ?? '').trim()
    const argv = ['answer', '--color', 'never']
    if (input.skip) {
      if (choices.length > 0 || text || input.question) {
        return { result: 'Not answered: `skip` goes alone, without choices, text or question.' }
      }
      argv.push('--skip')
    } else {
      if (choices.length === 0 && !text) {
        return { result: 'Not answered: give `choices`, `text`, or `skip`.' }
      }
      if (input.question) argv.push('--question', input.question)
      if (text) argv.push('--text', text)
    }
    argv.push('--', task, ...choices)
    return { result: said(await aurora($, exe, argv), 'Answered.') }
  }).catch(($, e, next) => ({ result: failure(next) }))

  on('tool.run', { tool: 'mcp__aurora-link__stop' }, async ($, e) => {
    const task = ((e as unknown as { task?: string }).task ?? '').trim()
    if (!task) return { result: 'Nothing stopped: `task` is needed.' }
    return { result: said(await aurora($, exe, ['cancel', '--color', 'never', '--', task]), 'Stopped.') }
  }).catch(($, e, next) => ({ result: failure(next) }))

  on('tool.run', { tool: 'mcp__aurora-link__conversations' }, async ($, e) => {
    const input = e as unknown as { project?: string; all?: boolean; limit?: number }
    const limit = Math.min(Math.max(Math.round(Number(input.limit) || 20), 1), 100)
    const argv = ['threads', '--json', '-n', String(limit)]
    if (input.all) argv.push('--all')
    else if (input.project) argv.push('-C', input.project)
    const ran = await aurora($, exe, argv)
    if (!ran.ok) return { result: said(ran, '') }
    return {
      result: cut(
        conversationLines(ran.stdout, !!input.all) ?? ran.text,
        'Pass a smaller `limit`, or a `project`.',
      ),
    }
  }).catch(($, e, next) => ({ result: failure(next) }))

  on('tool.run', { tool: 'mcp__aurora-link__models' }, async ($, e) => {
    const input = e as unknown as { query?: string; provider?: string }
    const argv = ['models', '--color', 'never']
    if (input.provider) argv.push('--provider', input.provider)
    if (input.query) argv.push('--', input.query)
    // A name with no exact match exits non-zero and lists the near ones: that
    // list is the answer, not a failure.
    const ran = await aurora($, exe, argv)
    return {
      result: cut(
        ran.text || (ran.ok ? 'Aurora has no models configured.' : `aurora failed (exit ${ran.exitCode}).`),
        'Pass `query` or `provider` to narrow it.',
      ),
    }
  }).catch(($, e, next) => ({ result: failure(next) }))

  // A dispatch through Aurora's own MCP tool is watched too.
  on('tool.call', { tool: 'mcp__aurora__aurora_agent_dispatch' }, async ($, e, next) => {
    const ran = await next(e)
    if (ran.deny === undefined) {
      const text = JSON.stringify(ran.result ?? '')
      const id = text.match(/taskId\\?"\s*:\s*\\?"([A-Za-z0-9_-]+)/)?.[1]
      const input = e as unknown as { prompt?: string; workspacePath?: string; path?: string }
      if (id) {
        await track($, { id, project: input.workspacePath ?? input.path ?? '', prompt: input.prompt ?? '' }, true)
      }
    }
    return ran
  }).catch(($, e, next) => next(e)) // tracking failed: the dispatch still goes through

  on('command.run', { command: 'aurora' }, async $ => {
    await $.ui.open({ id: PANE, title: 'Aurora tasks' })
    return { text: 'Aurora tasks pane opened.' }
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const { Box, Text } = $.ui.resolve(e)
    const list = await listTasks($)
    const err = await streamTrouble($)
    return (
      <Box flexDirection="column">
        {err && <Text color="yellow">{err}</Text>}
        {list.length === 0 && <Text dimColor>No Aurora tasks sent from this session yet.</Text>}
        {[...list].reverse().map(t => (
          <Text dimColor={t.isFinal}>
            {t.state.padEnd(18)} {projectName(t.project).padEnd(20)} {t.prompt}
          </Text>
        ))}
      </Box>
    )
  })
}
