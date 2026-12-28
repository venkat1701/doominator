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

/** What `doom sync --json` prints. */
export type Team = {
  me: string
  fresh: boolean
  people: {
    who: string
    device: string
    at: number
    clashes: string[]
    state: 'clear' | 'clash' | 'waiting' | 'agreed' | 'people'
    plan: string | null
    said: string[]
  }[]
  todo: { id: string; kind: string; who: string; text: string }[]
}

declare module 'claude-code' {
  interface PluginState {
    doom: {
      people: Shaped<Person[]>
      told: string
      team: Shaped<Team | null>
      given: string[]
      hidden: string
      picked: string
      view: 'people' | 'map'
    }
  }
}
