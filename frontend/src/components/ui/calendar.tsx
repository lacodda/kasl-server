import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { cn, useLocale } from 'dowel-ui'
import {
  addMonths,
  firstDayOfWeek,
  keyStep,
  monthGrid,
  parts,
  today,
  weekdayNames,
  type IsoDate,
} from './calendar-math'
import { CalendarMonths, CalendarTurn, type CalendarMonthsHold } from './calendar-months'

/*
 * Calendar - a month of days.
 *
 * The sums live next door in `calendar-math`, which has no React in it; this
 * is the grid that draws them and the keyboard that moves around it.
 *
 * One tab stop for the whole grid, arrows within - the arrangement a radio
 * group has, and the reason a calendar is usable at all: forty-two tab stops
 * is not a control. Arrows move a cursor and only Enter chooses, so a product
 * listening for a change does not receive five dates on the way to the sixth.
 *
 * The cursor is the focus itself, on the day's own button (a roving tab
 * stop, as BigCalendar has it). It used to be a ring drawn on a day while the
 * focus stayed on the grid, and nothing told a screen reader which day that
 * was: the arrows moved silently, and a picker opened from the keyboard put
 * its focus on the month-paging button instead.
 *
 * Its title is a button: the months of any year, in place of the days. In
 * place, not in a popup - a calendar already stands in one more often than
 * not, and there is nothing under it to go on looking at. The choice takes the
 * room the days had, so the popup round it does not move; Escape gives the
 * days back, and only the next one closes the popup.
 *
 * What a day holds is the product's to draw. A date for a release was picked
 * blind here: whether the 14th was free was known only to another screen, so
 * kilna drew a month of its own with the covers of what each day holds. Three
 * words of the product do that now - a ground for the day, a name for it, and
 * a foot that says about the day pointed at what a ground cannot.
 */

/** What the days and the months hold, said by the product. */
export interface CalendarHold extends CalendarMonthsHold {
  /** The ground of a day: a picture, a colour, a mark of what is on it. The
   * days grow to be told by it, and the number moves to its corner. For the
   * eye alone, so say the same in `dayName`; nothing for a day with nothing. */
  renderDay?: (date: IsoDate) => ReactNode
  /** Said after the date in the day's accessible name: "Spring sale, 2
   * more". */
  dayName?: (date: IsoDate) => string | undefined
  /** Drawn under the days, about the one under the pointer or, without a
   * pointer, under the cursor. Words, not controls: a reader is not told of
   * it, having heard `dayName`. Give it a height of its own, or the month
   * moves under the pointer that asked. */
  renderFoot?: (date: IsoDate) => ReactNode
}

export interface CalendarProps extends CalendarHold {
  /** The selected day, or `undefined` for none. */
  value?: IsoDate
  /** Called with the day the reader chose. It fires on Enter and on a click,
   * not on the arrows - those only move the cursor. */
  onValueChange?: (value: IsoDate) => void
  /** Which month is shown. Uncontrolled unless given. */
  month?: IsoDate
  /** Called with the new month when the shown month changes: the paging
   * buttons, or the cursor arrowing off the end of a month. */
  onMonthChange?: (month: IsoDate) => void
  /** Bounds, inclusive. A day outside them cannot be chosen. */
  min?: IsoDate
  /** The latest day that can be chosen, inclusive. See `min`. */
  max?: IsoDate
  /** For a range: the other end, so the days between can be shaded. */
  rangeEnd?: IsoDate
  /** Formats the names. The application's language by default - see `useLocale`. */
  locale?: string
  /** What the grid is called, for a screen reader. */
  'aria-label'?: string
  /** Put the focus on the day under the cursor when it mounts - for a
   * calendar that opens in a popup, where choosing a day is what the reader
   * came for. Left to the popup, the focus went to the first thing in it: the
   * month-paging button, two Tabs away from the days. */
  autoFocus?: boolean
  /** Names the buttons that page the months. Required: they are icons, and an
   * icon with no name is a button that announces nothing. */
  previousMonthLabel: string
  /** Names the button that pages to the next month. Required, for the same
   * reason as `previousMonthLabel`. */
  nextMonthLabel: string
  className?: string
}

export function Calendar({
  value,
  onValueChange,
  month,
  onMonthChange,
  min,
  max,
  rangeEnd,
  locale,
  previousMonthLabel,
  nextMonthLabel,
  className,
  'aria-label': ariaLabel,
  autoFocus = false,
  renderDay,
  dayName,
  renderFoot,
  ...months
}: CalendarProps) {
  const [ownMonth, setOwnMonth] = useState<IsoDate>(() => value ?? today())
  const shown = month ?? ownMonth

  /* Which day the keyboard is on. It is not the selection: arrowing around a
   * calendar moves a cursor, and only Enter chooses - otherwise every arrow
   * key would fire `onValueChange` and a product listening for it would save
   * five dates on the way to the sixth. */
  const [focused, setFocused] = useState<IsoDate>(() => value ?? today())

  const language = useLocale(locale)
  const weeks = useMemo(() => monthGrid(shown, language), [shown, language])
  const start = firstDayOfWeek(language)
  const names = useMemo(() => weekdayNames(language, start), [language, start])
  const heading = useMemo(
    () => new Intl.DateTimeFormat(language, { month: 'long', year: 'numeric' }).format(
      new Date(parts(shown).year, parts(shown).month - 1, 1),
    ),
    [shown, language],
  )
  const dayNumber = useMemo(() => new Intl.DateTimeFormat(language, { day: 'numeric' }), [language])
  const fullDate = useMemo(
    () => new Intl.DateTimeFormat(language, { dateStyle: 'long' }),
    [language],
  )

  const outOfBounds = (date: IsoDate) =>
    (min !== undefined && date < min) || (max !== undefined && date > max)

  /* The day that takes the Tab: the cursor while it is on the grid, the
   * chosen day when the month buttons paged the cursor away, and the first of
   * the month when neither is shown - a grid with no tab stop cannot be
   * entered at all. */
  const days = useMemo(() => weeks.flat(), [weeks])
  const cursor = days.includes(focused)
    ? focused
    : value !== undefined && days.includes(value)
      ? value
      : days.find((date) => parts(date).month === parts(shown).month)!

  const grid = useRef<HTMLDivElement>(null)
  const refocus = useRef(autoFocus)
  useEffect(() => {
    if (!refocus.current) return
    refocus.current = false
    grid.current?.querySelector<HTMLElement>(`[data-day="${cursor}"]`)?.focus()
  })

  /* The months stand in place of the days while one is chosen. */
  const [choosing, setChoosing] = useState(false)
  const title = useRef<HTMLButtonElement>(null)
  /* The day under the pointer, which the foot is about while there is one. */
  const [pointed, setPointed] = useState<IsoDate>()

  const goToMonth = (next: IsoDate) => {
    if (month === undefined) setOwnMonth(next)
    onMonthChange?.(next)
  }

  const moveFocus = (next: IsoDate) => {
    setFocused(next)
    refocus.current = true
    // Paging follows the cursor: arrowing off the end of a month shows the
    // next one rather than moving to a day nobody can see.
    if (parts(next).month !== parts(shown).month || parts(next).year !== parts(shown).year) {
      goToMonth(next)
    }
  }

  // Enter and Space are the focused day's own: a button clicks on both.
  const onKeyDown = (event: KeyboardEvent) => {
    const next = keyStep(event.key, cursor, start)
    // Alt and an arrow is the browser's own way back.
    if (next === undefined || event.altKey || event.ctrlKey || event.metaKey) return
    event.preventDefault()
    setPointed(undefined)
    moveFocus(next)
  }

  const onEscape = (event: KeyboardEvent) => {
    if (!choosing || event.key !== 'Escape') return
    // One step back, not two: the popup round the calendar listens too.
    event.stopPropagation()
    setChoosing(false)
    title.current?.focus()
  }

  const now = today()

  return (
    <div onKeyDown={onEscape} className={cn('w-64 select-none', renderDay && 'w-84', className)}>
      <div className="mb-2 flex items-center justify-between gap-1">
        <CalendarTurn
          to="back"
          aria-label={previousMonthLabel}
          onClick={() => goToMonth(addMonths(shown, -1))}
          className={cn(choosing && 'invisible')}
        />

        <button
          ref={title}
          type="button"
          aria-expanded={choosing}
          onClick={() => setChoosing(!choosing)}
          className={cn(
            'group/title flex h-7 min-w-0 items-center gap-1 rounded-md px-2 text-sm font-medium text-text',
            'transition-colors hover:bg-soft',
            'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
          )}
        >
          {/* The month is announced when it changes, so paging with the arrows
            * says where you have arrived rather than moving silently. */}
          <span aria-live="polite" className="truncate first-letter:uppercase">
            {heading}
          </span>
          <svg viewBox="0 0 16 16" className="size-3 shrink-0 text-faint group-aria-expanded/title:rotate-180" aria-hidden>
            <path d="M3 6l5 5 5-5" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>

        <CalendarTurn
          to="on"
          aria-label={nextMonthLabel}
          onClick={() => goToMonth(addMonths(shown, 1))}
          className={cn(choosing && 'invisible')}
        />
      </div>

      <div className="relative">
        {/* Kept while the months stand over it: it holds the room for them. */}
        <div aria-hidden={choosing || undefined} className={cn(choosing && 'invisible')}>
          {/* One tab stop for the whole grid - the cursor's day - and the
            * arrows move within it. */}
          <div ref={grid} role="grid" aria-label={ariaLabel} onKeyDown={onKeyDown} onPointerLeave={() => setPointed(undefined)}>
            <div role="row" className="mb-1 grid grid-cols-7">
              {names.map((name) => (
                <div
                  key={name}
                  role="columnheader"
                  aria-label={name}
                  className="caption py-1 text-center"
                >
                  {name}
                </div>
              ))}
            </div>

            {weeks.map((week) => (
              <div role="row" key={week[0]} className="grid grid-cols-7">
                {week.map((date) => {
                  const outside = parts(date).month !== parts(shown).month
                  const disabled = outOfBounds(date)
                  const selected =
                    value !== undefined &&
                    (rangeEnd === undefined
                      ? date === value
                      : date === value || date === rangeEnd)
                  const inRange =
                    value !== undefined && rangeEnd !== undefined && date > value && date < rangeEnd
                  const ground = renderDay?.(date) ?? undefined
                  const moment = new Date(parts(date).year, parts(date).month - 1, parts(date).day)

                  return (
                    <div
                      role="gridcell"
                      key={date}
                      aria-selected={selected || undefined}
                      onPointerEnter={renderFoot && (() => setPointed(date))}
                      className={cn(renderDay && 'p-px')}
                    >
                      <button
                        type="button"
                        data-day={date}
                        // A tab stop only under the cursor. Announced with its
                        // full date, because "14" on its own is not a date.
                        tabIndex={date === cursor ? 0 : -1}
                        // Not `disabled`: a disabled button cannot take the focus,
                        // and the cursor walks over days out of bounds on its way
                        // to the ones inside them.
                        aria-disabled={disabled || undefined}
                        aria-label={[fullDate.format(moment), dayName?.(date)].filter(Boolean).join(', ')}
                        aria-current={date === now ? 'date' : undefined}
                        // The day's state, said once on the element: the styles
                        // below read it, and so can a product's own or a test.
                        data-outside={outside || undefined}
                        data-selected={selected || undefined}
                        data-in-range={inRange || undefined}
                        data-held={ground !== undefined || undefined}
                        onClick={() => {
                          setFocused(date)
                          if (!disabled) onValueChange?.(date)
                        }}
                        className={cn(
                          'group/day relative flex h-8 w-full items-center justify-center rounded-md text-sm tabular-nums',
                          renderDay && 'h-11',
                          'transition-colors',
                          'text-text data-[outside]:text-faint',
                          'data-[in-range]:bg-accent-soft data-[in-range]:forced-edge',
                          'data-[selected]:bg-accent data-[selected]:font-medium data-[selected]:text-on-accent data-[selected]:forced-selected',
                          'not-data-[selected]:not-aria-disabled:hover:bg-soft',
                          'not-data-[selected]:aria-[current=date]:font-medium not-data-[selected]:aria-[current=date]:text-accent',
                          // Today in a contrast theme: a weight alone is not a mark.
                          'not-data-[selected]:aria-[current=date]:forced-edge',
                          'focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent',
                          'aria-disabled:cursor-not-allowed aria-disabled:opacity-40',
                        )}
                      >
                        {ground !== undefined && (
                          // A chosen day keeps its fill as a frame round the
                          // ground, with a line of the surface between them: the
                          // ground may be of the accent itself, and the frame
                          // would be nowhere. A day inside a range has a frame
                          // too. The ground's colours are what it says, in a
                          // contrast theme as well.
                          <span
                            aria-hidden
                            className="absolute inset-0 overflow-hidden rounded-md forced-datum group-data-[selected]/day:inset-1 group-data-[selected]/day:rounded-xs group-data-[selected]/day:ring-2 group-data-[selected]/day:ring-raise group-data-[in-range]/day:inset-0.5 group-data-[in-range]/day:rounded-sm"
                          >
                            {ground}
                          </span>
                        )}
                        {/* Over a ground the number stands on a chip of its own:
                          * what is under it is the product's, and may be any colour. */}
                        <span
                          className={cn(
                            'group-data-[held]/day:absolute group-data-[held]/day:top-1 group-data-[held]/day:left-1 group-data-[held]/day:rounded-xs',
                            'group-data-[held]/day:bg-raise group-data-[held]/day:px-1 group-data-[held]/day:text-2xs',
                            'group-data-[selected]/day:bg-accent',
                          )}
                        >
                          {dayNumber.format(moment)}
                        </span>
                      </button>
                    </div>
                  )
                })}
              </div>
            ))}
          </div>

          {renderFoot && (
            <div aria-hidden className="mt-2 border-t border-line pt-2 text-xs text-dim">
              {renderFoot(pointed ?? cursor)}
            </div>
          )}
        </div>

        {choosing && (
          <CalendarMonths
            {...months}
            value={shown}
            min={min}
            max={max}
            locale={language}
            autoFocus
            className="absolute inset-0 w-auto"
            onValueChange={(chosen) => {
              setChoosing(false)
              // On the chosen day when it is in that month, or its first.
              moveFocus(value?.slice(0, 7) === chosen.slice(0, 7) ? value : chosen)
            }}
          />
        )}
      </div>
    </div>
  )
}
