import { useCallback, useEffect, useState } from 'react'
import { useSearchParams } from 'react-router'
import { api, type PayPeriods } from '@/lib/api'
import { isoDate } from '@/lib/day'
import { paySpan, periodsAround, type PaySpan } from '@/lib/pay'

/**
 * Which pay period a screen shows, kept in its URL as `?from=`.
 *
 * In the URL for the reasons every other period is (see `use-period.ts`): it
 * can be linked, and it goes along from the team to one person and back. The
 * server cuts the periods, so it is asked for them: the list around the date in
 * the address, and again only when paging leaves it.
 */
export function usePaySpan(): {
  span: PaySpan | null
  periods: PayPeriods | null
  failed: boolean
  go: (date: string) => void
  reload: () => void
} {
  const [params, setParams] = useSearchParams()
  const anchor = /^\d{4}-\d{2}-\d{2}$/.test(params.get('from') ?? '') ? params.get('from') : null
  const range = periodsAround(isoDate(new Date()), anchor)
  const [loaded, setLoaded] = useState<{ range: string; answer: PayPeriods | null } | null>(null)
  // Bumped to ask again after a close, a reopening or another schedule.
  const [asked, setAsked] = useState(0)
  const key = `${range.from}:${range.to}`

  useEffect(() => {
    let cancelled = false
    api
      .payPeriods(range.from, range.to)
      .then((answer) => {
        if (!cancelled) setLoaded({ range: `${range.from}:${range.to}`, answer })
      })
      .catch(() => {
        if (!cancelled) setLoaded({ range: `${range.from}:${range.to}`, answer: null })
      })
    return () => {
      cancelled = true
    }
  }, [range.from, range.to, asked])

  const current = loaded?.range === key ? loaded : null
  // Merged rather than replaced: a screen keeps what else it has in its
  // address, the open view among them.
  const go = useCallback(
    (date: string) =>
      setParams(
        (before) => {
          const next = new URLSearchParams(before)
          next.set('from', date)
          return next
        },
        { replace: true },
      ),
    [setParams],
  )
  const reload = useCallback(() => setAsked((count) => count + 1), [])

  return {
    span: current?.answer ? paySpan(current.answer, anchor) : null,
    periods: current?.answer ?? null,
    failed: current !== null && current.answer === null,
    go,
    reload,
  }
}
