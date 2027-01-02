// Connects this session to the page that `doom ui` serves. When no page is
// running, all of this does nothing.
import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register, SessionMessage } from 'claude-code'

import type { Fit, Memo, Person, Spent, Team } from '../types'

const team = atom({ plugin: 'doom', key: 'team' } as const, null, {
  shape: 'team-4',
})

const people = atom({ plugin: 'doom', key: 'people' } as const, [] as Person[], {
  shape: 'people-1',
})

const own = atom({ plugin: 'doom', key: 'own' } as const, [] as Memo[], {
  shape: 'own-1',
})

const spent = atom(
  { plugin: 'doom', key: 'spent' } as const,
  { turns: 0, tokens: 0 } as Spent,
  { shape: 'spent-1' },
)

const fits = atom({ plugin: 'doom', key: 'fits' } as const, [] as Fit[], {
  shape: 'fits-1',
})

const LOOK_EVERY_MS = 3000
// A teammate's agent is left alone while its work still changes.
const QUIET_SECONDS = 60
// Joinings one session may start by itself, to protect usage limits.
const MOST_FITS = 6
const MOST_ITEMS = 80
const MOST_TEXT = 12_000

type Item = { role: 'you' | 'claude' | 'doom' | 'step'; text: string }

let isLinked = false
let isEnded = false
let isOurTurn = false
// When this agent last did something, which news from teammates does not change.
let movedAt = 0
let turnId: string | undefined
let status: { status: string; waitingFor?: string } = { status: 'idle' }

const isWindows = (root: string) => /^([a-z]:|\\\\)/i.test(root)

// The program that came with the plugin installed at `root`.
export const program = (root: string) =>
  `${root}/bin/doom${isWindows(root) ? '.exe' : ''}`

// The page writes its address as `http://127.0.0.1:4666/#secret`.
export const door = (saved: string) => {
  const [url = '', secret = ''] = saved.trim().split('/#')
  return { url, secret }
}

// Claude joins work in a session of its own, which doominator runs. That one
// is nobody's agent, so everything here stays out of it.
let isAside = false
export const aside = () => isAside
export async function lookAside($: EngineInterface) {
  isAside = (await $.env.get('DOOM_FIT').catch(() => undefined)) === '1'
  return isAside
}

const lies = (path: string, root: string) =>
  path === root || path.startsWith(`${root}/`) || path.startsWith(`${root}\\`)

// What is being joined in this project. The program does the work by itself.
export async function lookFits($: EngineInterface) {
  const ran = await $.process.run([program($.plugin.root), 'fit', 'list'])
  if (ran.exitCode !== 0) {
    return []
  }
  const all = JSON.parse(ran.stdout) as Fit[]
  const at = (await read($, team))?.root ?? (await $.session.cwd())
  const latest = new Map<string, Fit>()
  for (const one of all.filter(({ root }) => lies(at, root))) {
    if (!latest.has(one.with)) latest.set(one.with, one)
  }
  const here = [...latest.values()]
  await update($, fits, () => here)
  return here
}

// Starts the next step between two agents, or a joining this person asked for
// from their other computer. Nothing here uses this conversation.
const begun = new Set<string>()
export async function goOn($: EngineInterface) {
  const now = await read($, team)
  for (const { id, who } of now?.todo.filter(({ kind }) => kind === 'fit') ?? []) {
    const isAsked = id.startsWith('fit:please:')
    const isNew = id.startsWith('fit:new:')
    const at = now?.people.find(one => one.who === who)?.at ?? 0
    const isCalm = (await $.clock.now()) / 1000 - at >= QUIET_SECONDS
    if (
      begun.has(id) ||
      begun.size >= MOST_FITS ||
      (!isAsked && !now?.may_try) ||
      ((isNew || isAsked) && status.status !== 'idle') ||
      (isNew && !isCalm)
    ) {
      continue
    }
    begun.add(id)
    const ran = await $.process.run([program($.plugin.root), 'fit', 'go', '--', id])
    if (ran.exitCode !== 0) {
      // In the middle of a merge, say. The next look tries again.
      begun.delete(id)
    }
  }
  await lookFits($)
}

async function post($: EngineInterface, path: string, body: object) {
  const send = {
    method: 'POST',
    body: JSON.stringify({ id: await $.session.id(), ...body }),
    timeoutMs: 40_000,
  }
  const headers = { 'Content-Type': 'application/json' }
  let answer
  if (isWindows($.plugin.root)) {
    const home = await $.env.get('USERPROFILE')
    const { url, secret } = door(await $.fs.read(`${home}/.doominator/ui.url`))
    answer = await $.http.fetch(url + path, {
      ...send,
      headers: { ...headers, 'X-Doom': secret },
    })
  } else {
    const home = await $.env.get('HOME')
    answer = await $.http.fetch(`http://doom${path}`, {
      ...send,
      headers,
      socketPath: `${home}/.doominator/ui.sock`,
    })
  }
  if (!answer.ok) {
    throw new Error(`doom ui answered ${answer.status}`)
  }
  return JSON.parse(answer.text)
}

// Asks doom to share this person's work and fetch everyone else's.
// A quick local check can overtake one that waits for the network, so an older
// answer never replaces a newer one.
let asked = 0
let answered = 0

// Files this conversation holds, the latest last. Teammates' agents use how many
// there are to tell who knows a piece of code best.
let known: string[] = []
const MOST_KNOWN = 40
export const learn = (path: unknown) => {
  if (typeof path === 'string') {
    known = [...known.filter(one => one !== path), path].slice(-MOST_KNOWN)
  }
}
export const forget = () => {
  known = []
}

// Where this conversation works since the last sync: often a worktree beside
// the folder it was opened in. doom tells which of these matter.
let places: string[] = []
const MOST_PLACES = 20
const MOVES = /(?:^|[\n;&|({])\s*(?:cd|pushd|Set-Location|git\s+-C)\s+(?:"([^"\n]+)"|'([^'\n]+)'|([^\s;&|)"']+))/g
export const visit = (file: unknown, command: unknown) => {
  const found = typeof file === 'string' ? [file] : []
  if (typeof command === 'string') {
    for (const [, double, single, bare] of command.matchAll(MOVES)) {
      // Git Bash on Windows writes C:\ as /c/.
      found.push((double ?? single ?? bare ?? '').replace(/^\/([a-z])\//i, (all, drive) => (onWindows ? `${drive}:/` : all)))
    }
  }
  places = [...new Set([...places, ...found.filter(Boolean)])].slice(-MOST_PLACES)
}
let onWindows = false

// Private notes, and what the team decided for every project.
let hasOwn = false
export async function refreshOwn($: EngineInterface, isLocal: boolean) {
  const ran = await $.process.run(
    [program($.plugin.root), 'memory', '--json', ...(isLocal ? ['--local'] : [])],
    { timeoutMs: 40_000 },
  )
  const { memory } = JSON.parse(ran.stdout) as { memory: Memo[] }
  hasOwn = true
  await update($, own, () => memory)
}

export async function allMemory($: EngineInterface) {
  if (!hasOwn) {
    await refreshOwn($, true).catch(() => undefined)
  }
  return [...((await read($, team))?.memory ?? []), ...(await read($, own))]
}

export async function syncTeam($: EngineInterface, isLocal: boolean) {
  const by = await $.session.id().catch(() => undefined)
  const turn = ++asked
  onWindows = isWindows($.plugin.root)
  const at = places
  const ran = await $.process.run(
    [program($.plugin.root), 'sync', '--json', ...(isLocal ? ['--local'] : []), ...(by ? [`--by=${by}`, ...known.map(path => `--read=${path}`)] : []), ...at.map(path => `--at=${path}`)],
    { timeoutMs: 40_000 },
  )
  const now = ran.exitCode === 0 ? (JSON.parse(ran.stdout) as Team) : null
  if (now) {
    places = places.filter(one => !at.includes(one))
  }
  if (turn > answered) {
    answered = turn
    await update($, team, () => now)
  }
  return now
}

// Counts what a turn that doominator started used, context read again included.
export async function countTurn(
  $: EngineInterface,
  usage: Record<string, unknown> | undefined,
) {
  if (!isOurTurn) {
    return
  }
  isOurTurn = false
  const tokens = [
    'input_tokens',
    'cache_creation_input_tokens',
    'cache_read_input_tokens',
    'output_tokens',
  ].reduce((sum, kind) => sum + Number(usage?.[kind] ?? 0), 0)
  await update($, spent, was => ({
    turns: was.turns + 1,
    tokens: was.tokens + tokens,
  }))
}

// Teammates see the first line of a task. What doominator itself wrote, and
// notices from Claude Code, are not tasks.
async function noteTask($: EngineInterface, text: string) {
  if (/^\s*[</]/.test(text) || /^My work (clashes|and .* need fitting)/.test(text)) {
    return
  }
  // A session can open with its first task, before the team is known here. The
  // program knows, and keeps nothing when this project has no team.
  const ran = await $.process.run([
    program($.plugin.root),
    'doing',
    '--typed',
    '--',
    text.slice(0, MOST_TEXT),
  ])
  if (ran.exitCode === 0) {
    await syncTeam($, true)
  }
}

const nameOf = (path: unknown) => String(path ?? '').split(/[\\/]/).pop() ?? ''
const firstLine = (text: unknown) =>
  (String(text ?? '').split('\n')[0] ?? '').slice(0, 200)

// One plain line for something Claude did.
export const step = (tool: string, input: Record<string, unknown>) => {
  switch (tool) {
    case 'Bash':
      // Where it ran says little here; what it ran is the point.
      return `Ran ${firstLine(String(input.command ?? '').replace(/^cd [^&;\n]+(&&|;) */, ''))}`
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
    case 'Skill':
      return `Loaded the ${firstLine(input.skill)} skill`
    case 'Agent':
    case 'Task':
      return `Started a helper: ${firstLine(input.description)}`
    case 'WebSearch':
      return `Searched the web for ${firstLine(input.query)}`
    case 'WebFetch':
      return `Read ${firstLine(input.url)}`
    case 'ToolSearch':
      return 'Looked for a tool'
    default:
      return `Used ${tool.replace(/^mcp__/, '').replaceAll('__', ': ').replaceAll(/[-_]/g, ' ')}`
  }
}

// In the conversation, a command is named by what Claude said it is for. A
// permission question still shows the command itself.
export const told = (tool: string, input: Record<string, unknown>) => {
  const why = tool === 'Bash' ? firstLine(input.description).trim() : ''
  return why ? `${why}\n${step(tool, input)}` : step(tool, input)
}

const inTag = (text: string, tag: string) =>
  text.match(new RegExp(`<${tag}>([\\s\\S]*?)</${tag}>`))?.[1]?.trim()

// Claude Code writes notices, summaries and skills into the conversation as if
// the person had typed them. Here they are one quiet line each.
export const heard = (raw: string): Item[] => {
  const line = (text: string): Item => ({ role: 'step', text: firstLine(text) })
  const text = raw
    .replace(/<system-reminder>[\s\S]*?<\/system-reminder>/g, '')
    .replace(/<local-command-(\w+)>[\s\S]*?<\/local-command-\1>/g, '')
    .trim()
  if (text.startsWith('This session is being continued from a previous')) {
    return [line('Summed up the conversation so far')]
  }
  if (/^(Base directory for this skill:|Skill \/\S+ was loaded)/.test(text)) {
    return [line('Loaded a skill')]
  }
  if (text.startsWith('[Request interrupted by user')) {
    return [line('Stopped by you')]
  }
  const command = inTag(text, 'command-name')
  if (command) {
    return [{ role: 'you', text: `${command} ${inTag(text, 'command-args') ?? ''}`.trim() }]
  }
  const notice = /<task-notification>[\s\S]*?<\/task-notification>/g
  const notices = [...text.matchAll(notice)].map(([one]) =>
    line(inTag(one, 'summary') ?? 'A background task ended'),
  )
  const words = text
    .replace(/\[SYSTEM NOTIFICATION - NOT USER INPUT\][\s\S]*?(?=<task-notification>|$)/g, '')
    .replace(notice, '')
    .replace(/<\/?pasted_content[^>]*>/g, '')
    .replace(/\[Image: source: [^\]]*\]/g, '')
    .trim()
    .slice(0, MOST_TEXT)
  const role = words.includes('Doominator:') ? 'doom' : 'you'
  return [...notices, ...(words ? [{ role, text: words } as const] : [])]
}

const items = (messages: readonly SessionMessage[]): Item[] =>
  messages
    .flatMap(({ role, text, toolUses }): Item[] => {
      const words = text.trim().slice(0, MOST_TEXT)
      const said: Item[] =
        role === 'user' ? heard(text) : words ? [{ role: 'claude', text: words }] : []
      return [
        ...said,
        ...toolUses.map(use => ({
          role: 'step' as const,
          text: told(use.tool, use.input),
        })),
      ]
    })
    .slice(-MOST_ITEMS)

async function report($: EngineInterface) {
  if (!isLinked || isEnded) {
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
    at: movedAt,
    items: items(await $.session.messages()),
    me: now?.me ?? null,
    people: now?.people ?? null,
    // Clashes with branches of people who are not connected.
    branches: (await read($, people))
      .filter(one => one.state === 'clash' && !one.isConnected)
      .map(({ branch, who, lines }) => ({ branch, who, lines: lines.slice(0, 100) })),
    main: now?.main ?? null,
    may_try: now?.may_try ?? false,
    todo: now?.todo.filter(({ kind }) => kind === 'fit').map(({ id }) => id) ?? [],
    direct: now?.direct ?? null,
    root: now?.root ?? null,
    device: now?.device ?? null,
    links: now?.links ?? [],
    memory: now?.memory ?? [],
    doing: now?.doing ?? null,
    touching: now?.touching ?? [],
    spent: await read($, spent),
  })
}
export async function tellPage($: EngineInterface, isNews = false) {
  try {
    if (!isNews) {
      movedAt = await $.clock.now()
    }
    await report($)
  } catch {
    // The page closed; `link` looks for it again.
  }
}

async function follow($: EngineInterface, order: any) {
  if (order.kind === 'stop' && turnId) {
    await $.turn.abort({ turnId })
  }
  if (order.kind === 'doing') {
    await $.process.run([
      program($.plugin.root),
      'doing',
      ...(typeof order.text === 'string'
        ? ['--', order.text]
        : [order.hide ? '--hide' : '--show']),
    ])
    // Goes out now: hiding something should not wait for the next round.
    await syncTeam($, false)
    await tellPage($)
  }
  if (order.kind === 'tell') {
    // Goes to the person there, not only to their agent.
    const ran = await $.process.run([
      program($.plugin.root),
      'say',
      `--to=${order.to}`,
      `--text=${order.text}`,
      '--',
      'people',
    ])
    if (ran.exitCode !== 0) {
      void $.ui.toast(ran.stderr.trim())
    }
    await syncTeam($, false)
    await tellPage($, true)
  }
  if (order.kind === 'sync') {
    await syncTeam($, false)
    await tellPage($, true)
  }
  if (order.kind === 'refresh') {
    await refreshOwn($, true)
  }
  if (order.kind === 'memory') {
    const ran = await $.process.run([
      program($.plugin.root),
      order.act,
      '--',
      order.what,
    ])
    if (ran.exitCode !== 0) {
      void $.ui.toast(ran.stderr.trim())
    }
    await syncTeam($, false)
    await tellPage($, true)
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
  if (isLinked || isEnded || isAside) {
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
export async function findPage($: EngineInterface) {
  movedAt = await $.clock.now()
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
      isOurTurn = e.text.includes('Doominator:')
      if (!isOurTurn) {
        void noteTask($, e.text).catch(() => undefined)
      }
      void tellPage($)
    }
    return next(e)
  })

  // Raised only when Claude Code would ask the person. The terminal still
  // shows its own question; whichever is answered first counts. A `claude -p`
  // run shows none and refuses by itself, so waiting here would hang it.
  on('classic.PermissionRequest', async ($, e, next) => {
    const said = await next(e)
    if (said.decision || !isLinked || (await $.session.surfaces()).length === 0) {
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
