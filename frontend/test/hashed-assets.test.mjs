// The build's check that everything under assets/ is named by its content's hash, which the server's year-long
// caching of /assets/ rests on.
import assert from 'node:assert/strict'
import test from 'node:test'

import { unhashedAssets } from '../scripts/hashed-assets.ts'

test('a file under assets/ without a hash in its name is told; hashed files and files elsewhere are not', () => {
  assert.deepEqual(unhashedAssets([
    'index.html', 'about.html', 'manifest.webmanifest',
    'assets/index-DOiU01K7.js', 'assets/recorder-worklet-DDURFtLb.js', 'assets/geist-latin-wght-normal-Dm3htQBi.woff2', 'assets/compose-off-thread.worker-07uONpoU.js',
    'assets/plain.js', 'assets/logo.svg',
  ]), ['assets/plain.js', 'assets/logo.svg'])
})
