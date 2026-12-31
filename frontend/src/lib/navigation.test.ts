import { describe, expect, it } from 'vitest'
import { destinations, home } from '@/lib/navigation'
import en from '@/i18n/locales/en.json'

/*
 * The navigation.
 *
 * What these guard is the failure that says nothing when it happens: a screen
 * reachable in one navigation and not the other. On a desktop the header's
 * tabs are there to notice; on a phone there is only the bottom bar, and a
 * destination missing from it is a screen that cannot be opened at all.
 */

const resolve = (key: string): string | undefined =>
  key.split('.').reduce<unknown>((node, part) => (node as Record<string, unknown> | undefined)?.[part], en) as
    | string
    | undefined

const employee = { managesPeople: false, keepsThePay: false }
const manager = { managesPeople: true, keepsThePay: false }
const bookkeeper = { managesPeople: false, keepsThePay: true }
/** Somebody who has every screen there is: a manager who keeps the pay too. */
const everything = { managesPeople: true, keepsThePay: true }

describe('destinations', () => {
  it('gives an employee their own screens and nothing else', () => {
    expect(destinations(employee).map((d) => d.to)).toEqual(['/day', '/calendar', '/privacy'])
  })

  it('gives a manager the team screens as well, in reading order', () => {
    expect(destinations(manager).map((d) => d.to)).toEqual(['/day', '/team', '/month', '/calendar', '/privacy'])
  })

  it('gives the pay to whoever keeps it, by the privilege and not by the role', () => {
    expect(destinations(bookkeeper).map((d) => d.to)).toEqual(['/day', '/pay', '/calendar', '/privacy'])
    expect(destinations(manager).map((d) => d.to)).not.toContain('/pay')
  })

  it('names every destination with a string the product actually has', () => {
    // A missing key renders as the key itself: `nav.myDay` in the tab bar,
    // which looks like a bug nobody filed rather than like a missing string.
    for (const destination of destinations(everything)) {
      expect(resolve(destination.label), destination.label).toBeTypeOf('string')
    }
  })

  it('keeps the labels short enough for a bar six cells wide', () => {
    // At 320px a cell of six is 53px, which holds eight characters at 11px
    // and not nine. The screen headings are longer than that on purpose -
    // "What is stored about you" - and this is what keeps one from being used
    // as a tab name again.
    for (const destination of destinations(everything)) {
      expect(resolve(destination.label)!.length, destination.label).toBeLessThanOrEqual(8)
    }
  })

  it('fits the phone bar', () => {
    // The bottom bar divides the width between the destinations. At 320px -
    // the narrowest phone this product claims to work on - six cells are 53px
    // each, which clears the 44px minimum target; seven would be 45px with no
    // room for a word, and would have to become something other than a flat bar.
    expect(destinations(everything).length).toBeLessThanOrEqual(6)
  })

  it('leads every destination somewhere different', () => {
    const routes = destinations(everything).map((d) => d.to)
    expect(new Set(routes).size).toBe(routes.length)
  })
})

describe('home', () => {
  it('opens on the person\'s own day while they have any', () => {
    for (const reader of [employee, manager, bookkeeper, everything]) expect(home({ hasDays: true, ...reader })).toBe('/day')
  })

  it('opens on what somebody with no days of their own came for', () => {
    expect(home({ hasDays: false, ...manager })).toBe('/team')
    expect(home({ hasDays: false, ...bookkeeper })).toBe('/pay')
    expect(home({ hasDays: false, ...everything })).toBe('/team')
    // A new employee whose kasl has sent nothing yet: the page that will fill.
    expect(home({ hasDays: false, ...employee })).toBe('/day')
  })
})
