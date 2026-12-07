// A photo as the map keeps it: a JPEG, which phones' cameras write, as it was taken, every byte with the
// camera's metadata (the time, the camera, often the position), sent in parts up to PHOTO_BYTES_MAX; any
// other image, or a larger one, drawn again from the browser's own decoding to a JPEG, upright, at most
// 2048 pixels a side at quality 0.82 and without metadata, so that a weak signal sends it (about 1 MB for a
// 12-megapixel photo). The server checks a JPEG's structure and keeps it as it came
// (server/src/media/check.ts).
const PHOTO_SIDE_MAX = 2048
const JPEG_QUALITY = 0.82
/** A photo's most bytes: a 108-megapixel phone's JPEG, about 15 MB, goes as taken; a larger is drawn again. */
export const PHOTO_BYTES_MAX = 16 * 1024 ** 2

/** The photo the map keeps of `file`: the file itself when it is a JPEG of at most PHOTO_BYTES_MAX
 *  (`asTaken`), else drawn again; with its size in pixels. Null when this browser cannot read it (a HEIC
 *  outside Safari). */
export async function photoOf(file: File): Promise<{ blob: Blob, width: number, height: number, asTaken: boolean } | null> {
  const url = URL.createObjectURL(file)
  try {
    const image = new Image()
    image.src = url
    await image.decode()
    if (file.type === 'image/jpeg' && file.size <= PHOTO_BYTES_MAX) {
      return { blob: file, width: image.naturalWidth, height: image.naturalHeight, asTaken: true }
    }
    const scale = Math.min(1, PHOTO_SIDE_MAX / Math.max(image.naturalWidth, image.naturalHeight))
    const canvas = document.createElement('canvas')
    canvas.width = Math.round(image.naturalWidth * scale)
    canvas.height = Math.round(image.naturalHeight * scale)
    const context = canvas.getContext('2d')
    if (!context) return null
    context.imageSmoothingQuality = 'high'
    context.drawImage(image, 0, 0, canvas.width, canvas.height)
    const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/jpeg', JPEG_QUALITY))
    return blob && { blob, width: canvas.width, height: canvas.height, asTaken: false }
  } catch {
    return null
  } finally {
    URL.revokeObjectURL(url)
  }
}
