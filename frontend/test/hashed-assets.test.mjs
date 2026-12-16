// The build's check that assets/ holds only what the build named by its content's hash, which the server's
// year-long caching of /assets/ rests on.
import assert from 'node:assert/strict'
import test from 'node:test'

import { unhashedAssets } from '../scripts/hashed-assets.ts'

const BUILT = ['index.html', 'assets/index-DOiU01K7.js', 'assets/recorder-worklet-DDURFtLb.js', 'assets/geist-latin-wght-normal-Dm3htQBi.woff2', 'assets/plain.js']

test('a file in assets/ that the build did not write, or wrote without a hash, is told', () => {
  // config.json and icon-standard.svg as copied from public/assets/: the second looks hashed and is not the build's.
  assert.deepEqual(
    unhashedAssets(['index-DOiU01K7.js', 'recorder-worklet-DDURFtLb.js', 'geist-latin-wght-normal-Dm3htQBi.woff2', 'plain.js', 'config.json', 'icon-standard.svg'], BUILT),
    ['assets/plain.js', 'assets/config.json', 'assets/icon-standard.svg'],
  )
})
