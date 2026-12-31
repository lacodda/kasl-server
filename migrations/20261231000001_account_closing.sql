-- A leaving recorded ahead is carried out on its day (ADR 0038).
--
-- Until now "not employed from the 20th" stopped the norm on the 20th and
-- nothing else: the account went on signing in and its agents went on sending
-- days until an administrator remembered the switch. Notice is given weeks
-- ahead, and the day it runs out is the one day nobody is thinking about it.

-- Whether the account is switched off once the date has come. Said by the
-- version, so the history shows what will happen before it does, and so
-- somebody who keeps their account for a while after leaving - to read their
-- last pay - is stated rather than undone every few minutes.
--
-- False for everything recorded before this column: whoever recorded those was
-- told to throw the switch by hand, and a server that began locking people out
-- on the strength of an old note would be a surprise. It is the version's
-- default from here on that is true, and the server's to give, not the
-- column's.
ALTER TABLE employment
    ADD COLUMN close_account boolean NOT NULL DEFAULT false,
    -- Only leaving closes an account, and only on a date.
    ADD CONSTRAINT employment_closes_on_a_leaving_date
        CHECK (NOT close_account OR (work_rate IS NULL AND effective_from IS NOT NULL));

-- The leavings already carried out, each once. Without it an account let back
-- in - by the recovery command, which writes no history - would be switched off
-- again at the next pass, by a decision that has already been acted on. Beside
-- the history rather than in it: a version is never rewritten.
CREATE TABLE account_closures (
    version_id bigint      PRIMARY KEY REFERENCES employment (id) ON DELETE CASCADE,
    closed_at  timestamptz NOT NULL DEFAULT now()
);
