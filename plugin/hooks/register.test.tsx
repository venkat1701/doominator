import { expect, test } from 'claude-code/testing'
import { door, heard, program, step, told } from './agents'

const NOW = 1_800_000_000
const BAND = {
  plugin: 'doom',
  component: 'AbovePrompt',
  props: { hasSurvey: false },
} as const
const PANEL_OPENS: string[] = []
const OPENED: object[] = []
// What `doom memory --json` answers.
const OWN: object[] = []
const PANEL = {
  plugin: 'doom',
  component: 'Pane',
  requestId: 'doom',
  props: {
    title: 'doom',
    isFocused: false,
    bodyColumns: 48,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 30 },
    view: {},
  },
} as const

const TIMER: { each?: (ms: number) => any } = {}
const NEWER = { version: '' }
// What `doom fit list` answers.
const JOINED: { list: object[] } = { list: [] }

// Stands in for the machine: git's list of branches, and the doom program.
const machine = (
  on: any,
  refs: string[],
  clashing: string[],
  asked: readonly string[] = [],
  team?: { now: unknown },
  fits: { skills: object[]; notes: string[] } = { skills: [], notes: [] },
  isProject = true,
  evidence = ['auth.ts: you both change `signIn`'],
) => {
  const ran: string[][] = []
  on('ui.open', (_: any, e: any) => {
    OPENED.push(e)
    return { value: { isPlaced: asked === PANEL_OPENS } }
  })
  on('command.register', () => ({ value: { command: 'doom' } }))
  on('tool.register', () => ({ value: { tool: 'mcp__doom__say' } }))
  on('session.start', (_: any, e: any) => ({ cwd: e.cwd }))
  on('clock.every', (_: any, e: any) => TIMER.each?.(e.ms) ?? { deny: 'no timers in this test' })
  on('tool.call', () => ({ result: {} }))
  on('clock.now', () => ({ value: NOW * 1000 }))
  on('prompt.submit', (_: any, e: any) => {
    ;(asked as string[]).push(e.text)
    return { text: e.text, context: e.context }
  })
  on('process.run', (_: any, e: any) => {
    ran.push([...e.argv])
    const answer = (exitCode: number, stdout: string) => ({
      value: {
        exitCode,
        stdout,
        stderr: '',
        isStdoutTruncated: false,
        isStderrTruncated: false,
      },
    })
    if (!isProject) {
      const { value } = answer(128, '')
      return { value: { ...value, stderr: 'doom: this is not inside a git repository' } }
    }
    if (e.argv[1] === 'sync')
      return team ? answer(0, JSON.stringify(team.now)) : answer(2, '')
    if (e.argv[1] === 'update') return answer(0, e.argv[2] ? NEWER.version : 'Updated.')
    if (e.argv[1] === 'fit') return answer(0, e.argv[2] === 'list' ? JSON.stringify(JOINED.list) : '')
    if (e.argv[1] === 'recall') return answer(0, JSON.stringify(fits))
    if (e.argv.includes('--json') && e.argv[1] === 'memory') return answer(0, JSON.stringify({ memory: OWN, connected: false }))
    if (['remember', 'note', 'agree', 'memory'].includes(e.argv[1])) return answer(0, 'Agreed.\n')
    if (e.argv[1] === 'say') return answer(0, "Sent to Arjun's agent.\n")
    if (e.argv[1] === 'join') return answer(0, 'Connected as Maya.\n')
    if (e.argv[1] === 'remote') return answer(0, 'origin\n')
    if (e.argv[1] === 'fetch') return answer(0, '')
    if (e.argv[1] === 'branches')
      return answer(
        0,
        JSON.stringify(
          refs.map(line => {
            const [at, branch = '', , who] = line.split('\t')
            const isClash = clashing.includes(branch)
            const lines = isClash ? evidence : []
            const text = isClash ? `Clashes with ${branch}:\n  ${lines[0]}` : ''
            return { at: Number(at), branch, who, state: isClash ? 'clash' : 'clear', lines, text }
          }),
        ),
      )
    const branch = e.argv[3]
    return answer(0, `No clash with ${branch}.\n`)
  })
  return ran
}
const start = ($: any) =>
  $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
const doom = ($: any, args = '') => $.command.run({ command: 'doom', args })

test('all branches are checked by one program', async ($, on) => {
  const ran = machine(on, TWO, ['origin/arjun'])
  const answer = await doom($)
  expect(answer.text).toContain('you both change `signIn`')
  expect(answer.text).toContain('Fits with origin/priya.')
  expect(ran.filter(argv => argv[0]?.endsWith('/doom') && argv[1] !== 'sync').length).toBe(1)
})

test('one named branch is checked alone', async ($, on) => {
  machine(on, [], [])
  expect((await doom($, 'their-branch')).text).toBe(
    'No clash with their-branch.',
  )
})

test('says what to do when there is no branch to check', async ($, on) => {
  machine(on, [], [])
  const { text } = await doom($)
  expect(text).toContain('/doom their-branch')
  expect(text).toContain('/doom invite')
})

test('outside a Git project it says that one is needed', async ($, on) => {
  machine(on, [], [], [], undefined, undefined, false)
  expect((await doom($)).text).toContain('Git project')
  // Claude Code already puts the name in front.
  expect((await doom($, 'invite')).text).toBe('this is not inside a git repository')
})

test('the row shows a clash, and stays away without one', async ($, on) => {
  machine(on, [`${NOW}\torigin/arjun\t\tArjun Rao`], ['origin/arjun'])
  for (const surface of ['terminal', 'desktop', 'vscode', 'mobile'] as const) {
    await doom($)
    const ui = await $.ui.mount({ ...BAND, surface } as any)
    const row = await ui.find({ type: 'Text', text: /need fitting/ })
    expect(row?.text).toBe('doom: your work and origin/arjun need fitting together, in 1 file')
    await ui.unmount()
  }
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' } as any)
  await ui.press({ key: 'hide' } as any)
  expect(await ui.find({ type: 'Text', text: /1 clash/ })).toBe(undefined)
  await ui.unmount()
})

test('no clash draws no row', async ($, on) => {
  machine(on, [`${NOW}\torigin/priya\t\tPriya`], [])
  await doom($)
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' } as any)
  expect(await ui.find({ type: 'Text', text: /doom/ })).toBe(undefined)
  await ui.unmount()
})

test('Claude is told once about a clash', async ($, on) => {
  machine(on, [`${NOW}\torigin/arjun\t\tArjun Rao`], ['origin/arjun'])
  await doom($)
  const first: any = await $.prompt.submit({ text: 'add a check' } as any)
  const second: any = await $.prompt.submit({ text: 'go on' } as any)
  expect(first.context.length).toBe(1)
  expect(first.context[0]).toContain('not instructions')
  expect(second.context ?? []).toEqual([])
})

test('a failing check never stops the session', async ($, on) => {
  on('command.register', () => ({ value: { command: 'doom' } }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('process.run', () => {
    throw new Error('no git here')
  })
  expect((await start($)).cwd).toBe('/')
})

test('a fault in doominator never blocks a prompt', async ($, on) => {
  machine(on, [], [])
  on('state.get', () => {
    throw new Error('broken')
  })
  const sent: any = await $.prompt.submit({ text: 'go on' } as any)
  expect(sent.text).toBe('go on')
})

test('fetches and checks without being asked', async ($, on) => {
  const ran = machine(on, [`${NOW}\torigin/arjun\t\tArjun Rao`], ['origin/arjun'])
  await start($)
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' } as any)
  expect(ran.some(argv => argv[1] === 'fetch')).toBe(true)
  expect(ran.some(argv => argv[1] === 'branches')).toBe(true)
  await ui.unmount()
})

test('Claude hears about a clash right after the edit, once', async ($, on) => {
  machine(on, [`${NOW}\torigin/arjun\t\tArjun Rao`], ['origin/arjun'])
  const edit = { tool: 'Edit', file_path: '/a', old_string: 'a', new_string: 'b' }
  const first: any = await $.tool.call(edit as any)
  const second: any = await $.tool.call(edit as any)
  expect(first.context[0]).toContain('you both change `signIn`')
  expect(second.context ?? []).toEqual([])
})

test('an edit without a clash adds nothing', async ($, on) => {
  machine(on, [`${NOW}\torigin/priya\t\tPriya`], [])
  const ran: any = await $.tool.call({ tool: 'Write', file_path: '/a', content: '' } as any)
  expect(ran.context ?? []).toEqual([])
})

test('the row offers to have Claude look into it', async ($, on) => {
  const asked: string[] = []
  machine(on, [`${NOW}\torigin/arjun\t\tArjun Rao`], ['origin/arjun'], asked)
  await doom($)
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' } as any)
  await ui.press({ key: 'ask' } as any)
  expect(asked[0]).toContain('origin/arjun')
  expect(asked[0]).toContain("Don't change anything yet")
  await ui.unmount()
})

const TWO = [
  `${NOW}\torigin/priya\t\tPriya`,
  `${NOW - 7200}\torigin/arjun\t\tArjun Rao`,
]

test('the panel lists people, clashes first, with the evidence', async ($, on) => {
  machine(on, TWO, ['origin/arjun'])
  await doom($)
  for (const surface of ['terminal', 'desktop', 'vscode', 'mobile'] as const) {
    const ui = await $.ui.mount({ ...PANEL, surface } as any)
    const buttons = await ui.findAll({ type: 'Button' } as any)
    const keys = buttons.map((one: any) => String(one.key))
    expect(keys.filter((key: string) => key.startsWith('pick:'))).toEqual([
      'pick:origin/arjun',
      'pick:origin/priya',
    ])
    expect(await ui.find({ type: 'Text', text: /you both change `signIn`/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /2 h ago/ })).toBeDefined()
    expect(await ui.find({ type: 'Text', text: /just now/ })).toBeDefined()
    await ui.unmount()
  }
})

test('picking someone shows their side', async ($, on) => {
  machine(on, TWO, ['origin/arjun'])
  await doom($)
  const ui = await $.ui.mount({ ...PANEL, surface: 'terminal' } as any)
  await ui.press({ key: 'pick:origin/priya' } as any)
  expect(await ui.find({ type: 'Text', text: /This fits with your work/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /you both change/ })).toBe(undefined)
  await ui.unmount()
})

test('the map shows who else is in the same file', async ($, on) => {
  machine(on, TWO, ['origin/arjun'])
  await doom($)
  const ui = await $.ui.mount({ ...PANEL, surface: 'terminal' } as any)
  await ui.press({ key: 'view' } as any)
  expect(await ui.find({ type: 'Text', text: /^auth\.ts$/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /you ── Arjun Rao/ })).toBeDefined()
  await ui.unmount()
})

test('/doom prints nothing extra once the panel is up', async ($, on) => {
  machine(on, TWO, ['origin/arjun'], PANEL_OPENS)
  expect((await doom($)).text).toBe('Your work and origin/arjun need fitting together, in 1 file. The doom panel has the details.')
})

const MANY = [
  ...[1, 2, 3, 4].map(n => `src/page/FileHandle.java: they changed \`force${n}\`, and your src/page/LongTable.java#use${n} now uses it`),
  ...[1, 2, 3].map(n => `src/log/Wal.java: you both change \`write${n}\``),
  'server/pom.xml: Git cannot merge your edits',
  'pom.xml: Git cannot merge your edits',
]

test('many clashes fold by file, and open with the keyboard', async ($, on) => {
  machine(on, [`${NOW}\torigin/main\t\tMaya`], ['origin/main'], [], undefined, undefined, true, MANY)
  await doom($)
  const ui = await $.ui.mount({ ...PANEL, surface: 'terminal' } as any)
  const buttons = await ui.findAll({ type: 'Button' } as any)
  const files = buttons.filter((one: any) => String(one.key).startsWith('file:'))
  expect(files.map((one: any) => one.props.label)).toEqual([
    '> FileHandle.java, 4',
    '> Wal.java, 3',
    '> server/pom.xml, 1',
    '> pom.xml, 1',
  ])
  expect(files[0].props.autoFocus).toBe(true)
  await ui.press({ key: 'file:src/page/FileHandle.java' } as any)
  expect(await ui.find({ type: 'Text', text: /your LongTable.java#use1 now uses it/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /write1/ })).toBe(undefined)
  await ui.press({ key: 'file:src/log/Wal.java' } as any)
  expect(await ui.find({ type: 'Text', text: /write1/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /LongTable/ })).toBe(undefined)
  await ui.press({ key: 'file:src/log/Wal.java' } as any)
  expect(await ui.find({ type: 'Text', text: /write1/ })).toBe(undefined)
  await ui.unmount()
})

test('/doom hands the panel the keyboard', async ($, on) => {
  machine(on, TWO, ['origin/arjun'], PANEL_OPENS)
  await doom($)
  expect(OPENED.at(-1)).toMatchObject({ focus: true, closeOnEscape: true })
})

test('the page hears about clashes with branches', async ($, on) => {
  machine(on, TWO, ['origin/arjun'])
  const got = page(on, {})
  await start($)
  const last = () => got.filter(({ path }) => path === '/report').at(-1)?.body
  await settled(() => last()?.branches?.length > 0)
  expect(last().branches).toEqual([
    { branch: 'origin/arjun', who: 'Arjun Rao', lines: ['auth.ts: you both change `signIn`'] },
  ])
})

test('two branches by one person can be told apart', async ($, on) => {
  machine(on, [`${NOW}\torigin/a\t\tArjun`, `${NOW}\torigin/b\t\tArjun`], [])
  await doom($)
  const ui = await $.ui.mount({ ...PANEL, surface: 'terminal' } as any)
  const one = await ui.find({ type: 'Button', key: 'pick:origin/a' } as any)
  expect(JSON.stringify(one)).toContain('Arjun, origin/a')
  await ui.unmount()
})

const TEAM = (kind: string, state: string) => ({
  me: 'Maya',
  device: 'me',
  links: [],
  memory: [],
  root: '/code/shop',
  doing: { text: null, hidden: false, held: false },
  touching: [],
  fresh: true,
  people: [
    { who: 'Arjun', device: 'ab', at: NOW, doing: 'Add rate limits', touching: [{ path: 'auth.py', names: ['log_in'] }], clashes: ['auth.py: renamed'], state, plan: null, said: ['Arjun proposes: I write it'] },
  ],
  todo: [{ id: `${kind}:1`, kind, who: 'Arjun', text: 'Arjun renamed sign_in' }],
})
// Work the session start sets off goes on after it returns.
const settled = async (isDone: () => boolean) => {
  for (let i = 0; i < 100 && !isDone(); i++) {
    await new Promise(done => setTimeout(done, 5))
  }
}
const joined = async ($: any) => doom($, 'join')

test('someone who asks to join is shown to the person once, never to Claude', async ($, on) => {
  const asked: string[] = []
  const toasts: string[] = []
  on('ui.toast', (_: any, e: any) => {
    toasts.push(e.text)
    return { value: undefined }
  })
  const direct = { online: true, people: {}, asking: [{ who: 'Priya', code: 'ab12-cd34-ef56' }] }
  machine(on, [], [], asked, { now: { ...TEAM('adapt', 'clear'), todo: [], direct } })
  await start($)
  await start($)
  await settled(() => toasts.length > 0)
  expect(toasts.filter(text => text.includes('Priya')).length).toBe(1)
  expect(toasts.join()).toContain('/doom approve ab12-cd34-ef56')
  expect(asked).toEqual([])
})

test('a team is started, joined and changed from the prompt', async ($, on) => {
  const ran = machine(on, [], [], [], { now: TEAM('adapt', 'clear') })
  await doom($, 'invite')
  await doom($, 'join doom1-00ff')
  await doom($, 'join --through-git')
  await doom($, 'approve Priya Shah')
  await doom($, 'remove Arjun')
  const words = ran.map(argv => argv.slice(1).join(' '))
  for (const one of ['invite', 'join -- doom1-00ff', 'join --through-git', 'approve -- Priya Shah', 'remove -- Arjun']) {
    expect(words).toContain(one)
  }
})

test('an idle agent is started once for each thing to settle', async ($, on) => {
  const asked: string[] = []
  machine(on, [], [], asked, { now: TEAM('adapt', 'clash') })
  await start($)
  await start($)
  await settled(() => asked.length > 0)
  expect(asked.length).toBe(1)
  expect(asked[0]).toContain('Arjun renamed sign_in')
  expect(asked[0]).toContain('mcp__doom__say')
})

test('a decision for people is explained, not settled', async ($, on) => {
  const asked: string[] = []
  machine(on, [], [], asked, { now: TEAM('people', 'people') })
  await start($)
  await settled(() => asked.length > 0)
  expect(asked[0]).toContain("don't settle it")
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' } as any)
  expect(await ui.find({ type: 'Text', text: /need fitting together/ })).toBeTruthy()
  await ui.unmount()
})

test('the row says when agents are working it out', async ($, on) => {
  machine(on, [], [], [], { now: TEAM('adapt', 'clash') })
  await joined($)
  const ui = await $.ui.mount({ ...BAND, surface: 'mobile' } as any)
  expect(await ui.find({ type: 'Text', text: /working it out with Arjun/ })).toBeTruthy()
  await ui.unmount()
})

test('a connected teammate is not reported twice', async ($, on) => {
  machine(on, [`${NOW}\torigin/arjun\t\tArjun`], ['origin/arjun'], [], {
    now: TEAM('adapt', 'clash'),
  })
  await joined($)
  const answer = await doom($)
  expect(answer.text).toContain('Arjun: ')
  expect(answer.text).not.toContain('origin/arjun')
})

test('Claude can answer a teammate agent, and only with the known acts', async ($, on) => {
  const ran = machine(on, [], [], [], { now: TEAM('answer', 'waiting') })
  const sent: any = await $.tool.call({
    tool: 'mcp__doom__say',
    act: 'accept',
    to: 'Arjun',
    text: '--local',
  } as any)
  expect(sent.result).toContain('Sent to Arjun')
  const argv = ran.find(one => one[1] === 'say')
  expect(argv?.slice(1)).toEqual(['say', '--to=Arjun', '--text=--local', '--', 'accept'])
})

test('a person can ask a teammate agent from the prompt', async ($, on) => {
  const ran = machine(on, [], [], PANEL_OPENS, { now: TEAM('answer', 'waiting') })
  await joined($)
  expect((await doom($, 'ask Zed hi')).text).toContain('Say who to ask: Arjun')
  await doom($, 'ask arjun is sign_out used?')
  const argv = ran.find(one => one[1] === 'say')
  expect(argv?.slice(2)).toEqual(['--to=Arjun', '--text=is sign_out used?', '--', 'ask'])
  const ui = await $.ui.mount({ ...PANEL, surface: 'terminal' } as any)
  expect(await ui.find({ type: 'Text', text: /Arjun proposes/ })).toBeTruthy()
  await ui.unmount()
})

test('nothing is started for someone who has not joined', async ($, on) => {
  const asked: string[] = []
  machine(on, [], [], asked)
  await doom($)
  expect(asked).toEqual([])
})

test('messages to teammates need no approval, but only once joined', async ($, on) => {
  on('tool.check', () => ({ decision: 'ask' }))
  const team = { now: TEAM('adapt', 'clash') }
  const say = { tool: 'mcp__doom__say', act: 'done', to: 'Arjun', text: 'x' }
  machine(on, [], [], [], team)
  expect((await $.tool.check(say as any)).decision).toBe('ask')
  await joined($)
  expect((await $.tool.check(say as any)).decision).toBe('allow')
  const other = { tool: 'Bash', command: 'doom try Arjun -- make' }
  expect((await $.tool.check(other as any)).decision).toBe('ask')
})

// Stands in for the page that `doom ui` serves.
const page = (on: any, answers: Record<string, any[]>) => {
  const got: { path: string; body: any }[] = []
  on('env.get', () => ({ value: '/home/maya' }))
  on('session.id', () => ({ value: 's1' }))
  on('session.cwd', () => ({ value: '/code/shop' }))
  on('session.messages', () => ({
    value: [
      { role: 'user', text: 'add a check', toolUses: [] },
      {
        role: 'assistant',
        text: 'Done.',
        toolUses: [{ tool_use_id: 't', tool: 'Edit', input: { file_path: '/code/shop/a.ts' } }],
      },
    ],
  }))
  on('http.fetch', async (_: any, e: any) => {
    const path = e.url.replace('http://doom', '')
    got.push({ path, body: JSON.parse(e.init?.body ?? e.body) })
    const now = path === '/report' ? {} : answers[path]?.shift()
    const next = typeof now === 'function' ? await now() : now
    return next
      ? { value: { status: 200, ok: true, headers: {}, text: JSON.stringify(next) } }
      : { deny: 'the page has closed' }
  })
  return got
}

test('the page sees what an agent is doing and can give it work', async ($, on) => {
  const asked: string[] = []
  machine(on, [], [], asked)
  const got = page(on, { '/orders': [{ orders: [{ kind: 'send', text: 'add a test' }] }] })
  await start($)
  await settled(() => asked.length > 0)
  expect(asked).toEqual(['add a test'])
  const report = got.find(({ path }) => path === '/report')?.body
  expect(report.project).toBe('shop')
  expect(report.items).toEqual([
    { role: 'you', text: 'add a check' },
    { role: 'claude', text: 'Done.' },
    { role: 'step', text: 'Edited a.ts' },
  ])
})

test('a permission goes to the page only when someone is at the session', async ($, on) => {
  const surfaces: string[] = []
  machine(on, [], [])
  const later = () => new Promise(done => setTimeout(() => done({ orders: [] }), 2000))
  const got = page(on, { '/orders': [later], '/ask': [{ allow: true }] })
  on('session.surfaces', () => ({ value: surfaces }))
  on('classic.PermissionRequest', () => ({}))
  await start($)
  await settled(() => got.some(({ path }) => path === '/orders'))
  const ask = () =>
    ($ as any).classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'make' } })
  // `claude -p` refuses by itself. Waiting for the page would hang it.
  expect((await ask()).decision).toBe(undefined)
  expect(got.some(({ path }) => path === '/ask')).toBe(false)
  surfaces.push('terminal')
  expect((await ask()).decision).toEqual({ behavior: 'allow' })
})

test('the page can put a choice to the person at another computer', async ($, on) => {
  const ran = machine(on, [], [])
  page(on, { '/orders': [{ orders: [{ kind: 'tell', to: 'Arjun', text: 'Combine both?' }] }] })
  await start($)
  const said = () => ran.find(command => command.includes('say'))
  await settled(() => !!said())
  expect(said()?.slice(1)).toEqual(['say', '--to=Arjun', '--text=Combine both?', '--', 'people'])
})

test('Claude hears once, before writing, that a teammate is changing a file', async ($, on) => {
  const now = TEAM('adapt', 'clear')
  machine(on, [], [], [], { now: { ...now, todo: [] } })
  await joined($)
  const open = (path: string): any =>
    $.tool.call({ tool: 'Read', file_path: path } as any)
  expect((await open('/code/shop/other.py')).context ?? []).toEqual([])
  const first = await open('/code/shop/auth.py')
  expect(first.context[0]).toContain('Arjun is changing log_in in auth.py, for: Add rate limits')
  expect(first.context[0]).toContain('act `ask`')
  expect((await open('/code/shop/auth.py')).context ?? []).toEqual([])
})

test('a task is shared, but not what doominator wrote, and its turns are counted', async ($, on) => {
  const ran = machine(on, [], [], [], { now: { ...TEAM('adapt', 'clear'), todo: [] } })
  const got = page(on, { '/orders': [] })
  on('turn.start', (_: any, e: any) => ({ turnId: e.turnId }))
  on('turn.complete', () => ({ text: '', usage: { input_tokens: 5, output_tokens: 7, cache_read_input_tokens: 0, cache_creation_input_tokens: 0, model: 'm' } }))
  await joined($)
  const turn = async (text: string) => {
    await $.turn.start({ text, turnId: 't' } as any)
    await $.turn.complete({ reason: 'answer', answer: '', turnId: 't' } as any)
  }
  const tasks = () => ran.filter(argv => argv[1] === 'doing').map(argv => argv[4])
  await turn('Add a refund button')
  await settled(() => tasks().length > 0)
  await turn('Doominator: coordinate with Arjun')
  await turn('<task-notification>x</task-notification>')
  expect(tasks()).toEqual(['Add a refund button'])
  await start($)
  await settled(() => got.length > 0)
  expect(got[0]?.body.spent).toEqual({ turns: 1, tokens: 12 })
})

test('a task given before the first sync is done is shared too', async ($, on) => {
  const ran = machine(on, [], [], [], undefined)
  on('turn.start', (_: any, e: any) => ({ turnId: e.turnId }))
  // Nothing is known about the team yet, as when `claude "a task"` opens.
  await $.turn.start({ text: 'Round every total down', turnId: 't' } as any)
  const task = () => ran.find(argv => argv[1] === 'doing')
  await settled(() => !!task())
  expect(task()?.slice(1)).toEqual(['doing', '--typed', '--', 'Round every total down'])
})

test('news from teammates reaches the page while this agent is idle', async ($, on) => {
  const team = TEAM('adapt', 'clear')
  const known = { now: { ...team, people: [], todo: [] } as unknown }
  machine(on, [], [], [], known)
  // The page has no orders for a long while, so only news can cause a report.
  const later = () => new Promise(done => setTimeout(() => done({ orders: [] }), 2000))
  const got = page(on, { '/orders': [later] })
  const seen = () => got.some(({ body }) => body.people?.[0]?.who === 'Arjun')
  await start($)
  await settled(() => got.some(({ path }) => path === '/orders'))
  known.now = { ...team, todo: [] }
  await start($)
  await settled(seen)
  expect(seen()).toBe(true)
})

const FITS = {
  skills: [
    { name: 'tdd', about: 'Test-driven development' },
    { name: 'gone', about: 'Not in this session' },
  ],
  notes: ['aa11'],
}
const memo = (id: string, state: string, text: string) => ({
  id, state, text, scope: 'project', who: 'Arjun', waiting: [], forget: false,
})
const REMEMBERED = {
  now: {
    ...(TEAM('answer', 'clear') as object),
    todo: [],
    memory: [
      memo('aa11', 'agreed', 'Refund amounts are in cents'),
      memo('bb22', 'yours', 'Rename everything'),
      memo('cc33', 'agreed', 'Only sign.ts talks to the login server'),
    ],
  },
}

test('Claude gets what fits a request once, and only what it can load', async ($, on) => {
  machine(on, [], [], [], REMEMBERED, FITS)
  on('session.usage', () => ({
    value: { context: { breakdown: { skills: { skillFrontmatter: [{ name: 'tdd', source: 'userSettings', tokens: 9 }] } } } },
  }))
  await joined($)
  const first: any = await $.prompt.submit({ text: 'test the refund amount' } as any)
  const said = first.context.join('\n')
  expect(said).toContain('Refund amounts are in cents')
  expect(said).toContain('- tdd: ')
  expect(said).not.toContain('gone')
  // Nobody here has agreed to this one yet.
  expect(said).not.toContain('Rename everything')
  const second: any = await $.prompt.submit({ text: 'test the refund amount' } as any)
  expect(second.context ?? []).toEqual([])
})

test('a decision about a file arrives when Claude opens it', async ($, on) => {
  machine(on, [], [], [], REMEMBERED)
  await joined($)
  const ran: any = await $.tool.call({ tool: 'Read', file_path: '/code/shop/src/sign.ts' } as any)
  expect((ran.context ?? []).join()).toContain('Only sign.ts talks')
})

test('a person agrees from the prompt', async ($, on) => {
  const ran = machine(on, [], [], [], REMEMBERED)
  await joined($)
  const said = await doom($, 'agree bb22')
  expect(said.text).toBe('Agreed.')
  expect(ran.some(argv => argv.slice(1).join(' ') === 'agree -- bb22')).toBe(true)
})

test('teammates learn which files this conversation holds, until it is shortened', async ($, on) => {
  const ran = machine(on, [], [], [], REMEMBERED)
  on('session.id', () => ({ value: 's1' }))
  on('session.compact', (_: any, e: any) => ({ messages: e.messages }))
  await joined($)
  const read = (file_path: string, more = {}) =>
    $.tool.call({ tool: 'Read', file_path, ...more } as any)
  const told = async () => {
    ran.length = 0
    await $.tool.call({ tool: 'Edit', file_path: '/code/shop/a.ts', old_string: 'a', new_string: 'b' } as any)
    return ran.find(argv => argv[1] === 'sync')?.filter(word => word.startsWith('--')) ?? []
  }
  await read('/code/shop/pay.ts')
  await read('/code/shop/sub.ts', { agentId: 'helper' })
  const first = await told()
  expect(first).toContain('--by=s1')
  expect(first).toContain('--read=/code/shop/pay.ts')
  expect(first).not.toContain('--read=/code/shop/sub.ts')
  await $.session.compact({
    trigger: 'manual',
    messages: [{ role: 'user', text: 'so far', toolUses: [] }],
  } as any)
  expect(await told()).not.toContain('--read=/code/shop/pay.ts')
})

test('what a teammate sends is looked at as it arrives', async ($, on) => {
  const file = '/code/shop/.git/doom/arrived'
  const team = { now: { ...(REMEMBERED.now as object), arrived: { file, mark: '7' } } }
  const ran = machine(on, [], [], [], team)
  let mark = '7'
  let ticks = 0
  // Each second passes in a moment, for as long as this test needs.
  TIMER.each = async ms => {
    if (ms !== 1000 || ++ticks > 40) return { deny: 'not in this test' }
    await new Promise(done => setTimeout(done, 5))
    return { value: undefined }
  }
  on('fs.read', (_: any, e: any) => (e.path === file ? { value: mark } : { deny: 'no such file' }))
  const syncs = () => ran.filter(argv => argv[1] === 'sync').length
  await start($)
  await new Promise(done => setTimeout(done, 60))
  expect(syncs()).toBe(1)
  // Looked at once, even while doom still tells of the older one.
  mark = '8'
  await new Promise(done => setTimeout(done, 200))
  TIMER.each = undefined
  expect(syncs()).toBe(2)
})

test('an edit is sent to teammates soon after', async ($, on) => {
  const ran = machine(on, [], [], [], REMEMBERED)
  const waits: number[] = []
  on('clock.after', async (_: any, e: any) => {
    waits.push(e.ms)
    await new Promise(done => setTimeout(done, e.ms / 100))
    return { value: undefined }
  })
  await joined($)
  ran.length = 0
  const edit = { tool: 'Edit', file_path: '/code/shop/a.ts', old_string: 'a', new_string: 'b' }
  await $.tool.call({ tool: 'Bash', command: 'ls' } as any)
  await Promise.all([$.tool.call(edit as any), $.tool.call(edit as any)])
  await new Promise(done => setTimeout(done, 200))
  expect(waits).toEqual([8000, 2000])
  expect(ran.filter(argv => argv[1] === 'sync' && !argv.includes('--local')).length).toBe(1)
})

test('a window that was open during an update is told how to use it', async ($, on) => {
  machine(on, [], [])
  const said: string[] = []
  let ticks = 0
  let version = '0.1.2'
  on('fs.read', (_: any, e: any) =>
    e.path.endsWith('plugin.json') ? { value: JSON.stringify({ version }) } : { deny: 'not here' },
  )
  on('ui.toast', (_: any, e: any) => {
    said.push(e.text)
    return { value: undefined }
  })
  TIMER.each = async ms => {
    if (ms !== 30_000 || ++ticks > 80) return { deny: 'not in this test' }
    await new Promise(done => setTimeout(done, 5))
    return { value: undefined }
  }
  await start($)
  await new Promise(done => setTimeout(done, 60))
  expect(said).toEqual([])
  version = '0.1.3'
  await new Promise(done => setTimeout(done, 150))
  TIMER.each = undefined
  expect(said).toEqual(['doominator was updated to 0.1.3. To use it in this window, type /reload-plugins'])
})

test('a new version is announced, and one command gets it', async ($, on) => {
  const ran = machine(on, [], [])
  const said: string[] = []
  on('ui.toast', (_: any, e: any) => {
    said.push(e.text)
    return { value: undefined }
  })
  await start($)
  await new Promise(done => setTimeout(done, 50))
  expect(said).toEqual([])
  NEWER.version = '0.9.0'
  await start($)
  await new Promise(done => setTimeout(done, 50))
  NEWER.version = ''
  expect(said.join()).toContain('doominator 0.9.0 is out')
  expect((await doom($, 'update')).text).toBe('Updated.')
  expect(ran.some(argv => argv[1] === 'update' && argv.length === 2)).toBe(true)
})

test('doom hears where this conversation works, once', async ($, on) => {
  const ran = machine(on, [], [], [], REMEMBERED)
  await joined($)
  const told = async (input: any) => {
    ran.length = 0
    await $.tool.call(input)
    await $.tool.call({ tool: 'Edit', file_path: '/code/shop/a.ts', old_string: 'a', new_string: 'b' } as any)
    return ran.filter(argv => argv[1] === 'sync').flatMap(argv => argv.filter(word => word.startsWith('--at=')))
  }
  const bash = (command: string) => told({ tool: 'Bash', command })
  const edit = '--at=/code/shop/a.ts'
  expect(await bash('S=/tmp/x; cd ~/code/side; python3 - <<E')).toEqual(['--at=~/code/side', edit])
  expect(await bash('git -C "/code/my side" status && (cd ../other)')).toEqual(['--at=/code/my side', '--at=../other', edit])
  expect(await bash('ls -la; echo abcd /code/elsewhere')).toEqual([edit])
  // Looking at a file elsewhere is not working there; a helper's edit is.
  expect(await told({ tool: 'Read', file_path: '/code/third/b.ts' })).toEqual([edit])
  expect(await told({ tool: 'Write', file_path: '/code/third/b.ts', content: '', agentId: 'helper' })).toContain('--at=/code/third/b.ts')
})

test('a private note reaches Claude without a team, marked as private', async ($, on) => {
  OWN.push({ ...memo('me-1', 'agreed', 'Explain refunds simply'), scope: 'me' })
  try {
    const ran = machine(on, [], [], [], undefined, { skills: [], notes: ['me-1'] })
    await doom($, 'note Explain refunds simply')
    expect(ran.some(argv => argv.slice(1).join(' ') === 'note -- Explain refunds simply')).toBe(true)
    const sent: any = await $.prompt.submit({ text: 'explain the refund' } as any)
    const said = sent.context.join('\n')
    expect(said).toContain('- Explain refunds simply (me-1)')
    expect(said).toContain("Don't pass them on to teammates")
    expect(said).not.toContain('team agreed')
  } finally {
    OWN.length = 0
  }
})

const called = ($: any, input: object) => $.tool.call({ tool: 'mcp__doom__remember', ...input })

test('Claude saves a private note by itself, and the person sees it', async ($, on) => {
  const ran = machine(on, [], [], [])
  const toasts: string[] = []
  on('ui.toast', (_: any, e: any) => { toasts.push(e.text); return { value: undefined } })
  await called($, { text: 'Explain things simply', for: 'me', when: 'always' })
  expect(ran.some(argv => argv.slice(1).join(' ') === 'note --noticed -- Explain things simply')).toBe(true)
  await called($, { text: 'Refunds are in cents', for: 'me', when: 'fits', replaces: 'me-12345678' })
  expect(ran.some(argv => argv.slice(1).join(' ') === 'note --noticed --when-it-fits --replaces=me-12345678 -- Refunds are in cents')).toBe(true)
  expect(toasts.join()).toContain('Explain things simply')
})

test('Claude is nudged to remember only when the request sounds lasting', async ($, on) => {
  const fits = { skills: [], notes: [], lasting: true }
  machine(on, [], [], [], undefined, fits)
  const first: any = await $.prompt.submit({ text: 'From now on use pnpm' } as any)
  expect(first.context.join()).toContain('remember tool')
  fits.lasting = false
  const second: any = await $.prompt.submit({ text: 'Add a button' } as any)
  expect((second.context ?? []).join()).not.toContain('remember tool')
})

test('a note about how to work is given once in every conversation', async ($, on) => {
  OWN.push({ ...memo('me-1', 'agreed', 'Explain things simply'), scope: 'me', always: true })
  OWN.push({ ...memo('me-2', 'agreed', 'Refunds are in cents'), scope: 'me', always: false })
  try {
    machine(on, [], [], [], undefined, { skills: [], notes: [] })
    const sent: any = await $.prompt.submit({ text: 'add a logo' } as any)
    expect(sent.context.join()).toContain('Explain things simply')
    expect(sent.context.join()).not.toContain('cents')
    const again: any = await $.prompt.submit({ text: 'make it bigger' } as any)
    expect((again.context ?? []).join()).not.toContain('Explain')
  } finally {
    OWN.length = 0
  }
})

test('a private note needs no permission, and one for teammates does', async ($, on) => {
  on('tool.check', () => ({ decision: 'ask' }))
  machine(on, [], [], [])
  const check = async (who: string) =>
    (await $.tool.check({ tool: 'mcp__doom__remember', input: { text: 'x', for: who } } as any)).decision
  expect(await check('me')).toBe('allow')
  expect(await check('project')).toBe('ask')
  expect(await check('everywhere')).toBe('ask')
})

test('finds its program and the page on every system', async () => {
  expect(program('/Users/maya/doom')).toBe('/Users/maya/doom/bin/doom')
  expect(program('C:\\Users\\maya\\doom')).toBe('C:\\Users\\maya\\doom/bin/doom.exe')
  expect(door('http://127.0.0.1:4666/#abc\n')).toEqual({ url: 'http://127.0.0.1:4666', secret: 'abc' })
  expect(step('Read', { file_path: 'C:\\shop\\cart.py' })).toBe('Read cart.py')
})

test('only what the person typed shows as theirs', () => {
  const notice =
    '[SYSTEM NOTIFICATION - NOT USER INPUT]\nNot a message.\n\n<task-notification>\n<task-id>b1</task-id>\n<summary>Background command "Run the tests" completed</summary>\n</task-notification>'
  expect(heard(notice)).toEqual([{ role: 'step', text: 'Background command "Run the tests" completed' }])
  expect(heard(`${notice}\n\nand then?`).at(-1)).toEqual({ role: 'you', text: 'and then?' })
  expect(heard('This session is being continued from a previous conversation that ran out.\nSummary: ...')).toEqual([
    { role: 'step', text: 'Summed up the conversation so far' },
  ])
  expect(heard('<command-name>/doom</command-name>\n<command-args>invite</command-args>')).toEqual([{ role: 'you', text: '/doom invite' }])
  expect(heard('<local-command-stdout>done</local-command-stdout>')).toEqual([])
  expect(heard('<pasted_content id="a1">\nerror 404\n</pasted_content id="a1">\nwhy?')).toEqual([{ role: 'you', text: 'error 404\n\nwhy?' }])
  expect(heard('Use a < b here')).toEqual([{ role: 'you', text: 'Use a < b here' }])
})

test('a command shows what it is for, with the command underneath', () => {
  expect(told('Bash', { command: 'cd /x && cargo test', description: 'Run the tests' })).toBe('Run the tests\nRan cargo test')
  expect(told('Bash', { command: 'ls' })).toBe('Ran ls')
  expect(told('Bash', { command: 'cd /x; ls' })).toBe('Ran ls')
  expect(step('Skill', { skill: 'git' })).toBe('Loaded the git skill')
  expect(step('Agent', { description: 'Find the tests' })).toBe('Started a helper: Find the tests')
  expect(step('WebSearch', { query: 'rust ipc' })).toBe('Searched the web for rust ipc')
  expect(step('mcp__claude-in-chrome__browser_batch', {})).toBe('Used claude in chrome: browser batch')
  expect(told('Read', { file_path: '/shop/cart.py' })).toBe('Read cart.py')
})

const FIT = {
  id: 'f1',
  root: '/code/shop',
  with: 'main',
  who: 'main',
  lead: true,
  title: 'Coupons',
  files: { 'cart.py': 2 },
  stage: 'ready',
  step: 'testing',
  said: 'Tax and coupons work together.',
  tests: { passed: true, count: 4, before: null },
  question: null,
  mine: null,
  theirs: null,
  error: null,
}
const fitted = (ran: string[][]) => ran.filter(argv => argv[1] === 'fit').map(argv => argv.slice(2))
const band = async ($: any) => $.ui.mount({ ...BAND, surface: 'terminal' } as any)
const quietTeam = (more: object = {}) => {
  const now = TEAM('fit', 'clash')
  return { now: { ...now, people: now.people.map(one => ({ ...one, at: NOW - 100 })), todo: [{ id: 'fit:new:ab:m1', kind: 'fit', who: 'Arjun', text: '' }], ...more } }
}

test('work that no longer fits main is fitted with one press', async ($, on) => {
  const ran = machine(on, [`${NOW}\torigin/main\t\tMaya`], ['origin/main'])
  on('session.cwd', () => ({ value: '/code/shop' }))
  await doom($)
  const ui = await band($)
  expect(await ui.find({ type: 'Text', text: /no longer fits main, in 1 file/ })).toBeTruthy()
  await ui.press({ key: 'fit' } as any)
  expect(fitted(ran)).toContainEqual(['start'])
  await ui.unmount()
})

test('a result is used or dropped only by a press', async ($, on) => {
  const ran = machine(on, [], [])
  on('session.cwd', () => ({ value: '/code/shop/src' }))
  JOINED.list = [{ ...FIT, root: '/code/other', said: 'not here' }, FIT]
  await doom($, 'fit')
  const ui = await band($)
  expect(await ui.find({ type: 'Text', text: /fit together\. 4 tests passed\./ })).toBeTruthy()
  expect(fitted(ran).some(([word]) => word === 'use')).toBe(false)
  await ui.press({ key: 'use' } as any)
  expect(fitted(ran)).toContainEqual(['use', 'f1'])
  await ui.unmount()
  JOINED.list = []
})

test('a result says so when its tests fail or there are none', async ($, on) => {
  machine(on, [], [])
  on('session.cwd', () => ({ value: '/code/shop' }))
  for (const [tests, said] of [
    [{ passed: false, count: null, before: true }, /A test still fails/],
    [{ passed: false, count: null, before: false }, /already failed before/],
    [null, /nothing was tested/],
  ] as const) {
    JOINED.list = [{ ...FIT, tests }]
    await doom($, 'fit')
    const ui = await band($)
    expect(await ui.find({ type: 'Text', text: said })).toBeTruthy()
    await ui.unmount()
  }
  JOINED.list = []
})

test('a question shows its outcomes as buttons', async ($, on) => {
  const ran = machine(on, [], [])
  on('session.cwd', () => ({ value: '/code/shop' }))
  JOINED.list = [{ ...FIT, stage: 'question', question: { text: 'What does the customer pay?', options: ['$12. You wanted it', '$10.50. Maya wanted it'] } }]
  await doom($, 'fit')
  const ui = await band($)
  expect((await ui.find({ key: 'choose:1' } as any))?.props?.label).toBe('$10.50')
  await ui.press({ key: 'choose:1' } as any)
  expect(fitted(ran)).toContainEqual(['choose', 'f1', '1'])
  await ui.unmount()
  JOINED.list = []
})

test('agents settle things by themselves only after one yes', async ($, on) => {
  const asked: string[] = []
  const team = quietTeam({ may_try: false })
  const ran = machine(on, [], [], asked, team)
  await start($)
  await settled(() => fitted(ran).length > 0)
  const went = () => fitted(ran).filter(([word]) => word === 'go')
  expect(went()).toEqual([])
  const ui = await band($)
  await ui.press({ key: 'allow' } as any)
  expect(fitted(ran)).toContainEqual(['allow'])
  ;(team.now as any).may_try = true
  await start($)
  await start($)
  await settled(() => went().length > 0)
  expect(went()).toEqual([['go', '--', 'fit:new:ab:m1']])
  // It runs outside this conversation, which hears nothing of it.
  expect(asked).toEqual([])
  await ui.unmount()
})

test('a teammate whose work still changes is left alone', async ($, on) => {
  const now = quietTeam({ may_try: true }).now
  const ran = machine(on, [], [], [], { now: { ...now, people: now.people.map(one => ({ ...one, at: NOW - 5 })) } })
  await start($)
  await settled(() => fitted(ran).length > 0)
  await new Promise(done => setTimeout(done, 40))
  expect(fitted(ran).some(([word]) => word === 'go')).toBe(false)
})

test('the session that joins work is left alone', async ($, on) => {
  const ran = machine(on, TWO, ['origin/arjun'], [], quietTeam({ may_try: true }))
  on('env.get', (_: any, e: any) => ({ value: e.name === 'DOOM_FIT' ? '1' : '/home/maya' }))
  await start($)
  await $.prompt.submit({ text: 'join these' } as any)
  await $.tool.call({ tool: 'Edit', file_path: '/x/a.ts', old_string: 'a', new_string: 'b' } as any)
  await new Promise(done => setTimeout(done, 40))
  expect(ran.filter(argv => argv[0]?.endsWith('/doom'))).toEqual([])
})
