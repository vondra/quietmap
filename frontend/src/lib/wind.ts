// Wind on a phone's microphone, told from the take's own samples one block at a time, as each is recorded:
// wind is low and gusty, where a road's hum is as low but steady, and speech or birds are higher.

/** Over the last second's blocks, the energy below `lowHz` stands `overDb` above that of `bandHz`, and the
 *  low band's level spreads across those blocks by more than `gustDb`, a standard deviation estimated from
 *  the interquartile range, so that one block (a microphone starting mid-block, a knock) is no gust; the
 *  visitor is told for `toldS` after. On the first testers' takes it told 88 and 84 % of the time in the
 *  two windy ones, at most 6 % in the calm ones and none in speech. */
const WIND = { lowHz: 150, bandHz: [300, 3000], overDb: 20, gustDb: 4, toldS: 3 }

/** One take's listener: given each block, says whether to tell of wind now. A block without sound in
 *  either band (a microphone starting) is not judged, since its level would be minus infinity. */
export function windListener(rate: number, blocksASecond: number): (block: Float32Array) => boolean {
  const lows: number[] = []
  const bands: number[] = []
  let blocksLeft = 0
  let spectrum: Spectrum | null = null
  return block => {
    // The block's latest power of two of samples, through a Blackman window.
    let size = 1
    while (size * 2 <= block.length) size *= 2
    if (spectrum?.re.length !== size) spectrum = spectrumOf(size)
    const { re, im, window } = spectrum
    for (let k = 0; k < size; k++) re[k] = block[block.length - size + k] * window[k]
    im.fill(0)
    fft(spectrum)
    let low = 0
    let band = 0
    for (let bin = 1; bin * rate < WIND.bandHz[1] * size; bin++) {
      const power = re[bin] ** 2 + im[bin] ** 2
      if (bin * rate < WIND.lowHz * size) low += power
      else if (bin * rate >= WIND.bandHz[0] * size) band += power
    }
    // Judged anew only on a block heard: a silent one would judge the last second again and hold the word.
    let blows = false
    if (low > 0 && band > 0) {
      lows.push(low)
      bands.push(band)
      if (lows.length > blocksASecond) {
        lows.shift()
        bands.shift()
      }
      blows = lows.length === blocksASecond && windIn(lows, bands)
    }
    blocksLeft = blows ? WIND.toldS * blocksASecond : Math.max(0, blocksLeft - 1)
    return blocksLeft > 0
  }
}

function windIn(lows: number[], bands: number[]): boolean {
  const sum = (values: number[]) => values.reduce((total, value) => total + value, 0)
  const lowDb = lows.map(energy => 10 * Math.log10(energy)).sort((a, b) => a - b)
  // NumPy's percentile: linear between the nearest ranks.
  const percentile = (q: number) => {
    const rank = q * (lowDb.length - 1)
    const below = Math.floor(rank)
    return lowDb[below] + (lowDb[Math.min(below + 1, lowDb.length - 1)] - lowDb[below]) * (rank - below)
  }
  // The interquartile range of a normal spread is 1.349 standard deviations.
  return 10 * Math.log10(sum(lows) / sum(bands)) > WIND.overDb && (percentile(0.75) - percentile(0.25)) / 1.349 > WIND.gustDb
}

/** A transform's buffers for `size` samples, with NumPy's `blackman(size)`, which the thresholds were measured
 *  with, and the roots of unity its butterflies take, made once. */
type Spectrum = { re: Float64Array, im: Float64Array, window: Float64Array, cos: Float64Array, sin: Float64Array }
function spectrumOf(size: number): Spectrum {
  return {
    re: new Float64Array(size),
    im: new Float64Array(size),
    window: Float64Array.from({ length: size }, (_, k) => 0.42 - 0.5 * Math.cos(2 * Math.PI * k / (size - 1)) + 0.08 * Math.cos(4 * Math.PI * k / (size - 1))),
    cos: Float64Array.from({ length: size / 2 }, (_, k) => Math.cos(-2 * Math.PI * k / size)),
    sin: Float64Array.from({ length: size / 2 }, (_, k) => Math.sin(-2 * Math.PI * k / size)),
  }
}

/** The discrete Fourier transform of `re` + i `im` in place, their length a power of two (iterative radix 2). */
function fft({ re, im, cos, sin }: Spectrum) {
  const n = re.length
  for (let k = 1, j = 0; k < n; k++) {
    let bit = n >> 1
    for (; j & bit; bit >>= 1) j ^= bit
    j ^= bit
    if (k < j) {
      [re[k], re[j]] = [re[j], re[k]];
      [im[k], im[j]] = [im[j], im[k]]
    }
  }
  for (let length = 2; length <= n; length *= 2) {
    const half = length / 2
    for (let start = 0; start < n; start += length) {
      for (let k = 0; k < half; k++) {
        const wr = cos[k * n / length]
        const wi = sin[k * n / length]
        const [a, b] = [start + k, start + k + half]
        const vr = re[b] * wr - im[b] * wi
        const vi = re[b] * wi + im[b] * wr
        re[b] = re[a] - vr
        im[b] = im[a] - vi
        re[a] += vr
        im[a] += vi
      }
    }
  }
}
