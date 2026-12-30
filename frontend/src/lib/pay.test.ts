import { describe, expect, it } from 'vitest'
import type { PayPeriod, PayPeriods, PersonPay } from '@/lib/api'
import {
  addDays,
  currencyCode,
  decimal,
  entryDate,
  figure,
  isZero,
  layers,
  listed,
  money,
  nextMonth,
  overtimeDraft,
  overtimeOf,
  overtimePhrases,
  paySpan,
  periodsAround,
  startDate,
  usualCurrency,
} from '@/lib/pay'
import en from '@/i18n/locales/en.json'

describe('money', () => {
  it('groups thousands and keeps every digit it was given', () => {
    expect(figure('6200.00')).toBe('6,200.00')
    expect(figure('350000')).toBe('350,000')
    expect(figure('0.125')).toBe('0.125')
    expect(figure('999')).toBe('999')
  })

  it('does not go through a float', () => {
    // 9007199254740993 is the first whole number a float cannot hold.
    expect(figure('9007199254740993.01')).toBe('9,007,199,254,740,993.01')
  })

  it('writes a minus as a minus', () => {
    expect(figure('-1200.50')).toBe('−1,200.50')
  })

  it('keeps an amount and its currency on one line', () => {
    expect(money('25.00', 'EUR')).toBe('25.00\u00a0EUR')
  })

  it('knows nothing when it sees it', () => {
    expect(['0', '0.00', '0.000', '-0.00'].every(isZero)).toBe(true)
    expect(['0.01', '10', '-0.10'].some(isZero)).toBe(false)
  })
})

describe('what somebody typed', () => {
  it('is a decimal or it is refused', () => {
    expect(decimal(' 25.50 ')).toBe('25.50')
    expect(decimal('6200')).toBe('6200')
    expect(decimal('')).toBeNull()
    expect(decimal('12.34567')).toBeNull()
    expect(decimal('1e3')).toBeNull()
  })

  it('never reads a comma, which is thousands to one person and decimals to another', () => {
    expect(decimal('6,200')).toBeNull()
  })

  it('takes a minus only where a cut makes sense', () => {
    expect(decimal('-5')).toBeNull()
    expect(decimal('-5', { signed: true })).toBe('-5')
    expect(decimal('−5', { signed: true })).toBe('-5')
  })

  it('reads a currency in either case', () => {
    expect(currencyCode(' eur ')).toBe('EUR')
    expect(currencyCode('euro')).toBeNull()
  })
})

describe('usualCurrency', () => {
  const paid = (currency: string) => ({ basis: 'hourly' as const, rate: '1', currency, overtime: { daily: null, weekly: null, rest_days: null } })

  it('is the one most of the team is paid in', () => {
    expect(usualCurrency([paid('USD'), paid('EUR'), null, paid('EUR')])).toBe('EUR')
  })

  it('is nothing before anybody has terms', () => {
    expect(usualCurrency([null])).toBe('')
  })
})

describe('overtime', () => {
  const rules = {
    daily: { after: 'norm', multiplier: '1.5', then: { after: '2', multiplier: '2' } },
    weekly: { after: '40', multiplier: '1.25', then: null },
    rest_days: '2',
  }

  it('survives the form', () => {
    expect(overtimeOf(overtimeDraft(rules))).toEqual(rules)
  })

  it('is off until it is turned on', () => {
    expect(overtimeOf(overtimeDraft(null))).toEqual({ daily: null, weekly: null, rest_days: null })
  })

  it('is refused while a figure in it is not one, and only in a rule that is on', () => {
    const draft = overtimeDraft(rules)
    expect(overtimeOf({ ...draft, restMultiplier: 'two' })).toBeNull()
    expect(overtimeOf({ ...draft, restMultiplier: 'two', restDays: false })?.rest_days).toBeNull()
    expect(overtimeOf({ ...draft, daily: { ...draft.daily, secondAfter: '' } })).toBeNull()
  })

  it('reads as a phrase for each step, each of which the product has', () => {
    const phrases = overtimePhrases(rules)
    expect(phrases.map((phrase) => phrase.key)).toEqual([
      'pay.overtime.phrase.dailyNorm',
      'pay.overtime.phrase.then',
      'pay.overtime.phrase.weekly',
      'pay.overtime.phrase.restDays',
    ])
    for (const { key } of phrases) {
      const found = key.split('.').reduce<unknown>((node, part) => (node as Record<string, unknown> | undefined)?.[part], en)
      expect(found, key).toBeTypeOf('string')
    }
  })
})

describe('layers', () => {
  it('names what is in a total beside the hours, a deduction as what it takes', () => {
    const total = {
      currency: 'EUR',
      amount: '3100.00',
      basis_amount: '2970.00',
      overtime_amount: '0.00',
      piece_amount: '0.00',
      bonus_amount: '150.00',
      deduction_amount: '20.00',
      worked_seconds: 0,
      overtime_seconds: 0,
    }
    expect(layers(total)).toEqual([
      { key: 'bonuses', amount: '150.00' },
      { key: 'deductions', amount: '-20.00' },
    ])
  })
})

describe('listed', () => {
  const person = (name: string, active: boolean, earned = false): PersonPay => ({
    id: name,
    email: `${name.toLowerCase()}@example.com`,
    display_name: name,
    role: 'employee',
    active,
    finance: false,
    department: 'Design',
    terms: null,
    next_terms: null,
    totals: earned
      ? [
          {
            currency: 'EUR',
            amount: '1.00',
            basis_amount: '1.00',
            overtime_amount: '0',
            piece_amount: '0',
            bonus_amount: '0',
            deduction_amount: '0',
            worked_seconds: 0,
            overtime_seconds: 0,
          },
        ]
      : [],
    not_accrued: { no_terms_seconds: 0, open_days: 0, no_rate_pieces: 0 },
  })
  const team = [person('Ana', true), person('Ben', false), person('Cleo', false, true)]
  const names = (people: PersonPay[]) => people.map((one) => one.display_name)

  it('keeps somebody who left while the period still owes them', () => {
    expect(names(listed(team, ''))).toEqual(['Ana', 'Cleo'])
  })

  it('finds anybody by name, address or department', () => {
    expect(names(listed(team, 'ben'))).toEqual(['Ben'])
    expect(names(listed(team, 'DESIGN cleo@'))).toEqual(['Cleo'])
  })
})

describe('paySpan', () => {
  const period = (starts_on: string, ends_on: string, state: PayPeriod['state']): PayPeriod => ({ starts_on, ends_on, state, close: null })
  const scheduled: PayPeriods = {
    schedule: { kind: 'half_month', from: '2026-10-01', closed_through: '2026-11-15' },
    as_of: '2026-12-11',
    from: '2026-01-10',
    to: '2027-02-11',
    periods: [
      period('2026-11-01', '2026-11-15', 'closed'),
      period('2026-11-16', '2026-11-30', 'open'),
      period('2026-12-01', '2026-12-15', 'current'),
    ],
    next_to_close: { starts_on: '2026-11-16', ends_on: '2026-11-30', closable: true },
    reopened: [],
  }
  const unscheduled: PayPeriods = {
    ...scheduled,
    schedule: { kind: null, from: null, closed_through: null },
    periods: [],
    next_to_close: null,
  }

  it('opens on the period waiting to be closed', () => {
    expect(paySpan(scheduled, null)).toMatchObject({ from: '2026-11-16', to: '2026-11-30', state: 'open' })
  })

  it('opens on the running one when nothing is waiting', () => {
    const waiting = { ...scheduled, next_to_close: { starts_on: '2026-12-01', ends_on: '2026-12-15', closable: false } }
    expect(paySpan(waiting, null).from).toBe('2026-12-01')
  })

  it('shows the period holding the date in the address', () => {
    expect(paySpan(scheduled, '2026-11-07')).toMatchObject({ from: '2026-11-01', state: 'closed', next: '2026-11-16' })
  })

  it('falls back when the address names a date no period holds', () => {
    expect(paySpan(scheduled, '2020-01-01').from).toBe('2026-11-16')
  })

  it('goes on past the edge of what was asked for, and stops where the schedule starts', () => {
    expect(paySpan(scheduled, '2026-11-01').previous).toBe('2026-10-31')
    const fromHere = { ...scheduled, schedule: { ...scheduled.schedule, from: '2026-11-01' } }
    expect(paySpan(fromHere, '2026-11-01').previous).toBeNull()
    expect(paySpan(scheduled, '2026-12-01').next).toBeNull()
  })

  it('is a calendar month until a schedule is set', () => {
    expect(paySpan(unscheduled, null)).toEqual({
      from: '2026-12-01',
      to: '2026-12-31',
      state: null,
      close: null,
      previous: '2026-11-01',
      next: null,
    })
    expect(paySpan(unscheduled, '2026-10-09')).toMatchObject({ from: '2026-10-01', next: '2026-11-01' })
  })
})

describe('startDate', () => {
  it('covers the month being worked with somebody\'s first terms', () => {
    expect(startDate(true, '2026-12-11', null)).toBe('2026-12-01')
    expect(startDate(true, '2026-12-11', '2026-11-30')).toBe('2026-12-01')
  })

  it('never starts in money already frozen', () => {
    expect(startDate(true, '2026-12-20', '2026-12-15')).toBe('2026-12-16')
  })

  it('starts a change with the next month', () => {
    expect(startDate(false, '2026-12-11', null)).toBe('2027-01-01')
  })
})

describe('entryDate', () => {
  const span = (state: PayPeriod['state'] | null) => ({ from: '2026-11-16', to: '2026-11-30', state })

  it('is in the period on the screen', () => {
    expect(entryDate(span('current'), '2026-11-20')).toBe('2026-11-20')
    expect(entryDate(span('open'), '2026-12-11')).toBe('2026-11-30')
    expect(entryDate(span('upcoming'), '2026-11-02')).toBe('2026-11-16')
    expect(entryDate(span(null), '2026-12-11')).toBe('2026-11-30')
  })

  it('is today where the period takes nothing more', () => {
    expect(entryDate(span('closed'), '2026-12-11')).toBe('2026-12-11')
  })
})

describe('periodsAround', () => {
  const days = (from: string, to: string) => (Date.parse(to) - Date.parse(from)) / 86_400_000 + 1

  it('never asks for more than the server answers', () => {
    for (const anchor of [null, '2026-12-11', '2019-05-05', '2031-01-01']) {
      const { from, to } = periodsAround('2026-12-11', anchor)
      expect(days(from, to)).toBeLessThanOrEqual(400)
      if (anchor) expect(from <= anchor && anchor <= to).toBe(true)
    }
  })
})

describe('dates', () => {
  it('moves by days over the end of a month and of a year', () => {
    expect(addDays('2026-11-30', 1)).toBe('2026-12-01')
    expect(addDays('2027-01-01', -1)).toBe('2026-12-31')
  })

  it('starts a change of pay on the first of the next month', () => {
    expect(nextMonth('2026-12-31')).toBe('2027-01-01')
    expect(nextMonth('2026-01-31')).toBe('2026-02-01')
  })
})
