import { useCallback, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'
import { CalendarClock, KeyRound, Lock } from 'lucide-react'
import { api, type PayOverview, type PersonPay } from '@/lib/api'
import { entryDate, listed, type PaySpan } from '@/lib/pay'
import { usePaySpan } from '@/lib/use-pay-span'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { Panel } from '@/components/ui/panel'
import { Amounts, Gaps, OvertimeLine, Rate, TotalsCard } from '@/components/pay/figures'
import { CloseDialog, ScheduleDialog } from '@/components/pay/PeriodDialogs'
import { SpanBar } from '@/components/pay/SpanBar'
import { AdjustmentsDialog, TermsDialog } from '@/components/pay/TeamDialogs'

type Open = 'schedule' | 'close' | 'terms' | 'adjustment' | null

/**
 * The team's pay: what a pay period comes to, and everybody's terms beside it
 * (ADR 0034).
 *
 * For whoever holds the finance privilege, whatever their role - a bookkeeper
 * is usually an employee here, and an administrator usually has no business
 * on this screen. People are listed by name and never by what they earn: this
 * is a payroll to check, not a table to rank.
 *
 * Choosing people opens the two changes that are made for several at once - a
 * raise and a bonus. Anything about one person is on that person's page.
 */
export function Pay() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const { span, periods, failed: spanFailed, go, reload: reloadPeriods } = usePaySpan()
  const { overview, failed, reload } = useOverview(span)
  const [search, setSearch] = useState('')
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set())
  const [open, setOpen] = useState<Open>(null)
  const [done, setDone] = useState<string | null>(null)

  if (spanFailed || failed) return <p className="text-sm text-bad">{t('common.error')}</p>
  if (!span || !periods) return <p className="text-sm text-dim">{t('common.loading')}</p>

  const people = overview ? listed(overview.people, search) : []
  // Only of those on the screen: a search that hides somebody must not leave
  // them in a raise nobody can see they are getting.
  const picked = people.filter((person) => chosen.has(person.id))
  const closable = periods.next_to_close?.closable === true && periods.next_to_close.starts_on === span.from
  const scheduled = periods.schedule.kind !== null
  const hidden = overview && search.trim() === '' ? overview.people.length - people.length : 0

  const finished = (message: string) => {
    setOpen(null)
    setChosen(new Set())
    setDone(message)
    reload()
  }

  return (
    <div className="mx-auto max-w-5xl space-y-5">
      <header className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h1 className="text-lg font-semibold">{t('pay.title')}</h1>
          <p className="mt-1 text-sm text-dim">{t('pay.subtitle')}</p>
        </div>
        <Button size="sm" className="shrink-0 print:hidden" render={<Link to="/pay/access" />}>
          <KeyRound aria-hidden />
          {t('pay.access.link')}
        </Button>
      </header>

      {!scheduled && (
        <Alert
          tone="info"
          icon={<CalendarClock aria-hidden />}
          title={t('pay.schedule.none')}
          action={
            <Button size="sm" onClick={() => setOpen('schedule')}>
              {t('pay.schedule.set')}
            </Button>
          }
        >
          {t('pay.schedule.noneHint')}
        </Alert>
      )}

      {done && (
        <p role="status" className="rounded-md bg-good-soft px-3 py-2 text-sm text-good">
          {done}
        </p>
      )}

      <Panel className="space-y-4 p-4 sm:p-5">
        <SpanBar span={span} onGo={go}>
          {closable && (
            <Button size="sm" variant="primary" disabled={!overview} onClick={() => setOpen('close')}>
              <Lock aria-hidden />
              {t('pay.closing.open')}
            </Button>
          )}
          {span.close && (
            <Button size="sm" render={<Link to={`/pay/periods/${span.close.id}`} />}>
              {t('pay.period.frozen')}
            </Button>
          )}
          {scheduled && (
            <Button size="sm" onClick={() => setOpen('schedule')}>
              <CalendarClock aria-hidden />
              {t('pay.schedule.link')}
            </Button>
          )}
        </SpanBar>
        {overview ? <TotalsCard totals={overview.totals} label={t('pay.totals.team')} /> : <p className="text-sm text-dim">{t('common.loading')}</p>}
      </Panel>

      {overview && (
        <Panel>
          <div className="flex flex-col gap-3 border-b border-line px-4 py-3 sm:flex-row sm:items-center sm:justify-between sm:px-5 print:hidden">
            <Checkbox
              checked={people.length > 0 && picked.length === people.length}
              indeterminate={picked.length > 0 && picked.length < people.length}
              onCheckedChange={(all) => setChosen(new Set(all ? people.map((person) => person.id) : []))}
            >
              {picked.length > 0 ? t('pay.chosen', { count: picked.length }) : t('pay.chooseAll')}
            </Checkbox>
            {/* The changes take the search's place while somebody is chosen:
                a search typed then would drop people out of the choice. */}
            {picked.length > 0 ? (
              <div className="flex flex-wrap gap-2">
                <Button size="sm" variant="primary" onClick={() => setOpen('terms')}>
                  {t('pay.terms.open')}
                </Button>
                <Button size="sm" onClick={() => setOpen('adjustment')}>
                  {t('pay.adjustment.open')}
                </Button>
              </div>
            ) : (
              <Input
                type="search"
                value={search}
                onChange={(event) => setSearch(event.target.value)}
                placeholder={t('pay.search')}
                aria-label={t('pay.search')}
                className="h-control-sm sm:w-64"
              />
            )}
          </div>
          {people.length === 0 && <p className="px-4 py-3.5 text-sm text-dim sm:px-5">{t('pay.nobody')}</p>}
          <ul className="divide-y divide-line">
            {people.map((person) => (
              <PersonRow
                key={person.id}
                person={person}
                from={span.from}
                chosen={chosen.has(person.id)}
                onChoose={(on) => {
                  const next = new Set(chosen)
                  if (on) next.add(person.id)
                  else next.delete(person.id)
                  setChosen(next)
                }}
              />
            ))}
          </ul>
          {hidden > 0 && <p className="border-t border-line px-4 py-2.5 text-xs text-faint sm:px-5">{t('pay.hidden', { count: hidden })}</p>}
        </Panel>
      )}

      {open === 'schedule' && (
        <ScheduleDialog
          schedule={periods.schedule}
          onClose={() => setOpen(null)}
          onDone={() => {
            setOpen(null)
            setDone(t('pay.schedule.saved'))
            reloadPeriods()
          }}
        />
      )}
      {open === 'close' && overview && (
        <CloseDialog overview={overview} onClose={() => setOpen(null)} onDone={(close) => void navigate(`/pay/periods/${close.id}`)} />
      )}
      {open === 'terms' && (
        <TermsDialog
          people={picked}
          closedThrough={periods.schedule.closed_through}
          onClose={() => setOpen(null)}
          onDone={(outcome) => finished(t('pay.terms.recorded', { count: outcome.people.length, date: outcome.effective_from }))}
        />
      )}
      {open === 'adjustment' && (
        <AdjustmentsDialog
          people={picked}
          closedThrough={periods.schedule.closed_through}
          startOn={entryDate(span, periods.as_of)}
          onClose={() => setOpen(null)}
          onDone={(kind, count) => finished(t(`pay.adjustment.recordedMany.${kind}`, { count }))}
        />
      )}
    </div>
  )
}

/** One person: how they are paid, what changes next, and what the period came to. */
function PersonRow({ person, from, chosen, onChoose }: { person: PersonPay; from: string; chosen: boolean; onChoose: (on: boolean) => void }) {
  const { t } = useTranslation()
  return (
    <li className="flex gap-3 px-4 py-3 sm:px-5">
      <Checkbox checked={chosen} onCheckedChange={onChoose} aria-label={t('pay.choose', { name: person.display_name })} className="mt-0.5 print:hidden" />
      <div className="grid min-w-0 flex-1 gap-x-4 gap-y-1 text-sm sm:grid-cols-[minmax(0,1.1fr)_minmax(0,1.6fr)_minmax(0,1fr)]">
        <div className="min-w-0">
          <div className="flex items-center gap-x-2">
            <Link to={`/pay/people/${person.id}?from=${from}`} className="truncate font-medium underline-offset-2 hover:underline">
              {person.display_name}
            </Link>
            {!person.active && <Badge>{t('pay.left')}</Badge>}
          </div>
          <p className="truncate text-xs text-faint">{person.department ?? t('team.noDepartment')}</p>
        </div>
        <div className="min-w-0">
          {person.terms ? (
            <>
              <Rate {...person.terms} />
              <p className="text-xs text-dim">
                <OvertimeLine overtime={person.terms.overtime} />
              </p>
            </>
          ) : (
            <span className="text-dim">{t('pay.noTerms')}</span>
          )}
          {person.next_terms && (
            <p className="mt-0.5 text-xs text-accent-2">
              {t('pay.next', { date: person.next_terms.effective_from })} <Rate {...person.next_terms} />
            </p>
          )}
        </div>
        <div className="flex min-w-0 flex-col gap-0.5 sm:items-end sm:text-right">
          <Amounts totals={person.totals} className="sm:items-end" />
          <Gaps gaps={person.not_accrued} />
        </div>
      </div>
    </li>
  )
}

/** Everybody over a stretch of dates, asked again when the dates or the pay change. */
function useOverview(span: PaySpan | null) {
  const [loaded, setLoaded] = useState<{ range: string; answer: PayOverview | null } | null>(null)
  const [asked, setAsked] = useState(0)
  const from = span?.from
  const to = span?.to

  useEffect(() => {
    if (!from || !to) return
    let cancelled = false
    const range = `${from}:${to}`
    api
      .payOverview(from, to)
      .then((answer) => {
        if (!cancelled) setLoaded({ range, answer })
      })
      .catch(() => {
        if (!cancelled) setLoaded({ range, answer: null })
      })
    return () => {
      cancelled = true
    }
  }, [from, to, asked])

  // The answer before a change stays up until the one after it arrives: the
  // list must not blink out from under the line saying what was recorded.
  const current = loaded?.range === `${from}:${to}` ? loaded : null
  return {
    overview: current?.answer ?? null,
    failed: current !== null && current.answer === null,
    reload: useCallback(() => setAsked((count) => count + 1), []),
  }
}
