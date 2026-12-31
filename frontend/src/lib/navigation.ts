/**
 * Where a signed-in reader may go.
 *
 * One list, drawn twice: as tabs in the header from `md` up, and as the bar
 * along the bottom of a phone. Separate lists would be two places to add a
 * screen to, and forgetting the second one makes that screen unreachable on a
 * phone without anything failing - the header simply is not there to notice.
 *
 * Here rather than beside the component because it is the part worth a test:
 * who sees what, and in what order.
 */
export interface Destination {
  to: string
  /** The translation key. Short names - these are tabs, not headings: the
   * privacy screen is called "What is stored about you" and truncated to
   * "What is stored a…" in the bar along a phone. */
  label: string
  /** Named rather than imported, so this file stays free of React. */
  icon: 'day' | 'team' | 'month' | 'pay' | 'calendar' | 'privacy'
}

/**
 * The destinations, in the order both navigations show them.
 *
 * The team screens follow the role and the pay follows the finance privilege,
 * which no role implies: a bookkeeper who is an employee gets the pay and not
 * the team, an administrator usually the other way round (ADR 0034). Both are
 * left out for someone the server would refuse anyway - this is tidiness, not
 * a guard. Every one of those routes answers 403 on its own.
 */
export function destinations({ managesPeople, keepsThePay }: { managesPeople: boolean; keepsThePay: boolean }): Destination[] {
  return [
    { to: '/day', label: 'nav.myDay', icon: 'day' },
    ...(managesPeople
      ? ([
          { to: '/team', label: 'nav.team', icon: 'team' },
          { to: '/month', label: 'nav.month', icon: 'month' },
        ] as const)
      : []),
    ...(keepsThePay ? ([{ to: '/pay', label: 'nav.pay', icon: 'pay' }] as const) : []),
    // For everyone, not only the people who may change it: the calendar is
    // what a person's own norm is computed from, and an employee wondering why
    // a week asked for thirty-two hours has to be able to look (ADR 0017).
    { to: '/calendar', label: 'nav.calendar', icon: 'calendar' },
    { to: '/privacy', label: 'nav.privacy', icon: 'privacy' },
  ]
}

/**
 * The screen a person arrives at: their own day, if they have any. Somebody who
 * runs the server or keeps the books and tracks no time would be met by an
 * empty week every morning, so they get what they came for instead.
 */
export function home({ hasDays, managesPeople, keepsThePay }: { hasDays: boolean; managesPeople: boolean; keepsThePay: boolean }): string {
  if (hasDays) return '/day'
  if (managesPeople) return '/team'
  return keepsThePay ? '/pay' : '/day'
}
