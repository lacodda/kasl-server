import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'
import { ArrowLeft, LockOpen } from 'lucide-react'
import { api, type PeriodClose } from '@/lib/api'
import { dated } from '@/lib/day'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Panel, SectionLabel } from '@/components/ui/panel'
import { Amounts, Gaps, TotalsCard } from '@/components/pay/figures'
import { ReopenDialog } from '@/components/pay/PeriodDialogs'

/**
 * A closed pay period: what it froze for each person, and what the same dates
 * would come to now.
 *
 * The two stand side by side because that difference is the question the
 * screen is opened with. A day that arrived after the close, terms recorded
 * since - neither moves the money that was frozen, and this is where somebody
 * sees that there is something to settle in the next period.
 */
export function PayPeriod() {
  const { t } = useTranslation()
  const { id = '' } = useParams()
  const [loaded, setLoaded] = useState<{ id: string; close: PeriodClose | null; last: boolean } | null>(null)
  const [reopening, setReopening] = useState(false)

  useEffect(() => {
    let cancelled = false
    const load = async () => {
      const close = await api.payPeriod(id)
      // Only the last closed period can be reopened, and the schedule is what
      // says which one that is.
      const { schedule } = await api.payPeriods(close.starts_on, close.ends_on)
      return { close, last: close.reopened === null && schedule.closed_through === close.ends_on }
    }
    load()
      .then(({ close, last }) => {
        if (!cancelled) setLoaded({ id, close, last })
      })
      .catch(() => {
        if (!cancelled) setLoaded({ id, close: null, last: false })
      })
    return () => {
      cancelled = true
    }
  }, [id])

  if (loaded?.id !== id) return <p className="text-sm text-dim">{t('common.loading')}</p>
  const { close, last } = loaded
  if (!close) return <p className="text-sm text-bad">{t('common.error')}</p>

  const moved = close.people.filter((person) => person.changed).length

  return (
    <div className="mx-auto max-w-4xl space-y-5">
      <header className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
        <div className="min-w-0">
          <Link to={`/pay?from=${close.starts_on}`} className="inline-flex items-center gap-1 text-xs text-dim hover:text-text print:hidden">
            <ArrowLeft className="size-3" aria-hidden />
            {t('pay.backToTeam')}
          </Link>
          <h1 className="mt-1 text-lg font-semibold">{t('pay.frozen.title')}</h1>
          <p className="mt-1 font-mono text-sm tabular">
            {close.starts_on} — {close.ends_on}
          </p>
          <p className="mt-1 text-xs text-faint">{t('pay.frozen.closedBy', { name: close.closed_by.name, at: dated(close.closed_at) })}</p>
        </div>
        {last && (
          <Button size="sm" className="self-start sm:self-auto print:hidden" onClick={() => setReopening(true)}>
            <LockOpen aria-hidden />
            {t('pay.reopening.open')}
          </Button>
        )}
      </header>

      {close.reopened && (
        <Alert tone="warn" title={t('pay.frozen.reopened', { name: close.reopened.by.name, at: dated(close.reopened.at) })}>
          {close.reopened.reason}
        </Alert>
      )}

      <Panel className="space-y-3 p-4 sm:p-5">
        <TotalsCard totals={close.totals.frozen} label={t('pay.frozen.frozen')} />
        <p className={`text-sm ${moved > 0 ? 'text-warn' : 'text-dim'}`}>{moved > 0 ? t('pay.frozen.moved', { count: moved }) : t('pay.frozen.same')}</p>
      </Panel>

      <Panel className="divide-y divide-line">
        <div className="hidden grid-cols-[minmax(0,1fr)_10rem_10rem] gap-4 px-5 py-3 sm:grid">
          <SectionLabel>{t('pay.frozen.person')}</SectionLabel>
          <SectionLabel className="justify-end">{t('pay.frozen.frozen')}</SectionLabel>
          <SectionLabel className="justify-end">{t('pay.frozen.now')}</SectionLabel>
        </div>
        {close.people.length === 0 && <p className="px-4 py-3.5 text-sm text-dim sm:px-5">{t('pay.totals.nothing')}</p>}
        {close.people.map((person) => (
          <div key={person.user_id} className="grid gap-x-4 gap-y-1 px-4 py-3 text-sm sm:grid-cols-[minmax(0,1fr)_10rem_10rem] sm:px-5">
            <div className="min-w-0">
              <p className="flex items-center gap-2">
                <Link to={`/pay/people/${person.user_id}?from=${close.starts_on}`} className="truncate font-medium underline-offset-2 hover:underline">
                  {person.name}
                </Link>
                {person.changed && <Badge variant="warn">{t('pay.frozen.changed')}</Badge>}
              </p>
              <Gaps gaps={person.frozen.not_accrued} />
            </div>
            <Figure label={t('pay.frozen.frozen')}>
              <Amounts totals={person.frozen.totals} className="items-end" />
            </Figure>
            <Figure label={t('pay.frozen.now')}>
              <Amounts totals={person.now.totals} className={`items-end ${person.changed ? '' : 'text-faint'}`} />
            </Figure>
          </div>
        ))}
      </Panel>

      {reopening && (
        <ReopenDialog
          close={close}
          onClose={() => setReopening(false)}
          onDone={(next) => {
            setReopening(false)
            setLoaded({ id, close: next, last: false })
          }}
        />
      )}
    </div>
  )
}

/** A figure of a row: under its column's heading, or beside its own on a phone. */
function Figure({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-3 sm:justify-end">
      <span className="text-xs text-faint sm:hidden">{label}</span>
      {children}
    </div>
  )
}
