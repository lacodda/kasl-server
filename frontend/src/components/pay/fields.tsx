import { useId, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import type { AdjustmentKind } from '@/lib/api'
import type { IsoDate } from '@/components/ui/calendar-math'
import { DatePicker } from '@/components/ui/date-picker'
import { Field, FieldGroup } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Segment, SegmentedControl } from '@/components/ui/segmented-control'

/** A date with its caption. `min` is the first date the server would take. */
export function DateField({
  label,
  value,
  onChange,
  min,
  help,
}: {
  label: string
  value: string
  onChange: (date: string) => void
  min?: string | undefined
  help?: ReactNode
}) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <div className="flex flex-col gap-1.5">
      <span id={`${id}-label`} className="caption">
        {label}
      </span>
      <DatePicker
        value={(value || undefined) as IsoDate | undefined}
        onValueChange={(date) => onChange(date)}
        {...(min ? { min: min as IsoDate } : {})}
        placeholder={t('calendar.pickDate')}
        previousMonthLabel={t('calendar.previousMonth')}
        nextMonthLabel={t('calendar.nextMonth')}
        locale="en"
        aria-label={label}
        className="w-full"
      />
      {help !== undefined && <span className="text-xs text-dim">{help}</span>}
    </div>
  )
}

/**
 * An amount and its currency, side by side: one figure in two fields.
 *
 * A text field rather than a number one. A number field hands its value over
 * as a float and takes a wheel over it for a change, and neither belongs near
 * somebody's pay.
 */
export function MoneyFields({
  label,
  amount,
  onAmount,
  currency,
  onCurrency,
  help,
}: {
  label: string
  amount: string
  onAmount: (amount: string) => void
  currency: string
  onCurrency: (currency: string) => void
  help?: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <div className="space-y-1.5">
      <div className="grid grid-cols-[minmax(0,1fr)_6rem] gap-2">
        <Field label={label}>
          <Input inputMode="decimal" autoComplete="off" value={amount} onChange={(event) => onAmount(event.target.value)} className="font-mono tabular" />
        </Field>
        <Field label={t('pay.fields.currency')}>
          <Input
            autoComplete="off"
            maxLength={3}
            placeholder="EUR"
            value={currency}
            onChange={(event) => onCurrency(event.target.value.toUpperCase())}
            className="font-mono"
          />
        </Field>
      </div>
      <p className="text-xs text-dim">{help ?? t('pay.fields.amountHelp')}</p>
    </div>
  )
}

/** Which way the money goes. The amount itself never carries a sign. */
export function KindField({ kind, onChange }: { kind: AdjustmentKind; onChange: (kind: AdjustmentKind) => void }) {
  const { t } = useTranslation()
  return (
    <FieldGroup label={t('pay.adjustment.kindLabel')}>
      <SegmentedControl
        aria-label={t('pay.adjustment.kindLabel')}
        value={kind}
        onValueChange={(next) => onChange(next === 'deduction' ? 'deduction' : 'bonus')}
      >
        <Segment value="bonus">{t('pay.adjustment.kind.bonus')}</Segment>
        <Segment value="deduction">{t('pay.adjustment.kind.deduction')}</Segment>
      </SegmentedControl>
    </FieldGroup>
  )
}

/** Why. The person whose money it is reads these words. */
export function NoteField({
  value,
  onChange,
  label,
  required = false,
  placeholder,
}: {
  value: string
  onChange: (note: string) => void
  label?: string
  required?: boolean
  placeholder?: string
}) {
  const { t } = useTranslation()
  return (
    <Field label={label ?? t('pay.fields.note')} help={t('pay.fields.noteHelp')} required={required}>
      <Input value={value} maxLength={500} placeholder={placeholder} onChange={(event) => onChange(event.target.value)} />
    </Field>
  )
}
