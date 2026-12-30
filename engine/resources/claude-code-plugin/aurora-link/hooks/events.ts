/**
 * Aurora → Claude. For the session's life the mod runs `aurora events`, one
 * JSON line per task change, and starts a Claude turn when a followed task
 * ends or asks a question. Nothing polls.
 */

import type { EngineInterface } from 'claude-code'

import type { AuroraTask } from '../types'
import { taskRecord } from './aurora-cli'
import { adoptJoined, listTasks, patchTask, setStreamTrouble, track } from './tasks'
import { duration, projectName } from './words'

const RESTART_MS = 10_000
const RESULT_CHARS = 3000

/** One line of `aurora events` (`cli_delegate/ops/events.rs` in Aurora). */
type EventLine = {
  event: 'ready' | 'existing' | 'new' | 'changed'
  taskId?: string
  state?: string
  isFinal?: boolean
  workspacePath?: string
  threadId?: string
  sender?: string
  elapsedMs?: number
  question?: { toolUseId?: string } & Record<string, unknown>
  result?: string | null
  resultTruncated?: boolean
  /** Characters in the whole final answer. */
  resultChars?: number
  /** The file holding the whole final answer, written when the task ended. */
  answerFile?: string
  /** Canvas documents the task presented, each written to a file. */
  canvas?: CanvasDoc[]
  /** Why an answer or Canvas file is missing. */
  deliverablesError?: string
  error?: string | null
  changedFiles?: number
}

type CanvasDoc = { id: string; title: string; kind: string; version: string; chars: number; file?: string }

/**
 * The final answer as Claude reads it on waking. A long one is a labelled
 * preview naming the file with all of it: Claude reads that file with its own
 * tools, in whatever pieces it needs (field report 2026-12-14, where a cut
 * answer was summarised as if it were whole).
 */
function answerText(line: EventLine): string {
  const result = line.result ?? ''
  if (!result) return 'It gave no final answer.'
  const total = line.resultChars ?? result.length
  if (total <= RESULT_CHARS && !line.resultTruncated) return `Its final answer:\n${result}`
  const preview = result.slice(0, RESULT_CHARS)
  const where = line.answerFile
    ? `Read the whole answer from ${line.answerFile} before summarising it or acting on it.`
    : `No file holds the rest${line.deliverablesError ? ` (${line.deliverablesError})` : ''}.`
  return `Its final answer is ${total} characters. PREVIEW ONLY, the first ${preview.length}:\n${preview}\n[Preview ends. ${where}]`
}

/** The Canvas documents a task presented, each with the file that holds it. */
function canvasText(line: EventLine): string {
  const docs = line.canvas ?? []
  if (docs.length === 0) return ''
  const rows = docs.map(
    d => `- ${d.id} "${d.title}" (${d.kind} ${d.version}, ${d.chars} characters)${d.file ? `: ${d.file}` : ''}`,
  )
  return `\n\nIt also presented ${docs.length === 1 ? 'a Canvas document' : `${docs.length} Canvas documents`}, which its answer may point to and which are often the real deliverable:\n${rows.join('\n')}`
}

/** What Claude reads when a task ends or asks: plain, with the next step. */
function wakeText(task: AuroraTask, line: EventLine): string {
  const where = task.isOther
    ? `Aurora task ${task.id} in ${projectName(task.project)} (${task.prompt}; not sent by this session)`
    : `Aurora task ${task.id} in ${projectName(task.project)} ("${task.prompt}")`
  if (line.state === 'waiting_for_answer') {
    return `${where} is asking a question and is paused until it is answered:\n${JSON.stringify(
      line.question ?? {},
      null,
      2,
    )}\n\nAnswer with the answer tool (task "${task.id}"), or ask the person if it is theirs to decide.`
  }
  const files = line.changedFiles ? `, ${line.changedFiles} files changed` : ''
  const paused = line.state === 'waiting_for_user'
  const head = paused
    ? `${where} stopped part-way after ${duration(line.elapsedMs)} with its checklist still open${files}.`
    : `${where} ended: ${line.state} after ${duration(line.elapsedMs)}${files}.`
  const body = (line.error ? `Error: ${line.error}` : answerText(line)) + canvasText(line)
  const more = paused
    ? `To have it carry on, call fan_out with conversation "${task.id}" and say what to do next.`
    : `To give that conversation more work (a correction, the next part), call fan_out with conversation "${task.id}": Aurora still has everything it read and did there.`
  return `${head}\n${body}\n\nThe progress tool with task "${task.id}" shows its checklist and these files again (changes: true lists the files it changed). Check the work before building on it.\n${more}`
}

/**
 * A line about a task nobody here follows. A turn in a conversation this
 * session sent work to is news all the same: the person typed there, or
 * another agent sent to it. Follow it; anything else is not this session's.
 */
async function followIfOurs($: EngineInterface, line: EventLine, id: string): Promise<void> {
  const list = await listTasks($)
  if (list.some(t => t.id === id)) return
  const ours = line.threadId ? list.find(t => t.threadId === line.threadId) : undefined
  if (!ours) return
  await track(
    $,
    {
      id,
      project: line.workspacePath ?? ours.project,
      prompt: `a turn in the conversation of task ${ours.id}, ${
        line.sender ? `sent by ${line.sender}` : "started at Aurora's window or a terminal"
      }`,
      threadId: line.threadId,
    },
    false,
  )
}

/** One event line: update the task, and wake Claude when it ended or asks. */
async function onLine($: EngineInterface, exe: string, raw: string): Promise<void> {
  let line: EventLine
  try {
    line = JSON.parse(raw) as EventLine
  } catch {
    return
  }
  const state = line.state
  if (!line.taskId || !state) return
  await followIfOurs($, line, line.taskId)
  const task = (await listTasks($)).find(t => t.id === line.taskId)
  if (!task) return

  const was = task.state
  const ask = state === 'waiting_for_answer' ? (line.question?.toolUseId ?? 'question') : undefined
  const fresh = {
    state,
    isFinal: !!line.isFinal,
    ...(line.threadId ? { threadId: line.threadId } : {}),
    ...(ask ? { asked: ask } : {}),
  }
  await patchTask($, task.id, fresh)

  if (state === 'delivered_into_turn') {
    // Not an ending worth a turn: fan_out already said where it went.
    if (task.joined === undefined) {
      const { record } = await taskRecord($, exe, task.id)
      if (record) await adoptJoined($, task, record)
    }
    return
  }

  // Someone else's turn asks the person who started it, not Claude. A question
  // already woken for is not asked again when the stream restarts.
  const asks = ask !== undefined && !task.isOther && task.asked !== ask
  const ended = !!line.isFinal && was !== state
  if (!asks && !ended) return

  void $.ui.notify(
    asks
      ? `${projectName(task.project)}: Aurora is asking a question`
      : `${projectName(task.project)}: Aurora ${state}`,
    { title: 'Aurora' },
  )
  // Starts a turn when Claude is idle; joins the running one otherwise.
  await $.prompt.submit({ text: wakeText({ ...task, ...fresh }, line), wait: false })
}

/** `aurora events` for the session's life, restarted when it stops. */
export async function runStream($: EngineInterface, exe: string): Promise<void> {
  for (;;) {
    let buffer = ''
    try {
      const child = $.process.spawn({ argv: [exe, 'events', '--snapshot'] })
      await setStreamTrouble($, null)
      for await (const piece of child) {
        if (piece.stream !== 'stdout') continue
        buffer += piece.text
        let end = buffer.indexOf('\n')
        while (end >= 0) {
          const raw = buffer.slice(0, end).trim()
          buffer = buffer.slice(end + 1)
          end = buffer.indexOf('\n')
          if (raw) await onLine($, exe, raw)
        }
      }
      await setStreamTrouble($, 'aurora events stopped; restarting')
    } catch (err) {
      await setStreamTrouble($, `aurora events could not run: ${String(err)}`)
    }
    await $.clock.sleep(RESTART_MS)
  }
}
