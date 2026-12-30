/** One Aurora task this session follows, as the mod last heard of it. */
export type AuroraTask = {
  id: string
  /** The project folder it runs in. */
  project: string
  /** The first words of the prompt, or what the turn is when this session did not send it. */
  prompt: string
  /** Aurora's state word: queued, running, waiting_for_answer, done, failed… */
  state: string
  isFinal: boolean
  /** When it was sent, epoch ms. */
  sentAt: number
  /** The conversation it runs in, once Aurora has said. A follow-up names it. */
  threadId?: string
  /**
   * For a follow-up Aurora gave to a turn that was already running: that
   * turn's task id, or '' when no task follows that turn.
   */
  joined?: string
  /**
   * This session did not send it: someone else's turn in a conversation this
   * session sent work to. It wakes Claude when it ends, never when it asks.
   */
  isOther?: boolean
  /** The question Claude was last woken for, so a restart does not ask twice. */
  asked?: string
}

declare module 'claude-code' {
  interface PluginState {
    'aurora-link': {
      tasks: Shaped<AuroraTask[]>
      /** Why the event stream is down, or null while it runs. */
      streamError: Shaped<string | null>
    }
  }
}
