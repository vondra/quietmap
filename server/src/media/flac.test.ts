// The FLAC a take travels as: the page's encoder and the server's decoder rebuild every kind of sound
// to the bit, at any rate and block size; its bytes are FLAC, as FFmpeg's decoder read a file of them
// with its checksums on (the golden file); a quiet take is a fraction of its WAV and no sound more than
// the bound the server reads; and anything that encoder did not write is refused, a frame under another
// header or with bits in its padding too, though its checksums hold.
import assert from 'node:assert/strict'
import test from 'node:test'
import { FLAC_FRAME_SAMPLES, FLAC_HEADER_BYTES, flacBytesMax, flacCrc16, flacCrc8, flacStream } from '../../../frontend/src/lib/flac.ts'
import { flacAndWav, noise } from '../test-fixtures/media-routes.ts'
import { wavOfFlac } from './flac.ts'

const of = (length: number, sample: (k: number) => number) => Int16Array.from({ length }, (_, k) => sample(k))

test('every kind of sound is rebuilt to the bit: quiet and full-scale noise, silence, a constant, a tone, clipping, spikes, one sample', async () => {
  for (const [what, samples, rate, block] of [
    ['quiet noise', noise(50_001, 10), 44_100, 777], ['full-scale noise', noise(20_000, 32_767), 48_000, 4_800], ['silence', new Int16Array(10_000), 48_000, 4_800],
    ['a constant', of(FLAC_FRAME_SAMPLES, () => -1_234), 48_000, 100], ['a tone', of(3 * FLAC_FRAME_SAMPLES, k => Math.round(20_000 * Math.sin(k / 7))), 96_000, 9_600],
    ['clipping', of(9_000, k => (k >> 5) & 1 ? 32_767 : -32_768), 8_000, 800], ['one sample', of(1, () => 7), 48_000, 1], ['four samples', of(4, k => k * 3_000 - 5_000), 22_050, 4],
    ['spikes in a hiss', of(130_000, k => k % 1_000 === 0 ? 32_767 : k % 1_000 === 500 ? -32_768 : k % 3 - 1), 48_000, 4_800],
    ['two hundred frames and five samples', noise(200 * FLAC_FRAME_SAMPLES + 5, 150), 48_000, 4_800],
  ] as const) {
    const { flac, wav } = await flacAndWav(samples, rate, block)
    const rebuilt = wavOfFlac(flac)
    assert.ok(typeof rebuilt !== 'string' && rebuilt.equals(wav), `${what}: ${typeof rebuilt === 'string' ? rebuilt : 'other samples'}`)
    assert.deepEqual(flacStream(flac), { samples: samples.length, sampleRate: rate }, what)
    assert.ok(flac.length <= flacBytesMax(samples.length), what)
  }
})

test('the bytes are FLAC: 24 samples at 44.1 kHz as the file FFmpeg read back to them', async () => {
  const samples = Int16Array.from([0, 3, 9, 14, 22, 27, 35, 38, 41, 47, 44, 40, 31, 25, 12, -2, -17, -30, -41, -56, -64, -70, -69, -71])
  assert.equal((await flacAndWav(samples, 44_100)).flac.toString('hex'),
    '664c6143800000221000100000001e00001e0ac440f00000001800000000000000000000000000000000fff87d08000017ac441e1400000003009ab2b16305a5616d447190655ac9')
})

test('a quiet place takes under a fifth of its WAV, and full-scale noise under 1 % more than it', async () => {
  // A hiss of a unit on a hum of forty, as a phone hears a quiet room.
  const hiss = noise(480_000, 1.5)
  const quiet = await flacAndWav(of(480_000, k => Math.round(40 * Math.sin(k / 150)) + hiss[k]))
  assert.ok(quiet.flac.length < quiet.wav.length / 5, `${quiet.flac.length} of ${quiet.wav.length}`)
  const loud = await flacAndWav(noise(480_000, 32_767))
  assert.ok(loud.flac.length < loud.wav.length * 1.01, `${loud.flac.length} of ${loud.wav.length}`)
})

test("what the page's encoder did not write is refused: a flipped bit, a cut or longer file, other stream information", async () => {
  const { flac } = await flacAndWav(noise(3 * FLAC_FRAME_SAMPLES + 100, 300))
  const edited = (edit: (file: Buffer) => void) => {
    const file = Buffer.from(flac)
    edit(file)
    return file
  }
  for (const [what, file] of [
    ['a flipped bit in a frame', edited(file => { file[1_000] ^= 4 })], ['a flipped bit in a frame header', edited(file => { file[45] ^= 1 })],
    ['a flipped bit in the last checksum', edited(file => { file[file.length - 1] ^= 1 })], ['cut', flac.subarray(0, flac.length - 1)],
    ['cut in the header', flac.subarray(0, 30)], ['cut in a frame header', flac.subarray(0, 44)], ['a byte more', Buffer.concat([flac, Buffer.from([0])])], ['two channels', edited(file => { file[20] |= 2 })],
    ['24 bits', edited(file => { file[20] |= 1 })], ['more samples than its frames hold', edited(file => { file[25] += 1 })],
    ['fewer samples than its frames hold', edited(file => { file[25] -= 1 })], ['no samples', edited(file => { file.fill(0, 21, 26) })],
    ['another block size', edited(file => { file.writeUInt16BE(1_024, 8) })], ['more metadata', edited(file => { file[4] = 0 })], ['a WAV', Buffer.from('RIFF....WAVEfmt ')],
    ['nothing', Buffer.alloc(0)],
  ] as const) {
    assert.equal(typeof wavOfFlac(file), 'string', what)
  }
})

test("a frame the page's encoder would write otherwise is refused though its checksums hold: its rate left to the stream, a bit in its padding", async () => {
  const { flac } = await flacAndWav(noise(100, 300))
  const checked = (file: Buffer) => {
    file.writeUInt16BE(flacCrc16(file, FLAC_HEADER_BYTES, file.length - 2), file.length - 2)
    return file
  }
  // The frame's header is ten bytes: the last two before its checksum say the rate, which FLAC lets a
  // header leave to the stream's.
  const header = Buffer.from([0xff, 0xf8, flac[FLAC_HEADER_BYTES + 2] & 0xf0, 0x08, 0x00, flac[FLAC_HEADER_BYTES + 5], flac[FLAC_HEADER_BYTES + 6]])
  const rateLeftToTheStream = checked(Buffer.concat([flac.subarray(0, FLAC_HEADER_BYTES), header, Buffer.from([flacCrc8(header, 0, header.length)]), flac.subarray(FLAC_HEADER_BYTES + 10)]))
  const paddingSet = Buffer.from(flac)
  paddingSet[flac.length - 3] ^= 1
  assert.notEqual(typeof wavOfFlac(flac), 'string')
  assert.equal(typeof wavOfFlac(rateLeftToTheStream), 'string')
  assert.equal(typeof wavOfFlac(checked(paddingSet)), 'string')
})
