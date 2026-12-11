import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { TriangleAlert } from 'lucide-react'
import { api, type PayOverview, type PayPeriods, type PeriodClose, type PeriodKind } from '@/lib/api'
import { isoDate } from '@/lib/day'
import { hasGaps } from '@/lib/pay'
import { periodOf } from '@/lib/period'
import { Alert } from '@/components/ui/alert'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from '@/components/ui/select'
import { DateField } from '@/components/pay/fields'
import { Gaps, TotalsCard } from '@/components/pay/figures'
import { FormDialog, useWrite } from '@/components/pay/FormDialog'

const KINDS: PeriodKind[] = ['month', 'half_month', 'two_weeks', 'week']

/**
 * How the dates are cut into pay periods. One schedule for the installation;
 * its first date moves only while nothing is closed, so after the first close
 * the field is gone rather than there to be refused.
 */
export function ScheduleDialog({ schedule, onClose, onDone }: { schedule: PayPeriods['schedule']; onClose: () => void; onDone: () => void }) {
  const { t } = useTranslation()
  const [kind, setKind] = useState<PeriodKind>(schedule.kind ?? 'month')
  const [from, setFrom] = useState(() => schedule.from ?? periodOf('month', isoDate(new Date())).from)
  const { busy, refused, write } = useWrite()

  return (
    <FormDialog
      title={t('pay.schedule.title')}
      description={t('pay.schedule.description')}
      submit={t('pay.schedule.save')}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          await api.setPaySchedule(kind, from)
          onDone()
        })
      }
    >
      <div className="flex flex-col gap-1.5">
        <span className="caption">{t('pay.schedule.kindLabel')}</span>
        <Select
          value={kind}
          onValueChange={(next) => setKind(next as PeriodKind)}
          items={Object.fromEntries(KINDS.map((one) => [one, t(`pay.schedule.kind.${one}`)]))}
        >
          <SelectTrigger aria-label={t('pay.schedule.kindLabel')}>
            <SelectValue />
          </SelectTrigger>
          <SelectPopup>
            {KINDS.map((one) => (
              <SelectItem key={one} value={one}>
                {t(`pay.schedule.kind.${one}`)}
              </SelectItem>
            ))}
          </SelectPopup>
        </Select>
        <span className="text-xs text-dim">{t(`pay.schedule.kindHelp.${kind}`)}</span>
      </div>
      {schedule.closed_through === null ? (
        <DateField label={t('pay.schedule.from')} value={from} onChange={setFrom} help={t('pay.schedule.fromHelp')} />
      ) : (
        <p className="text-xs text-dim">{t('pay.schedule.fromFixed', { date: schedule.closed_through })}</p>
      )}
    </FormDialog>
  )
}

/**
 * Closing a pay period: the money as it is about to be frozen, and whatever
 * in it earned nothing - a day still open, hours no terms cover - because this
 * is the last moment either can be put right on the dates it belongs to.
 */
export function CloseDialog({ overview, onClose, onDone }: { overview: PayOverview; onClose: () => void; onDone: (close: PeriodClose) => void }) {
  const { t } = useTranslation()
  const { busy, refused, write } = useWrite()
  const gaps = overview.people.filter((person) => hasGaps(person.not_accrued))

  return (
    <FormDialog
      title={t('pay.closing.title', { from: overview.from, to: overview.to })}
      description={t('pay.closing.description')}
      submit={t('pay.closing.submit')}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() => void write(async () => onDone(await api.closePayPeriod(overview.from, overview.to)))}
    >
      <TotalsCard totals={overview.totals} label={t('pay.totals.team')} />
      {gaps.length > 0 && (
        <Alert tone="warn" icon={<TriangleAlert aria-hidden />} title={t('pay.closing.gaps', { count: gaps.length })}>
          <ul className="space-y-1">
            {gaps.map((person) => (
              <li key={person.id}>
                {person.display_name} - <Gaps gaps={person.not_accrued} plain />
              </li>
            ))}
          </ul>
        </Alert>
      )}
    </FormDialog>
  )
}

/**
 * Reopening the last closed period. The reason is asked for because it stays
 * with the close: what was frozen is kept, and somebody will want to know why
 * the figures they were shown stopped being the figures.
 */
export function ReopenDialog({ close, onClose, onDone }: { close: PeriodClose; onClose: () => void; onDone: (close: PeriodClose) => void }) {
  const { t } = useTranslation()
  const [reason, setReason] = useState('')
  const { busy, refused, write } = useWrite()

  return (
    <FormDialog
      title={t('pay.reopening.title', { from: close.starts_on, to: close.ends_on })}
      description={t('pay.reopening.description')}
      submit={t('pay.reopening.submit')}
      danger
      ready={reason.trim() !== ''}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() => void write(async () => onDone(await api.reopenPayPeriod(close.id, reason.trim())))}
    >
      <Field label={t('pay.reopening.reason')} help={t('pay.reopening.reasonHelp')} required>
        <Input value={reason} maxLength={500} placeholder={t('pay.reopening.placeholder')} onChange={(event) => setReason(event.target.value)} />
      </Field>
    </FormDialog>
  )
}
