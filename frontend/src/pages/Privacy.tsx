import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { api, type PrivacyManifest } from '@/lib/api'
import { dated } from '@/lib/day'
import { useSession } from '@/lib/session'
import { Panel } from '@/components/ui/panel'

/**
 * The privacy manifest, for the person it is about.
 *
 * The server generates it from the level it actually enforces (ADR 0011), so
 * this page renders what it is given rather than describing the levels itself:
 * a screen that explained the policy in its own words could disagree with the
 * server, and the employee would have no way to tell which was true.
 */
export function Privacy() {
  const { t } = useTranslation()
  const { user } = useSession()
  const [manifest, setManifest] = useState<PrivacyManifest | null>(null)
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    let cancelled = false
    api
      .privacy()
      .then((value) => {
        if (!cancelled) setManifest(value)
      })
      .catch(() => {
        if (!cancelled) setFailed(true)
      })
    return () => {
      cancelled = true
    }
  }, [])

  if (failed) return <p className="text-sm text-bad">{t('common.error')}</p>
  if (!manifest) return <p className="text-sm text-dim">{t('common.loading')}</p>

  return (
    <div className="mx-auto max-w-2xl space-y-5">
      <div>
        <h1 className="text-lg font-semibold">{t('privacy.title')}</h1>
        <p className="mt-2 text-sm text-dim">{manifest.summary}</p>
      </div>

      <Panel className="p-4 sm:p-5">
        <div className="flex items-baseline justify-between gap-4">
          <span className="text-xs font-medium text-dim">{t('privacy.level')}</span>
          <span className="rounded-[9px] bg-accent-soft px-2.5 py-1 font-mono text-xs text-accent-2">
            {t(`privacy.levels.${manifest.level}`)}
          </span>
        </div>
      </Panel>

      <Section title={t('privacy.stored')}>
        <dl className="space-y-3">
          {manifest.stored.map((item) => (
            <div key={item.what}>
              <dt className="font-mono text-xs text-accent-2">{item.what}</dt>
              <dd className="mt-0.5 text-sm text-dim">{item.detail}</dd>
            </div>
          ))}
        </dl>
      </Section>

      <Section title={t('privacy.neverCollected')}>
        <ul className="space-y-1.5">
          {manifest.never_collected.map((item) => (
            <li key={item} className="text-sm text-dim">
              {item}
            </li>
          ))}
        </ul>
      </Section>

      <Section title={t('privacy.visibleTo')}>
        <ul className="space-y-1.5">
          {manifest.visible_to.map((item) => (
            <li key={item} className="text-sm text-dim">
              {item}
            </li>
          ))}
        </ul>
      </Section>

      {/* By name, because "the people given access to pay" that every line
          about money mentions is a promise only a list keeps; and shown when
          empty too, which says that nobody can read the pay (ADR 0033). */}
      <Section title={t('privacy.payVisibleTo')}>
        {manifest.pay_visible_to.length === 0 ? (
          <p className="text-sm text-dim">{t('privacy.payVisibleToNobody')}</p>
        ) : (
          <>
            <p className="mb-2 text-xs text-faint">{t('privacy.payVisibleToHint')}</p>
            <ul className="space-y-1.5">
              {manifest.pay_visible_to.map((person) => (
                <li key={person} className="text-sm text-dim">
                  {person}
                </li>
              ))}
            </ul>
          </>
        )}
        {/* For whoever may change the list, beside the list: an administrator
            setting the pay up has no tab that leads there. */}
        {user?.may_give_finance && (
          <Link to="/pay/access" className="mt-3 inline-block text-sm text-accent-2 underline-offset-2 hover:underline">
            {t('privacy.payAccess')}
          </Link>
        )}
      </Section>

      {/* Always shown, including when empty: "nothing leaves this server" is a
          statement the employee is owed, and a section that appears only when
          something does would make its absence say nothing (ADR 0019). */}
      <Section title={t('privacy.sentElsewhere')}>
        {manifest.sent_elsewhere.length === 0 ? (
          <p className="text-sm text-dim">{t('privacy.sentNowhere')}</p>
        ) : (
          <div className="space-y-4">
            {manifest.sent_elsewhere.map((place) => (
              <div key={place.to}>
                <p className="text-sm">{place.to}</p>
                <p className="mt-0.5 text-xs text-faint">{t('privacy.about', { about: place.about })}</p>
                <ul className="mt-1.5 space-y-1">
                  {place.what.map((item) => (
                    <li key={item} className="text-sm text-dim">
                      {item}
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        )}
      </Section>

      {/* The same promise for what is read from outside rather than sent: a
          dashboard reading people's hours with somebody's token takes them
          off this server as surely as a webhook does (ADR 0025). */}
      <Section title={t('privacy.readElsewhere')}>
        {manifest.read_elsewhere.length === 0 ? (
          <p className="text-sm text-dim">{t('privacy.readNowhere')}</p>
        ) : (
          <div className="space-y-4">
            {manifest.read_elsewhere.map((reader, at) => (
              <div key={`${reader.through}-${at}`}>
                <p className="text-sm">{reader.through}</p>
                <p className="mt-0.5 text-xs text-faint">{t('privacy.readBy', { by: reader.by, about: reader.about })}</p>
                <ul className="mt-1.5 space-y-1">
                  {reader.what.map((item) => (
                    <li key={item} className="text-sm text-dim">
                      {item}
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        )}
      </Section>

      <Section title={t('privacy.retention')}>
        <p className="text-sm text-dim">{manifest.retention}</p>
      </Section>

      <Section title={t('privacy.onChange')}>
        <p className="text-sm text-dim">{manifest.on_change}</p>
        {manifest.updated_at && (
          <p className="mt-3 font-mono text-xs text-faint tabular">
            {t('privacy.updatedAt')}: {dated(manifest.updated_at)}
          </p>
        )}
      </Section>
    </div>
  )
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <Panel className="p-4 sm:p-5">
      <h2 className="text-xs font-medium tracking-wide text-dim uppercase">{title}</h2>
      <div className="mt-3">{children}</div>
    </Panel>
  )
}
