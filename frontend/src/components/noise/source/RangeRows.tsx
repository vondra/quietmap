// A military range's lines in its opened row: its area, the shots a year its level counts and
// where that count comes from (a typical range's where none is published), its firing days, one
// shot's level here per weapon class of its record, and who published the record.
import type { Contributor } from '../../../types/noise'
import { fmtCompact } from '../../../utils/formatters'
import { TEXT_LINK } from '../../ui/button'
import { HoverText } from '../../ui/hover-text'
import { lineRow } from '../shared'
import { shotLevels, shotsPerYear, weaponWord } from '../shots'

const LEVEL_TOOLTIP = 'The level counts the energy of these shots over the year,\nspread over the range. Other weapons fired there are not in it:\nnobody publishes their rounds a year.'
const TYPICAL_TOOLTIP = 'No count is published for this range. It takes the shots of the\nranges that have one, fewer in proportion if it is smaller than they\nare. Real ranges differ by more than we can state.'
const SHOT_TOOLTIP = 'One shot as it arrives here, the mean of the range\'s area: an\nestimate of its sound exposure level from 63 Hz up, not a peak.\ndB(C) keeps the low frequencies of a big gun, which dB(A) leaves out.'

/** The lines of a range; nothing for any other source. */
export function RangeRows({ c }: { c: Contributor }) {
  const m = c.metadata
  if (typeof m?.weapons !== 'string' || !Array.isArray(m.events_per_day)) return null
  const weapons = m.weapons.split(';')
  const typical = m.typical_shots === true
  const levels = c.shot_bands_db ? shotLevels(c.shot_bands_db, weapons) : []
  return (
    <>
      {typeof m.field_km2 === 'number' && lineRow('Area', `${m.field_km2 >= 10 ? m.field_km2.toFixed(0) : m.field_km2.toFixed(2)} km²`)}
      {lineRow(
        <HoverText title={LEVEL_TOOLTIP}>In the level</HoverText>,
        `${fmtCompact(shotsPerYear(m.events_per_day.map(Number)))} ${weaponWord(weapons[0])} shots a year`,
      )}
      {lineRow(
        typical ? <HoverText title={TYPICAL_TOOLTIP}>Count from</HoverText> : 'Count from',
        typical ? 'a typical range' : String(m.shots_from ?? ''),
      )}
      {typeof m.firing_days === 'number' && lineRow('Firing days a year', m.firing_days)}
      {levels.map((level, k) => (
        <div key={level.weapon}>
          {lineRow(
            <HoverText title={SHOT_TOOLTIP}>{k === 0 ? `One ${weaponWord(level.weapon)} shot here` : `One ${weaponWord(level.weapon)} round here, an estimate`}</HoverText>,
            `about ${level.dba.toFixed(0)} dB(A), ${level.dbc.toFixed(0)} dB(C)`,
          )}
        </div>
      ))}
      {typeof m.record === 'string' && lineRow('Data', typeof m.record_url === 'string'
        ? <a className={TEXT_LINK} href={m.record_url} target="_blank" rel="noreferrer">{m.record}</a>
        : m.record)}
    </>
  )
}
