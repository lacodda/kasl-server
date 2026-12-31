/**
 * The API client.
 *
 * These types mirror the server's response shapes. Nothing enforces that they
 * agree - the server is the contract, and a change there means a change here.
 *
 * Authentication is the session cookie from ADR 0007: the browser holds it, no
 * token is stored in JavaScript, and every request just carries it.
 */

export type UserRole = 'admin' | 'manager' | 'employee'

/** What `GET /auth/me` answers: the server's `Identity`. */
export interface Identity {
  id: string
  email: string
  display_name: string
  role: UserRole
  /**
   * Whether they hold the finance privilege: everybody's pay, beside whatever
   * the role gives. No role implies it, the administrator's included
   * (ADR 0033).
   */
  finance: boolean
  /**
   * Whether they may give and withdraw that privilege right now. Holders may;
   * an administrator only while nobody active holds it. Computed by the rule
   * the route enforces, so the screen never restates it (ADR 0034).
   */
  may_give_finance: boolean
  /** Whether days are kept of them, or a machine could send one. */
  has_days: boolean
}

export type PrivacyLevel = 'full' | 'moderate' | 'coarse'

export interface StoredItem {
  what: string
  detail: string
}

export interface PrivacyManifest {
  level: PrivacyLevel
  summary: string
  stored: StoredItem[]
  never_collected: string[]
  visible_to: string[]
  /**
   * Who can read everybody's pay, by name: the holders of the finance
   * privilege (ADR 0033). Empty rather than absent when nobody holds it.
   */
  pay_visible_to: string[]
  retention: string
  on_change: string
  updated_at: string | null
  /**
   * What leaves the server about people, and where to. Empty rather than
   * absent when nothing does - an empty list is a promise.
   */
  sent_elsewhere: SentElsewhere[]
  /**
   * The dashboard tools reading people's hours from here with somebody's read
   * token (ADR 0025). Empty rather than absent when none does.
   */
  read_elsewhere: ReadElsewhere[]
}

/** One dashboard tool that reads people's hours. Never the token. */
export interface ReadElsewhere {
  /** What its owner named it: "Grafana". */
  through: string
  /** "Priya Raman, a manager" */
  by: string
  /** "everyone", or "people in Design" */
  about: string
  what: string[]
}

/** One place the server sends messages about people. Never an address. */
export interface SentElsewhere {
  /** "a Slack channel (team)" */
  to: string
  /** "everyone", or "people in Design" */
  about: string
  what: string[]
}

export interface Pause {
  id: string
  started_at: string
  ended_at: string | null
  duration_seconds: number | null
  /** A break the employee entered by hand, as opposed to detected idleness. */
  manual: boolean
  reason: string | null
}

export interface Task {
  id: string
  name: string
  comment: string | null
  completeness: number
  recorded_at: string
}

/**
 * What kind of day this was, as the employee's agent reported it.
 *
 * A day the agent said nothing about is `work` - every kasl shipped before the
 * field exists says so by saying nothing (ADR 0017).
 */
export type WorkdayKind = 'work' | 'vacation' | 'sick' | 'day_off'

export interface Day {
  date: string
  kind: WorkdayKind
  started_at: string
  ended_at: string | null
  /** `null` while the day is still open - an unfinished day has no total. */
  worked_seconds: number | null
  paused_count: number
  paused_seconds: number
  pauses: Pause[]
  tasks: Task[]
  /**
   * What this date was meant to be worked, in seconds. Zero on a weekend, a
   * holiday, and a day the employee was away.
   */
  norm_seconds: number
  /** The day's newest report, absent until the person reports it (ADR 0022). */
  report: Report | null
}

/**
 * Where a day's report stands. Derived by the server on every read from the
 * report's figures and the day as it is now - never stored, so `changed` is
 * nobody's verdict: the day simply no longer comes to what was reported.
 */
export type ReportStatus = 'submitted' | 'approved' | 'returned' | 'changed'

/** The person saying a day is finished, at the figures it came to. Never edited. */
export interface Report {
  id: string
  user_id: string
  date: string
  status: ReportStatus
  submitted_at: string
  /** The figures as reported, which the day may since have moved away from. */
  kind: WorkdayKind
  started_at: string
  ended_at: string
  worked_seconds: number
  reviewed_at: string | null
  reviewer_id: string | null
  reviewer: string | null
  /** Why it was returned. Only on a returned report. */
  reason: string | null
}

/** A report waiting for an answer, with whose it is. */
export interface WaitingReport extends Report {
  display_name: string
  department: string | null
}

export interface ReportQueue {
  /** Off, nothing is asked - which a screen says differently from "all answered". */
  day_approval: boolean
  /** Oldest day first. */
  reports: WaitingReport[]
  /** How many wait in all; `reports` is the first page of them. */
  waiting: number
}

export interface ApprovalOutcome {
  approved: Report[]
  /** The ones that could not be approved, each with the server's reason. */
  refused: { id: string; error: string }[]
}

/** What a privacy level withholds, in the server's own vocabulary. */
export type NotStored = 'pauses' | 'tasks' | 'free_text'

/**
 * What a range asked of a person.
 *
 * A pair rather than a percentage: the server answers the two numbers a person
 * reads, and the screen divides them if it wants to (ADR 0017).
 */
export interface Progress {
  norm_seconds: number
  /**
   * The part of the norm that has come due: the dates before today, and today
   * once its day is closed. The whole norm once the range is over; what a
   * range still running is measured against (ADR 0023).
   */
  due_seconds: number
  /** The installation's full day, in hours. */
  standard_hours: number
  /**
   * This person's share of it as of the range's last date that has come - or
   * the last share they had, once they have left: `0.5` is half time. The
   * norm itself was computed date by date.
   */
  work_rate: number
}

export interface DaysResponse {
  from: string
  to: string
  days: Day[]
  progress: Progress
  /** Seconds worked across the range - what the norm is measured against. */
  worked_seconds: number
  privacy_level: PrivacyLevel
  /**
   * Kinds of detail this installation does not keep. The screen must say so
   * where it would otherwise render an empty section: "no pauses stored" and
   * "you took no breaks" look identical, and only one of them is true.
   */
  not_stored: NotStored[]
  /**
   * What a manager wrote on dates in the range, oldest first (ADR 0021).
   * Beside the days rather than inside them: a note on leave approved ahead
   * of time is on a date with no day to carry it.
   */
  notes: Note[]
  /** Whether this installation approves days - what makes a report a question. */
  day_approval: boolean
}

/** A manager's word on one of a person's days. Written once, never edited. */
export interface Note {
  id: string
  /** The person's local date it is written on. */
  date: string
  text: string
  /** Who wrote it - what decides who may withdraw it. Null once that account is gone. */
  author_id: string | null
  author: string | null
  created_at: string
}

/** One person's period, as the manager's dashboard lists them. */
export interface Member {
  id: string
  display_name: string
  email: string
  department: string | null
  /**
   * Whether the account is still in use. Somebody deactivated since appears
   * only in a range they have days in - their hours belong to that period
   * (ADR 0023).
   */
  active: boolean
  /** Days worked in the range. Days away are counted separately below. */
  days_recorded: number
  worked_seconds: number
  paused_seconds: number
  last_day: string | null
  /** A day is open right now on this person's calendar. */
  day_open: boolean
  /**
   * When one of their agents last delivered anything - the honest half of
   * "who is working now". The server knows when it last heard from a machine,
   * not whether someone is sitting at it.
   */
  last_seen_at: string | null
  /** Live agent tokens. Zero explains a silent row without guessing. */
  agents: number
  /**
   * This person's share of a full day, as of the range's last date that has
   * come. Carried so a row at half the team's hours reads as half time rather
   * than as half-hearted.
   */
  work_rate: number
  /** What the range asked of them, with days away taken out. */
  norm_seconds: number
  /** The part of it that has come due - see `Progress.due_seconds`. */
  due_seconds: number
  /** Days in the range they were on leave or ill. */
  days_away: number
}

export interface TeamResponse {
  from: string
  to: string
  members: Member[]
  privacy_level: PrivacyLevel
  not_stored: NotStored[]
  /** The installation's full day, in hours: one figure for the whole table. */
  standard_hours: number
}

/** What makes a date unlike the weekday it falls on. */
/** Where a version of a history stands today, as the server reads it. */
export type Standing = 'current' | 'upcoming' | 'ended' | 'superseded'

/** One version of a person's employment (ADR 0030). */
export interface EmploymentVersion {
  id: number
  /** `null`: from the start, before every dated version. */
  effective_from: string | null
  status: 'employed' | 'not_employed'
  /** Absent when the person is not employed. */
  work_rate: number | null
  note: string | null
  state: Standing
  recorded_at: string
  /** `null` where the server wrote the version itself. */
  recorded_by: { id: string; name: string } | null
}

/** A person's employment, latest start first. */
export interface EmploymentHistory {
  user_id: string
  as_of: string
  employed: boolean
  work_rate: number
  versions: EmploymentVersion[]
}

/** A version to record: a share from a date, or that the person is not employed from it. */
export type NewEmploymentVersion =
  | { effective_from: string | null; work_rate: number; note?: string }
  | { effective_from: string | null; employed: false; note?: string }

export type CalendarDayKind = 'holiday' | 'short_day' | 'working_weekend'

export interface CalendarDay {
  date: string
  kind: CalendarDayKind
  /** What the day is called. The date and the kind are the calendar. */
  note: string | null
}

export interface CalendarYear {
  year: number
  /** Only the exceptions, ascending. An empty year is a real answer. */
  days: CalendarDay[]
  standard_hours: number
}

/**
 * What the server concludes about a person right now.
 *
 * The first three are what an agent claimed. `offline` and `unknown` are not
 * claims - they are what silence means, and the two are kept apart on purpose:
 * an agent that stopped sending is a different fact from one that never sent
 * anything, and only the first says something about the person.
 */
export type LiveStatus = 'working' | 'paused' | 'idle' | 'offline' | 'unknown'

export interface LiveMember {
  user_id: string
  status: LiveStatus
  /** Seconds since the pulse arrived; null when none ever has. */
  since_received: number | null
}

export interface LiveTeamResponse {
  members: LiveMember[]
  /** How often to ask again. The server owns the cadence, not this client. */
  poll_seconds: number
  stale_after_seconds: number
}

/**
 * What a date was for one person (ADR 0024).
 *
 * Decided by the server, not here: which dates were owed and which have come
 * due is the norm's rule, and a second copy of it in the browser is a second
 * chance to disagree with the file a manager downloads.
 */
export type CellState =
  /** A finished day of work, with hours behind it. */
  | 'worked'
  /** A day of work still running: no total yet. */
  | 'open'
  /** Leave, illness or a day off - `kind` says which. Owes nothing. */
  | 'away'
  /** Owed, come due, and nothing recorded. Never a zero. */
  | 'unrecorded'
  /** Owed, and not come due yet. */
  | 'ahead'
  /** Owed nothing and nothing recorded: a weekend, a holiday. */
  | 'free'

/** Whether a day was reported before the person's next working day began. */
export type Filed = 'on_time' | 'late' | 'missing' | 'pending'

/** One date of one person's month. */
export interface TimesheetCell {
  date: string
  state: CellState
  /** What the agent recorded; `null` where nothing was. */
  kind: WorkdayKind | null
  /** `null` for an open day and for a date with nothing on it. */
  worked_seconds: number | null
  /** What the date asked of this person. A row's cells add up to its norm. */
  norm_seconds: number
  /** Only where a report is asked for. */
  filed: Filed | null
  /** Where the day's newest report stands, when it has one. */
  report: ReportStatus | null
}

/** One date of the month as the calendar has it. */
export interface TimesheetColumn {
  date: string
  /** What the date is worth at a full day: the plan. */
  hours: number
  calendar: CalendarDayKind | null
  note: string | null
  weekend: boolean
}

/** A row's dates counted by what they were. */
export interface TimesheetCounts {
  vacation: number
  sick: number
  day_off: number
  unrecorded: number
  on_time: number
  late: number
  missing: number
  pending: number
  approved: number
}

/** One person's month: the team table's row, and a cell for every date. */
export interface TimesheetRow extends Member {
  days: TimesheetCell[]
  counts: TimesheetCounts
}

export interface TimesheetResponse {
  month: string
  from: string
  to: string
  /** The server's date, which "come due" is measured by. */
  today: string
  standard_hours: number
  /** Whether an unanswered report waits for a manager, or for nobody. */
  day_approval: boolean
  dates: TimesheetColumn[]
  rows: TimesheetRow[]
}

/**
 * What the server noticed about one person.
 *
 * Always about that person against their own history - never against a
 * colleague and never against a norm, which this server does not have.
 */
export type SignalKind = 'declining' | 'no_data' | 'unusual_week'

export interface Signal {
  user_id: string
  display_name: string
  department: string | null
  kind: SignalKind
  /** Weeks the slide has been running. `declining` only. */
  weeks: number | null
  /** Where the slide started, in seconds of a week. `declining` only. */
  from_seconds: number | null
  /** Where it stands now. `declining` and `unusual_week`. */
  to_seconds: number | null
  /** The person's own median week - what `unusual_week` is unusual against. */
  median_seconds: number | null
  /** Days since the last recorded day. `no_data` only. */
  days_quiet: number | null
}

export interface SignalsResponse {
  from: string
  to: string
  signals: Signal[]
  /**
   * People examined. "Nothing found among twelve" and "nothing found because
   * nobody was looked at" are different answers, and a screen that cannot tell
   * them apart shows the reassuring one.
   */
  people: number
}

/** Which rule the server noticed something with. */
export type AlertRule = 'no_agent_data' | 'overwork' | 'day_not_closed'

/** Where an alert stands. */
export type AlertState = 'open' | 'acknowledged' | 'resolved'

/**
 * One thing the server noticed, at a moment, about one person.
 *
 * Unlike a `Signal`, this is a stored record rather than something computed
 * when the page asked: it knows when the condition began and what somebody
 * decided about it, and neither of those is derivable from a workday.
 */
export interface Alert {
  id: string
  user_id: string
  display_name: string
  department: string | null
  rule: AlertRule
  state: AlertState
  fired_at: string
  resolved_at: string | null
  acknowledged_at: string | null
  /** Who answered it, by name. Null on one the server resolved by itself. */
  acknowledged_by: string | null
  /** What was measured, in seconds: silence, hours worked, time open. */
  observed_seconds: number
  /** What it was measured against: the threshold, or the norm behind it. */
  against_seconds: number | null
  /** The date it is about, for the rules that are about a day. */
  subject_date: string | null
}

/** What an installation is willing to be interrupted about. */
export interface AlertThresholds {
  alert_silence_hours: number
  /** A share of the person's own norm, as a decimal string from the server. */
  alert_overwork_factor: string
  alert_open_day_hours: number
}

export interface AlertsResponse {
  alerts: Alert[]
  /** How many are open - the badge, which is not `alerts.length`. */
  open: number
  /**
   * People the sweep watches. "Nothing open among twelve" and "nothing open
   * because nobody is watched" are different answers, and a screen that cannot
   * tell them apart shows the reassuring one.
   */
  people: number
  thresholds: AlertThresholds
}

export type WebhookEvent = 'alert.raised' | 'alert.acknowledged' | 'alert.resolved' | 'day.closed' | 'test'
export type WebhookKind = 'slack' | 'mattermost' | 'telegram' | 'json'

/** One destination, as `GET /webhooks` shows it: by label, never by address. */
export interface WebhookDestination {
  name: string
  kind: WebhookKind
  /** The host of a hook or the chat of a bot - enough to tell two apart. */
  target: string
  events: WebhookEvent[]
  department: string | null
  /** False for a department nobody has: a destination that hears nothing. */
  department_exists: boolean | null
  pending: number
  delivered: number
  abandoned: number
  last_delivered_at: string | null
  last_error: string | null
  last_error_at: string | null
}

/** One event for one destination, and how it went. */
export interface WebhookDelivery {
  id: string
  event_id: string
  destination: string
  event: WebhookEvent
  person: string | null
  created_at: string
  attempts: number
  next_attempt_at: string
  delivered_at: string | null
  abandoned_at: string | null
  last_status: number | null
  last_error: string | null
}

export interface WebhooksOverview {
  destinations: WebhookDestination[]
  /** The last fifty, newest first. */
  recent: WebhookDelivery[]
  /** Whether messages link back - whether `KASL_PUBLIC_URL` is set. */
  links: boolean
}

/** What a notice is about - the server's `notification_kind`. */
export type NotificationKind =
  | 'alert.raised'
  | 'agent.issued'
  | 'agent.revoked'
  | 'privacy.changed'
  | 'note.added'
  | 'report.approved'
  | 'report.returned'
  | 'pay_access.changed'
  | 'pay_terms.recorded'

/**
 * One thing the server told the signed-in person (ADR 0020).
 *
 * The sentence is the server's: kasl shows the same words in a toast, and a
 * second renderer here would be a second text that could disagree with it.
 * The facts travel beside it for whatever wants to act on them.
 */
export interface Notification {
  /** The order it was said in, and what reading moves the cursor to. */
  id: number
  kind: NotificationKind
  created_at: string
  title: string
  /** May carry a command in backticks, which the inbox shows as code. */
  body: string
  /** When what it said stopped being true - the alert resolved, the note withdrawn. Kept, shown as over. */
  withdrawn_at: string | null
  read: boolean
  link?: string
  alert?: {
    id: string
    rule: AlertRule
    observed_seconds: number
    against_seconds: number | null
    subject_date: string | null
    fired_at: string
  }
  agent?: { id: string; name: string }
  privacy?: { from: PrivacyLevel; to: PrivacyLevel }
  /** `text` is absent once the note is withdrawn. */
  note?: { id: string; date: string; author: string; text?: string }
  /** One notice per approval, naming every day it covered at the figures approved. */
  approved?: { reviewer: string; days: { date: string; kind: WorkdayKind; worked_seconds: number }[] }
  returned?: { id: string; date: string; reviewer: string; reason?: string }
  /** Who can read everybody's pay after the change, by name (ADR 0034). */
  pay_access?: { id: string; name: string; change: 'granted' | 'withdrawn'; holders: string[]; yours: boolean }
  /** The version by its date, never by what it pays: a notice is also a toast. */
  pay_terms?: { version: number; effective_from: string; upcoming: boolean; corrects: boolean; recorded_by: string }
}

export interface Inbox {
  /** Newest first. */
  notifications: Notification[]
  /** Unread and still true - the badge. What is over asks for no attention. */
  unread: number
  read_through: number
}

/** One week on the trend chart. */
export interface TrendWeek {
  week_start: string
  worked_seconds: number
  /** Zero says the silence is real rather than a week of very short days. */
  days_recorded: number
  /**
   * Of those, days of leave, illness or time off. A week with any is left out
   * of the signals' comparisons; the chart still draws it.
   */
  days_away: number
}

export interface TrendResponse {
  user_id: string
  /** Every complete week in the window, empty ones included. */
  weeks: TrendWeek[]
  median_seconds: number | null
  signals: Signal[]
}

/** A request the server refused, carrying the status so a caller can branch. */
/*
 * The pay (ADRs 0027-0034).
 *
 * Every figure of money, and every multiplier and quantity, is a decimal
 * string: a JSON number is a float here, and money is not. The screens format
 * these strings and never do arithmetic on them - every sum a screen shows is
 * a sum the server answered.
 */

/** How somebody is paid: per hour worked, per day worked, or a salary. */
export type PayBasis = 'hourly' | 'daily' | 'monthly'

/** The second step of a ladder: `after` hours past the first. */
export interface OvertimeStep {
  after: string
  multiplier: string
}

/** From how many hours overtime is paid, and at what. `after` is hours, or `norm`. */
export interface OvertimeLadder extends OvertimeStep {
  then: OvertimeStep | null
}

export interface Overtime {
  daily: OvertimeLadder | null
  weekly: OvertimeLadder | null
  /** The multiplier of an hour on a date the calendar asks nothing of. */
  rest_days: string | null
}

/** Who recorded something. */
export interface Recorder {
  id: string
  name: string
}

/** One version of somebody's pay terms. */
export interface PayVersion {
  id: number
  effective_from: string
  basis: PayBasis
  rate: string
  currency: string
  note: string | null
  overtime: Overtime
  state: Standing
  recorded_at: string
  recorded_by: Recorder
}

/** Latest start first; a person with no terms has none. */
export interface PayHistory {
  user_id: string
  as_of: string
  versions: PayVersion[]
}

export interface NewPayVersion {
  effective_from: string
  basis: PayBasis
  rate: string
  currency: string
  note?: string
  overtime: Overtime
}

/** What a range came to in one currency. Amounts in two are never added. */
export interface PayTotal {
  currency: string
  /** Everything, the layers below included. */
  amount: string
  /** Ordinary time: hours, days or a salary. */
  basis_amount: string
  /** Time past a threshold, on top. */
  overtime_amount: string
  piece_amount: string
  bonus_amount: string
  deduction_amount: string
  worked_seconds: number
  overtime_seconds: number
}

/** What is in the range and earned nothing, and why. */
export interface NotAccrued {
  /** Hours worked on dates no terms cover. */
  no_terms_seconds: number
  /** Days their agent has not finished. */
  open_days: number
  /** Pieces dated before any rate of their kind. */
  no_rate_pieces: number
}

/** Somebody as the keeper of the pay sees them: nothing of their days. */
export interface FinancePerson {
  id: string
  email: string
  display_name: string
  role: UserRole
  active: boolean
  finance: boolean
  department: string | null
}

export interface PersonPay extends FinancePerson {
  /** In force today; `null` when nothing is. */
  terms: PayVersion | null
  /** The version that takes over next, when one is recorded already. */
  next_terms: PayVersion | null
  totals: PayTotal[]
  not_accrued: NotAccrued
}

export interface PayOverview {
  from: string
  to: string
  as_of: string
  totals: PayTotal[]
  people: PersonPay[]
}

/** One change of terms, for however many people. */
export type TermsChange =
  | { percent: string }
  | { amount: { add: string; currency: string; basis: PayBasis } }
  | { terms: { basis: PayBasis; rate: string; currency: string; overtime: Overtime } }

/** Why a change does not fit somebody - the server's `Misfit`. */
export type Misfit = 'no_terms' | 'already_changed' | 'other_terms' | 'unchanged' | 'out_of_range' | 'retired_currency'

export interface TermsOffer {
  basis: PayBasis
  rate: string
  currency: string
  overtime: Overtime
}

export interface TermsOutcomeRow {
  user_id: string
  name: string
  email: string
  before: TermsOffer | null
  after: TermsOffer | null
  misfit: Misfit | null
  /** The start of a later version recorded already: the change lasts until then. */
  until: string | null
  version: number | null
}

export interface TermsOutcome {
  effective_from: string
  recorded: boolean
  people: TermsOutcomeRow[]
}

export interface TermsRequest {
  people: string[]
  effective_from: string
  change: TermsChange
  note?: string
}

export type AdjustmentKind = 'bonus' | 'deduction'

export interface NewAdjustment {
  date: string
  kind: AdjustmentKind
  amount: string
  currency: string
  note: string
  corrects?: number
}

export interface AdjustmentEntry {
  id: number
  date: string
  kind: AdjustmentKind
  amount: string
  currency: string
  note: string
  corrects: number | null
  corrected_by: number | null
  /** Nothing has corrected it, and it is not a withdrawal. */
  counted: boolean
  recorded_at: string
  recorded_by: Recorder
}

export interface PieceRateVersion {
  id: number
  effective_from: string
  rate: string
  currency: string
  note: string | null
  state: Standing
  recorded_at: string
  recorded_by: Recorder
}

export interface PieceRates {
  user_id: string
  as_of: string
  units: { unit: string; versions: PieceRateVersion[] }[]
}

export interface NewPieceRate {
  unit: string
  effective_from: string
  rate: string
  currency: string
  note?: string
}

/** The kasl task some work was done under. No name once tasks are not stored. */
export interface TaskRef {
  group: number
  name: string | null
}

export interface PieceWorkEntry {
  id: number
  date: string
  unit: string
  quantity: string
  task: TaskRef | null
  note: string | null
  corrects: number | null
  corrected_by: number | null
  counted: boolean
  recorded_at: string
  recorded_by: Recorder
}

export interface NewPieceWork {
  date: string
  unit: string
  quantity: string
  task?: number
  note?: string
  corrects?: number
}

export type AccrualStatus = 'accrued' | 'open' | 'away' | 'no_terms'
export type AccrualLineKind = 'hours' | 'day' | 'overtime' | 'overtime_premium' | 'salary'

/** One line of a date's money: so many hours at such a rate. */
export interface AccrualLine {
  kind: AccrualLineKind
  rule: 'daily' | 'weekly' | 'rest_day' | null
  seconds: number | null
  of_seconds: number | null
  share: string | null
  rate: string
  multiplier: string
  amount: string
}

export interface AccrualDay {
  date: string
  kind: WorkdayKind
  rest_day: boolean
  worked_seconds: number | null
  norm_seconds: number
  status: AccrualStatus
  terms: { id: number; basis: PayBasis; currency: string } | null
  lines: AccrualLine[]
  amount: string | null
}

export interface AccrualPiece {
  entry: number
  date: string
  unit: string
  quantity: string
  task: TaskRef | null
  status: 'accrued' | 'no_rate'
  rate_id: number | null
  rate: string | null
  currency: string | null
  amount: string | null
}

export interface Accruals {
  user_id: string
  from: string
  to: string
  days: AccrualDay[]
  pieces: AccrualPiece[]
  totals: PayTotal[]
  not_accrued: NotAccrued
  closed_periods: { id: number; starts_on: string; ends_on: string; closed_at: string }[]
}

export type PeriodKind = 'week' | 'two_weeks' | 'half_month' | 'month'
export type PayPeriodState = 'closed' | 'open' | 'current' | 'upcoming'

export interface PayPeriod {
  starts_on: string
  ends_on: string
  state: PayPeriodState
  close: PeriodCloseRef | null
}

export interface PeriodCloseRef {
  id: number
  starts_on: string
  ends_on: string
  closed_at: string
  closed_by: Recorder
  reopened_at: string | null
}

export interface PayPeriods {
  /** Every field is `null` until a schedule is set: there are no periods yet. */
  schedule: { kind: PeriodKind | null; from: string | null; closed_through: string | null }
  as_of: string
  from: string
  to: string
  periods: PayPeriod[]
  next_to_close: { starts_on: string; ends_on: string; closable: boolean } | null
  reopened: PeriodCloseRef[]
}

export interface PayFigures {
  totals: PayTotal[]
  not_accrued: NotAccrued
}

/** A close: what it froze, beside what the same dates come to now. */
export interface PeriodClose {
  id: number
  starts_on: string
  ends_on: string
  closed_at: string
  closed_by: Recorder
  reopened: { at: string; by: Recorder; reason: string } | null
  totals: { frozen: PayTotal[]; now: PayTotal[] }
  people: {
    user_id: string
    name: string
    email: string
    frozen: PayFigures
    now: PayFigures
    changed: boolean
  }[]
}

export class ApiError extends Error {
  readonly status: number

  constructor(status: number, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
  }

  /** Not signed in, or the session ended. The caller shows the login screen. */
  get isUnauthorized() {
    return this.status === 401
  }
}

/**
 * Whether a failure means nobody is signed in: a `401`, and nothing else.
 *
 * A server that cannot be reached, or answers `500` because its database is
 * down, has not said the session ended - the cookie may be perfectly good.
 * Read as signed out, the page would send somebody with a live session to the
 * login screen, to type their password into a server that cannot check it.
 */
export function isSignedOut(failure: unknown): boolean {
  return failure instanceof ApiError && failure.isUnauthorized
}

interface Options extends RequestInit {
  /** Path is from the site root rather than under `/api/v1` - only `/health`. */
  absolute?: boolean
}

/** Whose hours an export holds: everyone the reader may see, or the reader. */
export type ExportSubject = 'team' | 'me'

/** Which file: both tables as a workbook, or one table as CSV (ADR 0023). */
export type ExportFile = 'xlsx' | 'summary.csv' | 'days.csv'

/** Where an export downloads from. */
export function exportUrl(subject: ExportSubject, file: ExportFile, from: string, to: string): string {
  const path = file === 'xlsx' ? `/${subject}/export.xlsx` : `/${subject}/export/${file}`
  return `/api/v1${path}?from=${from}&to=${to}`
}

/** Where a month's timesheet downloads from, as a workbook (ADR 0024). */
export function timesheetUrl(subject: ExportSubject, month: string): string {
  return `/api/v1/${subject}/timesheet.xlsx?month=${month}`
}

/** The file name a `Content-Disposition` header gives, if it gives one. */
export function attachmentName(disposition: string | null): string | null {
  return disposition?.match(/filename="([^"]+)"/)?.[1] ?? null
}

/**
 * Downloads an export and hands it to the browser to save.
 *
 * Fetched rather than navigated to, so a refusal is an error the screen can
 * word rather than a page of JSON replacing the app. The browser then saves
 * the bytes under the name the server chose.
 */
export async function downloadExport(subject: ExportSubject, file: ExportFile, from: string, to: string): Promise<void> {
  await download(exportUrl(subject, file, from, to), `kasl-${subject}-${from}-to-${to}`)
}

/** Downloads a month's timesheet workbook - the grid a company files. */
export async function downloadTimesheet(subject: ExportSubject, month: string): Promise<void> {
  await download(timesheetUrl(subject, month), `kasl-${subject}-timesheet-${month}.xlsx`)
}

async function download(url: string, fallbackName: string): Promise<void> {
  const response = await fetch(url, { credentials: 'same-origin' })
  if (!response.ok) throw new ApiError(response.status, response.statusText)

  const blob = await response.blob()
  const name = attachmentName(response.headers.get('Content-Disposition')) ?? fallbackName
  const link = document.createElement('a')
  link.href = URL.createObjectURL(blob)
  link.download = name
  document.body.append(link)
  link.click()
  link.remove()
  // After the click has been handled: revoking first cancels the download in
  // some browsers.
  setTimeout(() => URL.revokeObjectURL(link.href), 0)
}

async function request<T>(path: string, init?: Options): Promise<T> {
  const { absolute, ...rest } = init ?? {}
  const response = await fetch(absolute ? path : `/api/v1${path}`, {
    ...rest,
    // The session cookie. Without this the browser would send an anonymous
    // request and every page would bounce to login.
    credentials: 'same-origin',
    headers: {
      ...(rest.body ? { 'Content-Type': 'application/json' } : {}),
      ...rest.headers,
    },
  })

  if (!response.ok) {
    // The server answers a failure as `{"error": "..."}`, but a proxy or a
    // crash can return something else - so a body that is not the expected
    // shape must not turn into a second, confusing error.
    const message = await response
      .json()
      .then((body: unknown) =>
        typeof body === 'object' && body !== null && 'error' in body ? String(body.error) : response.statusText,
      )
      .catch(() => response.statusText)
    throw new ApiError(response.status, message)
  }

  // 204 and friends have no body to parse.
  if (response.status === 204) return undefined as T
  return (await response.json()) as T
}

/**
 * What a read token may read - the server's `read_scope`: the team's hours
 * (ADR 0025), the server's own health, an administrator's (ADR 0026), or its
 * owner's own pay (ADR 0037).
 */
export type ReadScope = 'hours' | 'metrics' | 'earnings'

/**
 * A token a dashboard tool reads the BI API with (ADR 0025), as the list
 * shows it. Never the token itself: that is answered once, at issue.
 */
export interface ReadToken {
  id: string
  name: string
  scope: ReadScope
  owner_id: string
  /** The owner's display name - an administrator lists everyone's. */
  owner: string
  created_at: string
  last_used_at: string | null
  revoked_at: string | null
}

/** What issuing answers: the only time the token is shown. */
export interface IssuedReadToken {
  id: string
  name: string
  scope: ReadScope
  token: string
  notice: string
}

export interface Health {
  status: string
  version: string
  database: string
  /**
   * This installation holds the demo's fictional team (ADR 0013). Read from
   * the database, not from the environment, so the label outlives the flag
   * that seeded it. Absent when the server could not reach its database.
   */
  demo?: boolean
}

/** One account a visitor may sign in as on a demo. */
export interface DemoAccount {
  role: UserRole
  /** Whether they keep the team's pay, which their role does not say. */
  finance: boolean
  email: string
  display_name: string
}

export interface DemoAccounts {
  /** The one password every demo account shares. */
  password: string
  accounts: DemoAccount[]
}

export const api = {
  /**
   * The server's version, which is the product's version.
   *
   * Deliberately not the frontend's `package.json`: the UI is embedded in the
   * binary (ADR 0012), so showing the two separately would put two different
   * numbers on one product and leave a bug report naming the wrong one.
   */
  health: () => request<Health>('/health', { absolute: true }),

  /**
   * Signs in. The answer is only `{"status":"ok"}` - what matters is the
   * cookie it sets, so the caller follows with `me()` rather than reading a
   * user out of this response.
   */
  login: (email: string, password: string) =>
    request<{ status: string }>('/auth/login', { method: 'POST', body: JSON.stringify({ email, password }) }),

  logout: () => request<{ status: string }>('/auth/logout', { method: 'POST' }),

  me: () => request<Identity>('/auth/me'),

  /**
   * Who a visitor may sign in as. Answers only on a demo; anywhere else the
   * server says 404, so a real installation never lists its people to
   * someone who has not signed in.
   */
  demoAccounts: () => request<DemoAccounts>('/demo/accounts'),

  privacy: () => request<PrivacyManifest>('/privacy'),

  /**
   * The signed-in person's own days, both ends inclusive.
   *
   * Dates are the employee's local calendar dates as their agent recorded
   * them, not dates derived from a timestamp in the browser's zone (ADR 0003).
   */
  myDays: (from: string, to: string) => request<DaysResponse>(`/me/days?from=${from}&to=${to}`),

  /** The team's hours over a range. Managers and administrators only. */
  teamDays: (from: string, to: string) => request<TeamResponse>(`/team/days?from=${from}&to=${to}`),

  /**
   * What the team is doing right now. Polled on a timer, so it is deliberately
   * separate from `teamDays`: re-running the week's totals every half minute
   * would be the heaviest query on the server answering with numbers that did
   * not change.
   */
  teamLive: () => request<LiveTeamResponse>('/team/live'),

  /**
   * The team's month as a record: every date of everybody's month, and what
   * it was (ADR 0024). One answer behind every view of the month screen, so
   * the timesheet, the reports and the shape cannot disagree.
   *
   * `month` is `YYYY-MM`. The server refuses anything else rather than
   * guessing - a caller who sent a date would otherwise get a plausible answer
   * to a question they did not ask.
   */
  teamTimesheet: (month: string) => request<TimesheetResponse>(`/team/timesheet?month=${month}`),

  /**
   * What the server thinks is worth a look. Asked once with the dashboard
   * rather than polled: it is about whole weeks, and whole weeks do not change
   * while somebody has the page open.
   */
  teamSignals: () => request<SignalsResponse>('/team/signals'),

  /**
   * What the server noticed on its own, before anybody opened this page.
   *
   * `state` is `open` by default; `all` brings the answered and resolved ones
   * for a second, deliberate click. Asked once with the dashboard rather than
   * polled: the sweep runs every five minutes on conditions measured in hours,
   * so a timer here would ask a question whose answer cannot have changed.
   */
  alerts: (state?: AlertState | 'all') => request<AlertsResponse>(`/alerts${state ? `?state=${state}` : ''}`),

  /**
   * Answers an alert: somebody looked, and it needs no action.
   *
   * Not a delete. The condition may well still hold - the alert is answered,
   * not gone - and it comes back only if it resolves and later returns.
   */
  acknowledgeAlert: (id: string) => request<{ id: string; state: AlertState }>(`/alerts/${id}/acknowledge`, { method: 'POST' }),

  /**
   * Where the server sends what it notices, and how the last ones went.
   * Administrators only. Read-only: destinations live in the environment,
   * where the credentials they carry belong (ADR 0019).
   */
  webhooks: () => request<WebhooksOverview>('/webhooks'),

  /** Queues a test message for one destination. Administrators only. */
  testWebhook: (name: string) =>
    request<{ event_id: string; destination: string }>(`/webhooks/${encodeURIComponent(name)}/test`, { method: 'POST' }),

  /** Sets what this installation is willing to be interrupted about. */
  putAlertThresholds: (thresholds: AlertThresholds) =>
    request<AlertThresholds>('/alerts/thresholds', { method: 'PUT', body: JSON.stringify(thresholds) }),

  /**
   * A year of the production calendar: only the dates that differ from the
   * weekday they fall on. Readable by anyone signed in - which days of the
   * year are worked is not a secret from the people working them.
   */
  calendar: (year: number) => request<CalendarYear>(`/calendar?year=${year}`),

  /**
   * Replaces a year of the calendar. Administrators only, and a replacement
   * rather than a merge: a corrected calendar is the document that is right.
   */
  putCalendar: (year: number, days: CalendarDay[]) =>
    request<CalendarYear>(`/calendar?year=${year}`, { method: 'PUT', body: JSON.stringify({ days }) }),

  /** Sets the installation's full day, in hours. Administrators only. */
  putStandardHours: (standard_hours: number) =>
    request<{ standard_hours: number }>('/calendar/standard-hours', {
      method: 'PUT',
      body: JSON.stringify({ standard_hours }),
    }),

  /**
   * One person's employment: the share of a full day they owe, from which
   * date, and when they were not employed. Administrators, and the managers
   * who see their days.
   */
  employment: (id: string) => request<EmploymentHistory>(`/users/${id}/employment`),

  /**
   * Records a version of somebody's employment. Administrators only. A share
   * from a date, or `employed: false`; `effective_from: null` is "from the
   * start". Answers the whole history.
   */
  recordEmployment: (id: string, version: NewEmploymentVersion) =>
    request<EmploymentHistory>(`/users/${id}/employment`, { method: 'POST', body: JSON.stringify(version) }),

  /**
   * What the server has told you. Yours alone: no role reads anybody else's.
   * Polled for the badge, so it stays one cheap query.
   */
  notifications: () => request<Inbox>('/me/notifications'),

  /**
   * You have seen everything up to `through`. The cursor only moves forward,
   * and never past what you were sent; kasl stops toasting what you read here.
   */
  readNotifications: (through: number) =>
    request<{ through: number }>('/me/notifications/read', { method: 'POST', body: JSON.stringify({ through }) }),

  /** One person's twelve-week shape, and the signals about them. */
  userTrend: (id: string) => request<TrendResponse>(`/users/${id}/trend`),

  /**
   * One person's days, for a manager who may see them.
   *
   * Answers exactly what `myDays` does - the drill-down is the personal screen
   * pointed at someone else, so the two share a renderer.
   */
  userDays: (id: string, from: string, to: string) => request<DaysResponse>(`/users/${id}/days?from=${from}&to=${to}`),
  /**
   * Writes a note on one of a person's days, and tells them. Refused unless
   * the writer may see that person's days, and on their own.
   */
  addNote: (userId: string, date: string, text: string) =>
    request<Note>(`/users/${userId}/notes`, { method: 'POST', body: JSON.stringify({ date, text }) }),
  /** Takes a note back: its words go, and the notice about it says so. Its author's, or an administrator's. */
  withdrawNote: (id: string) => request<{ id: string; withdrawn_at: string }>(`/notes/${id}`, { method: 'DELETE' }),

  /**
   * Reports one of the signed-in person's own days as finished. Sending it
   * again while the report still stands answers the same report: a second
   * click writes nothing.
   */
  reportDay: (date: string) => request<Report>('/me/reports', { method: 'POST', body: JSON.stringify({ date }) }),

  /** What waits for the reader's answer. Managers and administrators. */
  teamReports: () => request<ReportQueue>('/team/reports'),

  /** Approves any number of reports; each is decided on its own. */
  approveReports: (ids: string[]) =>
    request<ApprovalOutcome>('/reports/approve', { method: 'POST', body: JSON.stringify({ ids }) }),

  /** Sends one report back. The reason is required - the person has to know what to look at. */
  returnReport: (id: string, reason: string) =>
    request<Report>(`/reports/${id}/return`, { method: 'POST', body: JSON.stringify({ reason }) }),

  /** Whether this installation approves days. Readable by anyone signed in. */
  dayApproval: () => request<{ enabled: boolean }>('/reports/approval'),

  /** Turns approval on or off. Administrators only. */
  setDayApproval: (enabled: boolean) =>
    request<{ enabled: boolean }>('/reports/approval', { method: 'PUT', body: JSON.stringify({ enabled }) }),

  /**
   * The reader's read tokens, live ones first - or everyone's, to an
   * administrator. Managers and administrators.
   */
  readTokens: () => request<ReadToken[]>('/read-tokens'),

  /** Issues the reader a token that reads `scope` with their eyes. */
  issueReadToken: (name: string, scope: ReadScope) =>
    request<IssuedReadToken>('/read-tokens', { method: 'POST', body: JSON.stringify({ name, scope }) }),

  /** Ends a token: its owner's, or anybody's for an administrator. */
  revokeReadToken: (id: string) => request<void>(`/read-tokens/${id}`, { method: 'DELETE' }),

  /**
   * Everybody's terms and what a range came to, in one read. Holders of the
   * finance privilege only, like every route below that is not about access.
   */
  payOverview: (from: string, to: string) => request<PayOverview>(`/finance/overview?from=${from}&to=${to}`),

  /** What a change of terms would do to each of them. Records nothing. */
  previewTerms: (change: TermsRequest) =>
    request<TermsOutcome>('/finance/pay-terms', { method: 'POST', body: JSON.stringify({ ...change, dry_run: true }) }),

  /** Records a version for each of them, or for nobody. */
  changeTerms: (change: TermsRequest) =>
    request<TermsOutcome>('/finance/pay-terms', { method: 'POST', body: JSON.stringify(change) }),

  /** The same bonus or deduction for each of them, or for nobody. */
  adjustPeople: (people: string[], entry: Omit<NewAdjustment, 'corrects'>) =>
    request<{ people: { user_id: string; entry: number }[] }>('/finance/adjustments', {
      method: 'POST',
      body: JSON.stringify({ people, ...entry }),
    }),

  payTerms: (id: string) => request<PayHistory>(`/users/${id}/pay-terms`),

  /** Records a version. Answers the whole history: one can change another's state. */
  recordPayTerms: (id: string, version: NewPayVersion) =>
    request<PayHistory>(`/users/${id}/pay-terms`, { method: 'POST', body: JSON.stringify(version) }),

  accruals: (id: string, from: string, to: string) => request<Accruals>(`/users/${id}/accruals?from=${from}&to=${to}`),

  pieceRates: (id: string) => request<PieceRates>(`/users/${id}/piece-rates`),

  recordPieceRate: (id: string, rate: NewPieceRate) =>
    request<PieceRates>(`/users/${id}/piece-rates`, { method: 'POST', body: JSON.stringify(rate) }),

  pieceWork: (id: string, from: string, to: string) =>
    request<{ entries: PieceWorkEntry[] }>(`/users/${id}/piece-work?from=${from}&to=${to}`),

  /** Enters work, or corrects an entry; a quantity of `"0"` withdraws one. */
  recordPieceWork: (id: string, entry: NewPieceWork) =>
    request<PieceWorkEntry>(`/users/${id}/piece-work`, { method: 'POST', body: JSON.stringify(entry) }),

  adjustments: (id: string, from: string, to: string) =>
    request<{ entries: AdjustmentEntry[] }>(`/users/${id}/adjustments?from=${from}&to=${to}`),

  /** Records a bonus or a deduction, or corrects one; `"0"` withdraws it. */
  recordAdjustment: (id: string, entry: NewAdjustment) =>
    request<AdjustmentEntry>(`/users/${id}/adjustments`, { method: 'POST', body: JSON.stringify(entry) }),

  payPeriods: (from: string, to: string) => request<PayPeriods>(`/pay-periods?from=${from}&to=${to}`),

  setPaySchedule: (kind: PeriodKind, from: string) =>
    request<PayPeriods['schedule']>('/pay-periods/schedule', { method: 'PUT', body: JSON.stringify({ kind, from }) }),

  /** Closes the next period, named in full: a stale screen cannot close the one after it. */
  closePayPeriod: (starts_on: string, ends_on: string) =>
    request<PeriodClose>('/pay-periods/close', { method: 'POST', body: JSON.stringify({ starts_on, ends_on }) }),

  payPeriod: (id: string) => request<PeriodClose>(`/pay-periods/${id}`),

  /** Reopens the last closed period. The reason is kept with the close. */
  reopenPayPeriod: (id: number, reason: string) =>
    request<PeriodClose>(`/pay-periods/${id}/reopen`, { method: 'POST', body: JSON.stringify({ reason }) }),

  /** Everybody, as whoever keeps the pay sees them. Holders only. */
  financePeople: () => request<FinancePerson[]>('/finance/people'),

  /** Everybody, as an administrator sees them. */
  users: () => request<FinancePerson[]>('/users'),

  /** Gives or withdraws the finance privilege. Everybody active is told. */
  setFinance: (id: string, finance: boolean) =>
    request<void>(`/users/${id}/finance`, { method: 'PUT', body: JSON.stringify({ finance }) }),
}
