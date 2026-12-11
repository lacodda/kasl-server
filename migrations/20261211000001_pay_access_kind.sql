-- Who can read a person's pay changed: the eighth thing the server tells a
-- person (ADR 0034), and a new value of the kind rather than a channel of its
-- own (ADR 0020).
--
-- Its own migration because PostgreSQL will not let a value added to an enum
-- be used in the transaction that added it.
ALTER TYPE notification_kind ADD VALUE 'pay_access.changed';
