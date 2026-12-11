import { describe, expect, it } from 'vitest'
import type { Notification } from '@/lib/api'
import { noticeState, readThrough, screenFor, segments } from '@/lib/notifications'

const notice = (fields: Partial<Notification>): Notification => ({
  id: 1,
  kind: 'alert.raised',
  created_at: '2026-09-25T08:00:00Z',
  title: 'Your day of 2026-09-22 is still open here',
  body: 'This server has had it open for 17 h.',
  withdrawn_at: null,
  read: false,
  ...fields,
})

describe('noticeState', () => {
  it('draws what is over as over, new or not', () => {
    // The day closed: the notice stays a fact, and must not ask for attention
    // it no longer needs - the badge leaves it out for the same reason.
    expect(noticeState(notice({ id: 5, withdrawn_at: '2026-09-25T09:00:00Z' }), 0)).toBe('over')
    expect(noticeState(notice({ id: 5, withdrawn_at: '2026-09-25T09:00:00Z' }), 9)).toBe('over')
  })

  it('tells new from read by the cursor the screen was opened at', () => {
    // Not by the server's `read` flag: opening the screen marks everything
    // read a moment later, and the new ones must stay marked for this visit.
    expect(noticeState(notice({ id: 5, read: true }), 4)).toBe('new')
    expect(noticeState(notice({ id: 5, read: false }), 5)).toBe('read')
  })
})

describe('readThrough', () => {
  it('marks up to the newest notice on screen', () => {
    expect(readThrough([notice({ id: 7 }), notice({ id: 9 }), notice({ id: 8 })], 3)).toBe(9)
  })

  it('says nothing when nothing on screen is past the cursor', () => {
    // A reopened inbox must not post the same cursor on every visit.
    expect(readThrough([notice({ id: 7 })], 7)).toBeNull()
    expect(readThrough([], 0)).toBeNull()
  })
})

describe('segments', () => {
  it('draws a command in backticks as code', () => {
    expect(segments('The close did not arrive: `kasl server push --date 2026-09-22` sends it again.')).toEqual([
      { text: 'The close did not arrive: ', code: false },
      { text: 'kasl server push --date 2026-09-22', code: true },
      { text: ' sends it again.', code: false },
    ])
  })

  it('keeps a sentence without backticks whole', () => {
    expect(segments('Nothing had arrived for 13 h.')).toEqual([{ text: 'Nothing had arrived for 13 h.', code: false }])
  })

  it('leaves an unpaired backtick as text', () => {
    // Not a code block that swallows the rest of the sentence.
    expect(segments('one `two` three `four')).toEqual([
      { text: 'one ', code: false },
      { text: 'two', code: true },
      { text: ' three `four', code: false },
    ])
  })
})

describe('screenFor', () => {
  it('opens the day a report notice is about', () => {
    const approved = {
      reviewer: 'Priya Raman',
      days: [
        { date: '2026-09-28', kind: 'work' as const, worked_seconds: 28_800 },
        { date: '2026-09-29', kind: 'work' as const, worked_seconds: 27_000 },
      ],
    }
    expect(screenFor(notice({ kind: 'report.approved', approved }))?.to).toBe('/day?date=2026-09-28')
    const returned = { id: 'r', date: '2026-10-02', reviewer: 'Priya Raman', reason: 'Lunch is missing.' }
    expect(screenFor(notice({ kind: 'report.returned', returned }))?.to).toBe('/day?date=2026-10-02')
  })

  it('points an alert at the day and a privacy change at the manifest', () => {
    expect(screenFor(notice({ kind: 'alert.raised' }))).toEqual({ to: '/day', screen: 'day' })
    expect(screenFor(notice({ kind: 'privacy.changed' }))).toEqual({ to: '/privacy', screen: 'privacy' })
    expect(screenFor(notice({ kind: 'pay_access.changed' }))).toEqual({ to: '/privacy', screen: 'access' })
    expect(screenFor(notice({ kind: 'agent.issued' }))).toBeNull()
  })

  it('opens the day a notice is about', () => {
    const alert = {
      id: 'a',
      rule: 'day_not_closed' as const,
      observed_seconds: 61200,
      against_seconds: 57600,
      subject_date: '2026-09-22',
      fired_at: '2026-09-25T12:10:04Z',
    }
    expect(screenFor(notice({ kind: 'alert.raised', alert }))?.to).toBe('/day?date=2026-09-22')
    expect(
      screenFor(notice({ kind: 'note.added', note: { id: 'n', date: '2026-10-02', author: 'Priya Raman', text: 'Approved.' } }))?.to,
    ).toBe('/day?date=2026-10-02')
  })

  it('points a withdrawn note nowhere, since it is off its day', () => {
    const note = { id: 'n', date: '2026-10-02', author: 'Priya Raman' }
    expect(screenFor(notice({ kind: 'note.added', note, withdrawn_at: '2026-09-30T10:00:00Z' }))).toBeNull()
  })
})
