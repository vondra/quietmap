// The microphone recorded for the map's later levels (research of 2026-10-25): the browser's voice
// processing asked off (on an iPhone Safari then drops its gain control and noise suppression too;
// Android keeps its gain control), the samples kept raw, 16-bit, at the rate the page's audio runs,
// which the WAV states (wav.ts). Audio starts only in a tap, so the recording's context is made and
// resumed in the tap that asks for it; a browser that still holds it back gets one more tap. A
// microphone the phone still holds for a moment (an iPhone's camera, after a photo) is asked again for
// about 3 s before the visitor is told. The take's time is its first sound's, its length the samples
// taken, never a timer, and it lasts while the page is seen: hidden, interrupted or without its
// microphone, it ends with what it has. A take whose first seconds carry no sound at all (an input that
// gives zeros, as a Bluetooth headset's may) ends with nothing, as a paused microphone's does.
import workletUrl from './recorder-worklet.ts?worker&url'
import { RECORDING_SAMPLES_MAX, RECORDING_SECONDS_MAX, pcm16, wavFile } from './wav.ts'

/** The voice processing asked off: requests, which a browser may not grant; what it did is kept. */
const MICROPHONE = { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 }
/** What a microphone the phone still holds refuses with, at once: for a moment after a photo an
 *  iPhone's camera keeps the audio session, and the browser answers any of these, NotAllowedError too
 *  though the map may use the microphone; asked again after these pauses, about 3 s in all, it comes. */
const MICROPHONE_HELD = ['NotReadableError', 'AbortError', 'NotAllowedError']
const MICROPHONE_ASKED_AGAIN_AFTER_MS = [500, 1000, 1500]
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
/** The worklet's blocks in a second (recorder-worklet.ts). */
const TENTHS_A_SECOND = 10
/** The tenths of a second whose levels the page draws while recording: three seconds. */
export const LEVELS_SHOWN = 3 * TENTHS_A_SECOND
/** Wind on a microphone is low and gusty, where a road's hum is as low but steady, and speech or birds
 *  are higher: over the last second, the energy below `lowHz` stands `overDb` above that of `bandHz`,
 *  and the low band's level jumps by `gustDb` between tenths (their standard deviation); the visitor
 *  is told for `toldS` after. On the first testers' takes it told 84 and 86 % of the time in the two
 *  windy ones, and at most 7 % in the calm ones. */
const WIND = { lowHz: 150, bandHz: [300, 3000], overDb: 20, gustDb: 4, toldS: 3 }

/** Asking for the microphone; audio held back by the browser until a tap; recording. */
export type RecordingPhase = 'asking' | 'held' | 'recording'
/** Why a take ended. */
type TakeEnd = 'stopped' | 'limit' | 'hidden' | 'interrupted' | 'microphone'

export interface Take {
  wav: Blob
  durationS: number
  /** When its first sound was taken (ms), not when it was asked for: a permission's dialog may take a minute. */
  takenAt: number
  /** How it was recorded, for levels computed later: the browser, the screen, the microphone, the
   *  processing asked and the settings the browser reports (a missing one unknown), why it ended. */
  details: Record<string, unknown>
}

export interface Recorder {
  stop(): void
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

/** The microphone, asked again while the phone holds it (MICROPHONE_HELD), or what to tell the visitor
 *  when it does not come; null when the take `ended` meanwhile. */
async function openMicrophone(ended: () => boolean, pauses = MICROPHONE_ASKED_AGAIN_AFTER_MS): Promise<MediaStream | string | null> {
  const asked = performance.now()
  try {
    return await navigator.mediaDevices.getUserMedia({ audio: MICROPHONE })
  } catch (error) {
    const name = error instanceof DOMException ? error.name : ''
    const personRefused = name === 'NotAllowedError' && performance.now() - asked >= PROMPT_ANSWERED_AFTER_MS
    const [pause, ...later] = pauses
    if (pause === undefined || personRefused || !MICROPHONE_HELD.includes(name)) return problemOf(name, personRefused)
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

/** Starts a recording, in the tap that asked for it, of at most `secondsMax`. `onPhase` hears its phase,
 *  the seconds taken, the last LEVELS_SHOWN tenths' levels (dBFS, oldest first) and whether wind blows
 *  on the microphone; `onEnd` gets the take,
 *  or null and what went wrong when nothing was taken. */
export function startRecording(
  onPhase: (phase: RecordingPhase, seconds: number, levels: number[], windy: boolean) => void,
  onEnd: (take: Take | null, problem?: string) => void,
  secondsMax: number | null = null,
): Recorder {
  const context = new AudioContext()
  void context.resume()
  const rate = context.sampleRate
  // At most what the server keeps: ten minutes, and its samples at 48 kHz.
  const samplesMax = Math.min(RECORDING_SAMPLES_MAX, Math.round(Math.min(secondsMax ?? Infinity, RECORDING_SECONDS_MAX) * rate))
  const blocks: Int16Array<ArrayBuffer>[] = []
  let taken = 0
  let takenAt: number | null = null
  /** The levels of the last LEVELS_SHOWN tenths, oldest first. */
  const recentLevels: number[] = []
  /** The last second's tenths' energies below WIND.lowHz and in WIND.bandHz, as the analyser has them
   *  when each tenth arrives, and the samples taken until which wind is told. */
  const recentLow: number[] = []
  const recentBand: number[] = []
  let windToldUntil = 0
  let analyser: AnalyserNode | null = null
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
  const show = () => onPhase(phase, Math.floor(taken / rate), [...recentLevels], taken < windToldUntil)

  const hidden = () => {
    if (document.visibilityState === 'hidden') end('hidden')
  }
  const left = () => end('hidden')
  document.addEventListener('visibilitychange', hidden)
  window.addEventListener('pagehide', left)

  function end(why: TakeEnd | null, problem?: string) {
    if (ended) return
    ended = true
    document.removeEventListener('visibilitychange', hidden)
    window.removeEventListener('pagehide', left)
    stream?.getTracks().forEach(track => track.stop())
    void wakeLock?.release().catch(() => {})
    void context.close().catch(() => {})
    if (why === null || taken === 0) return onEnd(null, problem)
    // Ended before its first seconds were judged, it is judged by what it has.
    if (squaresAtStart !== null && dbfs(squaresAtStart, taken) < NO_SOUND_DBFS) return onEnd(null, NO_SOUND)
    const wav = wavFile(blocks, rate)
    blocks.length = 0
    onEnd({ wav, durationS: taken / rate, takenAt: takenAt ?? Date.now(), details: { ...details, endedAt: new Date().toISOString(), ended: why } })
  }

  function windBlows(analyser: AnalyserNode): boolean {
    const spectrum = new Float32Array(analyser.frequencyBinCount)
    analyser.getFloatFrequencyData(spectrum)
    const hz = rate / analyser.fftSize
    let low = 0
    let band = 0
    spectrum.forEach((db, bin) => {
      if (bin > 0 && bin * hz < WIND.lowHz) low += 10 ** (db / 10)
      else if (bin * hz >= WIND.bandHz[0] && bin * hz < WIND.bandHz[1]) band += 10 ** (db / 10)
    })
    recentLow.push(low)
    recentBand.push(band)
    if (recentLow.length > TENTHS_A_SECOND) {
      recentLow.shift()
      recentBand.shift()
    }
    if (recentLow.length < TENTHS_A_SECOND) return false
    const lowDb = recentLow.map(energy => 10 * Math.log10(Math.max(energy, 1e-30)))
    const meanDb = lowDb.reduce((sum, db) => sum + db, 0) / lowDb.length
    const gustDb = Math.sqrt(lowDb.reduce((sum, db) => sum + (db - meanDb) ** 2, 0) / lowDb.length)
    const sum = (energies: number[]) => energies.reduce((total, energy) => total + energy, 0)
    return 10 * Math.log10(sum(recentLow) / Math.max(sum(recentBand), 1e-30)) > WIND.overDb && gustDb > WIND.gustDb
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
    if (analyser && windBlows(analyser)) windToldUntil = taken + kept.length + WIND.toldS * rate
    blocks.push(pcm16(kept))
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
      if (typeof opened === 'string') return end(null, opened)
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
      const node = new AudioWorkletNode(context, 'quietmap-recorder', { channelCount: 1, channelCountMode: 'explicit', channelInterpretation: 'speakers' })
      node.port.onmessage = (event: MessageEvent<Float32Array>) => keep(event.data)
      // Safari runs only nodes that reach the speakers; this one reaches them silent.
      const silence = context.createGain()
      silence.gain.value = 0
      // The analyser passes the sound on unchanged and has its spectrum for the wind.
      analyser = Object.assign(context.createAnalyser(), { fftSize: 4096, smoothingTimeConstant: 0 })
      nodes = [context.createMediaStreamSource(stream), analyser, node, silence]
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
    resume: () => void context.resume(),
  }
}
