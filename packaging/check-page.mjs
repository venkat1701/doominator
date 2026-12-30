// The page is one file with its script inside, so nothing else would notice a
// mistake that stops the script and leaves the page blank.
import { readFileSync } from 'node:fs'
import { Script } from 'node:vm'

const page = readFileSync('crates/doom-cli/src/ui.html', 'utf8')
const scripts = [...page.matchAll(/<script[^>]*>([^]*?)<\/script>/g)]
if (scripts.length === 0) throw new Error('the page has no script')
for (const [, text] of scripts) new Script(text, { filename: 'ui.html' })
console.log('the page script is sound')
