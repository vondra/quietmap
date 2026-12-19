/// <reference types="vite/client" />

/** User-Agent Client Hints, which Chromium's browsers tell and TypeScript's DOM lacks. */
interface Navigator {
  userAgentData?: {
    brands: { brand: string, version: string }[]
    getHighEntropyValues(hints: string[]): Promise<Record<string, unknown>>
  }
}
