export type Clash = { branch: string; lines: string[] }

declare module 'claude-code' {
  interface PluginState {
    doom: { clashes: Clash[]; told: string; hidden: string }
  }
}
