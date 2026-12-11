import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ArrowRight } from 'lucide-react'
import { api, type AdjustmentKind, type PayBasis, type PersonPay, type TermsChange, type TermsOutcome, type TermsRequest } from '@/lib/api'
import { isoDate } from '@/lib/day'
import { currencyCode, decimal, firstOpen, money, nextMonth, usualCurrency } from '@/lib/pay'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field, FieldGroup } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Segment, SegmentedControl } from '@/components/ui/segmented-control'
import { DateField, KindField, MoneyFields, NoteField } from '@/components/pay/fields'
import { FormDialog, useWrite } from '@/components/pay/FormDialog'
import { OvertimeLine, Rate } from '@/components/pay/figures'
import { BasisField, offerOf, TermsFields, termsDraft, type TermsDraft } from '@/components/pay/TermsFields'

type Way = 'percent' | 'amount' | 'terms'

/** "Raise by so much", as a form holds it. */
interface AddDraft {
  amount: string
  currency: string
  basis: PayBasis
}

/**
 * New terms for several people: what to change, then what it does to each of
 * them, then recorded.
 *
 * The middle step is the server's dry run, not a sum worked out here - it is
 * the same code that records, so what is shown is what will be written
 * (ADR 0034). Somebody the change does not fit stops it for everybody, so they
 * are named with the reason and left out in one press.
 */
export function TermsDialog({
  people,
  closedThrough,
  onClose,
  onDone,
}: {
  people: PersonPay[]
  closedThrough: string | null
  onClose: () => void
  onDone: (outcome: TermsOutcome) => void
}) {
  const { t } = useTranslation()
  const currency = usualCurrency(people.map((person) => person.terms))
  const [way, setWay] = useState<Way>('percent')
  const [chosen, setChosen] = useState(() => people.map((person) => person.id))
  const [from, setFrom] = useState(() => nextMonth(isoDate(new Date())))
  const [note, setNote] = useState('')
  const [percent, setPercent] = useState('')
  const [add, setAdd] = useState<AddDraft>(() => ({
    amount: '',
    currency,
    basis: people.find((person) => person.terms)?.terms?.basis ?? 'monthly',
  }))
  const [terms, setTerms] = useState<TermsDraft>(() => termsDraft(null, currency))
  const [preview, setPreview] = useState<TermsOutcome | null>(null)
  const { busy, refused, write, forget } = useWrite()

  const change = changeOf(way, percent, add, terms)
  const request = (ids: string[]): TermsRequest | null =>
    change && { people: ids, effective_from: from, change, ...(note.trim() ? { note: note.trim() } : {}) }

  const look = (ids: string[]) =>
    void write(async () => {
      const asked = request(ids)
      if (asked) setPreview(await api.previewTerms(asked))
    })

  if (preview) {
    const misfits = preview.people.filter((row) => row.misfit !== null)
    const fitting = preview.people.filter((row) => row.misfit === null)
    const leaveOut = () => {
      const ids = fitting.map((row) => row.user_id)
      setChosen(ids)
      look(ids)
    }

    return (
      <FormDialog
        size="lg"
        title={t('pay.terms.previewTitle', { count: preview.people.length })}
        description={t('pay.terms.previewFrom', { date: preview.effective_from })}
        submit={t('pay.terms.record', { count: preview.people.length })}
        ready={misfits.length === 0}
        busy={busy}
        refused={refused}
        onClose={onClose}
        onSubmit={() =>
          void write(async () => {
            const asked = request(chosen)
            if (asked) onDone(await api.changeTerms(asked))
          })
        }
        start={
          <Button
            onClick={() => {
              forget()
              setPreview(null)
            }}
          >
            {t('pay.back')}
          </Button>
        }
      >
        {misfits.length > 0 && (
          <Alert
            tone="warn"
            title={t('pay.terms.misfits', { count: misfits.length })}
            action={
              fitting.length > 0 ? (
                <Button size="sm" disabled={busy} onClick={leaveOut}>
                  {t('pay.terms.leaveOut')}
                </Button>
              ) : undefined
            }
          >
            <ul className="space-y-0.5">
              {misfits.map((row) => (
                <li key={row.user_id}>
                  {row.name}: {t(`pay.terms.misfit.${row.misfit}`)}
                </li>
              ))}
            </ul>
          </Alert>
        )}
        <ul className="divide-y divide-line">
          {fitting.map((row) => (
            <li key={row.user_id} className="py-2.5 text-sm first:pt-0 last:pb-0">
              <div className="flex flex-col gap-x-4 gap-y-0.5 sm:flex-row sm:items-baseline sm:justify-between">
                <span className="font-medium">{row.name}</span>
                <span className="flex flex-wrap items-center gap-x-2">
                  {row.before ? <Rate {...row.before} /> : <span className="text-dim">{t('pay.noTerms')}</span>}
                  <ArrowRight className="size-3.5 shrink-0 text-faint" role="img" aria-label={t('pay.terms.becomes')} />
                  {row.after && <Rate {...row.after} />}
                </span>
              </div>
              {way === 'terms' && row.after && (
                <p className="mt-0.5 text-xs text-dim">
                  <OvertimeLine overtime={row.after.overtime} />
                </p>
              )}
              {row.until && <p className="mt-0.5 text-xs text-warn">{t('pay.terms.until', { date: row.until })}</p>}
            </li>
          ))}
        </ul>
      </FormDialog>
    )
  }

  return (
    <FormDialog
      title={t('pay.terms.title', { count: chosen.length })}
      description={t('pay.terms.description')}
      submit={t('pay.terms.preview')}
      ready={change !== null && chosen.length > 0}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() => look(chosen)}
    >
      <FieldGroup label={t('pay.terms.way')}>
        <SegmentedControl aria-label={t('pay.terms.way')} value={way} onValueChange={(next) => setWay(next as Way)}>
          <Segment value="percent">{t('pay.terms.byPercent')}</Segment>
          <Segment value="amount">{t('pay.terms.byAmount')}</Segment>
          <Segment value="terms">{t('pay.terms.same')}</Segment>
        </SegmentedControl>
      </FieldGroup>

      {way === 'percent' && (
        <Field label={t('pay.terms.percent')} help={t('pay.terms.percentHelp')}>
          <Input autoComplete="off" placeholder="5" value={percent} onChange={(event) => setPercent(event.target.value)} className="font-mono tabular" />
        </Field>
      )}
      {way === 'amount' && (
        <>
          <MoneyFields
            label={t('pay.terms.add')}
            amount={add.amount}
            onAmount={(amount) => setAdd({ ...add, amount })}
            currency={add.currency}
            onCurrency={(next) => setAdd({ ...add, currency: next })}
            help={t('pay.terms.addHelp')}
          />
          <BasisField label={t('pay.terms.paid')} basis={add.basis} onChange={(basis) => setAdd({ ...add, basis })} />
        </>
      )}
      {way === 'terms' && <TermsFields draft={terms} onChange={setTerms} />}

      <DateField label={t('pay.fields.from')} value={from} onChange={setFrom} min={firstOpen(closedThrough)} help={t('pay.fields.fromHelp')} />
      <NoteField value={note} onChange={setNote} placeholder={t('pay.terms.notePlaceholder')} />
    </FormDialog>
  )
}

/** What a form would change, or `null` while a figure in it is not one. */
function changeOf(way: Way, percent: string, add: AddDraft, terms: TermsDraft): TermsChange | null {
  switch (way) {
    case 'percent': {
      const value = decimal(percent, { signed: true })
      return value === null ? null : { percent: value }
    }
    case 'amount': {
      const value = decimal(add.amount, { signed: true })
      const currency = currencyCode(add.currency)
      return value === null || currency === null ? null : { amount: { add: value, currency, basis: add.basis } }
    }
    case 'terms': {
      const offer = offerOf(terms)
      return offer && { terms: offer }
    }
  }
}

/**
 * The same bonus or deduction for several people, each with an entry of their
 * own and the reason they will read.
 */
export function AdjustmentsDialog({
  people,
  closedThrough,
  startOn,
  onClose,
  onDone,
}: {
  people: PersonPay[]
  closedThrough: string | null
  /** The date the form opens on - see `entryDate`. */
  startOn: string
  onClose: () => void
  onDone: (kind: AdjustmentKind, count: number) => void
}) {
  const { t } = useTranslation()
  const [kind, setKind] = useState<AdjustmentKind>('bonus')
  const [date, setDate] = useState(startOn)
  const [amount, setAmount] = useState('')
  const [currency, setCurrency] = useState(() => usualCurrency(people.map((person) => person.terms)))
  const [note, setNote] = useState('')
  const { busy, refused, write } = useWrite()

  const value = decimal(amount)
  const code = currencyCode(currency)

  return (
    <FormDialog
      title={t('pay.adjustment.titleMany', { count: people.length })}
      description={people.map((person) => person.display_name).join(', ')}
      submit={t(`pay.adjustment.record.${kind}`)}
      ready={value !== null && code !== null && note.trim() !== ''}
      busy={busy}
      refused={refused}
      onClose={onClose}
      onSubmit={() =>
        void write(async () => {
          if (value === null || code === null) return
          await api.adjustPeople(
            people.map((person) => person.id),
            { date, kind, amount: value, currency: code, note: note.trim() },
          )
          onDone(kind, people.length)
        })
      }
    >
      <KindField kind={kind} onChange={setKind} />
      <MoneyFields
        label={t('pay.adjustment.each')}
        amount={amount}
        onAmount={setAmount}
        currency={currency}
        onCurrency={setCurrency}
        {...(value !== null && code !== null ? { help: t(`pay.adjustment.eachGets.${kind}`, { amount: money(value, code) }) } : {})}
      />
      <DateField label={t('pay.fields.date')} value={date} onChange={setDate} min={firstOpen(closedThrough)} help={t('pay.fields.dateHelp')} />
      <NoteField value={note} onChange={setNote} required placeholder={t('pay.adjustment.notePlaceholder')} />
    </FormDialog>
  )
}
