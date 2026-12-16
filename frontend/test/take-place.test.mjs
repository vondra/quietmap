// Where a take is filed, from the fixes the phone gave around it and who opened its place.
import assert from 'node:assert/strict'
import test from 'node:test'

import { placeOfATake, whereStood } from '../src/lib/take-place.ts'

const A = { lat: 50.10188, lng: 14.32718 }
/** `metres` north of A. */
const north = metres => ({ lat: A.lat + metres / 111_320, lng: A.lng })
const fix = (at, accuracyM, time) => ({ ...at, accuracyM, time })
/** The take's first sample. */
const FROM = 10_000

test('the phone stood where its latest fix of the take\'s own time says, not where a sharper one said before', () => {
  // 8 m at the start, then 25 and 40 m at the corner walked to.
  const walked = [fix(A, 8, FROM + 500), fix(north(700), 25, FROM + 30_000), fix(north(705), 40, FROM + 60_000)]
  assert.deepEqual(whereStood(walked, FROM), { ...north(705), accuracyM: 40 })
  // A fix from the browser's question, before the first sample, does not count against one of the take.
  assert.deepEqual(whereStood([fix(A, 8, FROM - 3000), fix(north(200), 15, FROM + 2000)], FROM), { ...north(200), accuracyM: 15 })
})

test('a take too short for a fix of its own has the newest from before it; one without any has none', () => {
  assert.deepEqual(whereStood([fix(north(700), 12, FROM - 1000)], FROM), { ...north(700), accuracyM: 12 })
  assert.equal(whereStood([], FROM), null)
})

test('a fix coarser than a street block counts when the take has no better, and a better earlier one goes before it', () => {
  assert.deepEqual(whereStood([fix(north(400), 120, FROM + 5000)], FROM), { ...north(400), accuracyM: 120 })
  assert.deepEqual(whereStood([fix(north(400), 20, FROM + 1000), fix(north(380), 300, FROM + 5000)], FROM), { ...north(400), accuracyM: 20 })
})

test('a take at the place the phone opened is filed where the phone stood, beyond a place\'s width and the fix\'s accuracy', () => {
  assert.deepEqual(placeOfATake(A, true, { ...north(700), accuracyM: 40 }), north(700))
  assert.deepEqual(placeOfATake(A, true, { ...north(400), accuracyM: 120 }), north(400))
  // Within the fix's own accuracy, or a place's width, the phone may stand at the place still.
  assert.equal(placeOfATake(A, true, { ...north(90), accuracyM: 120 }), A)
  assert.equal(placeOfATake(A, true, { ...north(20), accuracyM: 5 }), A)
  assert.equal(placeOfATake(A, true, null), A)
})

test('the fix\'s accuracy is compared as the phone gave it: 40.2 m off with 40.4 m of accuracy is the place still', () => {
  assert.equal(placeOfATake(A, true, { ...north(40.2), accuracyM: 40.4 }), A)
  assert.deepEqual(placeOfATake(A, true, { ...north(40.6), accuracyM: 40.4 }), north(40.6))
})

test('a place the visitor opened by hand keeps its takes, however near the phone\'s or far from the phone', () => {
  const byHand = north(20)
  assert.equal(placeOfATake(byHand, false, { ...north(700), accuracyM: 5 }), byHand)
})
