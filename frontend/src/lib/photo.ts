// A photo as the map keeps it: a JPEG, which phones' cameras write, the whole file as it was taken, with
// what the camera wrote in it (the time, the camera, often the position) and anything a phone attaches (a
// motion photo's clip), sent in parts up to PHOTO_BYTES_MAX; any other image, or a larger one, drawn again
// from the browser's own decoding to a JPEG, upright, at most 2048 pixels a side at quality 0.82 and
// without metadata, so that a weak signal sends it (about 1 MB for a 12-megapixel photo). A JPEG is told by
// its first bytes, as the server tells it (server/src/media/check.ts): a file's type comes from its name.
const PHOTO_SIDE_MAX = 2048
const JPEG_QUALITY = 0.82
const JPEG_MIME = 'image/jpeg'
/** A photo's most bytes, as a phone counts them: a 108-megapixel phone's JPEG, about 15 MB, goes as
 *  taken; a larger is drawn again. */
export const PHOTO_BYTES_MAX = 16_000_000

/** The photo the map keeps of `file`: the file itself, typed a JPEG, when it is one of at most
 *  PHOTO_BYTES_MAX, else drawn again; with its size in pixels. Null when this browser cannot read it (a
 *  HEIC outside Safari). */
export async function photoOf(file: File): Promise<{ blob: Blob, width: number, height: number } | null> {
  const url = URL.createObjectURL(file)
  try {
    const image = new Image()
    image.src = url
    await image.decode()
    const head = new Uint8Array(await file.slice(0, 3).arrayBuffer())
    if (head[0] === 0xff && head[1] === 0xd8 && head[2] === 0xff && file.size <= PHOTO_BYTES_MAX) {
      return { blob: new Blob([file], { type: JPEG_MIME }), width: image.naturalWidth, height: image.naturalHeight }
    }
    const scale = Math.min(1, PHOTO_SIDE_MAX / Math.max(image.naturalWidth, image.naturalHeight))
    const canvas = document.createElement('canvas')
    // An image thinner than a pixel at that scale (8000 by 1) keeps one.
    canvas.width = Math.max(1, Math.round(image.naturalWidth * scale))
    canvas.height = Math.max(1, Math.round(image.naturalHeight * scale))
    const context = canvas.getContext('2d')
    if (!context) return null
    context.imageSmoothingQuality = 'high'
    context.drawImage(image, 0, 0, canvas.width, canvas.height)
    const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, JPEG_MIME, JPEG_QUALITY))
    return blob && { blob, width: canvas.width, height: canvas.height }
  } catch {
    return null
  } finally {
    URL.revokeObjectURL(url)
  }
}
