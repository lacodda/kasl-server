-- Currencies no standard lists, and the one money is added up in (ADR 0036).

-- What people are paid in and ISO 4217 does not know: a stablecoin, a voucher.
-- ISO's own codes are not here - the program knows them.
CREATE TABLE currencies (
    code     text        PRIMARY KEY CHECK (code ~ '^[A-Z][A-Z0-9]{2,9}$'),
    -- What people call it.
    name     text        NOT NULL CHECK (btrim(name) <> '' AND char_length(name) <= 60),
    -- How many places it is counted in, which is how its amounts are rounded.
    -- The columns that hold money have four. The server keeps it from changing
    -- once anything is written in the currency.
    places   smallint    NOT NULL CHECK (places BETWEEN 0 AND 4),
    -- Checked at commit, for the demo's reseed, like every author here.
    added_by uuid        NOT NULL REFERENCES users (id) DEFERRABLE INITIALLY DEFERRED,
    added_at timestamptz NOT NULL DEFAULT now()
);

-- A longer code, for the currencies above. The server checks it against ISO's
-- list and this table; these only keep the shape.
ALTER TABLE pay_terms DROP CONSTRAINT pay_terms_currency_check;
ALTER TABLE pay_terms ADD CONSTRAINT pay_terms_currency_check CHECK (currency ~ '^[A-Z][A-Z0-9]{2,9}$');
ALTER TABLE piece_rates DROP CONSTRAINT piece_rates_currency_check;
ALTER TABLE piece_rates ADD CONSTRAINT piece_rates_currency_check CHECK (currency ~ '^[A-Z][A-Z0-9]{2,9}$');
ALTER TABLE adjustments DROP CONSTRAINT adjustments_currency_check;
ALTER TABLE adjustments ADD CONSTRAINT adjustments_currency_check CHECK (currency ~ '^[A-Z][A-Z0-9]{2,9}$');

-- The currency totals are also given in. Null until somebody who keeps the pay
-- chooses one, and then totals stay in the currencies they were earned in.
ALTER TABLE settings ADD COLUMN base_currency text CHECK (base_currency ~ '^[A-Z][A-Z0-9]{2,9}$');
