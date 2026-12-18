// A permission the browser refused, watched for the visitor to allow it without loading the page again (at
// the icon beside the address, in the browser's settings): the position (record-here.ts) and the
// microphone (media-keeper.ts) are offered again as soon as the page can see it.

/** Calls `lifted` once the browser's word on `name` changes from what it was at this call to anything but a
 *  refusal: allowed, or to be asked again. Looked at when the browser tells a change, and as the page is
 *  shown again, for a browser that tells the word but not its change. A browser without the Permissions
 *  API for `name` (Safari before 16; for the microphone Firefox before 132) tells nothing: the refusal
 *  stands until the next tap or load. The function returned ends the watch. */
export function whenRefusalLifted(name: PermissionName, lifted: (now: 'granted' | 'prompt') => void): () => void {
  let stopped = false
  let stop = () => { stopped = true }
  void navigator.permissions?.query({ name }).then(status => {
    if (stopped) return
    // A dismissed question leaves `prompt`, which a block may follow: the last word seen is the one to change.
    let seen = status.state
    const looks = () => {
      const now = status.state
      if (now === seen) return
      seen = now
      if (now === 'denied') return
      stop()
      lifted(now)
    }
    status.onchange = looks
    document.addEventListener('visibilitychange', looks)
    stop = () => {
      status.onchange = null
      document.removeEventListener('visibilitychange', looks)
    }
  }, () => {})
  return () => stop()
}
