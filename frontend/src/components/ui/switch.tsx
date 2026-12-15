// A layer panel's switch, and its row: the icon, the label and the switch, the whole row the button.
import type { ReactNode } from 'react'

/** `default` for the main layer and overlay rows, `sm` for the denser Advanced rows. */
const SIZES = {
  default: { track: 'h-5 w-9', knob: 'size-3.5', on: 'translate-x-[18px]', off: 'translate-x-[3px]', row: 'gap-2.5 py-1.5', label: 'text-sm' },
  sm: { track: 'h-4 w-7', knob: 'size-3', on: 'translate-x-[14px]', off: 'translate-x-[2px]', row: 'gap-2 py-1', label: 'text-xs' },
} as const

/** The pill alone: its row's button takes the click. */
export function Switch({ on, size = 'default' }: { on: boolean; size?: keyof typeof SIZES }) {
  const s = SIZES[size]
  return (
    <span
      className={`relative inline-flex ${s.track} shrink-0 items-center rounded-full transition-colors ${
        on ? 'bg-primary' : 'bg-muted-foreground/20'
      }`}
    >
      {/* The knob against its track in either scheme: the primary's own foreground when on. */}
      <span
        className={`inline-block ${s.knob} rounded-full shadow-sm transition-transform ${
          on ? `${s.on} bg-primary-foreground` : `${s.off} bg-background`
        }`}
      />
    </span>
  )
}

export function SwitchRow({ on, icon, label, title, onClick, size = 'default', disabled, testId }: {
  on: boolean
  icon: ReactNode
  label: string
  title: string
  onClick: () => void
  size?: keyof typeof SIZES
  disabled?: boolean
  testId?: string
}) {
  const shade = on ? 'text-foreground' : 'text-muted-foreground'
  return (
    <button
      type="button"
      onClick={onClick}
      title={title}
      aria-pressed={on}
      disabled={disabled}
      data-testid={testId}
      className={`flex w-full items-center ${SIZES[size].row} px-1 rounded-lg hover:bg-accent transition-colors cursor-pointer disabled:cursor-default disabled:opacity-50 disabled:hover:bg-transparent`}
    >
      <span className={shade}>{icon}</span>
      <span className={`flex-1 text-left ${SIZES[size].label} ${shade}`}>{label}</span>
      <Switch on={on} size={size} />
    </button>
  )
}
