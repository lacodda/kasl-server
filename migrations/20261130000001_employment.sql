-- Employment: how much of a full day a person owes, and from when (ADR 0030).
--
-- Until now a person's share of a full day was one column on `users`, and a
-- departed person had no date of leaving at all. Both answered "what now" and
-- lost "what then": moving a part-timer to full time back-dated rewrote the
-- norm of every month before it, and - once salaries are prorated by the norm
-- - the money; and someone who left in the middle of a month owed that month's
-- whole norm, because nothing said when they went.
--
-- This is the same shape as `pay_terms` (ADR 0027): a version names its first
-- date and no last one, ends where the next begins, and is never rewritten. A
-- version either gives the share of a full day owed from its date or says the
-- person is not employed from it - they left, or were not taken on yet.
--
-- Two things differ, because a norm has a default and money does not. A
-- version may start "from the start", before every dated one. And a date no
-- version covers owes a full day, as every date did before this table: days
-- routinely begin before anybody records anything about a person - a year
-- imported from kasl - and a hire nobody told the server of is no reason for
-- them to owe nothing. A hire is stated: not employed from the start, then
-- employed from the date.

CREATE TABLE employment (
    -- Also the order of recording: of two versions with one start, the one
    -- with the larger id is in force.
    id             bigserial    PRIMARY KEY,
    -- CASCADE like the person's days and terms: only the demo's reseed
    -- deletes accounts.
    user_id        uuid         NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The first date this version applies to, in the person's own calendar.
    -- Null: from the start - every date before the first dated version.
    effective_from date,
    -- The share of the installation's full day owed from `effective_from`:
    -- half time is 0.5, and stays half when the installation's day changes.
    -- Null: the person is not employed, and owes nothing from this date until
    -- a later version takes them on. Zero is somebody on the books who is not
    -- expected to work any hours - employed, with no norm.
    work_rate      numeric(4, 3) CHECK (work_rate IS NULL OR (work_rate >= 0 AND work_rate <= 2)),
    -- Why it changed: "moved to full time", "left". Read by the person as
    -- well as by whoever recorded it.
    note           text         CHECK (note IS NULL OR (btrim(note) <> '' AND char_length(note) <= 500)),
    -- Who entered it. Null where the server wrote it itself: the version every
    -- account gets when it is created outside the administrator's screens,
    -- and the ones this migration derives from the columns it replaces.
    -- Deferred for the demo's reseed, as on `pay_terms`.
    recorded_by    uuid         REFERENCES users (id) DEFERRABLE INITIALLY DEFERRED,
    recorded_at    timestamptz  NOT NULL DEFAULT now()
);

-- A person's history, in the order the rule "in force on a date" reads it.
CREATE INDEX employment_user_idx ON employment (user_id, effective_from, id);

-- A version is history, for the reason terms are: a back-dated change to what
-- a past date owed is a new version over it, not an edit that leaves no trace
-- of what the norm said before. A row goes only with its account, through the
-- cascade one trigger level down.
CREATE FUNCTION employment_is_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'employment is history: record a new version instead of changing or removing one'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER employment_is_history BEFORE UPDATE OR DELETE ON employment
    FOR EACH ROW EXECUTE FUNCTION employment_is_history();

-- Every account already here keeps every norm it had: a share other than a
-- full day becomes a version from the start, and a full day needs none - it
-- is what a date no version covers owes.
INSERT INTO employment (user_id, effective_from, work_rate, note)
SELECT u.id, NULL, u.work_rate, NULL
FROM users u
WHERE u.work_rate <> 1
ORDER BY u.created_at, u.id;

-- And everybody already deactivated, not employed from the day after their
-- last stored day: the date their work stopped is the best evidence there is
-- of when they left, since nothing recorded the deactivation itself. Somebody
-- who never stored a day is not employed from the day their account was made.
INSERT INTO employment (user_id, effective_from, work_rate, note)
SELECT u.id,
       coalesce((SELECT max(w.date) + 1 FROM workdays w WHERE w.user_id = u.id), u.created_at::date),
       NULL,
       'Left: the day after their last stored day, read when the history was introduced'
FROM users u
WHERE NOT u.active
ORDER BY u.created_at, u.id;

-- One truth for the share: the history. A column beside it would be a second
-- answer to "what does this person owe", and the first one to drift.
ALTER TABLE users DROP COLUMN work_rate;
