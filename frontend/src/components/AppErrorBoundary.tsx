// What the visitor sees instead of an empty page when the page fails to draw: a short message and a
// reload, which opens the same address, and the error sent to the map's server (lib/error-report.ts). A
// page left open while the map was updated fails so when it asks for a part the update removed.
import { Component, type ErrorInfo, type ReactNode } from 'react'
import { sendErrorReport } from '../lib/error-report'
import { LARGE_PRIMARY_BUTTON } from './ui/button'
import { PageCard } from './ui/page-card'

export default class AppErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    sendErrorReport(error, info.componentStack ?? undefined)
  }

  render() {
    if (!this.state.failed) return this.props.children
    return (
      <PageCard>
        <h1 className="text-xl font-semibold text-foreground">Something went wrong.</h1>
        <p className="text-muted-foreground">Reload the page to carry on where you were.</p>
        <button className={LARGE_PRIMARY_BUTTON} onClick={() => window.location.reload()}>Reload</button>
      </PageCard>
    )
  }
}
