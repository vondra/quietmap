// What the visitor sees instead of an empty page when the page fails to draw: a short message and a
// reload, which opens the same address, and the error sent to the map's server (lib/error-report.ts). A
// page left open while the map was updated fails so when it asks for a part the update removed. The page
// goes, by the reload or the map's name, only once a take the failure ended is kept in the browser
// (lib/pending-uploads.ts); what this browser could not keep is offered as files first.
import { Component, type ErrorInfo, type MouseEvent, type ReactNode } from 'react'
import { sendErrorReport } from '../lib/error-report'
import { FLAC_MIME } from '../lib/flac'
import type { Upload } from '../lib/media'
import { uploadsOnlyInThisPage } from '../lib/pending-uploads'
import { LARGE_PRIMARY_BUTTON, TEXT_LINK } from './ui/button'
import { PageCard } from './ui/page-card'

/** A recording or photo to save, named by when it was taken. */
type FileToSave = { name: string, url: string }

const fileOf = (upload: Upload): FileToSave => ({
  name: `quietmap-${new Date(upload.takenAt).toISOString().slice(0, 19).replaceAll(':', '-')}.${upload.kind === 'photo' ? 'jpg' : upload.body.type === FLAC_MIME ? 'flac' : 'wav'}`,
  url: URL.createObjectURL(upload.body),
})

export default class AppErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean, saving: boolean, files: FileToSave[] | null }> {
  state = { failed: false, saving: false, files: null as FileToSave[] | null }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    sendErrorReport(error, info.componentStack ?? undefined)
  }

  /** Goes by `go` once the takes are kept in the browser; offered as files, they no longer hold it. */
  async leave(go: () => void) {
    if (this.state.files) return go()
    this.setState({ saving: true })
    const onlyHere = await uploadsOnlyInThisPage()
    if (onlyHere.length === 0) return go()
    this.setState({ saving: false, files: onlyHere.map(fileOf) })
  }

  render() {
    if (!this.state.failed) return this.props.children
    const { saving, files } = this.state
    const home = (event: MouseEvent) => {
      event.preventDefault()
      void this.leave(() => window.location.assign('/'))
    }
    return (
      <PageCard onHome={home}>
        <h1 className="text-xl font-semibold text-foreground">Something went wrong.</h1>
        {files ? (
          <>
            <p className="text-muted-foreground">This browser could not keep what you recorded until the map has it. Save it before you reload:</p>
            <ul className="flex flex-col gap-1">
              {files.map(file => <li key={file.url}><a className={`${TEXT_LINK} text-foreground`} href={file.url} download={file.name}>{file.name}</a></li>)}
            </ul>
          </>
        ) : (
          <p className="text-muted-foreground">Reload the page to carry on where you were.</p>
        )}
        <button className={LARGE_PRIMARY_BUTTON} disabled={saving} onClick={() => void this.leave(() => window.location.reload())}>
          {saving ? 'Saving your recording…' : 'Reload'}
        </button>
      </PageCard>
    )
  }
}
