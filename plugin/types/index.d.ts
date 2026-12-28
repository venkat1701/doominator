export type Clash = { branch: string; lines: string[] }

export type Person = {
  branch: string
  who: string
  /** When they last committed, in seconds. */
  at: number
  state: 'clash' | 'clear' | 'unknown'
  lines: string[]
}

declare module 'claude-code' {
  interface PluginState {
    doom: {
      people: Shaped<Person[]>
      told: string
      hidden: string
      picked: string
      view: 'people' | 'map'
    }
  }
}
