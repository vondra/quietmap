// Recordings and photos of a place in a real browser with Chromium's fake microphone, the server
// mocked: on a phone the open place's row under the search field carries the microphone, which records at
// its tap and says how to help the take, asking for the microphone once a tap: one the camera still holds is
// told, to try again in a moment, and a person's no; the take shows its level, runs until
// Stop and goes to the account in parts, as the FLAC the server rebuilds its WAV from, under an id of its
// own, with the place, the time of its first sound and how it was recorded, unless its first seconds
// carry no sound; one the server did not keep waits in the browser, through a reload, plays from the
// page, and is sent again under the same id, by itself or at a tap, then listed, and a tap plays it from
// the server; one whose line dropped goes on from where it stopped, after a reload too, and soon again
// while parts get through. A JPEG,
// told by its bytes whatever its file's type, is kept as it was taken, its EXIF with it; another image, or one
// over 16 MB, is drawn again as a JPEG at most 2048 pixels a side without it. Signed out, on an
// iPhone's and a Pixel's screen, the place has the microphone and no camera, and a take goes without an
// account, carrying nothing written, claimed once signed in on the phone, its refusals said plainly. On
// a desktop without touch the place has no such buttons.
import { readFileSync } from 'node:fs'
import { expect, test, type Page, type Route } from '@playwright/test'
import { ACCOUNT, json, signedInMap, wavOf, type SentWithoutAccount } from './media-server'
import { IPHONE, PHONE, POINT, WEBVIEW_BRANDS, brandsNamed, canvasCenter, mapUrl, openPoint, setForTheMap } from './support'

test.use({ ...PHONE, permissions: ['microphone'] })

const PHOTO = readFileSync(new URL('../../server/src/media/photo-with-gps.jpg', import.meta.url))

test('wind on the microphone is told while it blows and not for a steady hum, then no more', async ({ page }) => {
  // The microphone starts silent, then hears a steady low hum (as a road's) with a faint hiss; the test
  // blows it in gusts, as wind on a microphone sounds, then silences it, which must not hold the word.
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      const context = new AudioContext()
      const at = context.currentTime
      const microphone = context.createMediaStreamDestination()
      const started = context.createGain()
      started.gain.setValueAtTime(0, at)
      started.gain.setValueAtTime(1, at + 0.3)
      started.connect(microphone)
      const hum = context.createGain()
      hum.gain.value = 0.25
      hum.connect(started)
      for (const hz of [45, 60, 80, 110]) {
        const tone = context.createOscillator()
        tone.frequency.value = hz
        tone.connect(hum)
        tone.start()
      }
      const gust = context.createOscillator()
      gust.frequency.value = 1.3
      const depth = context.createGain()
      depth.gain.value = 0
      gust.connect(depth).connect(hum.gain)
      Object.assign(window, {
        gusts: (blowing: boolean) => depth.gain.setValueAtTime(blowing ? 0.22 : 0, context.currentTime),
        silence: () => started.gain.setValueAtTime(0, context.currentTime),
      })
      gust.start()
      const noise = context.createBuffer(1, context.sampleRate, context.sampleRate)
      noise.getChannelData(0).forEach((_, k, samples) => { samples[k] = (Math.random() * 2 - 1) * 0.002 })
      const hiss = Object.assign(context.createBufferSource(), { buffer: noise, loop: true })
      hiss.connect(started)
      hiss.start()
      await context.resume()
      return microphone.stream
    }
  })
  await signedInMap(page)
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  const word = media.getByTestId('wind')
  const gusts = () => page.evaluate(() => (window as unknown as { gusts: (blowing: boolean) => void }).gusts(true))
  const silence = () => page.evaluate(() => (window as unknown as { silence: () => void }).silence())
  await expect(media.getByTestId('recording-time')).toHaveText('0:02')
  expect(await word.textContent()).toBe('Record the noise, not the wind')
  await gusts()
  await expect(word).toHaveText('Wind: turn your back to it')
  await page.screenshot({ path: test.info().outputPath('recording-wind.png') })
  // Silence after the gusts is no wind: the word goes after its hold.
  await silence()
  await expect(word).toHaveText('Record the noise, not the wind')
  await media.getByRole('button', { name: 'Stop' }).tap()
  await expect(word).toHaveCount(0)
})

test('a tap not meant is undone: a take discarded while it records is sent nowhere', async ({ page }) => {
  const { sent } = await signedInMap(page)
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  await expect(media.getByTestId('recording-time')).toHaveText('0:01')
  await media.getByRole('button', { name: 'Discard this recording' }).tap()
  await expect(media).toHaveCount(0)
  await page.waitForTimeout(1500)
  expect(sent).toHaveLength(0)
})

test('a recording at the open place goes to the account as a FLAC of its samples; one not kept waits and is sent again under its id at a tap', async ({ page }) => {
  const { sent } = await signedInMap(page, { refuseFirst: true })
  await page.clock.install()
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  // The tap records at once, and how to help the take is said while it runs.
  await expect(media.getByRole('listitem')).toHaveText(['Record the noise, not the wind', 'Hold it by the sides', 'Say anything to us: we answer by e-mail'])
  // One line on a phone's screen, as the rows above it: the card does not grow by it.
  expect((await media.getByRole('listitem').nth(2).boundingBox())!.height).toBe((await media.getByRole('listitem').nth(1).boundingBox())!.height)
  await expect(media.getByTestId('recording-time')).toHaveText('0:01')
  // The fake microphone's beep shows on the level's bar.
  await expect.poll(async () => Number(await media.getByRole('meter', { name: 'Sound level' }).getAttribute('aria-valuenow'))).toBeGreaterThan(-60)
  // Drawn as a phone's voice recorder draws it, not as a bar that fills like the time: three seconds of
  // tenths, once they are all heard the beep's taller than the quiet between.
  const bars = media.getByRole('meter', { name: 'Sound level' }).locator('span')
  await expect(bars).toHaveCount(30)
  await expect(media.getByTestId('recording-time')).toHaveText('0:03')
  await expect.poll(async () => new Set(await bars.evaluateAll(spans => spans.map(span => (span as HTMLElement).style.height))).size).toBeGreaterThan(1)
  // A beep is no wind.
  await expect(media.getByTestId('wind')).toHaveText('Record the noise, not the wind')
  await page.screenshot({ path: test.info().outputPath('recording-level.png') })
  // The page's clock held, so that the tap, not the pause, sends it again.
  await page.clock.pauseAt(Date.now() + 1000)
  await media.getByRole('button', { name: 'Stop' }).tap()

  // A tap plays it, in the tap: not kept, from the page's copy, which plays on once it is kept; then,
  // closed and tapped again, from the server.
  const playing = () => media.locator('audio').evaluate((audio: HTMLAudioElement) =>
    `${audio.src.startsWith('blob:') ? 'page' : new URL(audio.src).pathname.split('/')[2]} ${audio.played.length > 0 ? 'played' : 'silent'} ${audio.duration >= 1}`)
  await media.getByRole('button', { name: 'Waiting' }).tap()
  await expect.poll(playing).toBe('page played true')
  await expect(media).toContainText('Waiting to be sent: The map has no room for it now. Try again later.')
  await media.getByRole('button', { name: 'Send again' }).tap()
  await expect(media.getByTestId('media-item')).toHaveCount(1)
  await expect(media.getByText('Saving…')).toHaveCount(0)
  await media.getByTestId('media-item').tap()
  await expect(media.locator('audio')).toBeHidden()
  await media.getByTestId('media-item').tap()
  await expect.poll(playing).toBe('media played true')
  expect(sent).toHaveLength(2)
  const [first, again] = sent
  expect(again.id).toBe(first.id)
  // Refused at its first, empty part: no byte of the take went.
  expect(first.body).toHaveLength(0)

  expect(again.type).toBe('audio/flac')
  const wav = wavOf(again.body)
  expect(again.body.length).toBeLessThan(wav.length / 2)
  const rate = wav.readUInt32LE(24)
  expect([wav.toString('latin1', 0, 4), wav.toString('latin1', 8, 16), wav.toString('latin1', 36, 40)]).toEqual(['RIFF', 'WAVEfmt ', 'data'])
  expect([wav.readUInt16LE(20), wav.readUInt16LE(22), wav.readUInt16LE(34)]).toEqual([1, 1, 16])
  expect(wav.readUInt32LE(40)).toBe(wav.length - 44)
  expect(wav.readUInt32LE(40) / 2 / rate).toBeGreaterThanOrEqual(1)
  // The fake microphone's beep: not silence.
  const samples = new Int16Array(wav.buffer.slice(wav.byteOffset + 44, wav.byteOffset + wav.length))
  expect(samples.reduce((loudest, sample) => Math.max(loudest, Math.abs(sample)), 0)).toBeGreaterThan(1000)

  expect(again.account).toBe(ACCOUNT)
  expect(again.about.lat).toBeCloseTo(POINT.lat, 6)
  expect(again.about.lng).toBeCloseTo(POINT.lng, 6)
  expect(again.about.details).toMatchObject({
    recorder: 1, sampleRate: rate, ended: 'stopped',
    asked: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 },
  })
  expect(again.about.details.settings).not.toHaveProperty('deviceId')
  expect(typeof again.about.details.microphone).toBe('string')
})

for (const phone of [false, true]) test.describe(phone ? 'phone' : 'desktop', () => {
  // A desktop's width on a touch screen, a tablet's: the place's card, with the microphone.
  if (!phone) test.use({ viewport: { width: 1280, height: 720 }, isMobile: false, userAgent: undefined })
  test('a take the map did not get waits in the browser through a reload and sends itself once the map is reached', async ({ page }) => {
    const { sent, reach } = await signedInMap(page, { reachable: false })
    // The pauses before it is sent again pass on the page's clock.
    await page.clock.install()
    const row = await openPoint(page)
    const media = page.getByTestId('place-media')
    await row.getByRole('button', { name: 'Record the sound here' }).tap()
    await expect(media.getByTestId('recording-time')).toHaveText('0:01')
    await media.getByRole('button', { name: 'Stop' }).tap()
    await expect.poll(() => sent.length).toBeGreaterThanOrEqual(1)

    await page.reload()
    const waiting = media.getByRole('button', { name: 'Waiting' })
    await expect(waiting).toBeVisible()
    await page.screenshot({ path: test.info().outputPath(`waiting-${phone ? 'phone' : 'desktop'}.png`) })
    reach()
    await page.clock.fastForward('05:00')
    await expect(media.getByTestId('media-item')).toHaveCount(1)
    await expect(waiting).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath(`kept-${phone ? 'phone' : 'desktop'}.png`) })
    expect(sent.length).toBeGreaterThanOrEqual(3)
    expect(sent.every(each => each.id === sent[0].id)).toBe(true)
    expect(wavOf(sent.at(-1)!.body).length).toBeGreaterThan(48_000)
  })
})

test('a microphone the camera still holds is asked for once a tap: the visitor is told to try again in a moment, and the next tap records', async ({ page }) => {
  // An iPhone's camera keeps the audio session a moment after a photo: the first ask for the microphone is refused.
  await page.addInitScript(() => {
    const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
    const asks = window as unknown as { microphoneAsks: number }
    asks.microphoneAsks = 0
    navigator.mediaDevices.getUserMedia = constraints => asks.microphoneAsks++ === 0
      ? Promise.reject(new DOMException('The camera holds the audio session', 'NotReadableError'))
      : ask(constraints)
  })
  await signedInMap(page)
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  await expect(media.getByRole('alert')).toHaveText('The microphone is busy, perhaps with the camera or another app: try again in a moment.')
  // Asked again by itself, a browser's own question closed as it opened.
  await page.waitForTimeout(3500)
  expect(await page.evaluate(() => (window as unknown as { microphoneAsks: number }).microphoneAsks)).toBe(1)
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  await expect(media.getByTestId('recording-time')).toHaveText('0:01')
  await media.getByRole('button', { name: 'Stop' }).tap()
  await expect(media.getByTestId('media-item')).toHaveCount(1)
})

test("a person's no to the browser's prompt for the microphone is told at once, without asking again", async ({ page }) => {
  // Refused 2 s after the ask, as a person answers the prompt: asked again, an iPhone would prompt again.
  // The browser's word is to ask: allowed, the refusal would be the phone's. An app's own browser.
  await setForTheMap(page, 'microphone', 'prompt')
  await brandsNamed(page, WEBVIEW_BRANDS)
  await page.addInitScript(() => {
    const asks = window as unknown as { microphoneAsks: number }
    asks.microphoneAsks = 0
    navigator.mediaDevices.getUserMedia = async () => {
      asks.microphoneAsks++
      await new Promise(resolve => setTimeout(resolve, 2000))
      throw new DOMException('Permission denied', 'NotAllowedError')
    }
  })
  await signedInMap(page)
  await page.clock.install()
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  // The page's clock held: told at once is before any pause of asking again passes.
  await page.clock.pauseAt(Date.now() + 1000)
  await page.clock.runFor(2000)
  await expect(media.getByRole('alert')).toHaveText("The microphone is not allowed for the map: allow it in the browser's settings.")
  expect(await page.evaluate(() => (window as unknown as { microphoneAsks: number }).microphoneAsks)).toBe(1)
})

test("a phone's JPEG is kept at the place as it was taken, the EXIF that holds its position with it", async ({ page }) => {
  const { sent } = await signedInMap(page)
  const row = await openPoint(page)
  await row.getByTestId('photo-input').setInputFiles({ name: 'place.jpg', mimeType: 'image/jpeg', buffer: PHOTO })
  await expect(page.getByTestId('place-media').getByTestId('media-item')).toHaveCount(1)
  const [photo] = sent
  expect(photo.type).toBe('image/jpeg')
  expect(photo.body.equals(PHOTO)).toBe(true)
  expect(photo.about.details).toMatchObject({ width: 16, height: 12 })
})

test('a microphone that gives no sound, a Bluetooth headset\'s, ends the take with what to do, and nothing is sent', async ({ page }) => {
  // An input of zeros: an audio graph's output with nothing playing into it.
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => new AudioContext().createMediaStreamDestination().stream
  })
  const { sent } = await signedInMap(page)
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  await expect(media.getByRole('alert')).toHaveText("No sound arrives from the microphone. Turn Bluetooth off, or choose the phone's own microphone, and record again.")
  await expect(media.getByTestId('recording-time')).toHaveCount(0)
  await page.screenshot({ path: test.info().outputPath('no-sound.png') })
  expect(sent).toHaveLength(0)
})

test('a take of no sound stopped in its first second is told the same, and nothing is sent', async ({ page }) => {
  await page.addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => new AudioContext().createMediaStreamDestination().stream
  })
  const { sent } = await signedInMap(page)
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  // Half a second of its zeros arrived: a take stopped before any sample is no take.
  await expect(media.getByTestId('recording-time')).toBeVisible()
  await page.waitForTimeout(500)
  await media.getByRole('button', { name: 'Stop' }).tap()
  await expect(media.getByRole('alert')).toHaveText("No sound arrives from the microphone. Turn Bluetooth off, or choose the phone's own microphone, and record again.")
  await page.waitForTimeout(1000)
  expect(sent).toHaveLength(0)
})

test('a take\'s time is its first sound\'s, not the tap before a minute of the permission\'s dialog', async ({ page }) => {
  // The dialog that asks for the microphone, answered after 70 s of the page's clock.
  await page.addInitScript(() => {
    const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
    navigator.mediaDevices.getUserMedia = async constraints => {
      await new Promise(resolve => setTimeout(resolve, 70_000))
      return ask(constraints)
    }
  })
  const { sent } = await signedInMap(page)
  await page.clock.install()
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  // Read before the tap, which now starts the take and its dialog's wait.
  const tapped = await page.evaluate(() => Date.now())
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  await page.clock.fastForward(70_000)
  await expect(media.getByTestId('recording-time')).toHaveText('0:01')
  const stopped = await page.evaluate(() => Date.now())
  await media.getByRole('button', { name: 'Stop' }).tap()
  await expect(media.getByTestId('media-item')).toHaveCount(1)
  // At least a second of sound was taken before the clock read 0:01.
  expect(sent[0].about.takenAt).toBeGreaterThanOrEqual(tapped + 70_000)
  expect(sent[0].about.takenAt).toBeLessThanOrEqual(stopped - 900)
})

/** An image of `width` by `height` pixels as `type`, made in the page: shades that a JPEG keeps small. */
const shadesImage = async (page: Page, type: string, width: number, height: number) => Buffer.from(await page.evaluate(async ({ type, width, height }) => {
  const canvas = Object.assign(document.createElement('canvas'), { width, height })
  const context = canvas.getContext('2d')!
  const shades = context.createLinearGradient(0, 0, width, height)
  shades.addColorStop(0, '#2f6b3a')
  shades.addColorStop(1, '#a7c4e0')
  context.fillStyle = shades
  context.fillRect(0, 0, width, height)
  const image = await new Promise<Blob>(resolve => canvas.toBlob(blob => resolve(blob!), type, 0.9))
  return Array.from(new Uint8Array(await image.arrayBuffer()))
}, { type, width, height }))

/** The size in pixels a JPEG's own frame header (SOF0) says: its width, then its height. */
const frameOf = (jpeg: Buffer) => {
  const frame = jpeg.indexOf(Buffer.from([0xff, 0xc0]))
  return [jpeg.readUInt16BE(frame + 7), jpeg.readUInt16BE(frame + 5)]
}

test('a 12-megapixel phone photo goes whole, as it was taken, a JPEG whatever its file says', async ({ page }) => {
  const { sent } = await signedInMap(page)
  const row = await openPoint(page)
  // A phone camera's 4032 by 3024 pixels, in a file whose name gives it no type.
  const camera = await shadesImage(page, 'image/jpeg', 4032, 3024)
  await row.getByTestId('photo-input').setInputFiles({ name: 'IMG_0001', mimeType: 'application/octet-stream', buffer: camera })
  await expect(page.getByTestId('place-media').getByTestId('media-item')).toHaveCount(1)
  const [photo] = sent
  expect(photo.type).toBe('image/jpeg')
  expect(photo.body.equals(camera)).toBe(true)
  expect(photo.about.details).toMatchObject({ width: 4032, height: 3024, file: { bytes: camera.length } })
})

test('a photo that is no JPEG, named one or not, or one over 16 MB, is drawn again at most 2048 pixels a side without its EXIF', async ({ page }) => {
  const { sent } = await signedInMap(page)
  const row = await openPoint(page)
  // A wide screenshot named as a JPEG, and the photo with its EXIF followed by 17 MB of a maker's data:
  // past the most a photo goes as taken.
  const screenshot = await shadesImage(page, 'image/png', 3000, 300)
  const large = Buffer.concat([PHOTO, Buffer.alloc(17 * 1024 ** 2)])
  for (const [name, mimeType, buffer] of [['screen.jpg', 'image/jpeg', screenshot], ['IMG_0002.jpg', 'image/jpeg', large]] as const) {
    await row.getByTestId('photo-input').setInputFiles({ name, mimeType, buffer })
  }
  await expect(page.getByTestId('place-media').getByTestId('media-item')).toHaveCount(2)
  for (const [file, size] of [[screenshot, [2048, 205]], [large, [16, 12]]] as const) {
    const photo = sent.find(photo => (photo.about.details.file as { bytes: number }).bytes === file.length)!
    expect(photo.type).toBe('image/jpeg')
    expect(frameOf(photo.body)).toEqual(size)
    expect(photo.body.indexOf('Exif')).toBe(-1)
    expect(photo.about.details).toMatchObject({ width: size[0], height: size[1], file: { bytes: file.length } })
  }
})

for (const [name, phone] of Object.entries({ iPhone: IPHONE, Pixel: PHONE })) test.describe(`${name}, signed out`, () => {
  test.use(phone)
  /** A take at the open place, its first second recorded. */
  const recordASecond = async (page: Page) => {
    const media = page.getByTestId('place-media')
    await page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' }).tap()
    await expect(media.getByTestId('recording-time')).toHaveText('0:01')
    await media.getByRole('button', { name: 'Stop' }).tap()
  }

  test('a place has the microphone and no camera; a take goes without an account, carrying nothing written, and is claimed once signed in', async ({ page }) => {
    const { sent, anonymous, claims, signIn } = await signedInMap(page, { signedIn: false })
    const row = await openPoint(page)
    await expect(row.getByTestId('photo-input')).toHaveCount(0)
    await page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' }).tap()
    const media = page.getByTestId('place-media')
    // Without an account nobody is answered by e-mail, and the card promises it no one.
    await expect(media.getByRole('listitem').last()).toHaveText('Say anything about this place or the map')
    await expect(media.getByTestId('recording-time')).toHaveText('0:01')
    await media.getByRole('button', { name: 'Stop' }).tap()
    await expect(media.getByRole('button', { name: 'Keep your recordings and places: sign in' })).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('sign-in-row.png') })
    await page.screenshot({ path: test.info().outputPath(`sent-without-account-${name}.png`) })
    expect(sent).toHaveLength(0)
    expect(anonymous).toHaveLength(1)
    const [take] = anonymous
    expect(take.type).toBe('audio/flac')
    expect(wavOf(take.body).length).toBeGreaterThan(48_000)
    expect(take.device).toMatch(/^[0-9a-f]{32}$/)
    expect(Object.keys(take.about).sort()).toEqual(['lat', 'lng', 'takenAt'])
    expect(take.about.lat as number).toBeCloseTo(POINT.lat, 3)
    // Signed in on the phone, the account claims what this phone sent.
    signIn()
    await page.reload()
    await expect.poll(() => claims).toEqual([take.device])
  })

  test("a take without an account refused for its size, or by the day's limit, is said plainly", async ({ page }) => {
    const { answerAnonymous } = await signedInMap(page, { signedIn: false })
    answerAnonymous(route => route.fulfill({ status: 413 }))
    await openPoint(page)
    const media = page.getByTestId('place-media')
    await recordASecond(page)
    await media.getByRole('button', { name: 'Not kept' }).tap()
    await expect(media).toContainText('Not kept: Too large to keep.')
    const limit = 'This phone sent its recordings without an account for today. Sign in to send more, or try tomorrow.'
    answerAnonymous(route => json(route, { error: limit }, 429))
    await recordASecond(page)
    await media.getByRole('button', { name: 'Waiting' }).tap()
    await expect(media).toContainText(`Waiting to be sent: ${limit}`)
  })
})

test.describe('signed out, the session, the claims and the limits', () => {
  /** A take at the open place, its first second recorded. */
  const recordASecond = async (page: Page) => {
    const media = page.getByTestId('place-media')
    await page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' }).tap()
    await expect(media.getByTestId('recording-time')).toHaveText('0:01')
    await media.getByRole('button', { name: 'Stop' }).tap()
  }
  const keep = (route: Route, take: SentWithoutAccount) => json(route, { id: take.id, kind: 'sound', ...take.about, bytes: take.body.length, durationS: 1 })
  /** Opens the place while the session's first ask waits, then holds the page's clock and fails that
   *  ask: the page asks again only when the test moves the clock on. `answerAgain` answers the later asks. */
  const openPointThenFailTheSession = async (page: Page, answerAgain: (route: Route) => unknown) => {
    let failTheFirstAsk!: () => void
    const firstAskFails = new Promise<void>(resolve => { failTheFirstAsk = resolve })
    let asked = 0
    await page.route('**/api/me', async route => {
      if (++asked > 1) return answerAgain(route)
      await firstAskFails
      return route.fulfill({ status: 500 })
    })
    await page.clock.install()
    await expect(await openPoint(page)).toBeVisible()
    await page.clock.pauseAt(Date.now() + 1000)
    failTheFirstAsk()
    // Not told, the map keeps the places as signed out's meanwhile: the failure was taken.
    await expect(page.getByTestId('account').getByRole('button', { name: 'Sign in' })).toBeVisible()
  }

  test('nothing is sent before the session answers: a take left by a signed-out page then goes by its own route and is claimed', async ({ page }) => {
    const { sent, anonymous, claims, answerAnonymous, signIn, holdMe } = await signedInMap(page, { signedIn: false })
    answerAnonymous(route => route.fulfill({ status: 503 }))
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    signIn()
    answerAnonymous(keep)
    const release = holdMe()
    await page.reload()
    await expect(page.getByTestId('open-place')).toBeVisible()
    await page.waitForTimeout(1000)
    expect(anonymous).toHaveLength(1)
    release()
    await expect.poll(() => anonymous.length).toBe(2)
    await expect.poll(() => claims.length).toBeGreaterThan(0)
    expect(sent).toHaveLength(0)
  })

  test('a take without an account that lands after the sign-in is claimed again', async ({ page }) => {
    const { anonymous, claims, answerAnonymous, signIn } = await signedInMap(page, { signedIn: false })
    let land!: () => void
    const landed = new Promise<void>(resolve => { land = resolve })
    answerAnonymous(async (route, take) => { await landed; return keep(route, take) })
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    signIn()
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await expect.poll(() => claims.length).toBe(1)
    land()
    await expect.poll(() => claims.length).toBe(2)
  })

  test('takes the account has no room for are said', async ({ page }) => {
    const { anonymous, answerClaim, signIn } = await signedInMap(page, { signedIn: false })
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    answerClaim(route => json(route, { claimed: 0, left: 1 }))
    signIn()
    await page.reload()
    await expect(page.getByTestId('place-media')).toContainText('A recording this phone sent without an account could not be added: your account is full.')
  })

  test('a take goes on when the account appears, and is the account\'s', async ({ page }) => {
    const { sent, anonymous, signIn } = await signedInMap(page, { signedIn: false })
    await openPoint(page)
    const media = page.getByTestId('place-media')
    await page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' }).tap()
    await expect(media.getByTestId('recording-time')).toHaveText('0:01')
    signIn()
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await expect(media.getByTestId('recording-time')).toHaveText('0:03')
    await media.getByRole('button', { name: 'Stop' }).tap()
    await expect.poll(() => sent.length).toBe(1)
    expect(anonymous).toHaveLength(0)
  })

  test('a limit refused with when it reopens is not tried again before then', async ({ page }) => {
    const { anonymous, answerAnonymous } = await signedInMap(page, { signedIn: false })
    answerAnonymous(route => route.fulfill({ status: 429, contentType: 'application/json', headers: { 'Retry-After': '3600' },
      body: JSON.stringify({ error: 'This phone sent its recordings without an account for today. Sign in to send more, or try tomorrow.' }) }))
    await page.clock.install()
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    await page.clock.fastForward(600_000)
    await page.waitForTimeout(500)
    expect(anonymous).toHaveLength(1)
  })

  test('a session the map could not tell is asked again, and a take waits for it, then goes its way', async ({ page }) => {
    const { sent, anonymous } = await signedInMap(page, { signedIn: false })
    await openPointThenFailTheSession(page, route => json(route, { email: ACCOUNT, titles: [], recent: [] }))
    await recordASecond(page)
    await page.waitForTimeout(1000)
    expect(anonymous).toHaveLength(0)
    expect(sent).toHaveLength(0)
    await page.clock.fastForward(6_000)
    await expect.poll(() => sent.length).toBe(1)
    expect(anonymous).toHaveLength(0)
  })

  test('Send again on a take made before the session is known waits for the session, and the take goes its way whole', async ({ page }) => {
    const { sent, anonymous } = await signedInMap(page, { signedIn: false })
    let sessionKnown = false
    await openPointThenFailTheSession(page, route => sessionKnown ? json(route, { email: ACCOUNT, titles: [], recent: [] }) : route.fulfill({ status: 500 }))
    await recordASecond(page)
    const media = page.getByTestId('place-media')
    await media.getByRole('button', { name: 'Waiting' }).tap()
    await media.getByRole('button', { name: 'Send again' }).tap()
    await page.waitForTimeout(1000)
    expect(anonymous).toHaveLength(0)
    sessionKnown = true
    await page.clock.fastForward(6_000)
    await expect.poll(() => sent.length).toBe(1)
    expect(anonymous).toHaveLength(0)
  })

  test('a take without an account that fails after the sign-in is sent again by its own route, then claimed', async ({ page }) => {
    const { anonymous, claims, answerAnonymous, signIn } = await signedInMap(page, { signedIn: false })
    let fail!: () => void
    const failing = new Promise<void>(resolve => { fail = resolve })
    answerAnonymous(async (route, take) => {
      if (anonymous.length > 1) return keep(route, take)
      await failing
      return route.fulfill({ status: 503, headers: { 'Retry-After': '1' } })
    })
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    signIn()
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await expect.poll(() => claims.length).toBe(1)
    fail()
    await expect.poll(() => anonymous.length).toBe(2)
    expect(anonymous[1].device).toBe(anonymous[0].device)
    await expect.poll(() => claims.length).toBe(2)
  })

  test('a claim that fails is said and asked again', async ({ page }) => {
    const { anonymous, claims, answerClaim, signIn } = await signedInMap(page, { signedIn: false })
    await page.clock.install()
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    answerClaim(route => route.fulfill({ status: 500 }))
    signIn()
    await page.reload()
    const media = page.getByTestId('place-media')
    await expect(media).toContainText('could not be added to your account yet')
    answerClaim(route => json(route, { claimed: 1, left: 0 }))
    await page.clock.fastForward(31_000)
    await expect.poll(() => claims.length).toBe(2)
    await expect(page.getByText('could not be added to your account yet')).toHaveCount(0)
  })

  test("a limit's reopening the server gave is kept through a reload", async ({ page }) => {
    const { anonymous, answerAnonymous } = await signedInMap(page, { signedIn: false })
    answerAnonymous(route => route.fulfill({ status: 429, contentType: 'application/json', headers: { 'Retry-After': '3600' },
      body: JSON.stringify({ error: 'This phone sent its recordings without an account for today. Sign in to send more, or try tomorrow.' }) }))
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    await page.waitForTimeout(500)
    await page.reload()
    await expect(page.getByTestId('open-place')).toBeVisible()
    await page.waitForTimeout(1500)
    expect(anonymous).toHaveLength(1)
  })

  test('a take keeps the id it was made with, whatever the browser holds later', async ({ page }) => {
    const { anonymous, answerAnonymous } = await signedInMap(page, { signedIn: false })
    answerAnonymous(route => route.fulfill({ status: 503 }))
    await openPoint(page)
    await recordASecond(page)
    await expect.poll(() => anonymous.length).toBe(1)
    await page.evaluate(() => localStorage.removeItem('quietmap.device'))
    answerAnonymous(keep)
    await page.reload()
    await expect.poll(() => anonymous.length).toBe(2)
    expect(anonymous[1].device).toBe(anonymous[0].device)
  })

})

test('on a desktop a signed-in visitor has no microphone or camera, and the popup starts with the loudness', async ({ browser }) => {
  // A desktop: a mouse, no touch (the file's phone settings reach a new page too).
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 }, isMobile: false, hasTouch: false })
  await signedInMap(page)
  await page.goto(mapUrl(POINT))
  const { x, y } = await canvasCenter(page)
  await page.mouse.click(x, y)
  const row = page.getByTestId('open-place')
  await expect(row).toBeVisible()
  await expect(row.getByRole('button', { name: 'Record the sound here' })).toBeHidden()
  await expect(page.getByTestId('detail-popup-skeleton').filter({ visible: true })).toBeVisible()
  await page.close()
})
