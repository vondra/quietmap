// A permission the browser refused, watched for the visitor to allow it without loading the page again (at
// the icon beside the address, in the browser's settings): the position (record-here.ts) and the
// microphone (media-keeper.ts) are offered again as soon as the page can see it.

/** Calls `lifted` once the browser's word on `name` changes from what it was at this call to anything but a
 *  refusal: allowed, or to be asked again. The browser is asked now, when it tells a change, and as the page
 *  is shown again, each time anew: a browser that tells no change may not change the answer it gave either.
 *  A browser without the Permissions API for `name` (Safari before 16; for the microphone Firefox before
 *  132) tells nothing: the refusal stands until the next tap or load. The function returned ends the watch. */
export function whenRefusalLifted(name: PermissionName, lifted: (now: 'granted' | 'prompt') => void): () => void {
  let stopped = false
  let asked: PermissionStatus | undefined
  // A dismissed question leaves `prompt`, which a block may follow: the last word seen is the one to change.
  let seen: PermissionState | undefined
  const stop = () => {
    stopped = true
    if (asked) asked.onchange = null
    document.removeEventListener('visibilitychange', looks)
  }
  function looks() {
    void navigator.permissions?.query({ name }).then(status => {
      if (stopped) return
      if (asked) asked.onchange = null
      asked = status
      status.onchange = looks
      const before = seen
      const now = seen = status.state
      if (before === undefined || now === before || now === 'denied') return
      stop()
      lifted(now)
    }, () => {})
  }
  document.addEventListener('visibilitychange', looks)
  looks()
  return stop
}
