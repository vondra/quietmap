// Refuses a build into a folder that is a link: frontend/dist links to the served build once a deploy has
// replaced it with one rename, and a build there would empty the served build and rewrite it in place. A
// build goes beside it instead, into the folder BUILD_OUT_DIR names.
import { lstatSync } from 'node:fs'
import { resolve } from 'node:path'
import type { Plugin } from 'vite'

export function refuseBuildIntoLink(): Plugin {
  return {
    name: 'refuse-build-into-link',
    apply: 'build',
    configResolved({ root, build }) {
      const outDir = resolve(root, build.outDir)
      if (lstatSync(outDir, { throwIfNoEntry: false })?.isSymbolicLink()) {
        throw new Error(`${outDir} links to the served build: build beside it with BUILD_OUT_DIR=dist-NAME`)
      }
    },
  }
}
