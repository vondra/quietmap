// The microphone recorded for the map's later levels (research of 2026-10-25): the browser's voice
// processing asked off (on an iPhone Safari then drops its gain control and noise suppression too;
// Android keeps its gain control), the samples kept raw, 16-bit, at the rate the page's audio runs,
// coded without loss as they come (flac.ts), so the take is ready when it ends. Audio starts only in a
// tap, so the recording's context is made and resumed in the tap that asks for it; a browser that still
// holds it back gets one more tap. A
// microphone the phone still holds for a moment (an iPhone's camera, after a photo) is asked again for
// about 3 s before the visitor is told. The take's time is its first sound's, its length the samples
// taken, never a timer, and it lasts while the page is seen: hidden, interrupted or without its
// microphone, it ends with what it has. A take whose first seconds carry no sound at all (an input that
// gives zeros, as a Bluetooth headset's may) ends with nothing, as a paused microphone's does.
import workletUrl from './recorder-worklet.ts?worker&url'
import { windListener } from './wind.ts'
import { flacEncoder } from './flac.ts'
import { RECORDING_SAMPLES_MAX, RECORDING_SECONDS_MAX, pcm16 } from './wav.ts'

/** The voice processing asked off: requests, which a browser may not grant; what it did is kept. */
const MICROPHONE = { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 }
/** What a microphone the phone still holds refuses with, at once: for a moment after a photo an
 *  iPhone's camera keeps the audio session, and the browser answers any of these, NotAllowedError too
 *  though the map may use the microphone; asked again after these pauses, about 3 s in all, it comes. */
const MICROPHONE_HELD = ['NotReadableError', 'AbortError', 'NotAllowedError']
const MICROPHONE_ASKED_AGAIN_AFTER_MS = [500, 1000, 1500]
/** Whether this page had the microphone before. Only then is a NotAllowedError the phone holding it:
 *  before, it is the browser's answer or its question on its way, and asking again by itself closed that
 *  question as it opened (Chrome on an iPhone, the owner's takes of 2026-12-16). */
let microphoneCame = false
/** What kept the microphone is not the visitor, nor a microphone busy or missing: the browser. */
const NOT_THE_BROWSER = ['NotFoundError', 'NotReadableError', 'AbortError']
// The worklet's file comes with the page on a touch screen, where the microphone is, and a tap finds it
// in the browser's cache: asked for at the tap, it waited 12 s behind a photo's upload on a weak signal
// (the same takes), and a take's first sample waits for it.
if (window.matchMedia('(pointer: coarse)').matches) void fetch(workletUrl, { priority: 'low' }).catch(() => {})
/** A NotAllowedError later than this is a person's answer to the browser's prompt, told at once: asked
 *  again, an iPhone would prompt again. Seeing the prompt, reading it and pressing takes more than
 *  half a second (a reaction to a seen signal alone about a quarter), while a held audio session
 *  refuses within the call's own round trip. */
const PROMPT_ANSWERED_AFTER_MS = 500
const CANNOT_RECORD = 'This browser cannot record here.'
/** A take whose first NO_SOUND_CHECKED_S are quieter than NO_SOUND_DBFS (their RMS against full scale)
 *  holds no microphone's sound: a phone's microphone hisses at about -90 dBFS A-weighted, more
 *  unweighted, while an input that gives nothing gives zeros or their rounding (a Bluetooth headset's on
 *  a Pixel: -115 dBFS; 16-bit rounding alone, -101). */
const NO_SOUND_DBFS = -100
const NO_SOUND_CHECKED_S = 2
const NO_SOUND = "No sound arrives from the microphone. Turn Bluetooth off, or choose the phone's own microphone, and record again."
/** Raised when what a take keeps, or how, changes. */
const RECORDER_VERSION = 1
/** The blocks of samples the worklet hands over in a second: tenths. */
const BLOCKS_A_SECOND = 10
/** The blocks whose levels the page draws while recording: three seconds. */
export const LEVELS_SHOWN = 3 * BLOCKS_A_SECOND

/** Asking for the microphone; audio held back by the browser until a tap; recording. */
export type RecordingPhase = 'asking' | 'held' | 'recording'
/** Why a take ended. */
type TakeEnd = 'stopped' | 'limit' | 'hidden' | 'interrupted' | 'microphone'

export interface Take {
  /** The samples as a FLAC file, from which the server rebuilds them to the bit. */
  sound: Blob
  durationS: number
  /** When its first sound was taken (ms), not when it was asked for: a permission's dialog may take a minute. */
  takenAt: number
  /** How it was recorded, for levels computed later: the browser, the screen, the microphone, the
   *  processing asked and the settings the browser reports (a missing one unknown), why it ended. */
  details: Record<string, unknown>
}

export interface Recorder {
  stop(): void
  /** Ends the take and keeps nothing: a tap the visitor did not mean. */
  discard(): void
  /** Starts the audio the browser held back; called in a tap. */
  resume(): void
}

/** What the visitor is told when the microphone did not start, refused as `name`, by the person when
 *  `personRefused`. */
function problemOf(name: string, personRefused: boolean): string {
  if (name === 'NotAllowedError') {
    return personRefused
      ? "The microphone is not allowed for the map: allow it in the browser's settings."
      : "The microphone is busy or not allowed for the map: try again in a moment, or allow it in the browser's settings."
  }
  if (name === 'NotFoundError') return 'No microphone was found.'
  if (name === 'NotReadableError' || name === 'AbortError') return 'The microphone is busy, perhaps with the camera or another app: try again in a moment.'
  return CANNOT_RECORD
}

/** The microphone; or, when it does not come, what to tell the visitor and whether the browser kept it;
 *  null when the take `ended` meanwhile. Asked again while the phone holds it (MICROPHONE_HELD). */
async function openMicrophone(ended: () => boolean, pauses = MICROPHONE_ASKED_AGAIN_AFTER_MS): Promise<MediaStream | { problem: string, kept: boolean } | null> {
  const asked = performance.now()
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: MICROPHONE })
    microphoneCame = true
    return stream
  } catch (error) {
    const name = error instanceof DOMException ? error.name : ''
    const personRefused = name === 'NotAllowedError' && performance.now() - asked >= PROMPT_ANSWERED_AFTER_MS
    const held = MICROPHONE_HELD.includes(name) && (microphoneCame || name !== 'NotAllowedError')
    const [pause, ...later] = pauses
    if (pause === undefined || personRefused || !held) return { problem: problemOf(name, personRefused), kept: !personRefused && !NOT_THE_BROWSER.includes(name) }
    await new Promise(resolve => setTimeout(resolve, pause))
    return ended() ? null : openMicrophone(ended, later)
  }
}

/** The power of samples whose squares sum to `squares` over `count`, against full scale (dBFS). */
const dbfs = (squares: number, count: number) => 10 * Math.log10(squares / count)

/** The phone's model and system version where the browser tells them (Chrome on Android); an
 *  iPhone never does. */
async function device(): Promise<Record<string, unknown> | null> {
  const data = (navigator as Navigator & { userAgentData?: { getHighEntropyValues(hints: string[]): Promise<Record<string, unknown>> } }).userAgentData
  return data ? data.getHighEntropyValues(['model', 'platformVersion']).catch(() => null) : null
}

/** Starts a recording, in the tap that asked for it, of at most what the server keeps. `onPhase` hears its phase,
 *  the seconds taken, the last LEVELS_SHOWN blocks' levels (dBFS, oldest first) and whether wind blows
 *  on the microphone; `onEnd` gets the take,
 *  or null, what went wrong when nothing was taken, and whether the browser kept the microphone. */
export function startRecording(
  onPhase: (phase: RecordingPhase, seconds: number, levels: number[], windy: boolean) => void,
  onEnd: (take: Take | null, problem?: string, microphoneKept?: boolean) => void,
): Recorder {
  const context = new AudioContext()
  void context.resume()
  const rate = context.sampleRate
  // At most what the server keeps: ten minutes, and its samples at 48 kHz.
  const samplesMax = Math.min(RECORDING_SAMPLES_MAX, Math.round(RECORDING_SECONDS_MAX * rate))
  const flac = flacEncoder(rate)
  let taken = 0
  let takenAt: number | null = null
  /** The levels of the last LEVELS_SHOWN blocks, oldest first. */
  const recentLevels: number[] = []
  const windBlows = windListener(rate, BLOCKS_A_SECOND)
  let windy = false
  /** The squares of the samples of the first NO_SOUND_CHECKED_S, until they are judged. */
  let squaresAtStart: number | null = 0
  let phase: RecordingPhase = 'asking'
  let stream: MediaStream | null = null
  // The graph's nodes, held here: a browser may collect a source no one holds, and its sound stops.
  let nodes: AudioNode[] = []
  let wakeLock: WakeLockSentinel | null = null
  let ended = false
  const details: Record<string, unknown> = {
    recorder: RECORDER_VERSION,
    startedAt: new Date().toISOString(),
    userAgent: navigator.userAgent,
    screen: { width: screen.width, height: screen.height, pixelRatio: devicePixelRatio },
    sampleRate: rate,
    asked: MICROPHONE,
  }
  void device().then(values => { details.device = values })
  // The screen kept on, asked in the tap (Safari may refuse a lock asked later): a phone that locks
  // itself would end the take.
  void navigator.wakeLock?.request('screen').then(lock => {
    if (ended) void lock.release()
    else wakeLock = lock
  }).catch(() => {})
  const show = () => onPhase(phase, Math.floor(taken / rate), [...recentLevels], windy)

  const hidden = () => {
    if (document.visibilityState === 'hidden') end('hidden')
  }
  const left = () => end('hidden')
  document.addEventListener('visibilitychange', hidden)
  window.addEventListener('pagehide', left)

  function end(why: TakeEnd | null, problem?: string, microphoneKept = false) {
    if (ended) return
    ended = true
    document.removeEventListener('visibilitychange', hidden)
    window.removeEventListener('pagehide', left)
    stream?.getTracks().forEach(track => track.stop())
    void wakeLock?.release().catch(() => {})
    void context.close().catch(() => {})
    if (why === null || taken === 0) return onEnd(null, problem, microphoneKept)
    // Ended before its first seconds were judged, it is judged by what it has.
    if (squaresAtStart !== null && dbfs(squaresAtStart, taken) < NO_SOUND_DBFS) return onEnd(null, NO_SOUND)
    onEnd({ sound: flac.end(), durationS: taken / rate, takenAt: takenAt ?? Date.now(), details: { ...details, endedAt: new Date().toISOString(), ended: why } })
  }

  function begin() {
    if (ended) return
    phase = 'recording'
    show()
  }

  // A take runs until the visitor stops it, or until it holds its most samples, and is kept then.
  function keep(samples: Float32Array) {
    if (ended) return
    takenAt ??= Math.round(Date.now() - samples.length / rate * 1000)
    const kept = samples.subarray(0, samplesMax - taken)
    const squares = kept.reduce((sum, sample) => sum + sample * sample, 0)
    recentLevels.push(dbfs(squares, kept.length))
    if (recentLevels.length > LEVELS_SHOWN) recentLevels.shift()
    windy = windBlows(kept)
    flac.add(pcm16(kept))
    taken += kept.length
    if (squaresAtStart !== null) {
      squaresAtStart += squares
      if (taken >= NO_SOUND_CHECKED_S * rate) {
        if (dbfs(squaresAtStart, taken) < NO_SOUND_DBFS) return end(null, NO_SOUND)
        squaresAtStart = null
      }
    }
    if (taken >= samplesMax) end('limit')
    else show()
  }

  void (async () => {
    try {
      const opened = await openMicrophone(() => ended)
      if (opened && 'problem' in opened) return end(null, opened.problem, opened.kept)
      stream = opened
      if (!stream || ended) return stream?.getTracks().forEach(track => track.stop())
      const [track] = stream.getAudioTracks()
      // The device's ids are random per site and say nothing of the sound.
      const settings: Record<string, unknown> = { ...track.getSettings() }
      delete settings.deviceId
      delete settings.groupId
      Object.assign(details, { microphone: track.label, settings })
      // A microphone paused (another app, Safari's own control) gives silence, not quiet: the take
      // ends with what it has.
      if (track.muted) return end(null, 'The microphone is paused or in use by another app.')
      for (const lost of ['ended', 'mute']) track.addEventListener(lost, () => end('microphone'))
      await context.audioWorklet.addModule(workletUrl)
      if (ended) return
      const node = new AudioWorkletNode(context, 'quietmap-recorder', {
        channelCount: 1, channelCountMode: 'explicit', channelInterpretation: 'speakers', processorOptions: { blockSamples: Math.round(rate / BLOCKS_A_SECOND) },
      })
      node.port.onmessage = (event: MessageEvent<Float32Array>) => keep(event.data)
      // Safari runs only nodes that reach the speakers; this one reaches them silent.
      const silence = context.createGain()
      silence.gain.value = 0
      nodes = [context.createMediaStreamSource(stream), node, silence]
      nodes.reduce((from, to) => from.connect(to)).connect(context.destination)
      context.addEventListener('statechange', () => {
        if (ended) return
        if (context.state === 'running' && phase === 'held') begin()
        else if (context.state !== 'running' && phase === 'recording') end('interrupted')
      })
      // A context the browser does not let start leaves resume() waiting for a tap: after a second,
      // the visitor is asked for it.
      await Promise.race([context.resume(), new Promise(resolve => setTimeout(resolve, 1000))]).catch(() => {})
      if (ended) return
      if (context.state === 'running') begin()
      else {
        phase = 'held'
        show()
      }
    } catch {
      end(null, CANNOT_RECORD)
    }
  })()
  show()

  return {
    stop: () => end('stopped'),
    discard: () => end(null),
    resume: () => void context.resume(),
  }
}
