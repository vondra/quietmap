// The popup's answer, the same in the desktop's card and the phone's sheet: the skeleton from the click
// on, then the streamed answer, whose body is a chunk of its own off the first paint (App fetches it at
// the click, while the server computes), or the error.
import { Suspense } from 'react'
import { lazyPart } from '../lib/lazy-part'
import type { NoiseDetailContentProps } from './NoiseDetailContent'
import type { Stay } from '../lib/stays'
import type { DetailPosition } from '../lib/url-state'

/** The answer's body: App asks for its code at the click, and loads the page again for it if it failed. */
export const PopupAnswerBody = lazyPart(() => import('./NoiseDetailContent'), () => (
  <div className="px-2.5 py-2 text-sm text-muted-foreground" role="status">The details could not be loaded.</div>
))

type AnswerProps = Omit<NoiseDetailContentProps, 'data'> & { data: NoiseDetailContentProps['data'] | null, error: string | null }

/** The open place's popup as App gives it, the same to the desktop's card and the phone's sheet: the place
 *  from the click on, its streamed answer once one comes. Each draws the answer on its own side only. */
export interface PopupProps extends Omit<AnswerProps, 'place'> {
  place: DetailPosition | null
  onClose: () => void
  /** The place to stay at the point, when its pin opened the popup. */
  stay: Stay | null
  stayMessage: string | null
}

export default function PopupAnswer({ data, error, ...content }: AnswerProps) {
  const skeleton = <DetailSkeleton position={content.place} error={error} />
  return data ? <Suspense fallback={skeleton}><PopupAnswerBody data={data} {...content} /></Suspense> : skeleton
}

/** The popup before its first streamed update: the clicked coordinate and "computing…", or the error. */
function DetailSkeleton({ position, error }: { position: { lat: number; lng: number }, error: string | null }) {
  return (
    <div className="px-2.5 pt-1 pb-2" data-testid="detail-popup-skeleton">
      <div className="flex items-center justify-between mb-1">
        <span className={`text-2xl font-bold leading-none shrink-0 ${error ? 'text-destructive/60' : 'text-muted-foreground/40 animate-pulse'}`}>
          {error ? '⚠' : '— dB'}
        </span>
        <div className="text-right">
          <div className="text-xs text-muted-foreground/60 font-mono leading-tight">
            {position.lat.toFixed(4)}, {position.lng.toFixed(4)}
          </div>
          {!error && (
            <div className="text-xs font-mono leading-tight text-muted-foreground/40 animate-pulse">computing…</div>
          )}
        </div>
      </div>
      {error ? (
        <div role="alert" data-testid="detail-popup-error" className="text-xs text-destructive/80 py-1">
          {error}
        </div>
      ) : (
        <div className="border-b border-border pb-0.5 mb-0.5">
          <span className="text-[11px] font-medium text-muted-foreground/60 animate-pulse">
            Loading noise sources…
          </span>
        </div>
      )}
    </div>
  )
}
