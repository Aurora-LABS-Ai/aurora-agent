/**
 * Running the `aurora` command. Everything the mod does to Aurora goes through
 * here, so it works with no MCP server configured and reaches the same tasks
 * a person's terminal does.
 */

import type { EngineInterface } from 'claude-code'

export type Ran = { ok: boolean; exitCode: number; stdout: string; text: string }

/** `aurora progress <task> --json` (`cli_delegate/ops/progress.rs`), the part read here. */
export type TaskRecord = {
  taskId: string
  state: string
  threadId?: string | null
  workspacePath?: string | null
  joinedTask?: string | null
  error?: string | null
}

/** Run the `aurora` command. Never throws: a failure to start is an answer too. */
export async function aurora(
  $: EngineInterface,
  exe: string,
  args: string[],
  timeoutMs = 30_000,
): Promise<Ran> {
  try {
    const ran = await $.process.run([exe, ...args], { timeoutMs })
    const text = [ran.stdout, ran.stderr]
      .map(s => s.trim())
      .filter(Boolean)
      .join('\n')
    return { ok: ran.exitCode === 0, exitCode: ran.exitCode, stdout: ran.stdout, text }
  } catch (err) {
    return {
      ok: false,
      exitCode: -1,
      stdout: '',
      text: `The aurora command (${exe}) could not run: ${String(err)}`,
    }
  }
}

/** What a tool hands back from a command: its output, or why it failed. */
export function said(ran: Ran, empty: string): string {
  if (ran.ok) return ran.text || empty
  return `aurora failed (exit ${ran.exitCode}): ${ran.text || 'it printed nothing'}`
}

/** A task's record, by id or unique prefix. */
export async function taskRecord(
  $: EngineInterface,
  exe: string,
  id: string,
): Promise<{ record?: TaskRecord; why: string }> {
  const ran = await aurora($, exe, ['progress', '--json', '--color', 'never', '--', id])
  if (!ran.ok) return { why: ran.text.slice(0, 300) || `aurora progress failed (exit ${ran.exitCode})` }
  try {
    return { record: JSON.parse(ran.stdout) as TaskRecord, why: '' }
  } catch {
    return { why: 'aurora progress did not answer in JSON' }
  }
}
