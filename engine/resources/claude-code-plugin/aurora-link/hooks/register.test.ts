/**
 * `claude plugin test <this mod's folder>`.
 *
 * The `aurora` command is faked beneath the mod: what the mod runs is
 * recorded, and `aurora events` is a feed the test writes lines into. Not
 * shipped: Aurora embeds only the files `commands/claude_code_link.rs` lists.
 */

import { expect, mock, test } from 'claude-code/testing'
import type { On } from 'claude-code'

const FAN_OUT = 'mcp__aurora-link__fan_out'
const FIRST = '20261205T045710-38d2dd'
const PROJECT = 'E:\\work\\shop'

type Record = { [key: string]: unknown }

/** Everything beneath the mod: the `aurora` command, the prompt, the clock. */
function world(on: On, records: { [task: string]: Record } = {}) {
  const runs: string[][] = []
  const woken: string[] = []
  const waiting: string[] = []
  let pull: (() => void) | undefined
  let closed = false
  let sent = 0

  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.register', (_, e) => ({ value: { tool: `mcp__aurora-link__${e.name}` } }))
  on('command.register', (_, e) => ({ value: { command: e.name } }))
  on('ui.status', () => ({ value: undefined }))
  on('ui.notify', () => ({ value: { isSent: true as const, channel: 'client' as const } }))
  on('prompt.submit', (_, e) => {
    woken.push(e.text)
    return { text: e.text }
  })
  on('process.spawn', async function* () {
    for (;;) {
      while (waiting.length > 0) yield { stream: 'stdout' as const, text: waiting.shift() as string }
      if (closed) return { value: { code: 0, signal: null } }
      await new Promise<void>(resolve => {
        pull = resolve
      })
    }
  })
  on('process.run', (_, e) => {
    const argv = e.argv.slice(1)
    runs.push(argv)
    const answer = (exitCode: number, stdout: string, stderr = '') => ({
      value: { exitCode, stdout, stderr, isStdoutTruncated: false, isStderrTruncated: false },
    })
    if (argv[0] === 'agent') {
      sent += 1
      const at = argv.indexOf('--thread')
      const threadId = at >= 0 ? argv[at + 1] : argv.includes('--continue') ? 'th-latest' : null
      return answer(0, `${JSON.stringify({ type: 'dispatched', taskId: `20261206T00000${sent}-aaaaaa`, threadId })}\n`)
    }
    if (argv[0] === 'progress' && argv.includes('--json')) {
      const record = records[argv[argv.length - 1] as string]
      return record ? answer(0, JSON.stringify(record)) : answer(2, '', 'no task matches')
    }
    return answer(0, 'ok')
  })

  return {
    runs,
    woken,
    clock: mock.clock(on),
    /** The `aurora agent` runs, in order. */
    agentRuns: () => runs.filter(argv => argv[0] === 'agent'),
    /** One line of `aurora events`. */
    event(line: Record) {
      waiting.push(`${JSON.stringify(line)}\n`)
      pull?.()
    },
    /** `aurora events` exits: nothing is left reading when the test ends. */
    close() {
      closed = true
      pull?.()
    },
  }
}

const START = { cwd: '/', surface: 'terminal', isInteractive: true } as const

test('a task with no conversation starts a new one, the prompt after a bare --', async ($, on) => {
  const w = world(on)
  await $.session.start(START)

  const ran = await $.tool.run({
    tool: FAN_OUT,
    tasks: [{ project: PROJECT, prompt: '--fix the cart total' }],
  } as never)

  const argv = w.agentRuns()[0] as string[]
  expect(argv).toEqual([
    'agent', '-C', PROJECT, '--from', 'claude-code', '--json', '--no-input', '--', '--fix the cart total',
  ])
  expect(String(ran.result)).toContain('a new conversation')
})

test('a task id as the conversation continues that task, in its own project', async ($, on) => {
  const w = world(on, {
    [FIRST]: { taskId: FIRST, state: 'done', threadId: 'th-1', workspacePath: PROJECT },
    '20261206T000001-aaaaaa': { taskId: '20261206T000001-aaaaaa', state: 'running', threadId: 'th-1' },
  })
  await $.session.start(START)

  const ran = await $.tool.run({
    tool: FAN_OUT,
    tasks: [{ prompt: 'the total is still wrong for two items', conversation: FIRST }],
  } as never)

  const argv = w.agentRuns()[0] as string[]
  expect(argv.slice(0, 3)).toEqual(['agent', '-C', PROJECT])
  expect(argv.slice(argv.indexOf('--thread'), argv.indexOf('--thread') + 2)).toEqual(['--thread', 'th-1'])
  expect(argv).not.toContain('--continue')
  expect(String(ran.result)).toContain(`continuing the conversation of task ${FIRST}. It has started.`)
})

test('"latest" continues the project\'s newest conversation, with the delivery asked for', async ($, on) => {
  const w = world(on, {
    '20261206T000001-aaaaaa': {
      taskId: '20261206T000001-aaaaaa',
      state: 'delivered_into_turn',
      threadId: 'th-latest',
      joinedTask: FIRST,
    },
  })
  await $.session.start(START)

  const ran = await $.tool.run({
    tool: FAN_OUT,
    tasks: [{ project: PROJECT, prompt: 'also update the docs', conversation: 'latest', delivery: 'into_turn' }],
  } as never)

  const argv = w.agentRuns()[0] as string[]
  expect(argv).toContain('--continue')
  expect(argv.slice(argv.indexOf('--delivery'), argv.indexOf('--delivery') + 2)).toEqual(['--delivery', 'into-turn'])
  expect(String(ran.result)).toContain(`you are woken when ${FIRST} ends`)
})

test('a task that has not opened its conversation cannot be continued, and nothing is sent', async ($, on) => {
  const w = world(on, { [FIRST]: { taskId: FIRST, state: 'queued', threadId: null, workspacePath: PROJECT } })
  await $.session.start(START)

  const ran = await $.tool.run({
    tool: FAN_OUT,
    tasks: [{ prompt: 'carry on', conversation: FIRST }, { prompt: 'no project and no conversation' }],
  } as never)

  expect(w.agentRuns()).toEqual([])
  expect(String(ran.result)).toContain('has not opened its conversation yet')
  expect(String(ran.result)).toContain('a new conversation needs `project`')
  expect(String(ran.result)).not.toContain('You are woken')
})

test('a follow-up Aurora has not answered for says so after four seconds', async ($, on) => {
  const w = world(on, {
    '20261206T000001-aaaaaa': { taskId: '20261206T000001-aaaaaa', state: 'starting', threadId: 'th-9' },
  })
  await $.session.start(START)

  const call = $.tool.run({
    tool: FAN_OUT,
    tasks: [{ project: PROJECT, prompt: 'carry on', conversation: 'th-9' }],
  } as never)
  for (let look = 0; look < 8; look++) await w.clock.advance(500)

  expect(String((await call).result)).toContain('has not picked it up yet')
})

test('an ended task wakes Claude with how to continue it; a hand-over into a turn does not', async ($, on) => {
  const w = world(on, {
    '20261206T000002-aaaaaa': {
      taskId: '20261206T000002-aaaaaa',
      state: 'delivered_into_turn',
      threadId: 'th-new',
      joinedTask: '20261206T000001-aaaaaa',
    },
  })
  await $.session.start(START)
  await $.tool.run({ tool: FAN_OUT, tasks: [{ project: PROJECT, prompt: 'fix the cart total' }] } as never)
  const id = '20261206T000001-aaaaaa'

  w.event({ event: 'changed', taskId: id, state: 'running', isFinal: false, threadId: 'th-new' })
  await w.clock.settle()
  expect(w.woken).toEqual([])

  // The follow-up names the task; the mod learned its conversation from the stream.
  await $.tool.run({
    tool: FAN_OUT,
    tasks: [{ prompt: 'and the tax line', conversation: id, delivery: 'into_turn' }],
  } as never)
  expect((w.agentRuns()[1] as string[]).join(' ')).toContain('--thread th-new --delivery into-turn')
  w.event({
    event: 'changed',
    taskId: '20261206T000002-aaaaaa',
    state: 'delivered_into_turn',
    isFinal: true,
    threadId: 'th-new',
  })
  await w.clock.settle()
  expect(w.woken).toEqual([])

  w.event({
    event: 'changed',
    taskId: id,
    state: 'done',
    isFinal: true,
    threadId: 'th-new',
    elapsedMs: 65_000,
    result: 'Fixed.',
    changedFiles: 2,
  })
  await w.clock.settle()
  expect(w.woken.length).toBe(1)
  expect(w.woken[0]).toContain('ended: done after 1m 5s, 2 files changed')
  expect(w.woken[0]).toContain(`call fan_out with conversation "${id}"`)
  w.close()
})

test('a long answer wakes Claude with a labelled preview, its file, and the Canvas documents', async ($, on) => {
  // Field report 2026-12-14: a 68,225-character audit was read as whole from a cut copy.
  const w = world(on)
  await $.session.start(START)
  await $.tool.run({ tool: FAN_OUT, tasks: [{ project: PROJECT, prompt: 'audit the permissions' }] } as never)
  const id = '20261206T000001-aaaaaa'
  const answer = 'x'.repeat(4000)
  w.event({
    event: 'changed',
    taskId: id,
    state: 'done',
    isFinal: true,
    threadId: 'th-new',
    result: answer,
    resultTruncated: true,
    resultChars: 68225,
    answerFile: 'C:\\tasks\\t.files\\answer.md',
    canvas: [
      {
        id: 'gp-staff-permissions',
        title: 'Staff permissions audit',
        kind: 'markdown',
        version: 'v1',
        chars: 20158,
        file: 'C:\\tasks\\t.files\\canvas-gp-staff-permissions.md',
      },
    ],
  })
  await w.clock.settle()
  expect(w.woken.length).toBe(1)
  const text = w.woken[0]
  expect(text).toContain('Its final answer is 68225 characters. PREVIEW ONLY, the first 3000')
  expect(text).toContain('Read the whole answer from C:\\tasks\\t.files\\answer.md')
  expect(text).toContain('gp-staff-permissions "Staff permissions audit" (markdown v1, 20158 characters): C:\\tasks\\t.files\\canvas-gp-staff-permissions.md')
  expect(text).not.toContain('x'.repeat(3001))
  w.close()
})

test("someone else's turn in a followed conversation wakes Claude when it ends, never when it asks", async ($, on) => {
  const w = world(on)
  await $.session.start(START)
  await $.tool.run({ tool: FAN_OUT, tasks: [{ project: PROJECT, prompt: 'fix the cart total' }] } as never)
  const mine = '20261206T000001-aaaaaa'
  w.event({ event: 'changed', taskId: mine, state: 'done', isFinal: true, threadId: 'th-new', result: 'Fixed.' })
  await w.clock.settle()
  expect(w.woken.length).toBe(1)

  const theirs = '20261206T010000-bbbbbb'
  w.event({ event: 'new', taskId: theirs, state: 'running', isFinal: false, threadId: 'th-new', workspacePath: PROJECT })
  w.event({
    event: 'changed',
    taskId: theirs,
    state: 'waiting_for_answer',
    isFinal: false,
    threadId: 'th-new',
    question: { toolUseId: 'q1' },
  })
  // A turn in a conversation this session never sent work to is not its business.
  w.event({ event: 'new', taskId: '20261206T020000-cccccc', state: 'done', isFinal: true, threadId: 'th-other' })
  await w.clock.settle()
  expect(w.woken.length).toBe(1)

  w.event({ event: 'changed', taskId: theirs, state: 'done', isFinal: true, threadId: 'th-new', result: 'Reverted it.' })
  await w.clock.settle()
  expect(w.woken.length).toBe(2)
  expect(w.woken[1]).toContain('not sent by this session')
  expect(w.woken[1]).toContain(`in the conversation of task ${mine}`)
  w.close()
})
