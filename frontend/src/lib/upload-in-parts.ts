// A recording or a photo sent to the map in parts, so that a weak line that drops costs the part on its
// way and no more: each part is a PATCH of the item's address that says where its bytes begin in the
// body (Upload-Offset) and how long the body is (Upload-Length), as tus.io's uploads do. The server
// answers 204 and where the upload stands now, 409 and where it stands when the part began elsewhere,
// or, once every byte is in, as it answers a body sent at once. The first part is empty: it asks where
// the upload stands, begins it, and is refused before a byte of the body has gone. A part is as much as
// the line carried in PART_SECONDS the part before, from the smallest, so a drop costs seconds on any
// line and a good line sends in few parts. tus itself is not used: its client and server would bring their own addresses,
// stores and more code than this file and the route's (server/src/routes/media.ts), whose checks, an
// account or a device, its room and its limits before any byte is read, must come first.

/** A part's most bytes, which the server reads into memory. */
export const UPLOAD_PART_BYTES_MAX = 4 * 1024 ** 2
/** The smallest part, and each sending's first with bytes: over a second of a 100 kbit/s line. */
const PART_BYTES_MIN = 16 * 1024
const PART_SECONDS = 8
/** A part without its whole answer for this long is given up: a line that died without saying so, or a
 *  phone that slept, leaves a request that never ends. The smallest part takes this long at 1 kbit/s. */
const PART_GIVEN_UP_MS = 120_000

/** Sends `body` to `url` with `headers` until `signal` aborts it. `response` is the answer that ended
 *  it: the kept item's, a refusal's, or null when the map was not reached, did not answer a part in
 *  time or twice said the upload stands elsewhere. `progressed`: a part of it was taken. */
export async function sendInParts(url: string, headers: Record<string, string>, body: Blob, signal: AbortSignal): Promise<{ response: Response | null, progressed: boolean }> {
  let offset = 0
  let partBytes = 0
  let progressed = false
  let stoodElsewhere = false
  for (;;) {
    const part = body.slice(offset, offset + partBytes)
    const givenUp = new AbortController()
    const giveUp = () => givenUp.abort()
    signal.addEventListener('abort', giveUp)
    if (signal.aborted) giveUp()
    const timer = setTimeout(giveUp, PART_GIVEN_UP_MS)
    const sent = performance.now()
    // The answer read whole within the part's time: its headers may come and its body never.
    const response = await fetch(url, {
      method: 'PATCH', headers: { ...headers, 'Upload-Offset': String(offset), 'Upload-Length': String(body.size) }, body: part, signal: givenUp.signal,
    }).then(async answer => new Response(answer.status === 204 ? null : await answer.arrayBuffer(), answer)).catch(() => null)
    clearTimeout(timer)
    signal.removeEventListener('abort', giveUp)
    const stands = response?.headers.get('Upload-Offset')
    if (!response || stands == null || (response.status !== 204 && response.status !== 409)) return { response, progressed }
    if (response.status === 409 && stoodElsewhere) return { response: null, progressed }
    stoodElsewhere = response.status === 409
    if (stoodElsewhere || part.size === 0) partBytes ||= PART_BYTES_MIN
    else {
      progressed = true
      const carried = part.size / (performance.now() - sent) * 1000 * PART_SECONDS
      partBytes = Math.round(Math.min(UPLOAD_PART_BYTES_MAX, Math.max(PART_BYTES_MIN, carried)))
    }
    offset = Number(stands)
  }
}
