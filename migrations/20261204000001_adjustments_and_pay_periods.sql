-- One-off bonuses and deductions, pay periods and their close (ADR 0032).
--
-- The last layer of the first wave of the finance module, and the moment its
-- figures stop moving. Until now every amount was derived on every read, so
-- a day uploaded late or a version recorded back-dated changed the answer -
-- which is right while a period is open, and wrong once it has been paid.

-- Bonuses and deductions ------------------------------------------------------

CREATE TYPE adjustment_kind AS ENUM ('bonus', 'deduction');

-- One-off money, by an administrator's hand: a bonus for a release, a
-- deduction for an advance already paid. A layer over the basis, like
-- piecework (ADR 0027), and kept the way piecework is: an entry is never
-- rewritten, a mistake is corrected by a later entry that names the one it
-- corrects and takes its place, and an entry withdrawn is corrected to an
-- amount of nothing.
CREATE TABLE adjustments (
    id          bigserial       PRIMARY KEY,
    user_id     uuid            NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The date it counts on, in the person's own calendar: the pay period it
    -- belongs to is the one this date falls in.
    date        date            NOT NULL,
    kind        adjustment_kind NOT NULL,
    -- Always positive: the kind says which way it goes, so the log can name
    -- the kind without the amount. Zero only in a correction, where it
    -- withdraws the entry corrected. The server refuses more places than the
    -- currency's minor unit; the column holds four, like every amount here.
    amount      numeric(18, 4)  NOT NULL CHECK (amount >= 0),
    currency    text            NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    -- Why. Required: money given or taken by hand with no reason written
    -- down is the one entry nobody can explain a month later.
    note        text            NOT NULL CHECK (btrim(note) <> '' AND char_length(note) <= 500),
    -- The entry this one corrects. Unique, as on `piece_work`: an entry is
    -- corrected once, and a second correction corrects the first. Checked at
    -- commit, so a restore may load the rows in any order.
    corrects    bigint          UNIQUE REFERENCES adjustments (id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    recorded_by uuid            NOT NULL REFERENCES users (id) DEFERRABLE INITIALLY DEFERRED,
    recorded_at timestamptz     NOT NULL DEFAULT now(),
    CONSTRAINT adjustments_nothing_only_to_withdraw CHECK (amount > 0 OR corrects IS NOT NULL)
);

CREATE INDEX adjustments_user_date_idx ON adjustments (user_id, date);

CREATE FUNCTION adjustments_are_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'adjustments are history: record a correction instead of changing or removing one'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER adjustments_are_history BEFORE UPDATE OR DELETE ON adjustments
    FOR EACH ROW EXECUTE FUNCTION adjustments_are_history();

-- The schedule ------------------------------------------------------------------

CREATE TYPE pay_period_kind AS ENUM ('week', 'two_weeks', 'half_month', 'month');

-- How the installation's dates are cut into pay periods, and from which date.
-- One schedule for everybody: a period is closed for the whole team at once.
-- Both null until an administrator sets them - an installation that does not
-- pay through this server has no periods and nothing to close.
--
-- Not a history: a closed period keeps its own dates, so changing the kind
-- reshapes only the periods still open, which is what open means. The first
-- date can change only while nothing is closed.
ALTER TABLE settings ADD COLUMN pay_period pay_period_kind;
ALTER TABLE settings ADD COLUMN pay_periods_from date;
ALTER TABLE settings ADD CONSTRAINT settings_pay_schedule_whole
    CHECK ((pay_period IS NULL) = (pay_periods_from IS NULL));

-- Closes ------------------------------------------------------------------------

-- A pay period closed: from then on its figures are the ones frozen with it,
-- whatever arrives late. One row per close; a period reopened and closed
-- again has two, the first marked reopened, so the history says what was
-- frozen, why it was reopened and what was frozen instead.
--
-- The people who closed and reopened it cascade: accounts are deactivated,
-- never deleted (ADR 0007), so only the demo's reseed - which deletes every
-- account - ever takes a close away.
CREATE TABLE pay_period_closes (
    id            bigserial   PRIMARY KEY,
    starts_on     date        NOT NULL,
    ends_on       date        NOT NULL CHECK (ends_on >= starts_on),
    closed_by     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    closed_at     timestamptz NOT NULL DEFAULT now(),
    -- Set once, all three together, when the last close is reopened.
    reopened_by   uuid        REFERENCES users (id) ON DELETE CASCADE,
    reopened_at   timestamptz,
    reopen_reason text        CHECK (reopen_reason IS NULL OR (btrim(reopen_reason) <> '' AND char_length(reopen_reason) <= 500)),
    CONSTRAINT pay_period_closes_reopened_whole CHECK (
        (reopened_at IS NULL) = (reopened_by IS NULL) AND (reopened_at IS NULL) = (reopen_reason IS NULL)
    ),
    -- No date is in two closes in effect: one frozen answer per date.
    CONSTRAINT pay_period_closes_never_overlap
        EXCLUDE USING gist (daterange(starts_on, ends_on, '[]') WITH &&) WHERE (reopened_at IS NULL)
);

-- What each person's money came to in a closed period, frozen at the close:
-- every date with its lines, every piece priced, every bonus and deduction -
-- the parts, so any range inside the period adds up from them. One document
-- per person, in the shape the server wrote it (it names its format), with
-- every amount an exact decimal string.
CREATE TABLE pay_period_figures (
    close_id bigint NOT NULL REFERENCES pay_period_closes (id) ON DELETE CASCADE,
    user_id  uuid   NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    figures  jsonb  NOT NULL,
    PRIMARY KEY (close_id, user_id)
);

CREATE INDEX pay_period_figures_user_idx ON pay_period_figures (user_id, close_id);

-- A close is history: the only change it ever takes is being reopened, once.
-- Its figures take none. Rows go only with what they belong to, through a
-- cascade one trigger level down - the demo's reseed.
CREATE FUNCTION pay_period_closes_are_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    IF TG_OP = 'UPDATE'
       AND OLD.reopened_at IS NULL AND NEW.reopened_at IS NOT NULL
       AND NEW.id = OLD.id AND NEW.starts_on = OLD.starts_on AND NEW.ends_on = OLD.ends_on
       AND NEW.closed_by = OLD.closed_by AND NEW.closed_at = OLD.closed_at THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'a pay period close is history: it can only be reopened, once'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER pay_period_closes_are_history BEFORE UPDATE OR DELETE ON pay_period_closes
    FOR EACH ROW EXECUTE FUNCTION pay_period_closes_are_history();

CREATE FUNCTION pay_period_figures_are_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'the figures of a closed pay period are frozen'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER pay_period_figures_are_history BEFORE UPDATE OR DELETE ON pay_period_figures
    FOR EACH ROW EXECUTE FUNCTION pay_period_figures_are_history();
