// What is in the map's code only to find, on a real iPhone, what closes Chrome's question for the microphone
// by itself (the owner, 16 and 17 December 2026): words in the address that leave one thing out of the tap
// (/?without=wakelock,resume,rewrite), and what the page saw from the tap to a refusal, sent as an error
// report. Deleted with the finding.
import { sendErrorReport } from './error-report.ts'

const leftOut = new Set(new URLSearchParams(window.location.search).get('without')?.split(','))
/** Whether the address asks to leave `what` out. */
export const without = (what: 'wakelock' | 'resume' | 'rewrite') => leftOut.has(what)

/** Watches the page from a tap that asks for the microphone. The function it returns ends the watch and,
 *  given the name the microphone was refused by, sends the map's server what the page saw since the tap:
 *  nothing of the place or the visitor. */
export function microphoneAsked(audio: AudioContext) {
  const asked = performance.now()
  const address = window.location.href
  const since: string[] = []
  const saw = (event: Event) => since.push(event.type)
  document.addEventListener('visibilitychange', saw)
  window.addEventListener('blur', saw)
  return (refusedAs?: string) => {
    document.removeEventListener('visibilitychange', saw)
    window.removeEventListener('blur', saw)
    if (refusedAs !== undefined) sendErrorReport(`Microphone ${refusedAs || 'refused'}: after ${Math.round(performance.now() - asked)} ms; ${document.visibilityState}; ${document.hasFocus() ? 'focused' : 'not focused'}; audio ${audio.state}; since the tap: ${since.join(' ') || 'no event'}; address ${window.location.href === address ? 'kept' : 'rewritten'}`)
  }
}
