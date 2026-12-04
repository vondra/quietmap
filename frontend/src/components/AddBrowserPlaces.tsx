// After a sign-in, the question whether this browser's own places join the account, on the link's page
// (SignInPage) and in the account's panel after a code typed there; they stay in the browser either way.
import { loadBrowserPlaces } from '../lib/browser-places'
import { BUTTON, PRIMARY_BUTTON } from './ui/button'

/** How many named places and places opened this browser keeps of its own. */
export interface KeptInBrowser {
  titles: number
  recent: number
}

/** What this browser keeps of its own, or null when it keeps nothing to add. */
export function keptInBrowser(): KeptInBrowser | null {
  const { titles, recent } = loadBrowserPlaces()
  return titles.length + recent.length > 0 ? { titles: titles.length, recent: recent.length } : null
}

const plural = (count: number, one: string) => `${count} ${one}${count === 1 ? '' : 's'}`

export default function AddBrowserPlaces({ kept, onAdd, onKeepApart, className = '' }: {
  kept: KeptInBrowser
  onAdd: () => void
  onKeepApart: () => void
  /** The question's type size where it stands. */
  className?: string
}) {
  return (
    <>
      <p className={`text-muted-foreground ${className}`}>
        This browser keeps {[kept.titles && plural(kept.titles, 'named place'), kept.recent && `${plural(kept.recent, 'place')} you opened`].filter(Boolean).join(' and ')}.
        Add them to your account?
      </p>
      <div className="flex gap-2">
        <button className={PRIMARY_BUTTON} onClick={onAdd}>Add them</button>
        <button className={BUTTON} onClick={onKeepApart}>Keep them apart</button>
      </div>
    </>
  )
}
