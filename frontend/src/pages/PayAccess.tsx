import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'
import { ArrowLeft } from 'lucide-react'
import { api, type FinancePerson } from '@/lib/api'
import { useSession } from '@/lib/session'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Panel, SectionLabel } from '@/components/ui/panel'
import { FormDialog, useWrite } from '@/components/pay/FormDialog'

/**
 * Who can read and change everybody's pay (ADR 0033).
 *
 * For those who may change that list: the people on it - and, while nobody
 * active is, an administrator, who can then give it but still not read a single
 * amount. Who that is right now is the server's answer, `may_give_finance`,
 * and not a rule written a second time here.
 *
 * Every change is said to the whole team in a notice, and the dialog says so
 * before it is made.
 */
export function PayAccess() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const { user, refresh } = useSession()
  const holds = user?.finance === true
  const [people, setPeople] = useState<FinancePerson[] | null>(null)
  const [failed, setFailed] = useState(false)
  const [changing, setChanging] = useState<FinancePerson | null>(null)
  // Bumped after a change, to read the list it left.
  const [changes, setChanges] = useState(0)
  const { busy, refused, write, forget } = useWrite()

  useEffect(() => {
    let cancelled = false
    // The holders' own list, or the administrators' one: each is refused to
    // the other, and both say who holds it.
    const load = holds ? api.financePeople : api.users
    load()
      .then((answer) => {
        if (!cancelled) setPeople(answer)
      })
      .catch(() => {
        if (!cancelled) setFailed(true)
      })
    return () => {
      cancelled = true
    }
  }, [holds, changes])

  if (failed) return <p className="text-sm text-bad">{t('common.error')}</p>
  if (!people) return <p className="text-sm text-dim">{t('common.loading')}</p>

  const active = people.filter((person) => person.active)
  const holders = active.filter((person) => person.finance)
  const others = active.filter((person) => !person.finance)
  const close = () => {
    forget()
    setChanging(null)
  }

  const apply = (person: FinancePerson) =>
    void write(async () => {
      await api.setFinance(person.id, !person.finance)
      setChanging(null)
      if (person.id === user?.id || !holds) {
        // This person may no longer be who this screen is for: the one who
        // gave up their own access, or the administrator whose one chance to
        // give it has just been used. The list everybody may read is where
        // both can see what came of it.
        await navigate('/privacy')
        await refresh()
        return
      }
      setChanges((count) => count + 1)
    })

  return (
    <div className="mx-auto max-w-3xl space-y-5">
      <div>
        <Link to={holds ? '/pay' : '/privacy'} className="inline-flex items-center gap-1 text-xs text-dim hover:text-text">
          <ArrowLeft className="size-3" aria-hidden />
          {t(holds ? 'pay.backToTeam' : 'pay.access.backToPrivacy')}
        </Link>
        <h1 className="mt-1 text-lg font-semibold">{t('pay.access.title')}</h1>
        <p className="mt-2 text-sm text-dim">{t('pay.access.subtitle')}</p>
      </div>

      {!holds && (
        <Alert tone="info" title={t('pay.access.nobody')}>
          {t('pay.access.nobodyHint')}
        </Alert>
      )}

      {holders.length > 0 && (
        <List title={t('pay.access.holders')}>
          {holders.map((person) => (
            <Row key={person.id} person={person}>
              <Button
                size="sm"
                // The last one keeps it, or the money would be out of
                // everybody's reach; the server refuses this too.
                disabled={holders.length === 1}
                {...(holders.length === 1 ? { disabledReason: t('pay.access.last') } : {})}
                onClick={() => setChanging(person)}
              >
                {t('pay.access.withdraw')}
              </Button>
            </Row>
          ))}
        </List>
      )}

      <List title={t('pay.access.others')}>
        {others.map((person) => (
          <Row key={person.id} person={person}>
            <Button size="sm" onClick={() => setChanging(person)}>
              {t('pay.access.give')}
            </Button>
          </Row>
        ))}
      </List>

      {changing && (
        <FormDialog
          title={t(changing.finance ? 'pay.access.withdrawTitle' : 'pay.access.giveTitle', { name: changing.display_name })}
          description={t(changing.finance ? 'pay.access.withdrawDetail' : 'pay.access.giveDetail')}
          submit={t(changing.finance ? 'pay.access.withdraw' : 'pay.access.give')}
          danger={changing.finance}
          busy={busy}
          refused={refused}
          onClose={close}
          onSubmit={() => apply(changing)}
        >
          <p className="text-sm text-dim">{t('pay.access.told')}</p>
          {changing.id === user?.id && changing.finance && <p className="text-sm text-warn">{t('pay.access.yourself')}</p>}
        </FormDialog>
      )}
    </div>
  )
}

function List({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <Panel className="divide-y divide-line">
      <div className="px-4 py-3 sm:px-5">
        <SectionLabel>{title}</SectionLabel>
      </div>
      {children}
    </Panel>
  )
}

function Row({ person, children }: { person: FinancePerson; children: React.ReactNode }) {
  const { t } = useTranslation()
  return (
    <div className="flex items-center justify-between gap-3 px-4 py-2.5 sm:px-5">
      <div className="min-w-0">
        <p className="truncate text-sm font-medium">{person.display_name}</p>
        <p className="truncate text-xs text-faint">{[t(`pay.role.${person.role}`), person.department, person.email].filter(Boolean).join(' · ')}</p>
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  )
}
