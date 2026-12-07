// A take that travelled as the page's FLAC (frontend/src/lib/flac.ts), rebuilt as the WAV the map
// keeps, its samples to the bit: only what that encoder writes is read (one channel, 16 bits, frames of
// 4096 samples and a shorter last one under the very header the encoder writes, constant, verbatim and
// fixed-predictor subframes with Rice partitions, zeros to the byte's end), every frame's checksum
// holds, and the samples are as many as the stream says; anything else is refused where it is read. A
// finished upload's WAV is written a few frames at a time, the server left to its other requests
// between them, so that ten minutes take neither their WAV's memory nor every other request's time.
import { createHash } from 'node:crypto'
import { closeSync, openSync, rmSync, writeSync } from 'node:fs'
import { FLAC_FRAME_SAMPLES, FLAC_HEADER_BYTES, RICE_PARAMETER_MAX, flacCrc16, flacFrameHeader, flacStream } from '../../../frontend/src/lib/flac.ts'
import { RECORDING_SAMPLES_MAX, wavHeader } from '../../../frontend/src/lib/wav.ts'
import { RECORDING_HZ_MAX, RECORDING_HZ_MIN } from './check.ts'

const WAV_HEADER_BYTES = 44
const WRONG = "a recording must be the map's FLAC"
/** The frames rebuilt before the server turns to its other requests: 65,536 samples, over a second of
 *  sound, which wait for nothing but the processor. */
const FRAMES_A_TURN = 16

/** The frames of the map's FLAC `file` of `stream`'s samples and rate, each one's samples in turn, in
 *  one array used again for the next; then what is wrong with the file, or null. */
export function* flacFrames(file: Buffer, { samples: total, sampleRate }: { samples: number, sampleRate: number }): Generator<Int16Array, string | null, void> {
  const frame = new Int16Array(FLAC_FRAME_SAMPLES)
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
  /** The zeros before the next one bit, which is read too: more than a Rice code has, once it has more
   *  or the file ends. */
  const zerosBeforeOne = () => {
    for (let zeros = 0; zeros <= 0xffff;) {
      if (heldBits === 0) {
        if (at >= file.length) break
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
    return Infinity
  }
  const signed16 = () => (read(16) << 16) >> 16

  for (let decoded = 0, frameNumber = 0; decoded < total; frameNumber++) {
    const start = at
    const count = Math.min(FLAC_FRAME_SAMPLES, total - decoded)
    const header = flacFrameHeader(count, frameNumber, sampleRate)
    if (at + header.length > file.length || file.compare(header, 0, header.length, at, at + header.length) !== 0) return WRONG
    at += header.length

    const subframe = read(8)
    const order = (subframe >> 1) & 7
    if (subframe === 0b0000_0000) frame.fill(signed16(), 0, count)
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
          if (sample < -0x8000 || sample > 0x7fff) return WRONG
          frame[k] = sample
        }
      }
    } else return WRONG
    // The bits to the byte's end are zeros; then the frame's checksum.
    if (read(heldBits) !== 0 || at + 2 > file.length || file.readUInt16BE(at) !== flacCrc16(file, start, at)) return WRONG
    at += 2
    decoded += count
    yield frame.subarray(0, count)
  }
  return at === file.length ? null : WRONG
}

/** What the map's FLAC `file` says it holds, when it is a recording the map takes; else what is wrong. */
function recordingOf(file: Buffer): { samples: number, sampleRate: number } | string {
  const stream = flacStream(file)
  if (!stream || stream.samples === 0 || stream.sampleRate < RECORDING_HZ_MIN || stream.sampleRate > RECORDING_HZ_MAX) return WRONG
  return stream.samples > RECORDING_SAMPLES_MAX ? `a recording is at most ${RECORDING_SAMPLES_MAX} samples` : stream
}

/** The WAV of the map's FLAC `file` in memory, or what is wrong with it: for a test, and a test's server. */
export function wavOfFlac(file: Buffer): Buffer | string {
  const stream = recordingOf(file)
  if (typeof stream === 'string') return stream
  const wav = Buffer.alloc(WAV_HEADER_BYTES + stream.samples * 2)
  wav.set(new Uint8Array(wavHeader(stream.samples * 2, stream.sampleRate)))
  const frames = flacFrames(file, stream)
  for (let at = WAV_HEADER_BYTES; ;) {
    const next = frames.next()
    if (next.done) return next.value ?? wav
    // In this machine's order: little-endian, as WAV's (frontend/src/lib/wav.ts).
    at += Buffer.from(next.value.buffer, 0, next.value.byteLength).copy(wav, at)
  }
}

/** Writes at `path` the WAV of the map's FLAC `file`, which must hold just `samples`, the room its
 *  upload held, and last at most `secondsMax`, both judged before a frame is read: the WAV's bytes, its
 *  SHA-256 and its length (s); or what is wrong with the file, and then nothing at `path`. */
export async function wavFileOfFlac(file: Buffer, path: string, { samples, secondsMax }: { samples: number, secondsMax: number }):
  Promise<{ bytes: number, sha256: string, durationS: number } | string> {
  const stream = recordingOf(file)
  if (typeof stream === 'string') return stream
  if (stream.samples !== samples) return 'the recording holds other samples than its upload said'
  const durationS = samples / stream.sampleRate
  if (durationS > secondsMax) return `A take is at most ${secondsMax / 60} minutes`
  const hash = createHash('sha256')
  const wav = openSync(path, 'wx', 0o600)
  let wrong: string | null = WRONG
  try {
    const frames = flacFrames(file, stream)
    for (let bytes: Uint8Array = new Uint8Array(wavHeader(samples * 2, stream.sampleRate)), turn = 0; ; turn++) {
      hash.update(bytes)
      // A disk that fills takes part of a write: the hash would then name bytes the file lacks.
      if (writeSync(wav, bytes) !== bytes.length) throw new Error(`${path}: written short`)
      if (turn % FRAMES_A_TURN === 0) await new Promise(setImmediate)
      const next = frames.next()
      if (next.done) {
        wrong = next.value
        break
      }
      bytes = new Uint8Array(next.value.buffer, 0, next.value.byteLength)
    }
  } finally {
    closeSync(wav)
    if (wrong !== null) rmSync(path, { force: true })
  }
  return wrong ?? { bytes: WAV_HEADER_BYTES + samples * 2, sha256: hash.digest('hex'), durationS }
}
