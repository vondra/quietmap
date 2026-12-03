// A build into a link, the served build that frontend/dist links to after a deploy, is refused before
// anything is written; a build into a folder, a missing one or one named by BUILD_OUT_DIR goes on.
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

import { refuseBuildIntoLink } from '../scripts/build-out-dir.ts'

test('a build into the link to the served build is refused; into a folder or a new one it goes on', (t) => {
  const root = mkdtempSync(join(tmpdir(), 'qm-build-out-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  mkdirSync(join(root, 'dist-20261203T130000Z-91d46319-a1b2c3'))
  symlinkSync('dist-20261203T130000Z-91d46319-a1b2c3', join(root, 'dist'))
  mkdirSync(join(root, 'dist.check'))
  const plugin = refuseBuildIntoLink()
  assert.equal(plugin.apply, 'build')
  const resolved = outDir => plugin.configResolved({ root, build: { outDir } })
  assert.throws(() => resolved('dist'), /links to the served build: build beside it with BUILD_OUT_DIR/)
  assert.throws(() => resolved(join(root, 'dist')), /links to the served build/)
  for (const outDir of ['dist.check', 'dist-20261203T130000Z-91d46319-a1b2c3', 'dist-new', join(root, 'elsewhere')]) {
    assert.doesNotThrow(() => resolved(outDir), outDir)
  }
})
