// A military range's shots: the shots a year from the shots a day, and one shot's level here for
// each weapon class its record names, from the counted class's shot per band.
import assert from 'node:assert/strict'
import test from 'node:test'

import { heardText } from '../src/components/noise/heard.ts'
import { shotLevels, shotsPerYear, WEAPON_CLASSES, weaponWord } from '../src/components/noise/shots.ts'

const FLAT = [0, 0, 0, 0, 0, 0, 0, 0]
const table = [
  { class: 'rifle', single_shot_dba: 139.0, spectrum_db: FLAT },
  // 20 dB more at 63 Hz than the rifle and as much as it elsewhere, before each is scaled to its level.
  { class: 'howitzer', single_shot_dba: 163.0, spectrum_db: [20, 0, 0, 0, 0, 0, 0, 0] },
]

test('a shot of the counted class reads as its bands weigh, a band nothing arrives in left out', () => {
  // 50 dB in the 1 kHz band alone: A- and C-weighting are both zero there.
  const [shot] = shotLevels([null, null, null, null, 50, null, null, null], ['rifle'], table)
  assert.equal(shot.weapon, 'rifle')
  assert.ok(Math.abs(shot.dba - 50) < 1e-9 && Math.abs(shot.dbc - 50) < 1e-9)
})

test('another class of the record differs by the two classes\' spectra, band by band', () => {
  const bands = [40, 40, 40, 40, 40, 40, 40, 40]
  const [rifle, howitzer] = shotLevels(bands, ['rifle', 'howitzer'], table)
  // The howitzer's low band dominates in dB(C) and is weighted away in dB(A).
  assert.ok(howitzer.dba - rifle.dba > 20 && howitzer.dba - rifle.dba < 26, `${howitzer.dba} ${rifle.dba}`)
  assert.ok(howitzer.dbc - howitzer.dba > 10, `${howitzer.dbc} ${howitzer.dba}`)
  // A class the year's table lacks is left out; without the counted class there is nothing to tell.
  assert.deepEqual(shotLevels(bands, ['rifle', 'trebuchet'], table).map(level => level.weapon), ['rifle'])
  assert.deepEqual(shotLevels(bands, ['trebuchet', 'rifle'], table), [])
})

test('the year\'s table holds the classes the builder names, in words', () => {
  const names = WEAPON_CLASSES.map(weapon => weapon.class)
  for (const name of ['rifle', 'pistol', 'shotgun', 'howitzer', 'mortar']) assert.ok(names.includes(name), name)
  assert.equal(weaponWord('machine_gun'), 'machine gun')
  assert.equal(weaponWord('tank_gun'), 'tank gun')
})

test('a counted range\'s row tells its shots a year, any other that its shots are a typical range\'s', () => {
  assert.ok(Math.abs(shotsPerYear([1640.32, 136.41, 4.1]) - 365 * 1780.83) < 1e-6)
  const range = (shots, typical) => ({ weapons: 'rifle', events_per_day: [shots / 365, 0, 0], typical_shots: typical, firing_days: 166 })
  assert.equal(heardText('industrial', undefined, range(650_000, false)), '650k shots/yr')
  assert.equal(heardText('industrial', undefined, range(2_710_000, false)), '2.7M shots/yr')
  // Published firing days do not make a count: the row still says whose shots these are.
  assert.equal(heardText('industrial', undefined, range(1_330_000, true)), 'typical range')
  assert.equal(heardText('industrial', undefined, { source_type: 'factory' }), null)
})

test('a shot nothing of which arrived band by band has no level to tell', () => {
  assert.deepEqual(shotLevels([null, null, null, null, null, null, null, null], ['rifle', 'howitzer'], table), [])
})
