-- What a currency is worth in another, date by date (ADR 0036).

-- Who said so: somebody who keeps the pay, or a bank's published table.
CREATE TYPE exchange_rate_source AS ENUM ('entered', 'ecb', 'cbr');

CREATE TABLE exchange_rates (
    -- Also the order of recording: of two entered for one pair and one date,
    -- the later is in force.
    id             bigserial            PRIMARY KEY,
    -- One unit of `currency` is worth `rate` of `quote`, as whoever said it
    -- said it: the European Central Bank prices one euro in every other
    -- currency, the Bank of Russia every other currency in roubles. Which way
    -- round it is asked for later is arithmetic, not a second row.
    currency       text                 NOT NULL CHECK (currency ~ '^[A-Z][A-Z0-9]{2,9}$'),
    quote          text                 NOT NULL CHECK (quote ~ '^[A-Z][A-Z0-9]{2,9}$'),
    rate           numeric(24, 10)      NOT NULL CHECK (rate > 0),
    -- The first date it applies to. No last one: it holds until a newer one.
    effective_from date                 NOT NULL,
    source         exchange_rate_source NOT NULL,
    note           text                 CHECK (note IS NULL OR (btrim(note) <> '' AND char_length(note) <= 500)),
    -- Checked at commit, for the demo's reseed, like every author here.
    recorded_by    uuid                 REFERENCES users (id) DEFERRABLE INITIALLY DEFERRED,
    recorded_at    timestamptz          NOT NULL DEFAULT now(),
    CONSTRAINT exchange_rates_of_two_currencies CHECK (currency <> quote),
    -- A person's rate names the person, and a bank's names nobody.
    CONSTRAINT exchange_rates_entered_by_somebody CHECK ((source = 'entered') = (recorded_by IS NOT NULL))
);

-- A bank publishes one figure for a day, and asking twice changes nothing.
CREATE UNIQUE INDEX exchange_rates_published_once ON exchange_rates (source, effective_from, currency, quote) WHERE source <> 'entered';

-- "What was this pair worth on that date."
CREATE INDEX exchange_rates_pair_idx ON exchange_rates (currency, quote, effective_from);

-- A rate is history, like the terms: a mistake is corrected by a later one
-- for the same date.
CREATE FUNCTION exchange_rates_are_history() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'exchange rates are history: record a new one instead of changing one'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER exchange_rates_are_history BEFORE UPDATE ON exchange_rates
    FOR EACH ROW EXECUTE FUNCTION exchange_rates_are_history();
