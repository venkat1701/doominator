// Connects this session to the page that `doom ui` serves. When no page is
// running, all of this does nothing.
import { atom, read } from 'claude-code'
import type { EngineInterface, Register, SessionMessage } from 'claude-code'

import type { Team } from '../types'

const team = atom({ plugin: 'doom', key: 'team' } as const, null, {
  shape: 'team-1',
})

const LOOK_EVERY_MS = 3000
const MOST_ITEMS = 80
const MOST_TEXT = 12_000

type Item = { role: 'you' | 'claude' | 'doom' | 'step'; text: string }

let isLinked = false
let isEnded = false
let turnId: string | undefined
let status: { status: string; waitingFor?: string } = { status: 'idle' }

async function post($: EngineInterface, path: string, body: object) {
  const home = await $.env.get('HOME')
  const answer = await $.http.fetch(`http://doom${path}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: await $.session.id(), ...body }),
    socketPath: `${home}/.doominator/ui.sock`,
    timeoutMs: 40_000,
  })
  if (!answer.ok) {
    throw new Error(`doom ui answered ${answer.status}`)
  }
  return JSON.parse(answer.text)
}

const nameOf = (path: unknown) => String(path ?? '').split('/').pop() ?? ''
const firstLine = (text: unknown) =>
  (String(text ?? '').split('\n')[0] ?? '').slice(0, 200)

// One plain line for something Claude did.
export const step = (tool: string, input: Record<string, unknown>) => {
  switch (tool) {
    case 'Bash':
      // Where it ran says little here; what it ran is the point.
      return `Ran ${firstLine(String(input.command ?? '').replace(/^cd [^&;\n]+&& */, ''))}`
    case 'Read':
      return `Read ${nameOf(input.file_path)}`
    case 'Edit':
    case 'MultiEdit':
      return `Edited ${nameOf(input.file_path)}`
    case 'NotebookEdit':
      return `Edited ${nameOf(input.notebook_path)}`
    case 'Write':
      return `Wrote ${nameOf(input.file_path)}`
    case 'Grep':
    case 'Glob':
      return `Searched for ${firstLine(input.pattern)}`
    case 'mcp__doom__say':
      return `Told ${firstLine(input.to)}'s agent: ${firstLine(input.text)}`
    default:
      return `Used ${tool.replace(/^mcp__/, '').replaceAll('__', ' ')}`
  }
}

const items = (messages: readonly SessionMessage[]): Item[] =>
  messages
    .flatMap(({ role, text, toolUses }): Item[] => {
      const words = text
        .replace(/<system-reminder>[\s\S]*?<\/system-reminder>/g, '')
        .trim()
        .slice(0, MOST_TEXT)
      const isOurs = role === 'user' && words.includes('Doominator:')
      const who = role === 'assistant' ? 'claude' : isOurs ? 'doom' : 'you'
      return [
        ...(words ? [{ role: who, text: words } as const] : []),
        ...toolUses.map(use => ({
          role: 'step' as const,
          text: step(use.tool, use.input),
        })),
      ]
    })
    .slice(-MOST_ITEMS)

async function report($: EngineInterface) {
  if (!isLinked) {
    return
  }
  const cwd = await $.session.cwd()
  const branch = await $.process
    .run(['git', 'branch', '--show-current'])
    .catch(() => undefined)
  const now = await read($, team)
  await post($, '/report', {
    project: nameOf(cwd),
    path: cwd,
    branch: branch?.exitCode === 0 ? branch.stdout.trim() : '',
    ...status,
    at: await $.clock.now(),
    items: items(await $.session.messages()),
    me: now?.me ?? null,
    people: now?.people ?? null,
  })
}
export function tellPage($: EngineInterface) {
  return report($).catch(() => undefined)
}

async function follow($: EngineInterface, order: any) {
  if (order.kind === 'stop' && turnId) {
    await $.turn.abort({ turnId })
  }
  if (order.kind === 'send') {
    // The person typed this on their own page. Without `wait: false` it would
    // sit unseen until a long turn ends.
    void $.prompt
      .submit({ text: order.text, asUser: true, wait: false })
      .catch(() => undefined)
  }
}

// Stays connected while a page is running, and looks for one when it is not.
async function link($: EngineInterface) {
  if (isLinked || isEnded) {
    return
  }
  isLinked = true
  try {
    await report($)
    while (!isEnded) {
      const { orders } = await post($, '/orders', {})
      for (const order of orders) {
        await follow($, order).catch(() => undefined)
      }
    }
  } catch {
    // No page, or it was closed.
  } finally {
    isLinked = false
  }
}

// Called at the start of a session.
export function findPage($: EngineInterface) {
  void link($)
  $.clock.every(LOOK_EVERY_MS, () => link($))
}

export const connectPage: Register = on => {
  on('session.end', async ($, e, next) => {
    isEnded = true
    if (isLinked) {
      await post($, '/bye', {}).catch(() => undefined)
    }
    return next(e)
  })

  on('session.state', ($, e, next) => {
    status = { status: e.status, waitingFor: e.waitingFor }
    void tellPage($)
    return next(e)
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) {
      turnId = e.turnId
      void tellPage($)
    }
    return next(e)
  })

  // Raised only when Claude Code would ask the person. The terminal still
  // shows its own question; whichever is answered first counts.
  on('classic.PermissionRequest', async ($, e, next) => {
    const said = await next(e)
    if (said.decision || !isLinked) {
      return said
    }
    const input = (e.tool_input ?? {}) as Record<string, unknown>
    const id = `${await $.clock.now()}-${Math.random()}`
    const ask = {
      id,
      tool: e.tool_name,
      title: step(e.tool_name, input),
      detail: String(
        input.command ?? input.file_path ?? JSON.stringify(input, null, 2),
      ).slice(0, MOST_TEXT),
    }
    for (let again = false; !next.signal.aborted; again = true) {
      const answer = await post($, '/ask', { ask, again })
      if (answer.over) {
        return said
      }
      if (typeof answer.allow === 'boolean') {
        return answer.allow
          ? { ...said, decision: { behavior: 'allow' } }
          : {
              ...said,
              decision: { behavior: 'deny', message: 'The person said no.' },
            }
      }
    }
    return said
  }).catch((_, e, next) => next(e))
}
