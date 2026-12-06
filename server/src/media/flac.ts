// A take that travelled as the page's FLAC (frontend/src/lib/flac.ts), rebuilt as the WAV the map
// keeps, its samples to the bit: only what that encoder writes is read (one channel, 16 bits, frames of
// 4096 samples and a shorter last one, numbered in order, constant, verbatim and fixed-predictor
// subframes with Rice partitions), every frame's two checksums hold, and the samples are as many as the
// stream says; anything else is refused.
import { FLAC_FRAME_SAMPLES, FLAC_HEADER_BYTES, RICE_PARAMETER_MAX, flacCrc16, flacCrc8, flacStream } from '../../../frontend/src/lib/flac.ts'
import { RECORDING_SAMPLES_MAX, wavHeader } from '../../../frontend/src/lib/wav.ts'

const WAV_HEADER_BYTES = 44
const WRONG = "a recording must be the map's FLAC"

/** The WAV of the map's FLAC `file`, or what is wrong with it. */
export function wavOfFlac(file: Buffer): Buffer | string {
  const stream = flacStream(file)
  if (!stream || stream.samples === 0) return WRONG
  const { samples: total, sampleRate } = stream
  if (total > RECORDING_SAMPLES_MAX) return `a recording is at most ${RECORDING_SAMPLES_MAX} samples`
  const wav = Buffer.alloc(WAV_HEADER_BYTES + total * 2)
  wav.set(new Uint8Array(wavHeader(total * 2, sampleRate)))
  // In this machine's order: little-endian, as WAV's (frontend/src/lib/wav.ts).
  const samples = new Int16Array(wav.buffer, wav.byteOffset + WAV_HEADER_BYTES, total)

  let at = FLAC_HEADER_BYTES
  // The bits read ahead: the lowest `heldBits` of `held`.
  let held = 0
  let heldBits = 0
  const read = (bits: number) => {
    while (heldBits < bits) {
      held = (held << 8) | file[at++]
      heldBits += 8
    }
    heldBits -= bits
    return (held >>> heldBits) & ((1 << bits) - 1)
  }
  /** The zeros before the next one bit, which is read too; past the file's end, a number no frame holds. */
  const zerosBeforeOne = () => {
    let zeros = 0
    for (;;) {
      if (heldBits === 0) {
        if (at >= file.length) return Infinity
        held = file[at++]
        heldBits = 8
      }
      const leading = Math.clz32(held << (32 - heldBits))
      if (leading < heldBits) {
        heldBits -= leading + 1
        return zeros + leading
      }
      zeros += heldBits
      heldBits = 0
    }
  }
  const signed16 = () => (read(16) << 16) >> 16

  let decoded = 0
  let outOfRange = 0
  for (let frameNumber = 0; decoded < total; frameNumber++) {
    const start = at
    const count = Math.min(FLAC_FRAME_SAMPLES, total - decoded)
    const full = count === FLAC_FRAME_SAMPLES
    if (read(16) !== 0xfff8 || read(4) !== (full ? 0b1100 : 0b0111)) return WRONG
    const rateCode = read(4)
    if (read(8) !== 0b0000_1000) return WRONG
    const first = read(8)
    const number = first < 0x80 ? first : first < 0xe0 ? ((first & 0x1f) << 6) | (read(8) & 0x3f) : ((first & 0x0f) << 12) | ((read(8) & 0x3f) << 6) | (read(8) & 0x3f)
    if (number !== frameNumber || (!full && read(16) !== count - 1)) return WRONG
    if (rateCode !== 0 && read(16) * (rateCode === 0b1110 ? 10 : 1) !== sampleRate) return WRONG
    if (read(8) !== flacCrc8(file, start, at - 1)) return WRONG

    const frame = samples.subarray(decoded, decoded + count)
    const subframe = read(8)
    const order = (subframe >> 1) & 7
    if (subframe === 0b0000_0000) frame.fill(signed16())
    else if (subframe === 0b0000_0010) {
      for (let k = 0; k < count; k++) frame[k] = signed16()
    } else if ((subframe & 0b1111_0001) === 0b0001_0000 && order <= 4 && count > order) {
      for (let k = 0; k < order; k++) frame[k] = signed16()
      if (read(2) !== 0) return WRONG
      const partitionOrder = read(4)
      const size = count >> partitionOrder
      if (count % (1 << partitionOrder) !== 0 || size <= order) return WRONG
      for (let from = 0; from < count; from += size) {
        const parameter = read(4)
        if (parameter > RICE_PARAMETER_MAX) return WRONG
        for (let k = Math.max(from, order); k < from + size; k++) {
          const zeros = zerosBeforeOne()
          if (zeros > 0xffff) return WRONG
          const coded = (zeros << parameter) | read(parameter)
          const residual = (coded >>> 1) ^ -(coded & 1)
          // The fixed predictors: the last sample, the line through the last two, and so on.
          const sample = residual + (order === 0 ? 0 : order === 1 ? frame[k - 1] : order === 2 ? 2 * frame[k - 1] - frame[k - 2]
            : order === 3 ? 3 * (frame[k - 1] - frame[k - 2]) + frame[k - 3]
              : 4 * (frame[k - 1] + frame[k - 3]) - 6 * frame[k - 2] - frame[k - 4])
          outOfRange |= (sample + 0x8000) >>> 16
          frame[k] = sample
        }
      }
    } else return WRONG
    heldBits = 0
    if (at + 2 > file.length || file.readUInt16BE(at) !== flacCrc16(file, start, at)) return WRONG
    at += 2
    decoded += count
  }
  return at === file.length && outOfRange === 0 ? wav : WRONG
}
