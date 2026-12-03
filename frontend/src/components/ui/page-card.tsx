// A page of its own instead of the map (the sign-in, a failure): one card on the muted ground, the map's
// name at its top a link to the map, which the page may hold back with `onHome`.
import type { MouseEventHandler, ReactNode } from 'react'

export function PageCard({ children, onHome }: { children: ReactNode, onHome?: MouseEventHandler }) {
  return (
    <main className="h-full overflow-y-auto bg-muted px-4 py-12 sm:py-20">
      <div className="mx-auto flex max-w-md flex-col gap-4 rounded-xl border border-border bg-background p-8">
        <a href="/" onClick={onHome} className="mb-2 flex items-center gap-2.5">
          <img src="/favicon.svg" alt="" className="size-10" />
          <span className="text-2xl font-semibold tracking-[-0.04em] text-foreground">quietmap.org</span>
        </a>
        {children}
      </div>
    </main>
  )
}
