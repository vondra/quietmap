// What an upload is, read from its bytes: a recording must be the WAV the map keeps
// (frontend/src/lib/wav.ts: 16-bit PCM, one channel, 8 to 96 kHz, its header's sizes true, at most
// its most samples), which a take that travelled as the recorder's FLAC is rebuilt to (./flac.ts); a
// photo a whole JPEG, kept as it came, the camera's metadata with it (frontend/src/lib/photo.ts); anything
// else is refused.
import type { MediaItem } from '../../../frontend/src/lib/media.ts'
import { RECORDING_SAMPLES_MAX } from '../../../frontend/src/lib/wav.ts'

export type MediaKind = MediaItem['kind']
export const MEDIA_KINDS: Record<MediaKind, { mime: string, extension: string }> = {
  sound: { mime: 'audio/wav', extension: '.wav' },
  photo: { mime: 'image/jpeg', extension: '.jpg' },
}

/** A WAV's header before its samples, as the map writes and keeps it. */
export const WAV_HEADER_BYTES = 44

/** The rates a recording is taken at (Hz). */
export const RECORDING_HZ_MIN = 8_000
export const RECORDING_HZ_MAX = 96_000

const ascii = (file: Buffer, at: number, length: number) => file.toString('latin1', at, at + length)

/** The length (s) of the recording a WAV file holds, or what is wrong with it. */
export function soundOf(file: Buffer): { durationS: number } | string {
  if (file.length < WAV_HEADER_BYTES || ascii(file, 0, 4) !== 'RIFF' || ascii(file, 8, 8) !== 'WAVEfmt ' || ascii(file, 36, 4) !== 'data') {
    return 'a recording must be a WAV file'
  }
  const [format, channels, sampleRate, byteRate, blockAlign, bits] = [file.readUInt16LE(20), file.readUInt16LE(22),
    file.readUInt32LE(24), file.readUInt32LE(28), file.readUInt16LE(32), file.readUInt16LE(34)]
  if (file.readUInt32LE(16) !== 16 || format !== 1 || channels !== 1 || bits !== 16 || blockAlign !== 2
    || sampleRate < RECORDING_HZ_MIN || sampleRate > RECORDING_HZ_MAX || byteRate !== sampleRate * 2) {
    return 'a recording must be 16-bit PCM, one channel, 8 to 96 kHz'
  }
  const dataBytes = file.readUInt32LE(40)
  if (dataBytes !== file.length - WAV_HEADER_BYTES || file.readUInt32LE(4) !== file.length - 8 || dataBytes === 0 || dataBytes % 2 !== 0) {
    return "the recording's sizes do not match its length"
  }
  if (dataBytes > RECORDING_SAMPLES_MAX * 2) return `a recording is at most ${RECORDING_SAMPLES_MAX} samples`
  return { durationS: dataBytes / 2 / sampleRate }
}

/** A frame header (SOF0-15), which says the image's size and coding; 0xC4, 0xC8 and 0xCC are tables. */
const isFrame = (marker: number) => marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc

/** The JPEG `file` as it came, its metadata and anything after its image (a phone's second image, a
 *  maker's trailer) with it, once its segments, a frame and a scan lead to its end; or what is wrong. */
export function photoOf(file: Buffer): Buffer | string {
  const wrong = 'a photo must be a JPEG'
  if (file.length < 4 || file[0] !== 0xff || file[1] !== 0xd8) return wrong
  let framed = false
  let scanned = false
  for (let at = 2; at + 2 <= file.length;) {
    const marker = file[at + 1]
    if (file[at] !== 0xff) return wrong
    if (marker === 0xff) { // fill
      at++
      continue
    }
    if (marker === 0xd9) return scanned ? file : wrong
    // The markers without a length belong inside a scan's coded data only.
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8) || at + 4 > file.length) return wrong
    const length = file.readUInt16BE(at + 2)
    let end = at + 2 + length
    if (end > file.length || end < at + 4) return wrong
    // A frame and a scan name one component at least, each with its tables.
    if (isFrame(marker) && !(length >= 11 && file[at + 9] > 0 && length >= 8 + 3 * file[at + 9])) return wrong
    if (marker === 0xda && !(length >= 8 && file[at + 4] > 0 && length >= 6 + 2 * file[at + 4])) return wrong
    framed ||= isFrame(marker)
    if (marker === 0xda) {
      if (!framed) return wrong
      // A scan's coded data runs to the next marker: neither a stuffed 0xFF00 nor a restart, either of
      // which fill bytes (0xFF) may precede.
      for (;;) {
        while (end < file.length && file[end] !== 0xff) end++
        let next = end + 1
        while (next < file.length && file[next] === 0xff) next++
        if (next >= file.length || (file[next] !== 0 && (file[next] < 0xd0 || file[next] > 0xd7))) break
        end = next + 1
      }
      scanned = true
    }
    at = end
  }
  return wrong
}

/** What the map keeps of a WAV or a JPEG's whole `body`, of the type `mime`: a recording with its
 *  length (s), a photo as it came; or what is wrong with it. */
export function keptOf(mime: string, body: Buffer): { kind: MediaKind, file: Buffer, durationS: number | null } | string {
  if (mime === MEDIA_KINDS.photo.mime) {
    const file = photoOf(body)
    return typeof file === 'string' ? file : { kind: 'photo', file, durationS: null }
  }
  const sound = soundOf(body)
  return typeof sound === 'string' ? sound : { kind: 'sound', file: body, durationS: sound.durationS }
}
