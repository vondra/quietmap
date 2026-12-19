// What a browser's refusal of the position or the microphone leaves the page to offer, the way to the
// phone's own browser, once (real-browser.ts), and to say.
import { HANDED_OVER, realBrowser } from './real-browser.ts'
import { forgetWord, tabKeeps } from './record-here.ts'

const KEPT = 'quietmap.handed-over'
const handedOver = new URLSearchParams(window.location.search).has(HANDED_OVER) || tabKeeps.get(KEPT) !== null
// Where the tab cannot keep it, the mark stays in the address, for a reload.
if (handedOver && tabKeeps.set(KEPT, '1')) forgetWord(HANDED_OVER)

/** The phone's own browser to offer: none on a page it opened already, which the address's mark tells;
 *  the mark is kept for the tab, through a reload, and leaves the address, which may be copied. */
export const wayOut = handedOver ? null : realBrowser(navigator.userAgent, navigator.userAgentData?.brands)

/** What the page says when its browser does not allow `what`. Beside the way out the way is the cure; with
 *  none left (the page came that way, the browser is the phone's own, or the device is no phone), where a
 *  browser keeps a site's own permissions: Chrome's icon and Safari's page menu both stand beside the
 *  address (a tester on a Pixel, 2026-12-17: Chrome never asks again, and "the browser's settings" did not
 *  say where), which the map opened from the phone's home screen does not show (the manifest's standalone). */
export const notAllowed = (what: 'position' | 'microphone') =>
  `The ${what} is not allowed for the map: allow it ${wayOut || !window.matchMedia('(display-mode: browser)').matches ? "in the browser's settings" : 'at the icon beside the address'}.`
