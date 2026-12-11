import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import type { PayPeriodState } from '@/lib/api'
import type { PaySpan } from '@/lib/pay'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'

/** The colour a period's state wears. The word beside it is what says it. */
const STATE: Record<PayPeriodState, 'good' | 'warn' | 'accent' | 'outline'> = {
  closed: 'good',
  open: 'warn',
  current: 'accent',
  upcoming: 'outline',
}

/** Where a pay period stands, in a word. */
export function PeriodState({ state }: { state: PayPeriodState }) {
  const { t } = useTranslation()
  return <Badge variant={STATE[state]}>{t(`pay.period.state.${state}`)}</Badge>
}

/**
 * Which pay period the figures are for, and the way to its neighbours.
 *
 * The dates stand between the arrows rather than a "this period" button: a pay
 * period has no name of its own, so its dates are what it is called, and they
 * are the thing a reader checks before reading a sum under them.
 */
export function SpanBar({ span, onGo, children }: { span: PaySpan; onGo: (date: string) => void; children?: ReactNode }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div className="flex items-center justify-between gap-1.5 sm:justify-start">
        <Button
          variant="icon"
          size="icon-md"
          className="size-11 sm:size-8 print:hidden"
          aria-label={t('pay.period.previous')}
          disabled={span.previous === null}
          onClick={() => span.previous && onGo(span.previous)}
        >
          <ChevronLeft />
        </Button>
        <div className="flex flex-col items-center gap-1 sm:flex-row sm:gap-2.5">
          <span className="font-mono text-sm whitespace-nowrap tabular">
            {span.from} — {span.to}
          </span>
          {span.state && <PeriodState state={span.state} />}
        </div>
        <Button
          variant="icon"
          size="icon-md"
          className="size-11 sm:size-8 print:hidden"
          aria-label={t('pay.period.next')}
          disabled={span.next === null}
          onClick={() => span.next && onGo(span.next)}
        >
          <ChevronRight />
        </Button>
      </div>
      {children !== undefined && <div className="flex flex-wrap gap-2 print:hidden">{children}</div>}
    </div>
  )
}
