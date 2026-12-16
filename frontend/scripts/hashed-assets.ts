// Refuses a build whose assets/ holds a file not named by its content's hash: the server lets a browser
// keep everything under /assets/ for a year (server/src/web.ts), so a file there under a plain name would
// stay as it was in every browser that had it.
import type { Plugin } from 'vite'

/** Vite's hash: eight characters before the extension. */
const HASHED = /-[\w-]{8}\.[a-z0-9]+$/

/** The files of `names` under assets/ that carry no hash. */
export const unhashedAssets = (names: string[]) => names.filter(name => name.startsWith('assets/') && !HASHED.test(name))

export function hashedAssets(): Plugin {
  return {
    name: 'hashed-assets',
    apply: 'build',
    generateBundle(_options, bundle) {
      const plain = unhashedAssets(Object.keys(bundle))
      if (plain.length) this.error(`assets/ holds files not named by their content's hash, which browsers would keep for a year: ${plain.join(', ')}`)
    },
  }
}
