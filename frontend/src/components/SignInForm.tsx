// The sign-in by mail: an e-mail field and "Send me a link", then a field for the code the mail carries
// beside the link, typed with the challenge the map answered this page, which signs this page in: a
// phone's app added to the Home Screen keeps its own cookies, apart from the browser that opens the link
// (lib/account.ts). No password. A plain form with a named, labelled e-mail field and a submit button,
// as browsers want to offer a saved address: the field is left for the visitor to press, as Chrome offers
// its addresses on a press, not on a focus a script gave. Closing the panel forgets what was typed, as a
// way back to another address or a new link.
import { useId, useState, type FormEvent } from 'react'
import { mailSignInLink, signInWithCode } from '../lib/account'
import { BUTTON, PRIMARY_BUTTON, TEXT_LINK } from './ui/button'

/** 16 px on a touch screen: iOS zooms the page into a smaller field and keeps it zoomed. */
const FIELD = 'h-8 min-w-0 flex-1 rounded-md border border-input bg-background px-2 text-base text-foreground focus:border-ring focus:outline-none pointer-fine:text-sm'

/** The address to give; the code of the link sent to it; once the code signed in, the session being
 *  read, or not read, so read again at a press. */
type Step = { kind: 'email' } | { kind: 'code', sent: string, challenge: string } | { kind: 'reading' } | { kind: 'unread' }

export default function SignInForm({ onSignedIn }: { onSignedIn: () => Promise<boolean> }) {
  // The phone's panel and the desktop's tab may both hold a form, across a resize.
  const field = useId()
  const [step, setStep] = useState<Step>({ kind: 'email' })
  const [email, setEmail] = useState('')
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const ask = async (event: FormEvent) => {
    event.preventDefault()
    setBusy(true)
    const answer = await mailSignInLink(email)
    setBusy(false)
    setError('problem' in answer ? answer.problem : null)
    if ('challenge' in answer) setStep({ kind: 'code', sent: email.trim(), challenge: answer.challenge })
  }
  // The panel shows the account once the session is read.
  const read = async () => {
    setStep({ kind: 'reading' })
    if (!await onSignedIn()) setStep({ kind: 'unread' })
  }
  const signIn = async (event: FormEvent, challenge: string) => {
    event.preventDefault()
    setBusy(true)
    const failure = await signInWithCode(challenge, code)
    setBusy(false)
    setError(failure)
    if (failure != null) return
    // Spent, the code leaves the screen at once.
    setCode('')
    void read()
  }
  const alert = error && <p role="alert" className="text-xs text-destructive">{error}</p>
  if (step.kind === 'reading') return <p className="text-sm text-muted-foreground">Signing in…</p>
  if (step.kind === 'unread') {
    return (
      <div className="flex items-center justify-between gap-2">
        <p role="alert" className="text-sm text-muted-foreground">The sign-in could not be confirmed.</p>
        <button type="button" className={BUTTON} onClick={read}>Try again</button>
      </div>
    )
  }
  if (step.kind === 'code') {
    return (
      <form key="code" name="sign-in-code" className="flex flex-col gap-2" onSubmit={event => signIn(event, step.challenge)}>
        <label htmlFor={field} data-testid="sign-in-sent" className="text-sm text-muted-foreground">
          Code sent to <span className="font-medium text-foreground">{step.sent}</span>
        </label>
        <div className="flex gap-2">
          <input
            id={field}
            name="code"
            required
            minLength={6}
            autoComplete="one-time-code"
            inputMode="numeric"
            placeholder="6-digit code"
            value={code}
            // The six digits alone, as the mail's gap between the halves may be typed with them.
            onChange={event => setCode(event.target.value.replace(/\D/g, '').slice(0, 6))}
            className={FIELD}
          />
          <button type="submit" disabled={busy} className={PRIMARY_BUTTON}>Sign in</button>
        </div>
        {alert}
      </form>
    )
  }
  return (
    <form key="email" name="sign-in" className="flex flex-col gap-2" onSubmit={ask}>
      <div className="flex items-baseline justify-between gap-2">
        <label htmlFor={field} className="text-sm font-medium text-foreground">Sign in with your e-mail</label>
        <a href="/about/terms" className={`text-sm text-muted-foreground ${TEXT_LINK}`}>Privacy</a>
      </div>
      <div className="flex gap-2">
        <input
          id={field}
          name="email"
          type="email"
          required
          autoComplete="email"
          inputMode="email"
          placeholder="you@example.com"
          value={email}
          onChange={event => setEmail(event.target.value)}
          className={FIELD}
        />
        <button type="submit" disabled={busy} className={PRIMARY_BUTTON}>Send me a link</button>
      </div>
      {alert}
    </form>
  )
}
