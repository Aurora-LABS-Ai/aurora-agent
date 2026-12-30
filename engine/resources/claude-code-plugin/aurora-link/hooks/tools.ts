/**
 * The six tools Claude gets, as Claude reads them: names, descriptions and
 * inputs. What each one does is in `register.tsx`.
 */

import type { ToolSpec } from 'claude-code'

const TASK = { type: 'string', description: 'Task id, or any unique prefix of one.' }

/** Each tool but its name, which `register.tsx` spells where it registers it. */
export const TOOLS = {
  fan_out: {
    description:
      "Send work to Aurora, the coding agent on this PC. Each task runs in Aurora's Agent Window, in parallel with the others, on Aurora's own models and tools. " +
      "Use it instead of sub-agents when work spans several projects or should run on Aurora's models.\n\n" +
      'A task starts a new conversation unless `conversation` names one to continue. To give more work to something Aurora already did ' +
      '(a correction, the next part, "carry on"), pass the earlier task\'s id as `conversation`: Aurora still has everything it read and did there, ' +
      'so the prompt only needs what is new. Do not start a new task for a follow-up. ' +
      "A new conversation's prompt must stand alone: Aurora sees nothing of this conversation.\n\n" +
      "Returns at once with the task ids. You are woken with each task's result when it ends, or with its question when it asks one, so do not poll.",
    searchHint: 'Aurora send task follow up continue conversation delegate parallel projects',
    inputSchema: {
      type: 'object',
      properties: {
        tasks: {
          type: 'array',
          minItems: 1,
          items: {
            type: 'object',
            properties: {
              project: {
                type: 'string',
                description:
                  "Absolute path of the project folder. Leave it out when `conversation` is a task id: that task's project is used.",
              },
              prompt: {
                type: 'string',
                description:
                  'The task. For a new conversation: everything, with every path and acceptance check. For a follow-up: what is new.',
              },
              conversation: {
                type: 'string',
                description:
                  'Leave out for a new conversation. A task id (from an earlier fan_out, a wake-up, or the progress tool) continues the conversation that task ran in. ' +
                  '"latest" continues the project\'s most recent conversation. A conversation id from the conversations tool continues that one.',
              },
              delivery: {
                type: 'string',
                enum: ['after_turn', 'into_turn', 'fail_if_busy'],
                description:
                  'Only matters when the conversation is running a turn. after_turn (default): wait for that turn to end, then run as its own turn with its own result. ' +
                  'into_turn: hand it to the running turn, which reads it at its next tool call, like a message typed mid-turn. fail_if_busy: refuse.',
              },
              model: { type: 'string', description: 'Optional: provider:model, as the models tool lists.' },
              mode: {
                type: 'string',
                enum: ['agent', 'plan'],
                description: 'agent (default): full tools. plan: read-only, Aurora writes a plan and changes nothing.',
              },
            },
            required: ['prompt'],
          },
        },
      },
      required: ['tasks'],
    },
  },
  progress: {
    description:
      'Where an Aurora task is: its state, the step and checklist it is on, what it last said, the files it changed, and the question it waits on. ' +
      'With no `task`, lists the tasks this session follows with their ids and conversations. ' +
      'You are woken when a task ends or asks, so use this to look in on one that is still running, not to poll. ' +
      "A finished task's whole final answer and each Canvas document it presented are written to files whose paths this shows: " +
      'a long answer appears here only as a labelled preview, so read the file before relying on it.',
    searchHint: 'Aurora task status progress checklist result files changed',
    isReadOnly: true,
    isConcurrencySafe: true,
    inputSchema: {
      type: 'object',
      properties: {
        task: {
          type: 'string',
          description: "Task id, or any unique prefix of one. Leave out to list this session's tasks.",
        },
        changes: { type: 'boolean', description: 'Also list every file the task changed. Default false.' },
      },
    },
  },
  answer: {
    description:
      'Answer the question an Aurora task is paused on (its ask_question card). The wake-up and the progress tool show the question with its option ids. ' +
      'Pick options by id or label, add your own words with `text`, or `skip` to let Aurora use its own judgement. ' +
      "A task asking several questions needs one call per question, each with `question`. If the choice is the person's to make, ask them first.",
    searchHint: 'Aurora answer question task paused ask_question',
    inputSchema: {
      type: 'object',
      properties: {
        task: TASK,
        choices: { type: 'array', items: { type: 'string' }, description: 'Option ids or labels to choose.' },
        text: { type: 'string', description: 'An answer in your own words, alone or after the choices.' },
        question: {
          type: 'string',
          description: 'Which question this answers, by id, when the task asked several.',
        },
        skip: { type: 'boolean', description: 'Decline to answer; Aurora carries on with its own judgement.' },
      },
      required: ['task'],
    },
  },
  stop: {
    description:
      "Stop an Aurora task. One that has not started is dropped. One that is running stops like the Stop button in Aurora's window: " +
      'the turn ends once the tool it is in returns. Work already done is not undone; files Aurora wrote stay written.',
    searchHint: 'Aurora stop cancel task',
    inputSchema: { type: 'object', properties: { task: TASK }, required: ['task'] },
  },
  conversations: {
    description:
      "List Aurora's conversations in a project, most recently used first, with their ids, sizes and models. " +
      "Use it to continue one this session did not start (the person's own chat, yesterday's work): pass its id to fan_out as `conversation`.",
    searchHint: 'Aurora conversations threads chats list continue',
    isReadOnly: true,
    isConcurrencySafe: true,
    inputSchema: {
      type: 'object',
      properties: {
        project: {
          type: 'string',
          description: "Absolute path of the project. Defaults to this session's folder.",
        },
        all: { type: 'boolean', description: "Every project's conversations instead of one's. Default false." },
        limit: { type: 'number', description: 'How many to list. Default 20.' },
      },
    },
  },
  models: {
    description:
      'List the models Aurora can run, across its providers, with the provider:model name fan_out takes as `model`. ' +
      'The same model name is often served by several providers at different prices, so name the provider.',
    searchHint: 'Aurora models providers list',
    isReadOnly: true,
    isConcurrencySafe: true,
    inputSchema: {
      type: 'object',
      properties: {
        query: { type: 'string', description: 'Only models matching this name.' },
        provider: { type: 'string', description: 'Only models from this provider.' },
      },
    },
  },
} satisfies Record<string, Omit<ToolSpec, 'name'>>
