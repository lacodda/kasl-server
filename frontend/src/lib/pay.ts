/**
 * The pay section's decisions: how money is written, what a form sends, and
 * which stretch of dates a screen shows.
 *
 * One rule runs through all of it: **no arithmetic on money here.** Amounts
 * arrive as decimal strings, because a number in JSON is a float in a browser
 * and money is not (ADR 0027). They are grouped and written out as strings,
 * and every sum a screen shows is one the server answered (ADR 0034).
 */

import i18n from '@/i18n'
import type {
  Overtime,
  OvertimeLadder,
  PayPeriodState,
  PayPeriods,
  PayTotal,
  PayVersion,
  PeriodCloseRef,
  PersonPay,
  TermsOffer,
} from '@/lib/api'
import { isoDate } from '@/lib/day'
import { periodOf, shiftPeriod } from '@/lib/period'

/**
 * A decimal string with its thousands grouped: `6200.00` is `6,200.00`.
 *
 * Digit by digit rather than through a number format, which would turn the
 * string into a float on any browser that does not take strings yet. Only the
 * separators come from the app's language.
 */
export function figure(amount: string): string {
  const [whole = '0', fraction] = amount.replace(/^-/, '').split('.')
  const { group, decimal } = separators()
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, group)
  return `${amount.startsWith('-') ? '−' : ''}${grouped}${fraction === undefined ? '' : decimal + fraction}`
}

function separators(): { group: string; decimal: string } {
  const parts = new Intl.NumberFormat(i18n.language || 'en').formatToParts(12345.6)
  const of = (type: string, fallback: string) => parts.find((part) => part.type === type)?.value ?? fallback
  return { group: of('group', ','), decimal: of('decimal', '.') }
}

/** An amount with its currency: `6,200.00 EUR`. Never in two halves over a line break. */
export function money(amount: string, currency: string): string {
  return `${figure(amount)}\u00a0${currency}`
}

/** Whether a decimal string is nothing at all: `0`, `0.00`. */
export function isZero(amount: string): boolean {
  return /^-?0*(\.0*)?$/.test(amount)
}

/**
 * What somebody typed as a decimal the server takes, or `null` when it is not
 * one.
 *
 * A comma is refused rather than read: `6,200` is six thousand to one person
 * and six and a fifth to another, and this is somebody's pay.
 */
export function decimal(input: string, { signed = false }: { signed?: boolean } = {}): string | null {
  const text = input.trim().replace(/^−/, '-')
  return (signed ? /^-?\d+(\.\d{1,4})?$/ : /^\d+(\.\d{1,4})?$/).test(text) ? text : null
}

/** A currency as it is sent: three letters, whichever case they were typed in. */
export function currencyCode(input: string): string | null {
  const code = input.trim().toUpperCase()
  return /^[A-Z]{3}$/.test(code) ? code : null
}

/**
 * The currency most of the team is paid in: what a form starts from, so that
 * one currency is typed once in the life of an installation.
 */
export function usualCurrency(terms: (TermsOffer | PayVersion | null)[]): string {
  const counts = new Map<string, number>()
  for (const version of terms) {
    if (version) counts.set(version.currency, (counts.get(version.currency) ?? 0) + 1)
  }
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0], 'en'))[0]?.[0] ?? ''
}

/** One overtime rule as a form holds it. */
export interface LadderDraft {
  on: boolean
  /** Past the norm, or past a number of hours. */
  from: 'norm' | 'hours'
  after: string
  multiplier: string
  /** Whether further hours pay more again. */
  second: boolean
  secondAfter: string
  secondMultiplier: string
}

export interface OvertimeDraft {
  daily: LadderDraft
  weekly: LadderDraft
  restDays: boolean
  restMultiplier: string
}

const ladderDraft = (ladder: OvertimeLadder | null, hours: string): LadderDraft => ({
  on: ladder !== null,
  from: ladder && ladder.after !== 'norm' ? 'hours' : 'norm',
  after: ladder && ladder.after !== 'norm' ? ladder.after : hours,
  multiplier: ladder?.multiplier ?? '1.5',
  second: ladder?.then != null,
  secondAfter: ladder?.then?.after ?? '2',
  secondMultiplier: ladder?.then?.multiplier ?? '2',
})

/**
 * The form for some overtime rules - or, with none, for a new version without
 * any. A rule that is off still holds the figures most contracts would write,
 * so turning one on is one press.
 */
export function overtimeDraft(overtime: Overtime | null): OvertimeDraft {
  return {
    daily: ladderDraft(overtime?.daily ?? null, '8'),
    weekly: ladderDraft(overtime?.weekly ?? null, '40'),
    restDays: overtime?.rest_days != null,
    restMultiplier: overtime?.rest_days ?? '2',
  }
}

function ladderOf(draft: LadderDraft): OvertimeLadder | null | undefined {
  if (!draft.on) return null
  const after = draft.from === 'norm' ? 'norm' : decimal(draft.after)
  const multiplier = decimal(draft.multiplier)
  if (after === null || multiplier === null) return undefined
  if (!draft.second) return { after, multiplier, then: null }
  const secondAfter = decimal(draft.secondAfter)
  const secondMultiplier = decimal(draft.secondMultiplier)
  if (secondAfter === null || secondMultiplier === null) return undefined
  return { after, multiplier, then: { after: secondAfter, multiplier: secondMultiplier } }
}

/**
 * The rules a form holds, or `null` when one of its figures is not a figure.
 * Whether the figures make sense - a second step that pays less than the first
 * - is the server's to say, in words the form shows.
 */
export function overtimeOf(draft: OvertimeDraft): Overtime | null {
  const daily = ladderOf(draft.daily)
  const weekly = ladderOf(draft.weekly)
  const rest = draft.restDays ? decimal(draft.restMultiplier) : null
  if (daily === undefined || weekly === undefined || (draft.restDays && rest === null)) return null
  return { daily, weekly, rest_days: rest }
}

/** A phrase about some overtime: a translation key and what goes in it. */
export interface Phrase {
  key: string
  values: Record<string, string>
}

/**
 * Overtime rules as short phrases, one per step: "past the day's norm ×1.5".
 * Empty for terms without overtime, which the screen says in words of its own.
 */
export function overtimePhrases(overtime: Overtime): Phrase[] {
  const ladder = (rule: OvertimeLadder | null, of: 'daily' | 'weekly'): Phrase[] => {
    if (!rule) return []
    const first: Phrase =
      rule.after === 'norm'
        ? { key: `pay.overtime.phrase.${of}Norm`, values: { multiplier: rule.multiplier } }
        : { key: `pay.overtime.phrase.${of}`, values: { after: rule.after, multiplier: rule.multiplier } }
    if (!rule.then) return [first]
    return [first, { key: 'pay.overtime.phrase.then', values: { after: rule.then.after, multiplier: rule.then.multiplier } }]
  }
  return [
    ...ladder(overtime.daily, 'daily'),
    ...ladder(overtime.weekly, 'weekly'),
    ...(overtime.rest_days === null ? [] : [{ key: 'pay.overtime.phrase.restDays', values: { multiplier: overtime.rest_days } }]),
  ]
}

/** The parts of a total that are not hours at the ordinary rate, when there are any. */
export function layers(total: PayTotal): { key: 'pieces' | 'bonuses' | 'deductions'; amount: string }[] {
  return [
    { key: 'pieces' as const, amount: total.piece_amount },
    { key: 'bonuses' as const, amount: total.bonus_amount },
    { key: 'deductions' as const, amount: isZero(total.deduction_amount) ? '0' : `-${total.deduction_amount}` },
  ].filter((layer) => !isZero(layer.amount))
}

/** Whether something in the range earned nothing, and somebody should know why. */
export function hasGaps(gaps: { no_terms_seconds: number; open_days: number; no_rate_pieces: number }): boolean {
  return gaps.no_terms_seconds > 0 || gaps.open_days > 0 || gaps.no_rate_pieces > 0
}

/**
 * The people a list shows: those a search matches, and of the former ones only
 * those the range still owes something.
 *
 * Somebody who left is paid for their last month, so they cannot simply go;
 * a company's whole history of leavers on every page would bury the team.
 * A search finds them regardless, because somebody asked for them by name.
 */
export function listed(people: PersonPay[], search: string): PersonPay[] {
  const words = search.trim().toLocaleLowerCase('en').split(/\s+/).filter(Boolean)
  return people.filter((person) => {
    if (words.length === 0) return person.active || person.totals.length > 0 || hasGaps(person.not_accrued)
    const text = `${person.display_name} ${person.email} ${person.department ?? ''}`.toLocaleLowerCase('en')
    return words.every((word) => text.includes(word))
  })
}

/** The dates a screen shows, and how to get to its neighbours. */
export interface PaySpan {
  from: string
  to: string
  /** `null` where no schedule is set: the dates are a calendar month then. */
  state: PayPeriodState | null
  close: PeriodCloseRef | null
  /** A date in the stretch before and after, or `null` at the end of the line. */
  previous: string | null
  next: string | null
}

/** A `YYYY-MM-DD` moved by whole days. */
export function addDays(date: string, days: number): string {
  const [year = 0, month = 1, day = 1] = date.split('-').map(Number)
  return isoDate(new Date(year, month - 1, day + days, 12))
}

/** The first date no closed period holds: where a date picker starts. */
export function firstOpen(closedThrough: string | null): string | undefined {
  return closedThrough === null ? undefined : addDays(closedThrough, 1)
}

/**
 * The date new terms or a new rate start on in their form. The first of a kind
 * covers the month already being worked, or what is left open of it: nothing
 * before it says what those hours earn. A change of one starts with the next.
 */
export function startDate(first: boolean, today: string, closedThrough: string | null): string {
  if (!first) return nextMonth(today)
  const month = periodOf('month', today).from
  const open = firstOpen(closedThrough)
  return open !== undefined && open > month ? open : month
}

/**
 * The date a bonus or some piecework starts on in its form: in the period on
 * the screen, because that is the total the reader is looking at when they
 * decide to add to it. Today when it is in there, the period's last day when it
 * has ended. A closed period takes nothing more, so there it is today.
 */
export function entryDate(span: Pick<PaySpan, 'from' | 'to' | 'state'>, today: string): string {
  if (span.state === 'closed' || (span.from <= today && today <= span.to)) return today
  return span.to < today ? span.to : span.from
}

/** The first day of the month after `date`: when most changes of pay start. */
export function nextMonth(date: string): string {
  return shiftPeriod(periodOf('month', date), 1).from
}

/**
 * Which pay periods to ask the server for: a year back and two months ahead,
 * or a year around a date older than that. The server answers at most 400 days.
 */
export function periodsAround(today: string, anchor: string | null): { from: string; to: string } {
  const usual = { from: addDays(today, -335), to: addDays(today, 62) }
  if (anchor === null || (anchor >= usual.from && anchor <= usual.to)) return usual
  return { from: addDays(anchor, -199), to: addDays(anchor, 199) }
}

/**
 * The stretch of dates to show: the pay period holding `anchor`, or the one
 * whoever keeps the pay is most likely here for - the next to close once it
 * has ended, the running one until then.
 *
 * With no schedule set there are no pay periods, and the calendar month
 * stands in.
 */
export function paySpan(periods: PayPeriods, anchor: string | null): PaySpan {
  const list = periods.periods
  const holding = (date: string | null) => (date === null ? -1 : list.findIndex((period) => period.starts_on <= date && date <= period.ends_on))

  const candidates = [anchor, periods.next_to_close?.closable ? periods.next_to_close.starts_on : null, periods.as_of]
  const found = candidates.map(holding).find((at) => at >= 0) ?? list.length - 1
  const at = list[found]

  if (!at) {
    const month = periodOf('month', anchor ?? periods.as_of)
    return {
      from: month.from,
      to: month.to,
      state: null,
      close: null,
      previous: shiftPeriod(month, -1).from,
      next: month.to < periods.as_of ? shiftPeriod(month, 1).from : null,
    }
  }

  // Past the edge of what was asked for, the neighbour is not in the list: a
  // date beyond the edge asks for the stretch around it.
  const before = list[found - 1]?.starts_on ?? (periods.schedule.from !== null && at.starts_on > periods.schedule.from ? addDays(at.starts_on, -1) : null)
  const after = list[found + 1]?.starts_on ?? (at.ends_on < periods.as_of ? addDays(at.ends_on, 1) : null)
  return { from: at.starts_on, to: at.ends_on, state: at.state, close: at.close, previous: before, next: after }
}
