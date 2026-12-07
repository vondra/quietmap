// A recording's 16-bit samples as a FLAC file, as it travels: lossless, a fifth of the WAV for a quiet
// place's take, written a frame at a time while the take runs, so that its end costs nothing. One
// channel, frames of 4096 samples, each coded by the fixed predictor of order 0 to 4 that leaves the
// smallest residual, in Rice partitions; a frame that would not shrink goes verbatim, a constant one as
// its value. That is FLAC's streamable subset without linear prediction, which on phone takes saves
// under half a percent more of the WAV, so that any FLAC decoder reads it and the server's
// (server/src/media/flac.ts), which rebuilds the WAV to the bit, stays small. The format:
// https://www.rfc-editor.org/rfc/rfc9639.
export const FLAC_MIME = 'audio/flac'
export const FLAC_FRAME_SAMPLES = 4096
/** 'fLaC', the header of the one metadata block, the last, and its 34 bytes of stream information. */
export const FLAC_HEADER_BYTES = 42
/** A frame's most bytes beyond its samples verbatim: its header, its subframe's and its checksum. */
const FRAME_BYTES_BESIDE_SAMPLES = 20
/** The most bytes this encoder makes of `samples`: every frame verbatim. */
export const flacBytesMax = (samples: number) => FLAC_HEADER_BYTES + samples * 2 + Math.ceil(samples / FLAC_FRAME_SAMPLES) * FRAME_BYTES_BESIDE_SAMPLES
/** A Rice parameter takes four bits, of which fifteen is an escape this encoder never writes. */
export const RICE_PARAMETER_MAX = 14
const FLAC_MAGIC = 0x664c6143 // 'fLaC'
/** The header of the last metadata block, the stream's information, of 34 bytes. */
const LAST_BLOCK_STREAM_INFORMATION = 0x8000_0022
/** The finest Rice partitions tried: 64 of a full frame, 64 samples each. */
const PARTITION_ORDER_MAX = 6
const FIXED_ORDER_MAX = 4

/** The checksum of `bytes[from, to)` by `table`, a byte at a time from the highest bit, from zero:
 *  FLAC's CRC-8 of a frame's header and CRC-16 of the whole frame. */
function crcTable(polynomial: number, bits: 8 | 16): Uint16Array {
  const top = 1 << (bits - 1)
  const mask = (1 << bits) - 1
  return Uint16Array.from({ length: 256 }, (_, byte) => {
    let crc = bits === 8 ? byte : byte << 8
    for (let bit = 0; bit < 8; bit++) crc = (crc & top ? (crc << 1) ^ polynomial : crc << 1) & mask
    return crc
  })
}
const CRC8 = crcTable(0x07, 8)
const CRC16 = crcTable(0x8005, 16)
export function flacCrc8(bytes: Uint8Array, from: number, to: number): number {
  let crc = 0
  for (let at = from; at < to; at++) crc = CRC8[crc ^ bytes[at]]
  return crc
}
export function flacCrc16(bytes: Uint8Array, from: number, to: number): number {
  let crc = 0
  for (let at = from; at < to; at++) crc = ((crc << 8) & 0xffff) ^ CRC16[(crc >> 8) ^ bytes[at]]
  return crc
}

/** How a frame's header says the rate: in Hz, in tens of Hz above 65535 Hz, else as the stream's. */
function rateCode(sampleRate: number): { code: number, value: number } {
  if (sampleRate <= 0xffff) return { code: 0b1101, value: sampleRate }
  return sampleRate % 10 === 0 ? { code: 0b1110, value: sampleRate / 10 } : { code: 0, value: 0 }
}

/** A frame's header with its checksum: of `count` samples, the stream's `frameNumber`th, at
 *  `sampleRate`. The decoder takes a frame only under these very bytes. */
export function flacFrameHeader(count: number, frameNumber: number, sampleRate: number): Uint8Array {
  const rate = rateCode(sampleRate)
  const full = count === FLAC_FRAME_SAMPLES
  const header = [
    0xff, 0xf8, // the sync code, frames of one size
    ((full ? 0b1100 : 0b0111) << 4) | rate.code, // 4096 samples, or their number less one in 16 bits below
    0b0000_1000, // one channel, 16 bits
    // The frame's number as UTF-8 codes a character: 7, 11 or 16 bits, room for 74 hours at 48 kHz.
    ...(frameNumber < 0x80 ? [frameNumber] : frameNumber < 0x800 ? [0xc0 | (frameNumber >> 6), 0x80 | (frameNumber & 0x3f)]
      : [0xe0 | (frameNumber >> 12), 0x80 | ((frameNumber >> 6) & 0x3f), 0x80 | (frameNumber & 0x3f)]),
    ...(full ? [] : [(count - 1) >> 8, (count - 1) & 0xff]),
    ...(rate.code ? [rate.value >> 8, rate.value & 0xff] : []),
  ]
  return Uint8Array.from([...header, flacCrc8(Uint8Array.from(header), 0, header.length)])
}

/** One frame of `count` of `samples`, the stream's `frameNumber`th, at `sampleRate`. */
function flacFrame(samples: Int16Array, count: number, frameNumber: number, sampleRate: number, residuals: Int32Array[], sums: Float64Array): Uint8Array<ArrayBuffer> {
  // Nothing chosen below is longer than the samples verbatim.
  const out = new Uint8Array(count * 2 + FRAME_BYTES_BESIDE_SAMPLES)
  const header = flacFrameHeader(count, frameNumber, sampleRate)
  out.set(header)
  let at = header.length
  let held = 0
  let heldBits = 0
  /** Writes the lowest `bits` (at most 24) of `value`, highest first. */
  const write = (value: number, bits: number) => {
    held = (held << bits) | value
    heldBits += bits
    while (heldBits >= 8) {
      heldBits -= 8
      out[at++] = held >>> heldBits
    }
    held &= (1 << heldBits) - 1
  }

  // The residual each fixed predictor leaves, and its size past the samples every order predicts.
  let order = -1
  let constant = true
  for (let k = 1; k < count && constant; k++) constant = samples[k] === samples[0]
  if (!constant && count > FIXED_ORDER_MAX) {
    const [e0, e1, e2, e3, e4] = residuals
    sums.fill(0)
    for (let k = 0; k < count; k++) {
      e0[k] = samples[k]
      e1[k] = k < 1 ? 0 : e0[k] - e0[k - 1]
      e2[k] = k < 2 ? 0 : e1[k] - e1[k - 1]
      e3[k] = k < 3 ? 0 : e2[k] - e2[k - 1]
      e4[k] = k < 4 ? 0 : e3[k] - e3[k - 1]
      if (k >= FIXED_ORDER_MAX) for (let o = 0; o <= FIXED_ORDER_MAX; o++) sums[o] += Math.abs(residuals[o][k])
    }
    order = sums.indexOf(Math.min(...sums))
  }

  // The Rice partitions that take the fewest bits: each partition's parameter from its mean, finer
  // partitions as long as the frame divides into them and the first holds more than the warm-up.
  let partitionOrder = 0
  let parameters: number[] = []
  let residualBits = Infinity
  if (order >= 0) {
    const residual = residuals[order]
    // As unsigned: 0, -1, 1, -2, ... become 0, 1, 2, 3, ...
    for (let k = order; k < count; k++) residual[k] = (residual[k] << 1) ^ (residual[k] >> 31)
    for (let tried = 0; tried <= PARTITION_ORDER_MAX && count % (1 << tried) === 0 && (count >> tried) > order; tried++) {
      const size = count >> tried
      const triedParameters: number[] = []
      let bits = 0
      for (let from = 0; from < count && bits < residualBits; from += size) {
        const start = Math.max(from, order)
        let sum = 0
        for (let k = start; k < from + size; k++) sum += residual[k]
        const parameter = Math.min(RICE_PARAMETER_MAX, Math.max(0, Math.floor(Math.log2(sum / (from + size - start)))))
        triedParameters.push(parameter)
        bits += 4 + (from + size - start) * (parameter + 1)
        for (let k = start; k < from + size; k++) bits += residual[k] >>> parameter
      }
      if (bits < residualBits) [partitionOrder, parameters, residualBits] = [tried, triedParameters, bits]
    }
  }

  if (constant) {
    write(0b0000_0000, 8) // a constant subframe
    write(samples[0] & 0xffff, 16)
  } else if (order * 16 + 6 + residualBits >= count * 16) {
    write(0b0000_0010, 8) // a verbatim subframe
    for (let k = 0; k < count; k++) write(samples[k] & 0xffff, 16)
  } else {
    const residual = residuals[order]
    write(0b0001_0000 | (order << 1), 8) // a fixed predictor's subframe
    for (let k = 0; k < order; k++) write(samples[k] & 0xffff, 16)
    write(partitionOrder, 6) // Rice codes with four-bit parameters, and their partitions
    const size = count >> partitionOrder
    parameters.forEach((parameter, partition) => {
      write(parameter, 4)
      for (let k = Math.max(partition * size, order); k < (partition + 1) * size; k++) {
        // Its high bits as that many zeros and a one, then its low bits.
        let zeros = residual[k] >>> parameter
        for (; zeros > 24; zeros -= 24) write(0, 24)
        write(0, zeros)
        write((1 << parameter) | (residual[k] & ((1 << parameter) - 1)), parameter + 1)
      }
    })
  }
  if (heldBits) write(0, 8 - heldBits)
  write(flacCrc16(out, 0, at), 16)
  return out.slice(0, at)
}

/** How many samples the map's FLAC says it holds, and their rate, read from its first FLAC_HEADER_BYTES:
 *  null when they are not this encoder's (one channel, 16 bits, frames of 4096 samples). */
export function flacStream(header: Uint8Array): { samples: number, sampleRate: number } | null {
  if (header.length < FLAC_HEADER_BYTES) return null
  const view = new DataView(header.buffer, header.byteOffset, FLAC_HEADER_BYTES)
  const rateChannelsBits = view.getUint32(18)
  if (view.getUint32(0) !== FLAC_MAGIC || view.getUint32(4) !== LAST_BLOCK_STREAM_INFORMATION || view.getUint16(8) !== FLAC_FRAME_SAMPLES
    || view.getUint16(10) !== FLAC_FRAME_SAMPLES || ((rateChannelsBits >> 4) & 0xff) !== 15) return null
  return { samples: (rateChannelsBits & 0xf) * 2 ** 32 + view.getUint32(22), sampleRate: rateChannelsBits >>> 12 }
}

/** A FLAC file of the 16-bit samples added, at least one, taken at `sampleRate`, as a Blob at its end. */
export function flacEncoder(sampleRate: number): { add(pcm: Int16Array): void, end(): Blob } {
  const frames: Uint8Array<ArrayBuffer>[] = []
  const waiting = new Int16Array(FLAC_FRAME_SAMPLES)
  const residuals = Array.from({ length: FIXED_ORDER_MAX + 1 }, () => new Int32Array(FLAC_FRAME_SAMPLES))
  const sums = new Float64Array(FIXED_ORDER_MAX + 1)
  let waitingCount = 0
  let samples = 0
  const frame = () => {
    frames.push(flacFrame(waiting, waitingCount, frames.length, sampleRate, residuals, sums))
    samples += waitingCount
    waitingCount = 0
  }
  return {
    add(pcm) {
      for (let from = 0; from < pcm.length;) {
        const taken = Math.min(pcm.length - from, FLAC_FRAME_SAMPLES - waitingCount)
        waiting.set(pcm.subarray(from, from + taken), waitingCount)
        waitingCount += taken
        from += taken
        if (waitingCount === FLAC_FRAME_SAMPLES) frame()
      }
    },
    end() {
      if (waitingCount) frame()
      const header = new DataView(new ArrayBuffer(FLAC_HEADER_BYTES))
      const sizes = frames.map(each => each.length)
      header.setUint32(0, FLAC_MAGIC)
      header.setUint32(4, LAST_BLOCK_STREAM_INFORMATION)
      header.setUint16(8, FLAC_FRAME_SAMPLES)
      header.setUint16(10, FLAC_FRAME_SAMPLES)
      header.setUint32(12, Math.min(...sizes) << 8) // the smallest frame's bytes in 24 bits, then the largest's
      header.setUint32(15, Math.max(...sizes) << 8)
      // The rate in 20 bits, one channel less one in 3, 16 bits less one in 5, the samples in 36; the
      // MD5 of the samples left unknown, as zeros.
      header.setUint32(18, (sampleRate << 12) | (15 << 4) | Math.floor(samples / 2 ** 32))
      header.setUint32(22, samples >>> 0)
      return new Blob([header.buffer, ...frames], { type: FLAC_MIME })
    },
  }
}
