-- A read token for its owner's own pay: `/api/bi/v1/earnings` (ADR 0037).
--
-- Unlike `hours`, anybody may hold one, because it reads nobody but the person
-- who issued it.
ALTER TYPE read_scope ADD VALUE 'earnings';
