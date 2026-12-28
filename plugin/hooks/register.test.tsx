import { expect, test } from 'claude-code/testing'

const NOW = 1_800_000_000
const BAND = {
  plugin: 'doom',
  component: 'AbovePrompt',
  props: { hasSurvey: false },
} as const
const CLASH =
  'Clashes with origin/arjun:\n  auth.ts: you both change `signIn`\nWorth knowing:\n  a.ts: minor\n'

// Stands in for the machine: git's list of branches, and the doom program.
const machine = (on: any, refs: string[], clashing: string[]) => {
  const ran: string[][] = []
  on('command.register', () => ({ value: { command: 'doom' } }))
  on('session.start', (_: any, e: any) => ({ cwd: e.cwd }))
  on('clock.now', () => ({ value: NOW * 1000 }))
  on('prompt.submit', (_: any, e: any) => ({ text: e.text, context: e.context }))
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
      `${NOW} origin/arjun`,
      `${NOW} origin/mine`,
      `${NOW} origin/HEAD refs/remotes/origin/main`,
      `${NOW - 60 * 86400} origin/ancient`,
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
  expect((await doom($)).text).toContain('git fetch')
})

test('the row shows a clash, and stays away without one', async ($, on) => {
  machine(on, [`${NOW} origin/arjun`], ['origin/arjun'])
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
  machine(on, [`${NOW} origin/priya`], [])
  await doom($)
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' } as any)
  expect(await ui.find({ type: 'Text', text: /doom/ })).toBe(undefined)
  await ui.unmount()
})

test('Claude is told once about a clash', async ($, on) => {
  machine(on, [`${NOW} origin/arjun`], ['origin/arjun'])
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
