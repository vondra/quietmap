// Refuses a build whose assets/ holds anything but what the build itself named by its content's hash: the
// server lets a browser keep everything under /assets/ for a year (server/src/web.ts), so a file there
// under a plain name, the build's own or one copied from public/assets/, would stay as it was in every
// browser that had it. Read from the finished folder, after the public files are in it.
import { existsSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import type { Plugin } from 'vite'

/** Vite's hash: eight characters before the extension. */
const HASHED = /-[\w-]{8}\.[a-z0-9]+$/

/** The files of assets/ (`found`, their names) that the build did not write (`built`, paths from the
 *  build's folder) or that carry no hash. */
export const unhashedAssets = (found: string[], built: string[]) =>
  found.map(name => `assets/${name}`).filter(path => !built.includes(path) || !HASHED.test(path))

export function hashedAssets(): Plugin {
  return {
    name: 'hashed-assets',
    apply: 'build',
    writeBundle({ dir }, bundle) {
      const assets = join(dir!, 'assets')
      const plain = unhashedAssets(existsSync(assets) ? readdirSync(assets, { recursive: true }) as string[] : [], Object.keys(bundle))
      if (plain.length) this.error(`assets/ holds files not named by their content's hash, which browsers would keep for a year: ${plain.join(', ')}`)
    },
  }
}
