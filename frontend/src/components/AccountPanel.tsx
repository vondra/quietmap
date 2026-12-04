// The account's panel: signed out, the sign-in by mail; signed in, the address, "Sign out" and "Delete
// account", and first, after a code signed in this page, the question whether this browser's own places
// join the account, as the link's page asks it. The desktop card's tab (ControlCard) and the phone's
// account button show it.
import { useState } from 'react'
import { UserRound } from 'lucide-react'
import { isSignedIn, type AccountState } from '../lib/places-keeper'
import AddBrowserPlaces, { keptInBrowser, type KeptInBrowser } from './AddBrowserPlaces'
import SignInForm from './SignInForm'
import { BUTTON } from './ui/button'

export interface AccountProps {
  account: AccountState
  onSignOut: () => Promise<boolean>
  onDeleteAccount: () => Promise<boolean>
  /** A code signed this page in: the session is read again. */
  onSignedIn: () => void
  /** Adds this browser's own places to the account: whether they were. */
  onAddBrowserPlaces: () => Promise<boolean>
}

export default function AccountPanel({ account, onSignOut, onDeleteAccount, onSignedIn, onAddBrowserPlaces }: AccountProps) {
  const [failed, setFailed] = useState(false)
  const [offered, setOffered] = useState<KeptInBrowser | null>(null)
  if (!isSignedIn(account)) {
    return <SignInForm onSignedIn={() => { setOffered(keptInBrowser()); onSignedIn() }} />
  }
  const act = async (request: () => Promise<boolean>) => setFailed(!await request())
  return (
    <div className="flex flex-col gap-2">
      <p className="flex items-center gap-2 text-sm text-foreground">
        <UserRound className="size-4 shrink-0 text-muted-foreground" />
        <span className="min-w-0 truncate">{account.email}</span>
      </p>
      {offered ? (
        <AddBrowserPlaces
          kept={offered}
          className="text-sm"
          onAdd={() => act(async () => {
            const added = await onAddBrowserPlaces()
            if (added) setOffered(null)
            return added
          })}
          onKeepApart={() => setOffered(null)}
        />
      ) : (
        <div className="flex gap-2">
          <button className={BUTTON} onClick={() => act(onSignOut)}>Sign out</button>
          <button
            className={BUTTON}
            onClick={() => {
              if (window.confirm('Delete your account and the places, recordings and photos kept with it? Places this browser kept while signed out stay in it.')) void act(onDeleteAccount)
            }}
          >
            Delete account
          </button>
        </div>
      )}
      {failed && <p role="alert" className="text-xs text-destructive">The map could not be reached. Try again.</p>}
    </div>
  )
}
