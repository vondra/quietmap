// A take on a weak line in a real browser, the server mocked: sent in parts, one whose line dropped
// waits and goes on from where it stopped, after a reload too, so that what the map already holds is
// not sent twice; while parts get through, their answers lost too, it is tried again in seconds, however
// long nothing got through before; one sent to a server that takes no parts yet, or no more, waits
// and goes by itself once it does; and of the takes waiting together, the smallest goes first.
import { expect, test, type Page } from '@playwright/test'
import { signedInMap, wavOf } from './media-server'
import { PHONE, openPoint } from './support'

test.use({ ...PHONE, permissions: ['microphone'] })

/** A microphone of full-scale noise, which no coding shrinks: two seconds of it go in more than one part. */
const noisyMicrophone = (page: Page) => page.addInitScript(() => {
  navigator.mediaDevices.getUserMedia = async () => {
    const context = new AudioContext()
    const microphone = context.createMediaStreamDestination()
    const noise = context.createBuffer(1, context.sampleRate, context.sampleRate)
    noise.getChannelData(0).forEach((_, k, samples) => { samples[k] = Math.random() * 2 - 1 })
    const source = Object.assign(context.createBufferSource(), { buffer: noise, loop: true })
    source.connect(microphone)
    source.start()
    await context.resume()
    return microphone.stream
  }
})

/** Records two seconds at the open place. */
async function recordTwoSeconds(page: Page) {
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  await row.getByRole('button', { name: 'Record the sound here' }).tap()
  await expect(media.getByTestId('recording-time')).toHaveText('0:02')
  await media.getByRole('button', { name: 'Stop' }).tap()
  return media
}

for (const phone of [false, true]) test.describe(phone ? 'phone' : 'desktop', () => {
  // A desktop's width on a touch screen, a tablet's: the place's card, with the microphone.
  if (!phone) test.use({ viewport: { width: 1280, height: 720 }, isMobile: false, userAgent: undefined })
  test('a take whose line dropped goes on from where it stopped, after a reload too, and what the map holds is not sent twice', async ({ page }) => {
    await noisyMicrophone(page)
    const { sent, parts, loseParts } = await signedInMap(page)
    // The line carries the first part with bytes and drops in the next.
    loseParts(part => part.offset > 0)
    const media = await recordTwoSeconds(page)
    await expect.poll(() => parts.filter(part => part.offset > 0).length).toBe(1)
    await media.getByRole('button', { name: 'Waiting' }).tap()
    await expect(media).toContainText('Waiting to be sent: The map could not be reached.')
    const [asked, first, lost] = parts
    expect([asked.offset, asked.bytes, first.offset, lost.offset]).toEqual([0, 0, 0, first.bytes])
    expect(first.bytes).toBeGreaterThan(0)
    expect(lost.bytes).toBeGreaterThan(first.bytes)
    await page.screenshot({ path: test.info().outputPath(`waiting-after-a-drop-${phone ? 'phone' : 'desktop'}.png`) })

    loseParts(() => false)
    await page.reload()
    await expect(media.getByTestId('media-item')).toHaveCount(1)
    await expect(media.getByRole('button', { name: 'Waiting' })).toHaveCount(0)
    // The page reloaded asks where the upload stands and sends the rest.
    const [askedAgain, ...rest] = parts.slice(3)
    expect([askedAgain.offset, askedAgain.bytes]).toEqual([0, 0])
    expect(rest.map(part => part.offset)).toEqual(rest.map((_, k) => first.bytes + rest.slice(0, k).reduce((bytes, part) => bytes + part.bytes, 0)))
    const take = sent.at(-1)!
    expect(take.body).toHaveLength(first.bytes + rest.reduce((bytes, part) => bytes + part.bytes, 0))
    // Two seconds of noise at the browser's rate, each sample as recorded.
    expect(wavOf(take.body).length).toBeGreaterThan(2 * 2 * 44_100)
    await page.screenshot({ path: test.info().outputPath(`kept-after-a-drop-${phone ? 'phone' : 'desktop'}.png`) })
  })
})

test('a line that carries a part and then drops is tried again in seconds, however long nothing got through before', async ({ page }) => {
  await noisyMicrophone(page)
  const { sent, parts, loseParts, reach } = await signedInMap(page, { reachable: false })
  // The pauses before it is sent again pass on the page's clock.
  await page.clock.install()
  const media = await recordTwoSeconds(page)
  // Nothing gets through three times: the pauses grow to a minute.
  for (const [sendings, pause] of [[1, '00:06'], [2, '00:16'], [3, '01:01']] as const) {
    await expect.poll(() => sent.length).toBe(sendings)
    await expect(media.getByRole('button', { name: 'Waiting' })).toBeVisible()
    if (sendings === 3) {
      reach()
      loseParts(part => part.offset > 0)
    }
    await page.clock.fastForward(pause)
  }
  // The fourth sending gets a part through and loses the next: the fifth comes after five seconds.
  await expect.poll(() => parts.filter(part => part.offset > 0).length).toBe(1)
  await expect(media.getByRole('button', { name: 'Waiting' })).toBeVisible()
  loseParts(() => false)
  await page.clock.fastForward('00:06')
  await expect(media.getByTestId('media-item')).toHaveCount(1)
  expect(sent).toHaveLength(5)
})

test('parts taken whose answers were lost count as got through: the next sending comes in seconds', async ({ page }) => {
  await noisyMicrophone(page)
  const { sent, loseAnswers, reach } = await signedInMap(page, { reachable: false })
  await page.clock.install()
  const media = await recordTwoSeconds(page)
  // Nothing gets through three times; then the first part with bytes is taken and its answer lost, which
  // the page cannot know: the pauses grow to five minutes.
  for (const [sendings, pause] of [[1, '00:06'], [2, '00:16'], [3, '01:01'], [4, '05:01']] as const) {
    await expect.poll(() => sent.length).toBe(sendings)
    await expect(media.getByRole('button', { name: 'Waiting' })).toBeVisible()
    if (sendings === 3) {
      reach()
      loseAnswers(part => part.bytes > 0)
    }
    await page.clock.fastForward(pause)
  }
  // The fifth sending learns that the map holds that part, and loses the next one's answer: more got
  // through, so the sixth comes after five seconds, and learns that the map holds it all.
  await expect.poll(() => sent.length).toBe(5)
  await expect(media.getByRole('button', { name: 'Waiting' })).toBeVisible()
  loseAnswers(() => false)
  await page.clock.fastForward('00:06')
  await expect(media.getByTestId('media-item')).toHaveCount(1)
  expect(sent).toHaveLength(6)
})

test('a take sent to a server that takes no parts waits, and goes by itself once it does', async ({ page }) => {
  await noisyMicrophone(page)
  const { sent, takesParts } = await signedInMap(page)
  takesParts(false)
  await page.clock.install()
  const media = await recordTwoSeconds(page)
  await expect.poll(() => sent.length).toBe(1)
  await media.getByRole('button', { name: 'Waiting' }).tap()
  await expect(media).toContainText('Waiting to be sent: The map cannot take it now.')
  takesParts(true)
  await page.clock.fastForward('00:06')
  await expect(media.getByTestId('media-item')).toHaveCount(1)
})

test('takes that wait behind one on its way go the smallest first: on a weak line one arrives soon', async ({ page }) => {
  test.setTimeout(60_000)
  await noisyMicrophone(page)
  const { sent } = await signedInMap(page)
  // The line holds the first take's sending while the visitor records a long take and then a short one.
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route(/\/api\/media\/[0-9a-f]{32}$/, async route => {
    await held
    await route.fallback()
  })
  const row = await openPoint(page)
  const media = page.getByTestId('place-media')
  for (const seconds of [1, 2, 1]) {
    await row.getByRole('button', { name: 'Record the sound here' }).tap()
    await expect(media.getByTestId('recording-time')).toHaveText(`0:0${seconds}`)
    await media.getByRole('button', { name: 'Stop' }).tap()
  }
  release()
  await expect(media.getByTestId('media-item')).toHaveCount(3)
  const [, short, long] = sent
  expect(short.about.takenAt).toBeGreaterThan(long.about.takenAt)
  expect(short.body.length).toBeLessThan(long.body.length)
})
