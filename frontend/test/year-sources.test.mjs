// Public metadata and release visibility cannot remove methods or leak acquisition details.
import assert from 'node:assert/strict'
import test from 'node:test'
import { existsSync, readFileSync } from 'node:fs'
import { readYears, renderYearSources, validatePublicManifest, observedLabel, REGIONS, PRIVATE_SOURCE_TEXT } from '../scripts/year-sources.ts'
import { selectMapYear } from '../scripts/generate-datasets.ts'
import { MAP_YEAR } from '../src/lib/map-year.ts'

const source = (id, region, public_ok = true) => ({ id, kind: 'prepare-road-counts', region, public_ok,
  publisher: id, url: 'https://example.org/counts', observed: { start: '1999', end: '2000' }, published: '2002', licence: 'CC0',
  depends_on: [], description: 'Counted traffic.' })
const manifest = () => ({ year: '2000', built: true, as_of: '2001-01-01', flows: { start: '2000-01-01', end: '2001-01-01' },
  inputs: [source('Local', 'CZ'), source('City', 'CZ:Prague'), source('Regional', 'europe'), source('Global', 'world'), source('Restricted records', 'CZ', false)], unavailable: [] })

test('local citations show observation and publication separately; common lists live once', () => {
  const m = manifest()
  const years = [{ name: m.year, manifest: m }]
  const text = renderYearSources('data-sources/europe/cz.md', years)
  for (const label of ['### 2000', 'Local', 'City', 'Restricted records', '1999 to 2000', 'Published 2002']) assert.ok(text.includes(label), label)
  for (const label of ['[Global]', '[Regional]']) assert.ok(!text.includes(label))
  assert.ok(renderYearSources('data-sources/europe/index.md', years).includes('[Regional]'))
  assert.ok(renderYearSources('data-sources.md', years).includes('[Global]'))
  m.built = false
  assert.ok(!renderYearSources('data-sources/europe/cz.md', years).includes('### 2000'))
})

test('a country uses the global model when its raw count is not selected for the map year', () => {
  const m = manifest()
  m.inputs.push({ ...source('Unused network', 'CZ'), kind: 'prepare-road-network' })
  m.inputs.push({ ...source('conversion', 'world'), kind: 'road-conversion', depends_on: [] })
  const years = [{ name: m.year, manifest: m }]
  let text = renderYearSources('data-sources/europe/cz.md', years)
  assert.ok(text.includes('No road count at or before this year is used for this country.'))
  assert.ok(!text.includes('[Local]'))
  assert.ok(!text.includes('[Unused network]'))
  m.inputs.at(-1).depends_on = ['City']
  text = renderYearSources('data-sources/europe/cz.md', years)
  assert.ok(!text.includes('No road count'))
  assert.ok(text.includes('[City]'))
  assert.ok(!renderYearSources('data-sources.md', years).includes('No road count'))
})

test('the public projection rejects private fields, leaked phrases, moving URLs and unknown kinds', () => {
  for (const leaked of ['private enrichment inventory', 'example-cache', 'paged storage', '/private/storage', '[latest]', 'table{01..47}.csv']) {
    const m = manifest(); m.inputs[0].description = leaked
    assert.throws(() => validatePublicManifest(m), /Private|unpinned/)
  }
  for (const [key, value] of [['path', 'somewhere'], ['kind', 'prepare-typo'], ['region', 'Atlantis'], ['url', 'https://example.org/latest.zip']]) {
    const m = manifest(); m.inputs[0][key] = value; assert.throws(() => validatePublicManifest(m))
  }
})

test('all real source regions have pages; built maps alone are published with their methods', () => {
  const years = readYears()
  for (const path of Object.values(REGIONS)) {
    assert.ok(existsSync(new URL(`../src/about/${path}.md`, import.meta.url)) || existsSync(new URL(`../src/about/${path}/index.md`, import.meta.url)), path)
  }
  for (const [page, method] of [['data-sources/asia/th.md', 'vehicle-kilometres'], ['data-sources/north-america/us.md', '## Roads']]) {
    const markdown = readFileSync(new URL(`../src/about/${page}`, import.meta.url), 'utf8')
    assert.ok(markdown.includes(method), page)
    const text = renderYearSources(page, years)
    for (const year of years) assert.equal(text.includes(`### ${year.name}`), year.manifest.built)
    assert.ok(!PRIVATE_SOURCE_TEXT.test(text))
  }
})

test('popup citations change with the same manifest and never borrow a different year', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  const years = readYears()
  const current = years.find(year => year.name === MAP_YEAR).manifest
  const copy = structuredClone(current)
  const input = copy.inputs.find(input => input.kind === 'road-reference-counts')
  input.publisher = 'Synthetic traffic survey'
  input.observed = { start: '1990', end: '1991' }
  input.url = 'https://example.org/edition-1991'
  assert.deepEqual(datasetCitations(copy)[31], ['Synthetic traffic survey', '1990 to 1991', 'counted', 'https://example.org/edition-1991'])
  copy.inputs = []
  assert.equal(datasetCitations(copy)[31], undefined)
  assert.deepEqual(datasetCitations(copy)[9012], ['Road-class model', '', 'proxy', ''])
})


test('the preparation page takes the national road priors and aircraft window from their inputs', async () => {
  const { renderClassPriors, renderAircraftWindows } = await import('../scripts/year-sources.ts')
  const years = readYears()
  const table = renderClassPriors(years)
  assert.ok(table.includes('| Czechia | Tertiary | 632 | 415 | 962 |'))
  const m = manifest(); m.flows.increment_days = ['2000-01-01', '2000-03-01']; m.flows.excluded_days = ['2000-02-01']
  const text = renderAircraftWindows([{ name: m.year, manifest: m }])
  assert.ok(text.includes('2000-01-01 to 2001-01-01') && text.includes('2 sample days') && text.includes('1 missing day): 2000-02-01'))
})


test('a city collection credits its common publisher once and model codes invent no observation year', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  const m = manifest()
  m.inputs = [source('eu-city-brno', 'CZ:Brno'), source('eu-city-vienna', 'AT:Vienna')]
  m.inputs[0].publisher = 'Brno; Shared traffic survey'
  m.inputs[1].publisher = 'Vienna; Shared traffic survey'
  m.inputs[0].observed = { start: '1990', end: '1991' }
  m.inputs[1].observed = { start: '1999', end: '1999' }
  const citations = datasetCitations(m)
  assert.deepEqual(citations[10], ['Shared traffic survey', '1990 to 1999', 'counted', 'https://example.org/counts'])
  assert.deepEqual(citations[9860], ['Road-class model', '', 'proxy', ''])
})


test('every established popup provenance code retains its citation', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  // Established baseline catalogue for the 2026 release; earlier years exclude post-year sources.
  const current = readYears().find(year => year.name === '2026').manifest
  const citations = datasetCitations(current)
  const codes = [10, 11, 12, 20, 21, 22, 23, 24, 30, 31, 100, 110, 111, 112, 1004, 1013, 1019, 1023, 1025, 1026, 1031, 1034, 1037, 1039, 1041, 1048, 1049, 1050, 1054, 1088, 1090, 1093, 1095, 1097, 1098, 1102, 1103, 1113, 1124, 2000, 2004, 2005, 2009, 2015, 2021, 2024, 2028, 2030, 2035, 2036, 2037, 2040, 2044, 2057, 2066, 2067, 2073, 2075, 9003, 9004, 9005, 9012, 9013, 9180, 9181, 9231, 9232, 9263, 9364, 9365, 9368, 9369, 9392, 9398, 9399, 9404, 9405, 9484, 9504, 9505, 9528, 9566, 9567, 9643, 9644, 9705, 9729, 9730, 9752, 9756, 9792, 9793, 9804, 9805, 9818, 9819, 9834, 9835, 9860, 9861, 9862, 9863, 9864, 9865, 9870, 9871, 9872, 9873, 9874, 9875, 9876]
  for (const code of codes) assert.ok(citations[code]?.[0], `Missing citation for ${code}`)
  assert.ok(citations[10][0].length < 100)
  for (const code of [2024, 2028, 2030, 2035, 2057, 2073, 2075]) assert.ok(citations[code][1])
})

test('railway citations follow the admitted movement objects in every year', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  for (const { manifest } of readYears()) {
    const citations = datasetCitations(manifest)
    const admitted = new Set(manifest.inputs.find(input => input.kind === 'rail-flows').depends_on)
    for (const object of manifest.railways.objects) {
      if (object.source_id != null && admitted.has(object.input)) {
        assert.ok(citations[object.source_id], `${manifest.year}: ${object.input}`)
        if (object.format === 'gtfs') assert.equal(citations[object.source_id][2], '')
      }
    }
    const calendar = manifest.railways.objects.find(object => object.format === 'czptt')
    if (calendar) {
      const input = manifest.inputs.find(input => input.id === calendar.input)
      if (input.fallback_vintage) {
        assert.ok(citations[calendar.source_id][1].startsWith(`${observedLabel(input.observed)} (`))
        assert.ok(citations[calendar.source_id][1].includes('fallback'))
      } else {
        assert.equal(citations[calendar.source_id][1], observedLabel(input.observed))
      }
    }
  }
})

test('fallback_vintage validates reason text, shows gap on About pages and keeps mixed popup vintages separate', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  const bad = manifest()
  bad.inputs[0].fallback_vintage = { reason: 'leaked /private/path' }
  assert.throws(() => validatePublicManifest(bad), /Private|unpinned/)
  bad.inputs[0].fallback_vintage = { reason: '   ' }
  assert.throws(() => validatePublicManifest(bad), /Invalid fallback_vintage/)

  const m = manifest()
  m.year = '2024'
  m.as_of = '2025-01-01'
  m.inputs = [
    { ...source('barriers', 'PL'), kind: 'barriers', publisher: 'GUGiK', observed: { start: '2026-10-08', end: '2026-10-08' } },
    { ...source('pl-2024', 'PL'), kind: 'prepare-timetable', publisher: 'Regional', observed: { start: '2024-06-01', end: '2024-07-01' } },
    { ...source('pl-2026', 'PL'), kind: 'prepare-timetable', publisher: 'Polish Trains', observed: { start: '2026-09-09', end: '2026-10-09' },
      fallback_vintage: { reason: 'Uncovered operators [6] from *2026* feed' } },
    { ...source('rail-movements', 'world'), kind: 'rail-flows', depends_on: ['pl-2024', 'pl-2026'] },
  ]
  m.railways = { objects: [{ input: 'pl-2024', source_id: 2066 }, { input: 'pl-2026', source_id: 2066 }] }
  validatePublicManifest(m)
  const page = renderYearSources('data-sources/europe/pl.md', [{ name: '2024', manifest: m }])
  assert.ok(page.includes('[GUGiK]'), 'barriers must appear on Poland About page')
  assert.ok(page.includes('Fallback vintage (+2 years from 2024): Uncovered operators \\[6\\] from \\*2026\\* feed. Licence:'))
  const cite = datasetCitations(m)[2066]
  assert.equal(cite[1], '2024-06-01 to 2024-07-01; 2026-09-09 to 2026-10-09 (+2 years fallback)')
  // An earlier vintage, a timetable whose service ended before the year, reads with its own sign.
  m.inputs[2] = { ...m.inputs[2], observed: { start: '2023-01-01', end: '2023-12-31' } }
  assert.ok(renderYearSources('data-sources/europe/pl.md', [{ name: '2024', manifest: m }]).includes('Fallback vintage (-1 year from 2024):'))
  assert.equal(datasetCitations(m)[2066][1], '2024-06-01 to 2024-07-01; 2023-01-01 to 2023-12-31 (-1 year fallback)')
  // A span from before the year to after it names both ends.
  m.inputs[2] = { ...m.inputs[2], observed: { start: '2022-05-25', end: '2026-11-05' } }
  assert.ok(renderYearSources('data-sources/europe/pl.md', [{ name: '2024', manifest: m }]).includes('Fallback vintage (-2 to +2 years from 2024):'))

  // Real manifests expose fallback dates on the 17 corridor priors (e.g. 9181 DR Congo) in 2024.
  const years = readYears()
  const c2024 = datasetCitations(years.find(y => y.name === '2024').manifest)[9181]
  const c2026 = datasetCitations(years.find(y => y.name === '2026').manifest)[9181]
  assert.equal(c2024[1], '2026 (+2 years fallback)')
  assert.equal(c2026[1], '2026')
})

test('an excluded railway object cannot widen an admitted timetable citation', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  const input = (id, publisher, start, end) => ({ id, publisher, kind: 'prepare-timetable', region: 'MX', url: `https://example.com/${id}`, observed: { start, end } })
  const manifest = {
    inputs: [input('current', 'Current operator', '2024-01-01', '2024-12-31'), input('future', 'Excluded operator', '2000', '2100'), { id: 'movements', kind: 'rail-flows', depends_on: ['current'] }],
    railways: { objects: [{ input: 'current', source_id: 2057 }, { input: 'future', source_id: 2057 }] },
  }
  assert.deepEqual(datasetCitations(manifest)[2057], ['Current operator', observedLabel({ start: '2024-01-01', end: '2024-12-31' }), '', 'https://example.com/current'])
})

test('when several maps are built, MAP_YEAR selects one for citations while About lists all built years', async () => {
  const { datasetCitations } = await import('../scripts/dataset-citations.ts')
  const makeYear = (year, publisher) => ({
    name: year,
    manifest: {
      ...manifest(),
      year,
      inputs: [{ ...source('eu-city-brno', 'CZ'), publisher, observed: { start: year, end: year } }],
    },
  })
  const both = [makeYear('2024', 'Survey 2024'), makeYear('2026', 'Survey 2026')]
  assert.throws(() => selectMapYear(both, undefined), /MAP_YEAR/)
  assert.throws(() => selectMapYear(both, '2025'), /MAP_YEAR/)
  assert.throws(() => selectMapYear([{ name: '2024', manifest: { ...both[1].manifest } }], '2024'), /disagrees/)
  assert.equal(selectMapYear(both, '2024').name, '2024')
  assert.equal(selectMapYear(both, '2026').name, '2026')
  assert.equal(datasetCitations(selectMapYear(both, '2024').manifest)[10][0], 'Survey 2024')
  assert.equal(datasetCitations(selectMapYear(both, '2026').manifest)[10][0], 'Survey 2026')
  const page = renderYearSources('data-sources/europe/cz.md', both)
  assert.ok(page.includes('### 2026') && page.includes('### 2024'))
  assert.ok(page.indexOf('### 2026') < page.indexOf('### 2024'))
})
