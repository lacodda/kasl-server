import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useParams, useSearchParams } from 'react-router'
import { ArrowLeft, Plus } from 'lucide-react'
import {
  api,
  type AccrualDay,
  type AccrualLine,
  type Accruals,
  type AdjustmentEntry,
  type FinancePerson,
  type PayHistory,
  type PieceRates,
  type PieceWorkEntry,
  type Standing,
} from '@/lib/api'
import { dated, duration, weekdayName } from '@/lib/day'
import { entryDate, figure, money, type PaySpan } from '@/lib/pay'
import { usePaySpan } from '@/lib/use-pay-span'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Panel, SectionLabel } from '@/components/ui/panel'
import { Segment, SegmentedControl } from '@/components/ui/segmented-control'
import { Gaps, OvertimeLine, Rate, TotalsCard } from '@/components/pay/figures'
import { AdjustmentDialog, PieceRateDialog, PieceWorkDialog, VersionDialog, WithdrawDialog } from '@/components/pay/PersonDialogs'
import { SpanBar } from '@/components/pay/SpanBar'

type View = 'period' | 'terms'

/** What a dialog on this page is open on. */
type Open =
  | { what: 'version' }
  | { what: 'rate'; unit: string }
  | { what: 'work'; corrects: PieceWorkEntry | null }
  | { what: 'adjustment'; corrects: AdjustmentEntry | null }
  | { what: 'withdrawWork'; entry: PieceWorkEntry }
  | { what: 'withdrawAdjustment'; entry: AdjustmentEntry }
  | null

/**
 * One person's pay, for whoever keeps it.
 *
 * Two views, because there are two kinds of thing here. What is dated - the
 * days, the pieces, the bonuses and deductions - belongs to a pay period and
 * is read against its total. What stands - the terms and the piece rates - is
 * a history that outlives every period. Both views are in the address.
 */
export function PayPerson() {
  const { t } = useTranslation()
  const { id = '' } = useParams()
  const [params, setParams] = useSearchParams()
  const view: View = params.get('view') === 'terms' ? 'terms' : 'period'
  const { span, periods, failed: spanFailed, go } = usePaySpan()
  const standing = useStanding(id)
  const [open, setOpen] = useState<Open>(null)
  // Bumped when an entry is recorded, so the period is read again.
  const [written, setWritten] = useState(0)
  const dates = useDates(id, span, written)

  if (spanFailed || standing === 'failed' || dates === 'failed') return <p className="text-sm text-bad">{t('common.error')}</p>
  if (!span || !periods || !standing) return <p className="text-sm text-dim">{t('common.loading')}</p>

  const { person, history, rates } = standing
  const name = person?.display_name ?? ''
  const current = history.versions.find((version) => version.state === 'current') ?? null
  const currency = current?.currency ?? history.versions[0]?.currency ?? ''
  const about = { userId: id, name, closedThrough: periods.schedule.closed_through, onClose: () => setOpen(null) }
  const startOn = entryDate(span, periods.as_of)
  const recorded = () => {
    setOpen(null)
    setWritten((count) => count + 1)
  }
  const show = (next: string) =>
    setParams(
      (before) => {
        const after = new URLSearchParams(before)
        if (next === 'terms') after.set('view', 'terms')
        else after.delete('view')
        return after
      },
      { replace: true },
    )

  return (
    <div className="mx-auto max-w-4xl space-y-5">
      <header className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
        <div className="min-w-0">
          <Link to={`/pay?from=${span.from}`} className="inline-flex items-center gap-1 text-xs text-dim hover:text-text print:hidden">
            <ArrowLeft className="size-3" aria-hidden />
            {t('pay.backToTeam')}
          </Link>
          <h1 className="mt-1 flex flex-wrap items-center gap-2 text-lg font-semibold">
            {name}
            {person && !person.active && <Badge>{t('pay.left')}</Badge>}
          </h1>
          <p className="truncate text-xs text-faint">{[person?.department ?? t('team.noDepartment'), person?.email].filter(Boolean).join(' · ')}</p>
        </div>
        <SegmentedControl aria-label={t('pay.view.label')} value={view} onValueChange={show} className="print:hidden">
          <Segment value="period">{t('pay.view.period')}</Segment>
          <Segment value="terms">{t('pay.view.terms')}</Segment>
        </SegmentedControl>
      </header>

      {view === 'terms' ? (
        <>
          <Terms history={history} onNew={() => setOpen({ what: 'version' })} />
          <Rates rates={rates} onNew={(unit) => setOpen({ what: 'rate', unit })} />
        </>
      ) : (
        <>
          <Panel className="space-y-4 p-4 sm:p-5">
            <SpanBar span={span} onGo={go} />
            {dates ? (
              <div className="space-y-2">
                <TotalsCard totals={dates.accruals.totals} label={t('pay.totals.person')} />
                <Gaps gaps={dates.accruals.not_accrued} />
              </div>
            ) : (
              <p className="text-sm text-dim">{t('common.loading')}</p>
            )}
          </Panel>
          {dates && (
            <>
              <Adjustments
                entries={dates.adjustments}
                frozen={span.state === 'closed'}
                onNew={() => setOpen({ what: 'adjustment', corrects: null })}
                onCorrect={(entry) => setOpen({ what: 'adjustment', corrects: entry })}
                onWithdraw={(entry) => setOpen({ what: 'withdrawAdjustment', entry })}
              />
              <Work
                entries={dates.work}
                accruals={dates.accruals}
                priced={rates.units.length > 0}
                frozen={span.state === 'closed'}
                onNew={() => setOpen({ what: 'work', corrects: null })}
                onCorrect={(entry) => setOpen({ what: 'work', corrects: entry })}
                onWithdraw={(entry) => setOpen({ what: 'withdrawWork', entry })}
                onPrice={() => show('terms')}
              />
              <Days days={dates.accruals.days} />
            </>
          )}
        </>
      )}

      {open?.what === 'version' && (
        <VersionDialog
          {...about}
          from={current ?? history.versions[0] ?? null}
          first={history.versions.length === 0}
          currency={currency}
          onDone={(next) => {
            standing.put({ history: next })
            recorded()
          }}
        />
      )}
      {open?.what === 'rate' && (
        <PieceRateDialog
          {...about}
          unit={open.unit}
          currency={currency}
          onDone={(next) => {
            standing.put({ rates: next })
            recorded()
          }}
        />
      )}
      {open?.what === 'work' && <PieceWorkDialog {...about} units={rates.units.map((unit) => unit.unit)} startOn={startOn} corrects={open.corrects} onDone={recorded} />}
      {open?.what === 'adjustment' && <AdjustmentDialog {...about} currency={currency} startOn={startOn} corrects={open.corrects} onDone={recorded} />}
      {open?.what === 'withdrawWork' && (
        <WithdrawDialog
          what={`${open.entry.date} · ${t('pay.pieceWork.done', { quantity: figure(open.entry.quantity), unit: open.entry.unit })}`}
          onClose={about.onClose}
          onWithdraw={async (note) => {
            const { date, unit, id: corrects } = open.entry
            await api.recordPieceWork(id, { date, unit, quantity: '0', corrects, note })
          }}
          onDone={recorded}
        />
      )}
      {open?.what === 'withdrawAdjustment' && (
        <WithdrawDialog
          what={`${open.entry.date} · ${t(`pay.adjustment.kind.${open.entry.kind}`)} · ${money(open.entry.amount, open.entry.currency)}`}
          onClose={about.onClose}
          onWithdraw={async (note) => {
            const { date, kind, currency: code, id: corrects } = open.entry
            await api.recordAdjustment(id, { date, kind, amount: '0', currency: code, corrects, note })
          }}
          onDone={recorded}
        />
      )}
    </div>
  )
}

/** A panel with a heading and, beside it, the one thing that adds to it. */
function Section({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <Panel className="divide-y divide-line">
      <div className="flex min-h-12 items-center justify-between gap-3 px-4 py-2.5 sm:px-5">
        <SectionLabel>{title}</SectionLabel>
        {action !== undefined && <div className="shrink-0 print:hidden">{action}</div>}
      </div>
      {children}
    </Panel>
  )
}

function Empty({ children }: { children: ReactNode }) {
  return <p className="px-4 py-3.5 text-sm text-dim sm:px-5">{children}</p>
}

function Add({ onClick, children, primary = false }: { onClick: () => void; children: ReactNode; primary?: boolean }) {
  return (
    <Button size="sm" variant={primary ? 'primary' : 'ghost'} onClick={onClick}>
      <Plus aria-hidden />
      {children}
    </Button>
  )
}

const STANDING: Record<Standing, 'good' | 'accent' | 'outline'> = {
  current: 'good',
  upcoming: 'accent',
  ended: 'outline',
  superseded: 'outline',
}

function StandingBadge({ state }: { state: Standing }) {
  const { t } = useTranslation()
  return <Badge variant={STANDING[state]}>{t(`pay.standing.${state}`)}</Badge>
}

/**
 * Every version of their terms, the corrected ones struck through rather than
 * hidden: the history says both what applied and what was entered by mistake.
 */
function Terms({ history, onNew }: { history: PayHistory; onNew: () => void }) {
  const { t } = useTranslation()
  return (
    <Section
      title={t('pay.version.history')}
      action={
        <Add onClick={onNew} primary={history.versions.length === 0}>
          {t('pay.version.new')}
        </Add>
      }
    >
      {history.versions.length === 0 && <Empty>{t('pay.version.none')}</Empty>}
      {history.versions.map((version) => (
        <div key={version.id} className="space-y-1 px-4 py-3 text-sm sm:px-5">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="font-mono text-xs text-dim tabular">{t('pay.since', { date: version.effective_from })}</span>
            <span className={version.state === 'superseded' ? 'text-faint line-through' : ''}>
              <Rate {...version} />
            </span>
            <StandingBadge state={version.state} />
          </div>
          <p className="text-xs text-dim">
            <OvertimeLine overtime={version.overtime} />
          </p>
          {version.note && <p className="break-words text-dim">{version.note}</p>}
          <p className="text-xs text-faint">{t('pay.recordedBy', { name: version.recorded_by.name, at: dated(version.recorded_at) })}</p>
        </div>
      ))}
    </Section>
  )
}

function Rates({ rates, onNew }: { rates: PieceRates; onNew: (unit: string) => void }) {
  const { t } = useTranslation()
  return (
    <Section title={t('pay.pieceRate.history')} action={<Add onClick={() => onNew('')}>{t('pay.pieceRate.new')}</Add>}>
      {rates.units.length === 0 && <Empty>{t('pay.pieceRate.none')}</Empty>}
      {rates.units.map(({ unit, versions }) => (
        <div key={unit} className="space-y-2 px-4 py-3 text-sm sm:px-5">
          <div className="flex items-center justify-between gap-3">
            <span className="font-medium">{unit}</span>
            <Button variant="link" className="text-xs print:hidden" onClick={() => onNew(unit)}>
              {t('pay.pieceRate.change')}
            </Button>
          </div>
          {versions.map((version) => (
            <div key={version.id} className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <span className="font-mono text-xs text-dim tabular">{t('pay.since', { date: version.effective_from })}</span>
              <span className={`font-mono tabular ${version.state === 'superseded' ? 'text-faint line-through' : ''}`}>{money(version.rate, version.currency)}</span>
              <StandingBadge state={version.state} />
              {version.note && <span className="text-xs text-dim">{version.note}</span>}
            </div>
          ))}
        </div>
      ))}
    </Section>
  )
}

/** What an entry that no longer counts says about itself. */
function EntryState({ entry }: { entry: { counted: boolean; corrected_by: number | null } }) {
  const { t } = useTranslation()
  if (entry.counted) return null
  return <Badge>{t(entry.corrected_by === null ? 'pay.entry.withdrawal' : 'pay.entry.corrected')}</Badge>
}

/** What can be done to an entry that counts, while its period is open. */
function EntryActions({ onCorrect, onWithdraw }: { onCorrect: () => void; onWithdraw: () => void }) {
  const { t } = useTranslation()
  return (
    <span className="flex gap-3 text-xs print:hidden">
      <Button variant="link" onClick={onCorrect}>
        {t('pay.entry.correct')}
      </Button>
      <Button variant="link" onClick={onWithdraw}>
        {t('pay.entry.withdraw')}
      </Button>
    </span>
  )
}

function Adjustments({
  entries,
  frozen,
  onNew,
  onCorrect,
  onWithdraw,
}: {
  entries: AdjustmentEntry[]
  frozen: boolean
  onNew: () => void
  onCorrect: (entry: AdjustmentEntry) => void
  onWithdraw: (entry: AdjustmentEntry) => void
}) {
  const { t } = useTranslation()
  return (
    <Section title={t('pay.adjustment.section')} action={<Add onClick={onNew}>{t('pay.adjustment.new')}</Add>}>
      {entries.length === 0 && <Empty>{t('pay.adjustment.none')}</Empty>}
      {entries.map((entry) => (
        <div key={entry.id} className="space-y-1 px-4 py-3 text-sm sm:px-5">
          <div className="flex items-baseline justify-between gap-3">
            <span className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <span className="font-mono text-xs text-dim tabular">{entry.date}</span>
              <span>{t(`pay.adjustment.kind.${entry.kind}`)}</span>
              <EntryState entry={entry} />
            </span>
            {/* A withdrawal has no amount of its own: it is an entry of zero. */}
            {entry.counted || entry.corrected_by !== null ? (
              <span className={`font-mono whitespace-nowrap tabular ${entry.counted ? '' : 'text-faint line-through'}`}>
                {money(entry.kind === 'deduction' ? `-${entry.amount}` : entry.amount, entry.currency)}
              </span>
            ) : (
              <span className="text-faint">—</span>
            )}
          </div>
          <p className="break-words text-dim">{entry.note}</p>
          <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
            <span className="text-xs text-faint">{t('pay.recordedBy', { name: entry.recorded_by.name, at: dated(entry.recorded_at) })}</span>
            {entry.counted && !frozen && <EntryActions onCorrect={() => onCorrect(entry)} onWithdraw={() => onWithdraw(entry)} />}
          </div>
        </div>
      ))}
    </Section>
  )
}

/**
 * Piecework in the period. Only for somebody who has piece rates, or had some
 * work entered: for everybody else the section is one line saying where rates
 * are set.
 */
function Work({
  entries,
  accruals,
  priced,
  frozen,
  onNew,
  onCorrect,
  onWithdraw,
  onPrice,
}: {
  entries: PieceWorkEntry[]
  accruals: Accruals
  priced: boolean
  frozen: boolean
  onNew: () => void
  onCorrect: (entry: PieceWorkEntry) => void
  onWithdraw: (entry: PieceWorkEntry) => void
  onPrice: () => void
}) {
  const { t } = useTranslation()
  const earned = new Map(accruals.pieces.map((piece) => [piece.entry, piece]))
  return (
    <Section title={t('pay.pieceWork.section')} {...(priced ? { action: <Add onClick={onNew}>{t('pay.pieceWork.new')}</Add> } : {})}>
      {entries.length === 0 && (
        <Empty>
          {priced ? (
            t('pay.pieceWork.none')
          ) : (
            <>
              {t('pay.pieceWork.unpriced')}{' '}
              <Button variant="link" onClick={onPrice}>
                {t('pay.pieceWork.setRate')}
              </Button>
            </>
          )}
        </Empty>
      )}
      {entries.map((entry) => {
        const piece = earned.get(entry.id)
        return (
          <div key={entry.id} className="space-y-1 px-4 py-3 text-sm sm:px-5">
            <div className="flex items-baseline justify-between gap-3">
              <span className="flex flex-wrap items-center gap-x-3 gap-y-1">
                <span className="font-mono text-xs text-dim tabular">{entry.date}</span>
                <span className={entry.counted ? '' : 'text-faint line-through'}>
                  {t('pay.pieceWork.done', { quantity: figure(entry.quantity), unit: entry.unit })}
                  {piece?.rate && piece.currency && <span className="text-xs text-dim"> × {money(piece.rate, piece.currency)}</span>}
                </span>
                <EntryState entry={entry} />
              </span>
              <span className="font-mono whitespace-nowrap tabular">
                {piece?.amount && piece.currency ? (
                  money(piece.amount, piece.currency)
                ) : entry.counted ? (
                  <span className="font-sans text-xs text-warn">{t('pay.pieceWork.noRate')}</span>
                ) : (
                  <span className="text-faint">—</span>
                )}
              </span>
            </div>
            {(entry.note || entry.task?.name) && <p className="break-words text-dim">{[entry.task?.name, entry.note].filter(Boolean).join(' · ')}</p>}
            <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
              <span className="text-xs text-faint">{t('pay.recordedBy', { name: entry.recorded_by.name, at: dated(entry.recorded_at) })}</span>
              {entry.counted && !frozen && <EntryActions onCorrect={() => onCorrect(entry)} onWithdraw={() => onWithdraw(entry)} />}
            </div>
          </div>
        )
      })}
    </Section>
  )
}

/** The days, newest first, each with how its money was worked out. */
function Days({ days }: { days: AccrualDay[] }) {
  const { t } = useTranslation()
  return (
    <Section title={t('pay.day.section')}>
      {days.length === 0 && <Empty>{t('pay.day.none')}</Empty>}
      {[...days].reverse().map((day) => (
        <div key={day.date} className="flex items-start justify-between gap-3 px-4 py-2.5 text-sm sm:px-5">
          <div className="min-w-0 space-y-0.5">
            <p className="flex flex-wrap items-center gap-x-2">
              <span className="font-mono text-xs text-dim tabular">{day.date}</span>
              <span className="text-xs text-faint">{weekdayName(day.date)}</span>
              {day.kind === 'work' ? <span>{duration(day.worked_seconds)}</span> : <span className="text-dim">{t(`myDay.dayKind.${day.kind}`)}</span>}
              {day.rest_day && <Badge>{t('pay.day.rest')}</Badge>}
            </p>
            {day.lines.map((line, at) => (
              <p key={at} className="text-xs text-dim">
                <LineWords line={line} currency={day.terms?.currency ?? ''} />
              </p>
            ))}
          </div>
          <span className="shrink-0 font-mono whitespace-nowrap tabular">
            {day.amount !== null && day.terms ? (
              money(day.amount, day.terms.currency)
            ) : (
              <span className={`font-sans text-xs ${day.status === 'away' ? 'text-faint' : 'text-warn'}`}>{t(`pay.day.status.${day.status}`)}</span>
            )}
          </span>
        </div>
      ))}
    </Section>
  )
}

/** One line of a day's money, as the sum somebody would check it by. */
function LineWords({ line, currency }: { line: AccrualLine; currency: string }) {
  const { t } = useTranslation()
  const rate = money(line.rate, currency)
  const hours = line.seconds === null ? '' : duration(line.seconds)
  switch (line.kind) {
    case 'hours':
      return <>{t('pay.day.line.hours', { hours, rate })}</>
    case 'day':
      return <>{t('pay.day.line.day', { rate, hours, of: duration(line.of_seconds) })}</>
    case 'salary':
      return <>{t('pay.day.line.salary', { rate, hours, of: duration(line.of_seconds) })}</>
    case 'overtime':
      return <>{t('pay.day.line.overtime', { hours, rate, multiplier: line.multiplier })}</>
    case 'overtime_premium':
      return <>{t('pay.day.line.premium', { hours, rate, multiplier: line.multiplier })}</>
  }
}

interface StandingRecord {
  person: FinancePerson | null
  history: PayHistory
  rates: PieceRates
  /** Replaces what a write has just answered with, without asking again. */
  put: (next: Partial<Pick<StandingRecord, 'history' | 'rates'>>) => void
}

/** Who they are, and the two histories that do not belong to any period. */
function useStanding(id: string): StandingRecord | 'failed' | null {
  const [loaded, setLoaded] = useState<{ id: string; answer: Omit<StandingRecord, 'put'> | 'failed' } | null>(null)

  useEffect(() => {
    let cancelled = false
    Promise.all([api.financePeople(), api.payTerms(id), api.pieceRates(id)])
      .then(([people, history, rates]) => {
        if (!cancelled) setLoaded({ id, answer: { person: people.find((person) => person.id === id) ?? null, history, rates } })
      })
      .catch(() => {
        if (!cancelled) setLoaded({ id, answer: 'failed' })
      })
    return () => {
      cancelled = true
    }
  }, [id])

  const put = useCallback(
    (next: Partial<Pick<StandingRecord, 'history' | 'rates'>>) =>
      setLoaded((before) => (before && before.answer !== 'failed' ? { ...before, answer: { ...before.answer, ...next } } : before)),
    [],
  )
  if (loaded?.id !== id) return null
  return loaded.answer === 'failed' ? 'failed' : { ...loaded.answer, put }
}

interface Dates {
  accruals: Accruals
  work: PieceWorkEntry[]
  adjustments: AdjustmentEntry[]
}

/** Everything dated in the period, newest first, asked again after a write. */
function useDates(id: string, span: PaySpan | null, written: number): Dates | 'failed' | null {
  const [loaded, setLoaded] = useState<{ key: string; answer: Dates | 'failed' } | null>(null)
  const from = span?.from
  const to = span?.to

  useEffect(() => {
    if (!from || !to) return
    let cancelled = false
    const key = `${id}:${from}:${to}`
    Promise.all([api.accruals(id, from, to), api.pieceWork(id, from, to), api.adjustments(id, from, to)])
      .then(([accruals, work, adjustments]) => {
        if (!cancelled) setLoaded({ key, answer: { accruals, work: [...work.entries].reverse(), adjustments: [...adjustments.entries].reverse() } })
      })
      .catch(() => {
        if (!cancelled) setLoaded({ key, answer: 'failed' })
      })
    return () => {
      cancelled = true
    }
  }, [id, from, to, written])

  return loaded?.key === `${id}:${from}:${to}` ? loaded.answer : null
}
