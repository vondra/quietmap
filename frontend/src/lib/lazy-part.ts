// A part of the page in a chunk of its own, asked for once, early by `load` or as it is first drawn. Its code
// failing to come (a connection lost, a page left open over an update) takes that part only: `Missing` is drawn
// in its place and the failure reported, while the place, its takes and the search go on. A browser asks no more
// for a module it once failed to fetch, so `failed` tells the page to load itself again for the part to come.
import { lazy, type ComponentType } from 'react'
import { sendErrorReport } from './error-report'

export function lazyPart<Props extends object>(load: () => Promise<{ default: ComponentType<Props> }>, Missing: ComponentType<Props>) {
  let loading: Promise<{ default: ComponentType<Props> }> | null = null
  let failed = false
  const once = () => loading ??= load().catch((error: unknown) => {
    sendErrorReport(error)
    failed = true
    return { default: Missing }
  })
  return Object.assign(lazy(once), { load: once, failed: () => failed })
}
