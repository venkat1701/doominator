import { expect, test } from 'claude-code/testing'

const NOW = 1_800_000_000
const BAND = {
  plugin: 'doom',
  component: 'AbovePrompt',
  props: { hasSurvey: false },
} as const
const CLASH =
  'Clashes with origin/arjun:\n  auth.ts: you both change `signIn`\nWorth knowing:\n  a.ts: minor\n'

const PANEL_OPENS: string[] = []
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

// Stands in for the machine: git's list of branches, and the doom program.
const machine = (
  on: any,
  refs: string[],
  clashing: string[],
  asked: readonly string[] = [],
) => {
  const ran: string[][] = []
  on('ui.open', () => ({ value: { isPlaced: asked === PANEL_OPENS } }))
  on('command.register', () => ({ value: { command: 'doom' } }))
  on('session.start', (_: any, e: any) => ({ cwd: e.cwd }))
  on('clock.every', () => ({ deny: 'no timers in this test' }))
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
    if (e.argv[1] === 'remote') return answer(0, 'origin\n')
    if (e.argv[1] === 'fetch') return answer(0, '')
    if (e.argv[1] === 'branch') return answer(0, 'mine\n')
    if (e.argv[1] === 'for-each-ref') return answer(0, refs.join('\n'))
    const branch = e.argv[3]
    return clashing.includes(branch)
      ? answer(1, CLASH)
      : answer(0, `No clash with ${branch}.\n`)
  })
  return ran
}
const start = ($: any) =>
  $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
const doom = ($: any, args = '') => $.command.run({ command: 'doom', args })

test('checks only teammates recent branches', async ($, on) => {
  const ran = machine(
    on,
    [
      `${NOW}\torigin/arjun\t\tArjun Rao`,
      `${NOW}\torigin/mine\t\tMe`,
      `${NOW}\torigin/HEAD\trefs/remotes/origin/main\tMe`,
      `${NOW - 60 * 86400}\torigin/ancient\t\tOld`,
    ],
    ['origin/arjun'],
  )
  const answer = await doom($)
  expect(answer.text).toContain('you both change `signIn`')
  const checked = ran.filter(argv => argv[1] === 'clash').map(argv => argv[3])
  expect(checked).toEqual(['origin/arjun'])
})

test('one named branch is checked alone', async ($, on) => {
  machine(on, [], [])
  expect((await doom($, 'their-branch')).text).toBe(
    'No clash with their-branch.',
  )
})

test('says what to do when there is no branch to check', async ($, on) => {
  machine(on, [], [])
  expect((await doom($)).text).toContain('/doom their-branch')
})

test('the row shows a clash, and stays away without one', async ($, on) => {
  machine(on, [`${NOW}\torigin/arjun\t\tArjun Rao`], ['origin/arjun'])
  for (const surface of ['terminal', 'desktop'] as const) {
    await doom($)
    const ui = await $.ui.mount({ ...BAND, surface } as any)
    const row = await ui.find({ type: 'Text', text: /1 clash with/ })
    expect(row?.text).toBe('doom: 1 clash with origin/arjun')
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
  expect(ran.some(argv => argv[1] === 'clash')).toBe(true)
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
  for (const surface of ['terminal', 'desktop'] as const) {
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
  expect(await ui.find({ type: 'Text', text: /Nothing here clashes/ })).toBeDefined()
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
  expect((await doom($)).text).toBe('1 clash. The doom panel has the details.')
})

test('two branches by one person can be told apart', async ($, on) => {
  machine(on, [`${NOW}\torigin/a\t\tArjun`, `${NOW}\torigin/b\t\tArjun`], [])
  await doom($)
  const ui = await $.ui.mount({ ...PANEL, surface: 'terminal' } as any)
  const one = await ui.find({ type: 'Button', key: 'pick:origin/a' } as any)
  expect(JSON.stringify(one)).toContain('Arjun, origin/a')
  await ui.unmount()
})
