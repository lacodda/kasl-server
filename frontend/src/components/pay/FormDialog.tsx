import { useId, useState, type FormEvent, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { X } from 'lucide-react'
import { ApiError } from '@/lib/api'
import { Button } from '@/components/ui/button'
import { Dialog, DialogActions, DialogBody, DialogClose, DialogDescription, DialogHeader, DialogPopup, DialogTitle } from '@/components/ui/dialog'

/**
 * One write, with what came of it: in flight, or refused and why.
 *
 * The refusal is the server's own sentence. Most of them name the thing to
 * change - "a pay period through 2026-11-30 is closed" - and a wording of this
 * page's own would be a second, vaguer one.
 */
export function useWrite() {
  const { t } = useTranslation()
  const [busy, setBusy] = useState(false)
  const [refused, setRefused] = useState<string | null>(null)

  const write = async (action: () => Promise<void>) => {
    setBusy(true)
    setRefused(null)
    try {
      await action()
    } catch (failure) {
      setRefused(failure instanceof ApiError && failure.message ? failure.message : t('common.error'))
    } finally {
      setBusy(false)
    }
  }
  return { busy, refused, write, forget: () => setRefused(null) }
}

/**
 * A dialog that asks for something and sends it: every change to the pay goes
 * through one.
 *
 * A dialog rather than a form in the page, because the page is a record being
 * read, and a change to somebody's money should be a thing a person set out to
 * do. It closes itself only by the caller, once the server has said yes: a
 * refusal leaves everything that was typed where it was.
 */
export function FormDialog({
  title,
  description,
  submit,
  danger = false,
  ready = true,
  busy,
  refused,
  size = 'md',
  start,
  onSubmit,
  onClose,
  children,
}: {
  title: ReactNode
  description?: ReactNode
  /** What the button that sends it says: the act, not "OK". */
  submit: ReactNode
  danger?: boolean
  /** Whether what was typed can be sent. */
  ready?: boolean
  busy: boolean
  refused: string | null
  size?: 'sm' | 'md' | 'lg'
  /** At the other end of the buttons' row: a way back. */
  start?: ReactNode
  onSubmit: () => void
  onClose: () => void
  children?: ReactNode
}) {
  const { t } = useTranslation()
  const form = useId()

  const send = (event: FormEvent) => {
    event.preventDefault()
    if (ready && !busy) onSubmit()
  }

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogPopup size={size}>
        <DialogHeader
          action={
            <DialogClose render={<Button variant="icon" size="icon-sm" aria-label={t('pay.close')} />}>
              <X aria-hidden />
            </DialogClose>
          }
        >
          <DialogTitle>{title}</DialogTitle>
          {description !== undefined && <DialogDescription>{description}</DialogDescription>}
        </DialogHeader>
        <DialogBody>
          <form id={form} onSubmit={send} className="flex flex-col gap-4" noValidate>
            {children}
            {refused && (
              <p role="alert" className="rounded-md bg-bad-soft px-3 py-2 text-sm text-bad">
                {refused}
              </p>
            )}
          </form>
        </DialogBody>
        <DialogActions start={start}>
          <DialogClose render={<Button />}>{t('pay.cancel')}</DialogClose>
          <Button type="submit" form={form} variant={danger ? 'danger-ghost' : 'primary'} disabled={!ready || busy}>
            {submit}
          </Button>
        </DialogActions>
      </DialogPopup>
    </Dialog>
  )
}
