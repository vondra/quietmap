// The popup's answer, the same in the desktop's card and the phone's sheet: the skeleton from the click
// on, then the streamed answer, whose body is a chunk of its own off the first paint (App fetches it at
// the click, while the server computes), or the error.
import { lazy, Suspense } from 'react'
import DetailSkeleton from './DetailSkeleton'
import type { NoiseDetailContentProps } from './NoiseDetailContent'
import type { Stay } from '../lib/stays'
import type { DetailPosition } from '../lib/url-state'

const NoiseDetailContent = lazy(() => import('./NoiseDetailContent'))

/** The open place's popup as App gives it, the same to the desktop's card and the phone's sheet: the place
 *  from the click on, its streamed answer once one comes. Each draws the answer on its own side only. */
export interface PopupProps extends Omit<NoiseDetailContentProps, 'data' | 'place'> {
  data: NoiseDetailContentProps['data'] | null
  place: DetailPosition | null
  error: string | null
  onClose: () => void
  /** The place to stay at the point, when its pin opened the popup. */
  stay: Stay | null
  stayMessage: string | null
}

export default function PopupAnswer({ data, error, ...content }: Omit<NoiseDetailContentProps, 'data'> & {
  data: NoiseDetailContentProps['data'] | null
  error: string | null
}) {
  const skeleton = <DetailSkeleton position={content.place} error={error} />
  return data ? <Suspense fallback={skeleton}><NoiseDetailContent data={data} {...content} /></Suspense> : skeleton
}
