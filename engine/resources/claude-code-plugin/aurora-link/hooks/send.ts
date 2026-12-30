/**
 * Claude → Aurora: sending one task, into a new conversation or continuing
 * one, and hearing straight away what Aurora did with a follow-up.
 */

import type { EngineInterface } from 'claude-code'

import { aurora, taskRecord } from './aurora-cli'
import type { TaskRecord } from './aurora-cli'
import { adoptJoined, listTasks, track } from './tasks'
import { projectName, shortId } from './words'

/** The name Aurora tells its model the message came from. */
const SENDER = 'claude-code'
/** How long a follow-up waits to hear what Aurora did with it: 8 looks, 4 s. */
const RECEIPT_TRIES = 8
const RECEIPT_GAP_MS = 500
/** A task id leads with its time (20261205T045710-38d2dd); a conversation id never does. */
const TASK_ID = /^\d{8}T\d{6}/

/** fan_out's spelling of `aurora agent --delivery`. */
const DELIVERY: Record<string, string> = {
  after_turn: 'after-turn',
  into_turn: 'into-turn',
  fail_if_busy: 'fail-if-busy',
}

/** One entry of fan_out's `tasks`. */
export type Job = {
  project?: string
  prompt?: string
  conversation?: string
  delivery?: string
  model?: string
  mode?: string
}

/** What `send` did: the line for Claude, and Aurora's first word on a follow-up. */
export type Sent = { ok: boolean; line: string; receipt?: Promise<string> }

/** Which conversation a job goes to. */
type Target =
  | { kind: 'new' }
  | { kind: 'latest' }
  | { kind: 'thread'; thread: string; project?: string; task?: string }
  | { kind: 'refused'; why: string }

/** The conversation a job names: none, the latest, a task's, or one by id. */
async function resolveTarget($: EngineInterface, exe: string, job: Job): Promise<Target> {
  const want = (job.conversation ?? '').trim()
  if (!want || want.toLowerCase() === 'new') return { kind: 'new' }
  if (want.toLowerCase() === 'latest') return { kind: 'latest' }
  if (!TASK_ID.test(want)) return { kind: 'thread', thread: want }

  // A task id: its conversation, and the project that conversation lives in.
  const known = (await listTasks($)).find(t => t.id === want)
  if (known?.threadId && known.project) {
    return { kind: 'thread', thread: known.threadId, project: known.project, task: known.id }
  }
  const { record, why } = await taskRecord($, exe, want)
  if (!record) return { kind: 'refused', why }
  if (!record.threadId) {
    return {
      kind: 'refused',
      why: `task ${record.taskId} is ${record.state} and has not opened its conversation yet, so there is nothing to continue. Send the follow-up once it has started.`,
    }
  }
  return {
    kind: 'thread',
    thread: record.threadId,
    project: record.workspacePath ?? undefined,
    task: record.taskId,
  }
}

/** Aurora's first word on a follow-up, from its record; nothing while it has not said. */
function receiptOf(record: TaskRecord): string | undefined {
  if (record.state === 'failed') return `Aurora refused it: ${record.error ?? 'no reason given'}`
  if (record.state === 'stopped') return 'It was stopped before it began.'
  if (record.joinedTask) {
    return `Aurora gave it to the turn already running there (task ${record.joinedTask}), which reads it at its next tool call. This task is over; you are woken when ${record.joinedTask} ends.`
  }
  if (record.state === 'delivered_into_turn') {
    return 'Aurora gave it to the turn already running there. No task follows that turn, so nothing will wake you when it ends.'
  }
  if (record.state === 'waiting_for_turn') {
    return 'That conversation is running a turn, so this starts when the turn ends.'
  }
  if (record.state === 'queued' || record.state === 'starting') return undefined
  return 'It has started.'
}

/**
 * Wait a few seconds for what Aurora did with a follow-up: started it, queued
 * it behind a running turn, gave it to that turn, or refused it. A new
 * conversation needs none of this; a follow-up into a busy one can go four ways.
 */
async function receipt($: EngineInterface, exe: string, id: string, project: string): Promise<string> {
  try {
    for (let look = 0; look < RECEIPT_TRIES; look++) {
      const { record } = await taskRecord($, exe, id)
      const word = record ? receiptOf(record) : undefined
      if (record && word) {
        if (record.joinedTask || record.state === 'delivered_into_turn') {
          await adoptJoined($, { id, project }, record)
        }
        return word
      }
      await $.clock.sleep(RECEIPT_GAP_MS)
    }
  } catch {
    // The wait was cut short; the event stream still reports the task.
  }
  return 'Aurora has not picked it up yet. If that conversation is running a turn, it waits for the turn to end (or joins it, with delivery into_turn).'
}

/** Send one task with the `aurora` command. */
export async function send($: EngineInterface, exe: string, job: Job): Promise<Sent> {
  const refuse = (why: string): Sent => ({
    ok: false,
    line: `${job.project ? `${projectName(job.project)}: ` : ''}NOT sent: ${why}`,
  })
  const prompt = (job.prompt ?? '').trim()
  if (!prompt) return refuse('a task needs a prompt.')

  const deliveryKey = (job.delivery ?? '').trim().toLowerCase().replace(/-/g, '_')
  const delivery = deliveryKey ? DELIVERY[deliveryKey] : undefined
  if (deliveryKey && !delivery) {
    return refuse(`delivery must be after_turn, into_turn or fail_if_busy, not "${job.delivery}".`)
  }
  const mode = (job.mode ?? '').trim().toLowerCase()
  if (mode && mode !== 'agent' && mode !== 'plan') {
    return refuse(`mode must be agent or plan, not "${job.mode}".`)
  }

  const target = await resolveTarget($, exe, job)
  if (target.kind === 'refused') return refuse(target.why)
  // A task's conversation lives in that task's project, whatever the job says.
  const project = (target.kind === 'thread' && target.project) || (job.project ?? '').trim()
  if (!project) {
    return refuse(
      target.kind === 'new'
        ? 'a new conversation needs `project`, the absolute path of the project folder.'
        : '`project` is needed to continue a conversation by id or "latest": conversations are looked up inside their project.',
    )
  }
  const name = projectName(project)

  const argv = ['agent', '-C', project, '--from', SENDER, '--json', '--no-input']
  if (target.kind === 'latest') argv.push('--continue')
  if (target.kind === 'thread') argv.push('--thread', target.thread)
  if (target.kind !== 'new' && delivery) argv.push('--delivery', delivery)
  if (job.model) argv.push('--model', job.model)
  if (mode === 'plan') argv.push('--plan')
  // After a bare `--`, so a prompt that starts with a dash is still the prompt.
  argv.push('--', prompt)

  const ran = await aurora($, exe, argv, 60_000)
  let dispatched: { taskId?: string; threadId?: string | null } | undefined
  for (const s of ran.stdout.split('\n')) {
    try {
      const found = JSON.parse(s.trim()) as { taskId?: string; threadId?: string | null }
      if (found.taskId) dispatched = found
    } catch {
      // not the dispatch line
    }
  }
  if (!dispatched?.taskId) {
    return { ok: false, line: `${name}: NOT sent (exit ${ran.exitCode}): ${ran.text.slice(0, 400)}` }
  }
  const id = dispatched.taskId
  const thread = dispatched.threadId ?? undefined
  await track($, { id, project, prompt, threadId: thread }, true)

  const plan = mode === 'plan' ? ' (plan mode: it changes nothing)' : ''
  if (!thread) {
    return {
      ok: true,
      line:
        target.kind === 'latest'
          ? `${name}: sent as ${id}${plan}. This project had no conversation to continue, so it starts a new one.`
          : `${name}: sent as ${id}${plan}, a new conversation.`,
    }
  }
  const into =
    target.kind === 'thread' && target.task
      ? `the conversation of task ${target.task}`
      : target.kind === 'latest'
        ? `this project's latest conversation (${shortId(thread)})`
        : `conversation ${shortId(thread)}`
  return {
    ok: true,
    line: `${name}: sent as ${id}${plan}, continuing ${into}.`,
    receipt: receipt($, exe, id, project),
  }
}
