import { useEffect, useMemo, useRef, useState, type ButtonHTMLAttributes, type KeyboardEvent, type ReactNode } from 'react'
import { cn, useLocale } from 'dowel-ui'
import { addDays, addMonths, parts, today, type IsoDate } from './calendar-math'

/*
 * CalendarMonths - a month of any year, in two presses.
 *
 * The years in a row, the months of one of them under it. It is what the
 * Calendar's title opens, and it stands on its own wherever the month is the
 * answer: a period to plan, a month of a report, a jump in a feed.
 *
 * It exists because a calendar that turns by its arrows is one press a month:
 * March 2024 from December 2026 was thirty-three of them.
 *
 * Three in a row, so a row is a quarter and the names are written whole. One
 * tab stop, arrows within, and only Enter chooses, as in the grid of days; the
 * arrows walk on into the next year, and PageUp and PageDown turn it.
 *
 * It asks for no words. A month is named by `Intl`, and so is each field; the
 * button that turns the years is named by the years it turns to, which says
 * more than "earlier" would.
 *
 * The value is a date, like everywhere here: the first day of the month.
 */

/** What a month holds, said by the product. */
export interface CalendarMonthsHold {
  /** Drawn under the month's name: how many entries it holds, a dot. For the
   * eye - say the same in `monthName`. Told the first day of the month. */
  renderMonth?: (month: IsoDate) => ReactNode
  /** Said after the month in its accessible name: "12 releases". */
  monthName?: (month: IsoDate) => string | undefined
}

export interface CalendarMonthsProps extends CalendarMonthsHold {
  /** The chosen month: any day of it, or `undefined` for none. */
  value?: IsoDate
  /** Told the first day of the month the reader chose, by a press or by
   * Enter. The arrows only move the cursor. */
  onValueChange?: (month: IsoDate) => void
  /** The earliest day there is, inclusive. A month with no day inside the
   * bounds cannot be chosen. */
  min?: IsoDate
  /** The latest day there is, inclusive. See `min`. */
  max?: IsoDate
  /** Writes the names. The application's language by default - see `useLocale`. */
  locale?: string
  /** Put the focus on the month under the cursor when it mounts - for one that
   * opens in a popup or in place of something. */
  autoFocus?: boolean
  className?: string
}

/** How many years stand in the row: the shown one, and two either side. */
const YEARS = 5

const focusRing = 'focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent'

export interface CalendarTurnProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Which way it turns, and so which way its chevron points. */
  to: 'back' | 'on'
}

/** The button that turns a calendar, by whatever it turns: the Calendar's
 * months, the years here. Its name is the caller's, since a chevron says only
 * which way. */
export function CalendarTurn({ to, className, ...props }: CalendarTurnProps) {
  return (
    <button
      type="button"
      className={cn(
        'flex size-7 shrink-0 items-center justify-center rounded-md text-dim transition-colors hover:bg-soft hover:text-text',
        focusRing,
        className,
      )}
      {...props}
    >
      <svg viewBox="0 0 16 16" className="size-4" aria-hidden>
        <path
          d={to === 'back' ? 'M10 3l-5 5 5 5' : 'M6 3l5 5-5 5'}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.75"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    </button>
  )
}

/** Every month of a year by its first day. */
const monthsOf = (year: IsoDate) => Array.from({ length: 12 }, (_, month) => addMonths(`${year.slice(0, 4)}-01-01`, month))

export function CalendarMonths({
  value,
  onValueChange,
  min,
  max,
  locale,
  renderMonth,
  monthName,
  autoFocus = false,
  className,
}: CalendarMonthsProps) {
  const language = useLocale(locale)
  const now = `${today().slice(0, 7)}-01`
  const chosen = value && `${value.slice(0, 7)}-01`

  /* The month the keyboard is on; the year shown is its year. */
  const [at, setAt] = useState<IsoDate>(chosen ?? now)
  /* The first year of the row. It stands still while a year in it is pressed:
   * a row that moved under the pointer would hide what was pressed. */
  const [first, setFirst] = useState(() => addMonths(at, -12 * Math.floor(YEARS / 2)))

  const write = useMemo(() => {
    const as = (options: Intl.DateTimeFormatOptions) => {
      const format = new Intl.DateTimeFormat(language, options)
      return (date: IsoDate) => format.format(new Date(parts(date).year, parts(date).month - 1, 1))
    }
    const field = new Intl.DisplayNames(language, { type: 'dateTimeField' })
    return {
      month: as({ month: 'long' }),
      year: as({ year: 'numeric' }),
      full: as({ month: 'long', year: 'numeric' }),
      field: (name: 'month' | 'year') => field.of(name),
    }
  }, [language])

  const grid = useRef<HTMLDivElement>(null)
  const refocus = useRef(autoFocus)
  useEffect(() => {
    if (!refocus.current) return
    refocus.current = false
    grid.current?.querySelector<HTMLElement>('[tabindex="0"]')?.focus()
  })

  const move = (next: IsoDate) => {
    const past = parts(next).year - parts(first).year
    if (past < 0) setFirst(addMonths(first, past * 12))
    if (past >= YEARS) setFirst(addMonths(first, (past - YEARS + 1) * 12))
    setAt(next)
  }

  const onKeyDown = (event: KeyboardEvent) => {
    const month = parts(at).month - 1
    const by = {
      ArrowLeft: -1,
      ArrowRight: 1,
      ArrowUp: -3,
      ArrowDown: 3,
      PageUp: -12,
      PageDown: 12,
      Home: -month,
      End: 11 - month,
    }[event.key]
    // Alt and an arrow is the browser's own way back.
    if (by === undefined || event.altKey || event.ctrlKey || event.metaKey) return
    event.preventDefault()
    refocus.current = true
    move(addMonths(at, by))
  }

  /** What turns the row, named by the years it turns to. */
  const turn = (by: number) => {
    const start = addMonths(first, by * 12)
    return {
      'aria-label': `${write.year(start)} – ${write.year(addMonths(start, 12 * (YEARS - 1)))}`,
      onClick: () => {
        setFirst(start)
        setAt(addMonths(at, by * 12))
      },
    }
  }

  return (
    <div className={cn('flex w-64 flex-col gap-2 select-none', className)}>
      <div role="group" aria-label={write.field('year')} className="flex items-center">
        <CalendarTurn to="back" {...turn(-YEARS)} />
        {Array.from({ length: YEARS }, (_, index) => addMonths(first, index * 12)).map((year) => (
          <button
            key={year}
            type="button"
            aria-pressed={parts(year).year === parts(at).year}
            onClick={() => setAt(`${year.slice(0, 4)}${at.slice(4)}`)}
            className={cn(
              'h-7 min-w-0 flex-1 rounded-md text-sm tabular-nums text-dim transition-colors hover:bg-soft hover:text-text',
              'aria-pressed:bg-accent-soft aria-pressed:font-medium aria-pressed:text-accent aria-pressed:forced-selected',
              focusRing,
            )}
          >
            {write.year(year)}
          </button>
        ))}
        <CalendarTurn to="on" {...turn(YEARS)} />
      </div>

      <div
        ref={grid}
        role="group"
        aria-label={write.field('month')}
        onKeyDown={onKeyDown}
        className="grid grow auto-rows-fr grid-cols-3 gap-1"
      >
        {monthsOf(at).map((month) => {
          // Not `disabled`, as with a day: the cursor walks over it.
          const shut = (max !== undefined && month > max) || (min !== undefined && addDays(addMonths(month, 1), -1) < min)
          const held = monthName?.(month)
          return (
            <button
              // By its year as well, so turning the year moves the focus to
              // another button and a reader hears which month it is on.
              key={month}
              type="button"
              data-month={month}
              tabIndex={month === at ? 0 : -1}
              // In the order it is seen, the month and then what it holds,
              // and the year after them: "February 14" is not to be found in
              // "February 2026, 14 entries" by whoever says what they see to
              // a machine that listens (WCAG 2.5.3).
              aria-label={held ? `${write.month(month)}, ${held}, ${write.year(month)}` : write.full(month)}
              aria-pressed={month === chosen}
              aria-current={month === now ? 'date' : undefined}
              aria-disabled={shut || undefined}
              onClick={() => {
                setAt(month)
                if (!shut) onValueChange?.(month)
              }}
              className={cn(
                'group/month flex min-w-0 flex-col items-center justify-center rounded-md px-1 py-1.5 text-sm text-text transition-colors',
                'aria-pressed:bg-accent aria-pressed:font-medium aria-pressed:text-on-accent aria-pressed:forced-selected',
                'not-aria-pressed:not-aria-disabled:hover:bg-soft',
                'not-aria-pressed:aria-[current=date]:font-medium not-aria-pressed:aria-[current=date]:text-accent not-aria-pressed:aria-[current=date]:forced-edge',
                'aria-disabled:cursor-not-allowed aria-disabled:opacity-40',
                focusRing,
              )}
            >
              {/* A name starts with a capital where a language writes months
                * small: on its own it is a title. */}
              <span className="block max-w-full truncate first-letter:uppercase">{write.month(month)}</span>
              {renderMonth !== undefined && (
                // Its line is there when it is empty, or the names of a year
                // would stand at two heights. A space before it: two blocks
                // side by side read as one word, "February14".
                <>
                  {' '}
                  <span className="flex h-4 items-center text-2xs font-normal tabular-nums text-dim group-aria-pressed/month:text-inherit">
                    {renderMonth(month)}
                  </span>
                </>
              )}
            </button>
          )
        })}
      </div>
    </div>
  )
}
