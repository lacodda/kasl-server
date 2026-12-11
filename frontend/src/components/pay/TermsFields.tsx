import { useTranslation } from 'react-i18next'
import type { PayBasis, TermsOffer } from '@/lib/api'
import { currencyCode, decimal, overtimeDraft, overtimeOf, type LadderDraft, type OvertimeDraft } from '@/lib/pay'
import { Checkbox } from '@/components/ui/checkbox'
import { Field, FieldGroup } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Segment, SegmentedControl } from '@/components/ui/segmented-control'
import { MoneyFields } from '@/components/pay/fields'

const BASES: PayBasis[] = ['hourly', 'daily', 'monthly']

/** Terms as a form holds them, before anybody has checked the figures. */
export interface TermsDraft {
  basis: PayBasis
  rate: string
  currency: string
  overtime: OvertimeDraft
}

/** The form for terms like these, or an empty one in the team's currency. */
export function termsDraft(from: TermsOffer | null, currency: string): TermsDraft {
  return {
    basis: from?.basis ?? 'monthly',
    rate: from?.rate ?? '',
    currency: from?.currency ?? currency,
    overtime: overtimeDraft(from?.overtime ?? null),
  }
}

/** What the form would send, or `null` while a figure in it is not one. */
export function offerOf(draft: TermsDraft): TermsOffer | null {
  const rate = decimal(draft.rate)
  const currency = currencyCode(draft.currency)
  const overtime = overtimeOf(draft.overtime)
  return rate && currency && overtime ? { basis: draft.basis, rate, currency, overtime } : null
}

/** By the hour, by the day or by the month. */
export function BasisField({ label, basis, onChange }: { label: string; basis: PayBasis; onChange: (basis: PayBasis) => void }) {
  const { t } = useTranslation()
  return (
    <FieldGroup label={label}>
      <SegmentedControl aria-label={label} value={basis} onValueChange={(next) => onChange(next as PayBasis)}>
        {BASES.map((one) => (
          <Segment key={one} value={one}>
            {t(`pay.basis.${one}`)}
          </Segment>
        ))}
      </SegmentedControl>
    </FieldGroup>
  )
}

/** How somebody is paid: the basis, the rate, and what overtime pays. */
export function TermsFields({ draft, onChange }: { draft: TermsDraft; onChange: (next: TermsDraft) => void }) {
  const { t } = useTranslation()
  const { overtime } = draft
  const setOvertime = (next: Partial<OvertimeDraft>) => onChange({ ...draft, overtime: { ...overtime, ...next } })

  return (
    <>
      <BasisField label={t('pay.fields.basis')} basis={draft.basis} onChange={(basis) => onChange({ ...draft, basis })} />

      <MoneyFields
        label={t(`pay.fields.rate.${draft.basis}`)}
        amount={draft.rate}
        onAmount={(rate) => onChange({ ...draft, rate })}
        currency={draft.currency}
        onCurrency={(currency) => onChange({ ...draft, currency })}
      />

      <FieldGroup label={t('pay.overtime.title')} help={t('pay.overtime.help')}>
        <div className="divide-y divide-line rounded-md border border-line">
          <Ladder of="daily" draft={overtime.daily} onChange={(daily) => setOvertime({ daily })} />
          <Ladder of="weekly" draft={overtime.weekly} onChange={(weekly) => setOvertime({ weekly })} />
          <div className="space-y-2 p-3">
            <Checkbox checked={overtime.restDays} onCheckedChange={(restDays) => setOvertime({ restDays })}>
              {t('pay.overtime.restDays')}
            </Checkbox>
            {overtime.restDays && (
              <div className="pl-6">
                <Multiplier value={overtime.restMultiplier} onChange={(restMultiplier) => setOvertime({ restMultiplier })} />
              </div>
            )}
          </div>
        </div>
      </FieldGroup>
    </>
  )
}

/** A daily or a weekly rule: from where, at what, and an optional second step. */
function Ladder({ of, draft, onChange }: { of: 'daily' | 'weekly'; draft: LadderDraft; onChange: (next: LadderDraft) => void }) {
  const { t } = useTranslation()
  const set = (next: Partial<LadderDraft>) => onChange({ ...draft, ...next })

  return (
    <div className="space-y-3 p-3">
      <Checkbox checked={draft.on} onCheckedChange={(on) => set({ on })}>
        {t(`pay.overtime.${of}`)}
      </Checkbox>
      {draft.on && (
        <div className="space-y-3 pl-6">
          <SegmentedControl aria-label={t('pay.overtime.from')} value={draft.from} onValueChange={(from) => set({ from: from === 'hours' ? 'hours' : 'norm' })}>
            <Segment value="norm">{t(`pay.overtime.${of}Norm`)}</Segment>
            <Segment value="hours">{t('pay.overtime.setHours')}</Segment>
          </SegmentedControl>
          <div className="grid grid-cols-2 gap-2">
            {draft.from === 'hours' && (
              <Field label={t('pay.overtime.after')}>
                <Input inputMode="decimal" autoComplete="off" value={draft.after} onChange={(event) => set({ after: event.target.value })} className="font-mono tabular" />
              </Field>
            )}
            <Multiplier value={draft.multiplier} onChange={(multiplier) => set({ multiplier })} />
          </div>
          <Checkbox checked={draft.second} onCheckedChange={(second) => set({ second })}>
            {t('pay.overtime.second')}
          </Checkbox>
          {draft.second && (
            <div className="grid grid-cols-2 gap-2">
              <Field label={t('pay.overtime.secondAfter')}>
                <Input
                  inputMode="decimal"
                  autoComplete="off"
                  value={draft.secondAfter}
                  onChange={(event) => set({ secondAfter: event.target.value })}
                  className="font-mono tabular"
                />
              </Field>
              <Multiplier value={draft.secondMultiplier} onChange={(secondMultiplier) => set({ secondMultiplier })} />
            </div>
          )}
        </div>
      )}
    </div>
  )
}

function Multiplier({ value, onChange }: { value: string; onChange: (next: string) => void }) {
  const { t } = useTranslation()
  return (
    <Field label={t('pay.overtime.multiplier')}>
      <Input inputMode="decimal" autoComplete="off" value={value} onChange={(event) => onChange(event.target.value)} className="font-mono tabular" />
    </Field>
  )
}
