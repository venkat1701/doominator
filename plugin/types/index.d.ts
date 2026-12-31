export type Clash = { branch: string; lines: string[] }

export type Person = {
  branch: string
  who: string
  /** When they last committed, in seconds. */
  at: number
  state: 'clash' | 'talking' | 'agreed' | 'clear' | 'unknown'
  lines: string[]
  /** Whether their agent can talk to this one. */
  isConnected?: boolean
  /** What the two agents plan or agreed. */
  plan?: string
  /** The latest messages between the two agents. */
  said?: string[]
}

/** A file someone is changing, and the named pieces in it. */
export type Touch = { path: string; names: string[] }

/** The turns doominator started here, and every token they used. */
export type Spent = { turns: number; tokens: number }

/** How two people's agents are getting on. People are named by device. */
export type Link = {
  between: [string, string]
  state: 'clash' | 'waiting' | 'agreed' | 'written' | 'people' | 'settled'
  turn: string | null
  about: string[]
  /** How many files around the clash each one's agent has read. */
  opened: [number, number]
  said: { from: string; act: string; text: string }[]
}

/** Something the team decided, or was asked to. */
export type Memo = {
  /** Given in every conversation, not only when it fits. */
  always?: boolean
  scope: 'project' | 'everywhere' | 'me'
  id: string
  text: string
  who: string
  state: 'agreed' | 'yours' | 'waiting'
  waiting: string[]
  forget: boolean
}

/** Two sides' work being joined in a separate copy, as `doom fit list` has it. */
export type Fit = {
  id: string
  root: string
  /** `main`, or a teammate's device. */
  with: string
  who: string
  lead: boolean
  title: string | null
  files: Record<string, number>
  stage: 'working' | 'waiting' | 'question' | 'ready' | 'used' | 'failed'
  step: string
  said: string
  tests: { passed: boolean; count: number | null; before: boolean | null } | null
  question: { text: string; options: string[] } | null
  mine: number | null
  theirs: number | null
  error: string | null
}

/** What `doom sync --json` prints. */
export type Team = {
  me: string
  device: string
  root: string
  places?: string[]
  /** What teammates see this person working on. */
  doing: { text: string | null; hidden: boolean; held: boolean }
  touching: Touch[]
  fresh: boolean
  /** A file that changes each time a teammate's work arrives directly. */
  arrived?: { file: string; mark: string } | null
  /** This person's work against the main line. */
  main?: {
    branch: string
    clashes: string[]
    landed?: { title: string; at: number }[]
  } | null
  /** Whether agents may settle things in a separate copy by themselves. */
  may_try?: boolean
  /** Set when teammates' computers connect to each other directly. */
  direct?: {
    online: boolean
    /** By device. */
    people: Record<string, { online: boolean; direct: boolean }>
    asking: { who: string; code: string }[]
  } | null
  people: {
    who: string
    device: string
    at: number
    doing: string | null
    touching: Touch[]
    clashes: string[]
    /** Between their work and the main line. */
    main?: string[]
    main_fit?: { stage: Fit['stage']; step: string } | null
    is_asked?: boolean
    state: 'clear' | 'clash' | 'waiting' | 'agreed' | 'people'
    plan: string | null
    said: string[]
  }[]
  links: Link[]
  memory: Memo[]
  todo: { id: string; kind: string; who: string; text: string }[]
}

declare module 'claude-code' {
  interface PluginState {
    doom: {
      people: Shaped<Person[]>
      told: string
      team: Shaped<Team | null>
      given: string[]
      hinted: string[]
      recalled: string[]
      /** Memory that is not about one project. */
      own: Shaped<Memo[]>
      spent: Shaped<Spent>
      hidden: string
      fits: Shaped<Fit[]>
      picked: string
      view: 'people' | 'map'
      /** The file whose clashes are unfolded in the panel. */
      unfolded: string
    }
  }
}
