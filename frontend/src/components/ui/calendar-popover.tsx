import { useId } from 'react'
import { cn } from 'dowel-ui'
import { Button } from './button'
import { Calendar, type CalendarProps } from './calendar'
import { fieldClasses } from './input'
import { Popover, PopoverPopup, PopoverTrigger } from './popover'

/*
 * CalendarPopover.
 *
 * A field that opens a month: the trigger dressed as a field, with a calendar
 * mark and the chosen value written out, and a popup holding the Calendar and,
 * for a value that can be taken back, a button under the month. DatePicker and
 * DateRangePicker are this shell around their own arithmetic - one day, or a
 * day and then another - and a product's own picker of a month, a week or a
 * date and a time is the same shell around its own.
 *
 * It exists because the two pickers carried the same shape twice, and a fix
 * to it had to land twice: in v0.40 the popup took the focus to its first
 * button before the calendar could put it on the day, and it was found and
 * fixed in one picker and then found again in the other. The rules that live
 * here are the ones a copy gets wrong:
 *
 * - **The trigger is named by its label and then by what it shows.** A label
 *   alone would be announced without the value on the button, and a name that
 *   does not hold the words on the button fails WCAG 2.5.3: someone saying
 *   what they see to voice control says words the name does not have. With an
 *   `aria-label` the trigger names itself - an element listed in its own
 *   `aria-labelledby` is read by its `aria-label`.
 * - **The popup moves the focus nowhere.** The calendar takes it to the day
 *   under the cursor itself, and a popup that focused its first control first
 *   put it on the month's paging button.
 * - **The popup is a dialog, so it is named** - for the field.
 * - **Taking the value back is under the month**, in the product's word, and
 *   only while there is a value to take back.
 */

export interface CalendarPopoverProps {
  /** Whether the month is showing. The picker holds it, because choosing a
   * value closes it and only the picker knows when a choice is complete. */
  open: boolean
  /** Told when the trigger, Escape or a press outside opens or closes it. */
  onOpenChange: (open: boolean) => void
  /** The chosen value as the trigger writes it - "14 September 2026",
   * "14 Sept – 2 Oct" - or `undefined` for the placeholder. */
  shown: string | undefined
  /** What the trigger says when nothing is chosen. The product's word. */
  placeholder: string
  /** The month inside, without its name and its focus: those are the
   * shell's, so they cannot differ between two pickers. */
  calendar: Omit<CalendarProps, 'aria-label' | 'autoFocus'>
  /** The words of the button under the month that takes the value back, and
   * what it does. Leave it out while there is nothing to take back. */
  clear?: { label: string; onClear: () => void }
  /** Stops the trigger opening the month. */
  disabled?: boolean
  /** Put on the trigger, so a `Field` label can point at it. */
  id?: string
  /** Names the trigger when there is no visible label. The trigger's name is
   * this and then the value it shows. */
  'aria-label'?: string
  /** Points the trigger at its visible label. The value it shows is added to
   * the name. */
  'aria-labelledby'?: string
  /** Points the trigger at a hint or an error message. */
  'aria-describedby'?: string
  /** Marks the trigger as holding a value that is not accepted. */
  'aria-invalid'?: boolean | 'true' | 'false'
  /** On the trigger. */
  className?: string
}

export function CalendarPopover({
  open,
  onOpenChange,
  shown,
  placeholder,
  calendar,
  clear,
  disabled = false,
  id,
  className,
  'aria-label': ariaLabel,
  'aria-labelledby': labelledBy,
  'aria-describedby': describedBy,
  'aria-invalid': invalid,
}: CalendarPopoverProps) {
  const ownId = useId()
  const triggerId = id ?? ownId
  const shownId = useId()
  const naming = labelledBy ?? (ariaLabel === undefined ? undefined : triggerId)

  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger
        disabled={disabled}
        aria-label={ariaLabel}
        id={triggerId}
        aria-labelledby={naming === undefined ? undefined : `${naming} ${shownId}`}
        aria-describedby={describedBy}
        aria-invalid={invalid}
        className={cn(
          fieldClasses,
          'flex h-control cursor-pointer items-center gap-2 text-left',
          'disabled:cursor-not-allowed',
          className,
        )}
      >
        <svg viewBox="0 0 16 16" className="size-4 shrink-0 text-faint" fill="none" aria-hidden>
          <rect x="2" y="3" width="12" height="11" rx="2" stroke="currentColor" strokeWidth="1.3" />
          <path d="M2 6.5h12M5.5 2v2M10.5 2v2" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
        </svg>
        {/* The empty face in `dim`: `faint` at this size measured 3.2:1. */}
        <span id={shownId} data-placeholder={shown === undefined ? '' : undefined} className="truncate data-[placeholder]:text-dim">
          {shown ?? placeholder}
        </span>
      </PopoverTrigger>

      <PopoverPopup
        arrow={false}
        className="w-auto p-3"
        initialFocus={false}
        aria-label={labelledBy === undefined ? (ariaLabel ?? placeholder) : undefined}
        aria-labelledby={labelledBy}
      >
        <Calendar {...calendar} autoFocus aria-label={ariaLabel ?? placeholder} />
        {clear !== undefined && (
          <div className="mt-2 flex justify-end border-t border-line pt-2">
            <Button variant="ghost" size="sm" onClick={clear.onClear}>
              {clear.label}
            </Button>
          </div>
        )}
      </PopoverPopup>
    </Popover>
  )
}
