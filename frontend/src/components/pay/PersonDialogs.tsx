import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  api,
  type AdjustmentEntry,
  type AdjustmentKind,
  type PayHistory,
  type PieceRates,
  type PieceWorkEntry,
  type TermsOffer,
} from '@/lib/api'
import { isoDate } from '@/lib/day'
import { currencyCode, decimal, firstOpen, startDate } from '@/lib/pay'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from '@/components/ui/select'
import { DateField, KindField, MoneyFields, NoteField } from '@/components/pay/fields'
import { FormDialog, useWrite } from '@/components/pay/FormDialog'
import { offerOf, TermsFields, termsDraft } from '@/components/pay/TermsFields'

/** Whose record a dialog writes, and what every one of them needs to know. */
interface About {
  userId: string
  name: string
  closedThrough: string | null
  onClose: () => void
}

/**
 * A new version of one person's terms: a raise, or a correction of the version
 * starting on the same date. It opens on the terms in force, because most new
 * versions change one figure of them.
 */
export function VersionDialog({
  userId,
  name,
  closedThrough,
  from,
  currency,
  first,
  onClose,
  onDone,
}: About & { from: TermsOffer | null; currency: string; first: boolean; onDone: (history: PayHistory) => void }) {
  const { t } = useTranslation()
  const [draft, setDraft] = useState(() => termsDraft(from, currency))
  const [date, setDate] = useState(() => startDate(first, isoDate(new Date()), closedThrough))
  const [note, setNote] = useState('')
  const { busy, refused, write } = useWrite()
  const offer = offerOf(draft)

  return (
    <FormDialog
      title={t('pay.version.title', { name })}
      description={t('pay.version.description')}
      submit={t('pay.version.submit')}
      ready={offer !== null}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          if (offer) onDone(await api.recordPayTerms(userId, { effective_from: date, ...offer, ...noted(note) }))
        })
      }
    >
      <TermsFields draft={draft} onChange={setDraft} />
      <DateField label={t('pay.fields.from')} value={date} onChange={setDate} min={firstOpen(closedThrough)} help={t('pay.version.fromHelp')} />
      <NoteField value={note} onChange={setNote} placeholder={t('pay.terms.notePlaceholder')} />
    </FormDialog>
  )
}

/** What one unit of a kind pays them, from a date. */
export function PieceRateDialog({
  userId,
  name,
  closedThrough,
  unit: startingUnit,
  currency: startingCurrency,
  onClose,
  onDone,
}: About & { unit: string; currency: string; onDone: (rates: PieceRates) => void }) {
  const { t } = useTranslation()
  const [unit, setUnit] = useState(startingUnit)
  const [rate, setRate] = useState('')
  const [currency, setCurrency] = useState(startingCurrency)
  // A kind named from its own row has a rate already; typed, it is a new one.
  const [from, setFrom] = useState(() => startDate(startingUnit === '', isoDate(new Date()), closedThrough))
  const [note, setNote] = useState('')
  const { busy, refused, write } = useWrite()
  const value = decimal(rate)
  const code = currencyCode(currency)

  return (
    <FormDialog
      title={t('pay.pieceRate.title', { name })}
      description={t('pay.pieceRate.description')}
      submit={t('pay.pieceRate.submit')}
      ready={unit.trim() !== '' && value !== null && code !== null}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          if (value === null || code === null) return
          onDone(await api.recordPieceRate(userId, { unit: unit.trim(), effective_from: from, rate: value, currency: code, ...noted(note) }))
        })
      }
    >
      <Field label={t('pay.pieceRate.unit')} help={t('pay.pieceRate.unitHelp')}>
        <Input value={unit} maxLength={60} placeholder={t('pay.pieceRate.unitPlaceholder')} onChange={(event) => setUnit(event.target.value)} />
      </Field>
      <MoneyFields label={t('pay.pieceRate.rate')} amount={rate} onAmount={setRate} currency={currency} onCurrency={setCurrency} />
      <DateField label={t('pay.fields.from')} value={from} onChange={setFrom} min={firstOpen(closedThrough)} />
      <NoteField value={note} onChange={setNote} />
    </FormDialog>
  )
}

/**
 * Work done by the piece, or a correction of an entry: the same form, because
 * a correction takes an entry's place whole. The kinds come from the person's
 * rates - a kind nobody priced is a typo, and the server refuses it.
 */
export function PieceWorkDialog({
  userId,
  name,
  closedThrough,
  units,
  startOn,
  corrects,
  onClose,
  onDone,
}: About & { units: string[]; startOn: string; corrects: PieceWorkEntry | null; onDone: () => void }) {
  const { t } = useTranslation()
  const [unit, setUnit] = useState(corrects?.unit ?? units[0] ?? '')
  const [quantity, setQuantity] = useState(corrects?.quantity ?? '')
  const [date, setDate] = useState(corrects?.date ?? startOn)
  const [note, setNote] = useState(corrects?.note ?? '')
  const { busy, refused, write } = useWrite()
  const value = decimal(quantity)

  return (
    <FormDialog
      title={t(corrects ? 'pay.pieceWork.correctTitle' : 'pay.pieceWork.title', { name })}
      description={t(corrects ? 'pay.correcting' : 'pay.pieceWork.description')}
      submit={t(corrects ? 'pay.saveCorrection' : 'pay.pieceWork.submit')}
      ready={unit !== '' && value !== null}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          if (value === null) return
          await api.recordPieceWork(userId, {
            date,
            unit,
            quantity: value,
            ...noted(note),
            // The task stays with the work: a corrected count is of the same thing.
            ...(corrects ? { corrects: corrects.id, ...(corrects.task ? { task: corrects.task.group } : {}) } : {}),
          })
          onDone()
        })
      }
    >
      <div className="flex flex-col gap-1.5">
        <span className="caption">{t('pay.pieceRate.unit')}</span>
        <Select value={unit} onValueChange={(next) => setUnit(next as string)} items={Object.fromEntries(units.map((one) => [one, one]))}>
          <SelectTrigger aria-label={t('pay.pieceRate.unit')}>
            <SelectValue />
          </SelectTrigger>
          <SelectPopup>
            {units.map((one) => (
              <SelectItem key={one} value={one}>
                {one}
              </SelectItem>
            ))}
          </SelectPopup>
        </Select>
      </div>
      <Field label={t('pay.pieceWork.quantity')} help={t('pay.pieceWork.quantityHelp')}>
        <Input inputMode="decimal" autoComplete="off" value={quantity} onChange={(event) => setQuantity(event.target.value)} className="font-mono tabular" />
      </Field>
      <DateField label={t('pay.fields.date')} value={date} onChange={setDate} min={firstOpen(closedThrough)} help={t('pay.fields.dateHelp')} />
      <NoteField value={note} onChange={setNote} />
    </FormDialog>
  )
}

/** A bonus or a deduction for one person, or a correction of one. */
export function AdjustmentDialog({
  userId,
  name,
  closedThrough,
  currency: startingCurrency,
  startOn,
  corrects,
  onClose,
  onDone,
}: About & { currency: string; startOn: string; corrects: AdjustmentEntry | null; onDone: () => void }) {
  const { t } = useTranslation()
  const [kind, setKind] = useState<AdjustmentKind>(corrects?.kind ?? 'bonus')
  const [date, setDate] = useState(corrects?.date ?? startOn)
  const [amount, setAmount] = useState(corrects?.amount ?? '')
  const [currency, setCurrency] = useState(corrects?.currency ?? startingCurrency)
  const [note, setNote] = useState(corrects?.note ?? '')
  const { busy, refused, write } = useWrite()
  const value = decimal(amount)
  const code = currencyCode(currency)

  return (
    <FormDialog
      title={t(corrects ? 'pay.adjustment.correctTitle' : 'pay.adjustment.title', { name })}
      {...(corrects ? { description: t('pay.correcting') } : {})}
      submit={corrects ? t('pay.saveCorrection') : t(`pay.adjustment.record.${kind}`)}
      ready={value !== null && code !== null && note.trim() !== ''}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          if (value === null || code === null) return
          await api.recordAdjustment(userId, {
            date,
            kind,
            amount: value,
            currency: code,
            note: note.trim(),
            ...(corrects ? { corrects: corrects.id } : {}),
          })
          onDone()
        })
      }
    >
      <KindField kind={kind} onChange={setKind} />
      <MoneyFields label={t('pay.fields.amount')} amount={amount} onAmount={setAmount} currency={currency} onCurrency={setCurrency} />
      <DateField label={t('pay.fields.date')} value={date} onChange={setDate} min={firstOpen(closedThrough)} help={t('pay.fields.dateHelp')} />
      <NoteField value={note} onChange={setNote} required placeholder={t('pay.adjustment.notePlaceholder')} />
    </FormDialog>
  )
}

/**
 * Taking an entry back. Nothing is deleted: a correction to zero is recorded
 * with its reason, and the entry stays where somebody disputing a month will
 * look for it.
 */
export function WithdrawDialog({ what, onClose, onWithdraw, onDone }: { what: string; onClose: () => void; onWithdraw: (reason: string) => Promise<void>; onDone: () => void }) {
  const { t } = useTranslation()
  const [reason, setReason] = useState('')
  const { busy, refused, write } = useWrite()

  return (
    <FormDialog
      size="sm"
      title={t('pay.withdraw.title')}
      description={what}
      submit={t('pay.withdraw.submit')}
      danger
      ready={reason.trim() !== ''}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          await onWithdraw(reason.trim())
          onDone()
        })
      }
    >
      <NoteField value={reason} onChange={setReason} label={t('pay.withdraw.reason')} required placeholder={t('pay.withdraw.placeholder')} />
    </FormDialog>
  )
}

/** A note as the server takes it: sent when there is one, left out when not. */
function noted(note: string): { note?: string } {
  return note.trim() ? { note: note.trim() } : {}
}
