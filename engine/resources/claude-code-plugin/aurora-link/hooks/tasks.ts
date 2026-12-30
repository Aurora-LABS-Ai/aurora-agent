/**
 * The Aurora tasks this session follows: the ones it sent, and other people's
 * turns in the conversations it sent work to. Kept in `$.state`, so a reload
 * of the mod does not forget them.
 *
 * The only file that touches `$.state`: Claude Code lists what a mod stores by
 * reading its source, and accepts a stored value only in the file that names
 * it. Every other file goes through the functions here.
 */

import { atom, read, update } from 'claude-code'
import type { EngineInterface } from 'claude-code'

import type { AuroraTask } from '../types'
import type { TaskRecord } from './aurora-cli'
import { projectName, shortId } from './words'

const tasks = atom({ plugin: 'aurora-link', key: 'tasks' } as const, [], { shape: 'tasks-1' })
const streamError = atom({ plugin: 'aurora-link', key: 'streamError' } as const, null, {
  shape: 'stream-error-1',
})

/** Every followed task, oldest first. */
export function listTasks($: EngineInterface): Promise<AuroraTask[]> {
  return read($, tasks)
}

/** Why the event stream is down, or null while it runs. */
export function streamTrouble($: EngineInterface): Promise<string | null> {
  return read($, streamError)
}

export async function setStreamTrouble($: EngineInterface, why: string | null): Promise<void> {
  await update($, streamError, () => why)
}

/** Change one followed task's fields, then the status line. */
export async function patchTask($: EngineInterface, id: string, patch: Partial<AuroraTask>): Promise<void> {
  await update($, tasks, list => list.map(t => (t.id === id ? { ...t, ...patch } : t)))
  await refreshStatus($)
}

/** The status line from the task list: nothing when none is open. */
async function refreshStatus($: EngineInterface): Promise<void> {
  const list = await read($, tasks)
  const open = list.filter(t => !t.isFinal)
  const asking = open.filter(t => t.state === 'waiting_for_answer').length
  const running = open.length - asking
  $.ui.status(
    open.length === 0 ? undefined : `Aurora ${running} running${asking ? ` · ${asking} asking` : ''}`,
  )
}

/**
 * Follow a task, so its events wake Claude. `mine`: this session sent it. A
 * task the event stream reported first (as someone else's turn) becomes this
 * session's when its send returns; one already followed is never relabelled
 * as someone else's.
 */
export async function track(
  $: EngineInterface,
  entry: { id: string; project: string; prompt: string; threadId?: string },
  mine: boolean,
): Promise<void> {
  // A sent prompt is cut to its first words; a label the mod wrote is kept whole.
  const prompt = mine ? entry.prompt.replace(/\s+/g, ' ').slice(0, 60) : entry.prompt
  await update($, tasks, list => {
    const known = list.find(t => t.id === entry.id)
    if (!known) {
      const added: AuroraTask = {
        id: entry.id,
        project: entry.project,
        prompt,
        state: 'queued',
        isFinal: false,
        sentAt: Date.now(),
        ...(entry.threadId ? { threadId: entry.threadId } : {}),
        ...(mine ? {} : { isOther: true }),
      }
      return [...list, added].slice(-100)
    }
    if (!mine) return list
    return list.map(t => {
      if (t.id !== entry.id) return t
      const { isOther: _wasOther, ...rest } = t
      return {
        ...rest,
        project: entry.project || t.project,
        prompt,
        ...(t.threadId || !entry.threadId ? {} : { threadId: entry.threadId }),
      }
    })
  })
  await refreshStatus($)
}

/**
 * A follow-up Aurora gave to a turn that was already running is over as a
 * task; the work goes on in that turn. Follow that turn instead.
 */
export async function adoptJoined(
  $: EngineInterface,
  followUp: { id: string; project: string },
  record: TaskRecord,
): Promise<void> {
  const joined = record.joinedTask ?? ''
  await patchTask($, followUp.id, { joined })
  if (!joined) return
  await track(
    $,
    {
      id: joined,
      project: followUp.project,
      prompt: `the running turn that took follow-up ${followUp.id}`,
      threadId: record.threadId ?? undefined,
    },
    false,
  )
}

/** The tasks this session follows, newest first, for the `progress` tool. */
export async function followedTasks($: EngineInterface): Promise<string> {
  const list = await read($, tasks)
  const err = await read($, streamError)
  if (list.length === 0) {
    return `This session follows no Aurora tasks yet.${err ? `\nWarning: ${err}.` : ''}`
  }
  const rows = [...list].reverse().map(t => {
    const conversation = t.threadId ? `  conversation ${shortId(t.threadId)}` : ''
    const joined = t.joined ? `  joined ${t.joined}` : ''
    const other = t.isOther ? '  (not sent by this session)' : ''
    return `${t.id}  ${t.state}  ${projectName(t.project)}  ${t.prompt}${conversation}${joined}${other}`
  })
  return `Aurora tasks this session follows, newest first:\n${rows.join('\n')}\n\nPass one as \`task\` for its full record, or to fan_out as \`conversation\` to give it more work.${
    err ? `\nWarning: ${err}.` : ''
  }`
}
