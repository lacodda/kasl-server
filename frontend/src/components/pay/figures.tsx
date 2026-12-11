import { useTranslation } from 'react-i18next'
import { TriangleAlert } from 'lucide-react'
import type { NotAccrued, Overtime, PayBasis, PayTotal } from '@/lib/api'
import { duration } from '@/lib/day'
import { figure, hasGaps, layers, money, overtimePhrases } from '@/lib/pay'

/** A rate in words: `6,200.00 EUR a month`. */
export function Rate({ rate, currency, basis }: { rate: string; currency: string; basis: PayBasis }) {
  const { t } = useTranslation()
  return (
    <span>
      <span className="font-mono tabular">{money(rate, currency)}</span> <span className="whitespace-nowrap text-dim">{t(`pay.per.${basis}`)}</span>
    </span>
  )
}

/** What overtime pays, one phrase per step - or that it pays nothing extra. */
export function OvertimeLine({ overtime }: { overtime: Overtime }) {
  const { t } = useTranslation()
  const phrases = overtimePhrases(overtime)
  if (phrases.length === 0) return <>{t('pay.overtime.none')}</>
  return <>{phrases.map((phrase) => t(phrase.key, phrase.values)).join(' · ')}</>
}

/**
 * What a range came to, a line per currency. The sums are the server's: two
 * currencies stand on two lines because nothing here could add them, and
 * nothing here should.
 */
export function Amounts({ totals, className = '' }: { totals: PayTotal[]; className?: string }) {
  if (totals.length === 0) return <span className={`text-faint ${className}`}>—</span>
  return (
    <span className={`flex flex-col font-mono tabular ${className}`}>
      {totals.map((total) => (
        <span key={total.currency} className="whitespace-nowrap">
          {money(total.amount, total.currency)}
        </span>
      ))}
    </span>
  )
}

/**
 * The range's money as the figure a screen opens with, and what is in it: the
 * hours, the overtime among them, the pieces, the bonuses and the deductions.
 */
export function TotalsCard({ totals, label }: { totals: PayTotal[]; label: string }) {
  const { t } = useTranslation()
  return (
    <div>
      <p className="caption">{label}</p>
      {totals.length === 0 ? (
        <p className="mt-1 text-sm text-dim">{t('pay.totals.nothing')}</p>
      ) : (
        <ul className="mt-1 flex flex-wrap gap-x-10 gap-y-3">
          {totals.map((total) => (
            <li key={total.currency}>
              {/* One currency leads the page; seven of them are a list. */}
              <p className={`font-mono tabular ${totals.length === 1 ? 'text-2xl' : 'text-lg'}`}>{money(total.amount, total.currency)}</p>
              <p className="text-xs text-dim">
                {[
                  t('pay.totals.worked', { hours: duration(total.worked_seconds) }),
                  ...(total.overtime_seconds > 0 ? [t('pay.totals.overtime', { hours: duration(total.overtime_seconds) })] : []),
                  ...layers(total).map((layer) => t(`pay.totals.${layer.key}`, { amount: figure(layer.amount) })),
                ].join(' · ')}
              </p>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

/**
 * Why something in the range earned nothing. Nothing at all when nothing did.
 * `plain` is the words alone, for a warning that already wears the mark.
 */
export function Gaps({ gaps, plain = false }: { gaps: NotAccrued; plain?: boolean }) {
  const { t } = useTranslation()
  if (!hasGaps(gaps)) return null
  const words = [
    ...(gaps.no_terms_seconds > 0 ? [t('pay.gaps.noTerms', { hours: duration(gaps.no_terms_seconds) })] : []),
    ...(gaps.open_days > 0 ? [t('pay.gaps.openDays', { count: gaps.open_days })] : []),
    ...(gaps.no_rate_pieces > 0 ? [t('pay.gaps.noRate', { count: gaps.no_rate_pieces })] : []),
  ].join(' · ')
  if (plain) return <>{words}</>
  return (
    <span className="inline-flex items-start gap-1.5 text-xs text-warn">
      <TriangleAlert className="mt-0.5 size-3 shrink-0" aria-hidden />
      <span>{words}</span>
    </span>
  )
}
