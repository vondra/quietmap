// Open the sign-in page or the map with its published heatmap tile build; what fails is told to the
// visitor (AppErrorBoundary) and reported to the map's server (lib/error-report.ts).
import { StrictMode, Suspense, lazy } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'
import AppErrorBoundary from './components/AppErrorBoundary'
import { reportErrorsOutsideReact } from './lib/error-report'
import { initTileBuild } from './lib/tile-urls'
const SignInPage = lazy(() => import('./components/SignInPage'))
const signIn = window.location.pathname === '/signin'

reportErrorsOutsideReact()

// Resolve the published tile build in parallel with the React mount — the
// heatmap layers stay unmounted until the manifest lands.
if (!signIn) void initTileBuild()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <AppErrorBoundary>
      {signIn ? <Suspense fallback={null}><SignInPage /></Suspense> : <App />}
    </AppErrorBoundary>
  </StrictMode>,
)
