// The popup's answer, the same in the desktop's card and the phone's sheet: the skeleton from the click
// on, then the streamed answer, whose body is a chunk of its own off the first paint (App fetches it at
// the click, while the server computes), or the error.
import { lazy, Suspense } from 'react'
import DetailSkeleton from './DetailSkeleton'
import type { NoiseDetailContentProps } from './NoiseDetailContent'

const NoiseDetailContent = lazy(() => import('./NoiseDetailContent'))

export default function PopupAnswer({ data, error, ...content }: Omit<NoiseDetailContentProps, 'data'> & {
  data: NoiseDetailContentProps['data'] | null
  error: string | null
}) {
  const skeleton = <DetailSkeleton position={content.place} error={error} />
  return data ? <Suspense fallback={skeleton}><NoiseDetailContent data={data} {...content} /></Suspense> : skeleton
}
