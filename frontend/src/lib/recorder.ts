// The microphone recorded for the map's later levels (research of 2026-10-25): the browser's voice
// processing asked off (on an iPhone Safari then drops its gain control and noise suppression too;
// Android keeps its gain control), the samples kept raw, 16-bit, at the rate the page's audio runs,
// coded without loss as they come (flac.ts), so the take is ready when it ends. Audio starts only in a
// tap, so the recording's context is made and resumed in the tap that asks for it; a browser that still
// holds it back gets one more tap. The microphone is asked for once a tap. Chrome's question on an iPhone
// still closes by itself after a second or two (the owner, 16 and 17 December 2026), by a cause this file
// does not show: a refusal is reported with what the page saw since the tap (trial.ts). The
// take's time is its first sound's, its length the samples
// taken, never a timer, and it lasts while the page is seen: hidden, interrupted or without its
// microphone, it ends with what it has. A take whose first seconds carry no sound at all (an input that
// gives zeros, as a Bluetooth headset's may) ends with nothing, as a paused microphone's does.
import workletUrl from './recorder-worklet.ts?worker&url'
import { microphoneAsked, without } from './trial.ts'
import { notAllowed } from './way-out.ts'
import { windListener } from './wind.ts'
import { flacEncoder } from './flac.ts'
import { RECORDING_SAMPLES_MAX, RECORDING_SECONDS_MAX, pcm16 } from './wav.ts'

/** The voice processing asked off: requests, which a browser may not grant; what it did is kept. */
const MICROPHONE = { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 }
// The worklet's file comes with the page on a touch screen, where the microphone is, and a tap finds it
// in the browser's cache: asked for at the tap, it waited 12 s behind a photo's upload on a weak signal
// (the owner's takes of 2026-12-16), and a take's first sample waits for it.
// Read to its end: a cache may keep only an answer that was.
if (window.matchMedia('(pointer: coarse)').matches) void fetch(workletUrl).then(answer => answer.arrayBuffer()).catch(() => {})
const CANNOT_RECORD = 'This browser cannot record here.'
/** A worklet hands a block over every tenth of a second once the audio runs: thirty missed are no slow start. */
const NO_BLOCKS_MS = 3000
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

/** What the visitor is told when the microphone did not start, refused as `name`. Refused though the
 *  browser allows it to the map, the phone keeps it from the browser, and the phone's settings are the
 *  cure: the error's name and message are the same whoever refused, and the browser's word on the
 *  microphone is the map's own, the phone's for the browser left out (Chromium's source, Chrome 158; a
 *  tester's Pixel, 2026-12-18: a grant to Chrome for once had passed, the browser's settings allowing all). */
async function problemOf(name: string): Promise<string> {
  if (name === 'NotAllowedError') {
    const allowedToTheMap = await navigator.permissions?.query({ name: 'microphone' }).then(status => status.state === 'granted', () => false)
    return allowedToTheMap ? "The microphone is not allowed for this browser: allow it in the phone's settings." : notAllowed('microphone')
  }
  if (name === 'NotFoundError') return 'No microphone was found.'
  if (name === 'NotReadableError' || name === 'AbortError') return 'The microphone is busy, perhaps with the camera or another app: try again in a moment.'
  return CANNOT_RECORD
}

/** The microphone, asked for once; or, when it does not come, what to tell the visitor, whether the
 *  browser kept it, as one that does not let pages have it, where the phone's own browser may, and
 *  whether by the permission refused, which the browser may come to give. */
async function openMicrophone(audio: AudioContext): Promise<MediaStream | { problem: string, kept: boolean, refused: boolean }> {
  const answered = microphoneAsked(audio)
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: MICROPHONE })
    answered()
    return stream
  } catch (error) {
    const name = error instanceof Error ? error.name : ''
    answered(name)
    return { problem: await problemOf(name), kept: !['NotFoundError', 'NotReadableError', 'AbortError'].includes(name), refused: name === 'NotAllowedError' }
  }
}

/** The power of samples whose squares sum to `squares` over `count`, against full scale (dBFS). */
const dbfs = (squares: number, count: number) => 10 * Math.log10(squares / count)

/** The phone's model and system version where the browser tells them (Chrome on Android); an
 *  iPhone never does. */
async function device(): Promise<Record<string, unknown> | null> {
  return navigator.userAgentData?.getHighEntropyValues(['model', 'platformVersion']).catch(() => null) ?? null
}

/** Starts a recording, in the tap that asked for it, of at most what the server keeps. `onPhase` hears its phase,
 *  the seconds taken, the last LEVELS_SHOWN blocks' levels (dBFS, oldest first) and whether wind blows
 *  on the microphone; `onEnd` gets the take,
 *  or null, what went wrong when nothing was taken, whether the browser kept the microphone, and whether
 *  by the permission refused. */
export function startRecording(
  onPhase: (phase: RecordingPhase, seconds: number, levels: number[], windy: boolean) => void,
  onEnd: (take: Take | null, problem?: string, microphoneKept?: boolean, microphoneRefused?: boolean) => void,
): Recorder {
  const context = new AudioContext()
  if (!without('resume')) void context.resume()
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
  if (!without('wakelock')) void navigator.wakeLock?.request('screen').then(lock => {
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

  function end(why: TakeEnd | null, problem?: string, microphoneKept = false, microphoneRefused = false) {
    if (ended) return
    ended = true
    clearTimeout(noBlocks)
    document.removeEventListener('visibilitychange', hidden)
    window.removeEventListener('pagehide', left)
    stream?.getTracks().forEach(track => track.stop())
    void wakeLock?.release().catch(() => {})
    void context.close().catch(() => {})
    if (why === null || taken === 0) return onEnd(null, problem, microphoneKept, microphoneRefused)
    // Ended before its first seconds were judged, it is judged by what it has.
    if (squaresAtStart !== null && dbfs(squaresAtStart, taken) < NO_SOUND_DBFS) return onEnd(null, NO_SOUND)
    onEnd({ sound: flac.end(), durationS: taken / rate, takenAt: takenAt ?? Date.now(), details: { ...details, endedAt: new Date().toISOString(), ended: why } })
  }

  /** The audio runs: the take records from its first block of samples, and a worklet that hands none
   *  over ends it. */
  let noBlocks: ReturnType<typeof setTimeout> | undefined
  function begin() {
    if (ended) return
    noBlocks ??= setTimeout(() => end(null, CANNOT_RECORD, true), NO_BLOCKS_MS)
  }

  // A take runs until the visitor stops it, or until it holds its most samples, and is kept then.
  function keep(samples: Float32Array) {
    if (ended) return
    clearTimeout(noBlocks)
    phase = 'recording'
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
      // Not before the caller holds the recorder: a browser without the worklet throws here at once, and
      // a take ended inside the call that makes it left the page with a recorder that could not end.
      await null
      // The worklet loads while the browser asks for the microphone, not after.
      const worklet = context.audioWorklet.addModule(workletUrl)
      worklet.catch(() => {})
      const opened = await openMicrophone(context)
      if ('problem' in opened) return end(null, opened.problem, opened.kept, opened.refused)
      stream = opened
      if (ended) return stream.getTracks().forEach(track => track.stop())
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
      await worklet
      if (ended) return
      const node = new AudioWorkletNode(context, 'quietmap-recorder', {
        channelCount: 1, channelCountMode: 'explicit', channelInterpretation: 'speakers', processorOptions: { blockSamples: Math.round(rate / BLOCKS_A_SECOND) },
      })
      node.port.onmessage = (event: MessageEvent<Float32Array>) => keep(event.data)
      // A worklet that dies gives no more samples, the audio still running: the take ends with what it has.
      node.addEventListener('processorerror', () => end('interrupted', CANNOT_RECORD, true))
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
      // A browser that cannot set the recorder up: the phone's own may.
      end(null, CANNOT_RECORD, true)
    }
  })()
  show()

  return {
    stop: () => end('stopped'),
    discard: () => end(null),
    resume: () => void context.resume(),
  }
}
