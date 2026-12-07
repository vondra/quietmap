// A military range's shots as its row tells them: the shots a year, and one shot's level at the
// click for each weapon class the range's record names. The popup tells the shot of the class the
// level counts per octave band; another class differs from it by the two classes' own spectra (the
// year's weapon classes, generated beside the datasets). Pure TypeScript, so it has unit tests.
import classes from '../../../.generated/weapon-classes.json' with { type: 'json' }

export interface WeaponClass { class: string, single_shot_dba: number, spectrum_db: number[] }

export const WEAPON_CLASSES = (classes as { rows: WeaponClass[] }).rows

/** Octave bands 63 Hz to 8 kHz: the A- and C-weighting of IEC 61672-1 (`physics/src/bands.rs`). */
const A_WEIGHTING_DB = [-26.2, -16.1, -8.6, -3.2, 0, 1.2, 1.0, -1.1]
const C_WEIGHTING_DB = [-0.8, -0.2, 0, 0, 0, -0.2, -0.8, -3.0]

const WEAPON_WORDS: Record<string, string> = {
  rifle: 'rifle',
  pistol: 'pistol',
  shotgun: 'shotgun',
  machine_gun: 'machine gun',
  cannon: 'cannon',
  mortar: 'mortar',
  howitzer: 'howitzer',
  tank_gun: 'tank gun',
  shell_impact: 'shell impact',
  demolition: 'demolition charge',
}

export function weaponWord(weapon: string): string {
  return WEAPON_WORDS[weapon] ?? weapon.replace(/_/g, ' ')
}

function weighted(bandsDb: (number | null)[], weightingDb: number[]): number {
  const energy = bandsDb.reduce<number>((sum, level, band) => level == null ? sum : sum + 10 ** ((level + weightingDb[band]) / 10), 0)
  return 10 * Math.log10(energy)
}

/** A class's single shot per band, its A-weighted sum the class's level (the builder's scaling). */
function sourceBandsDb(weapon: WeaponClass): number[] {
  const shape = weighted(weapon.spectrum_db, A_WEIGHTING_DB)
  return weapon.spectrum_db.map(relative => weapon.single_shot_dba + relative - shape)
}

export interface ShotLevel { weapon: string, dba: number, dbc: number }

/** One shot of each of `weapons` at the click (dB(A) and dB(C), sound exposure level), from the shot
 *  of the first of them per band as the popup tells it; a class the year's table lacks is left out,
 *  and so is a level that is no number (no band arrived). */
export function shotLevels(shotBandsDb: (number | null)[], weapons: string[], table: WeaponClass[] = WEAPON_CLASSES): ShotLevel[] {
  const sources = new Map(table.map(weapon => [weapon.class, sourceBandsDb(weapon)]))
  const counted = sources.get(weapons[0])
  if (!counted) return []
  return weapons.flatMap((weapon) => {
    const source = sources.get(weapon)
    if (!source) return []
    const here = shotBandsDb.map((level, band) => level == null ? null : level + source[band] - counted[band])
    const level = { weapon, dba: weighted(here, A_WEIGHTING_DB), dbc: weighted(here, C_WEIGHTING_DB) }
    return Number.isFinite(level.dba) && Number.isFinite(level.dbc) ? [level] : []
  })
}

/** A range's shots a year from its shots a day by period. */
export function shotsPerYear(eventsPerDay: number[]): number {
  return 365 * eventsPerDay.reduce((sum, shots) => sum + shots, 0)
}
