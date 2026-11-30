-- Piecework: units of work, and what each unit pays (ADR 0031).
--
-- A layer on top of a person's basis, not a basis of its own (ADR 0027): a
-- salary with piece rates is a monthly basis plus this, and an hourly one the
-- same. Two tables, because two facts change at different times: what a unit
-- of a kind pays, which is agreed now and then, and how many units were done
-- on a date, which is entered as work is delivered.

-- What a unit pays, version by version, per person and per kind of unit -
-- the same history as `pay_terms`: a first date and no last one, a correction
-- is a later version with the same start, and nothing is rewritten.
CREATE TABLE piece_rates (
    id             bigserial      PRIMARY KEY,
    user_id        uuid           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The kind of unit: "page", "illustration", "ticket". Written in lower
    -- case by the server, so "Page" and "page" are one kind.
    unit           text           NOT NULL CHECK (btrim(unit) = unit AND char_length(unit) BETWEEN 1 AND 60),
    effective_from date           NOT NULL,
    -- Per unit, exact, as on `pay_terms`: four places at most, refused rather
    -- than rounded beyond that.
    rate           numeric(18, 4) NOT NULL CHECK (rate > 0),
    currency       text           NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    note           text           CHECK (note IS NULL OR (btrim(note) <> '' AND char_length(note) <= 500)),
    recorded_by    uuid           NOT NULL REFERENCES users (id) DEFERRABLE INITIALLY DEFERRED,
    recorded_at    timestamptz    NOT NULL DEFAULT now()
);

CREATE INDEX piece_rates_user_idx ON piece_rates (user_id, unit, effective_from, id);

-- Units done. An entry is never rewritten either: a mistake is corrected by a
-- later entry that names the one it corrects and takes its place, and an
-- entry withdrawn is corrected to a quantity of nothing. The history then says
-- what was entered, what replaced it and when - what somebody disputing a
-- month has to be able to read.
CREATE TABLE piece_work (
    id          bigserial      PRIMARY KEY,
    user_id     uuid           NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The date the work counts on, in the person's own calendar: the one an
    -- accrual and, later, a pay period cut it by.
    date        date           NOT NULL,
    unit        text           NOT NULL CHECK (btrim(unit) = unit AND char_length(unit) BETWEEN 1 AND 60),
    -- How many, to four places: half a page is a quantity too. Zero only in
    -- a correction, where it withdraws the entry corrected.
    quantity    numeric(14, 4) NOT NULL CHECK (quantity >= 0),
    -- The kasl task the work was done under: the agent's task chain, as the
    -- task's own rows carry it (`tasks.agent_group_id`). A number, not a copy
    -- of the task's name - the name is read from the task when it is shown,
    -- so a privacy level that stops keeping tasks takes it away from here too
    -- (ADR 0011).
    task_group  integer,
    note        text           CHECK (note IS NULL OR (btrim(note) <> '' AND char_length(note) <= 500)),
    -- The entry this one corrects. Unique: an entry is corrected once, and a
    -- second correction corrects the first, so a chain never forks into two
    -- answers. The reference is checked at commit, so a restore may load the
    -- rows in whatever order the backup holds them.
    corrects    bigint         UNIQUE REFERENCES piece_work (id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    recorded_by uuid           NOT NULL REFERENCES users (id) DEFERRABLE INITIALLY DEFERRED,
    recorded_at timestamptz    NOT NULL DEFAULT now(),
    CONSTRAINT piece_work_nothing_only_to_withdraw CHECK (quantity > 0 OR corrects IS NOT NULL)
);

CREATE INDEX piece_work_user_date_idx ON piece_work (user_id, date);

-- Both are history, under the rule `pay_terms` and `employment` follow.
CREATE FUNCTION piecework_is_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'piecework is history: record a new version or a correction instead of changing or removing a row'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER piece_rates_are_history BEFORE UPDATE OR DELETE ON piece_rates
    FOR EACH ROW EXECUTE FUNCTION piecework_is_history();

CREATE TRIGGER piece_work_is_history BEFORE UPDATE OR DELETE ON piece_work
    FOR EACH ROW EXECUTE FUNCTION piecework_is_history();
