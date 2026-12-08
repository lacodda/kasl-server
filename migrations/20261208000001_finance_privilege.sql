-- The finance privilege: who may read and write other people's money
-- (ADR 0033).
--
-- Until now every pay route asked for an administrator. Running the
-- installation and reading everybody's pay are different duties, held by
-- different people in most companies: the person who issues agent tokens is
-- rarely the one who should know what each colleague earns. A flag beside the
-- role rather than a fourth role: a bookkeeper need not run a department or
-- the installation, and a department's manager who also keeps the payroll
-- must not lose the department to get it.
ALTER TABLE users ADD COLUMN finance boolean NOT NULL DEFAULT false;

-- An upgrade changes nobody's access. Every administrator active now could
-- read the money before this migration, and keeps it - as a grant of its own
-- that a holder of the privilege can withdraw, no longer as a side effect of
-- the role.
UPDATE users SET finance = true WHERE role = 'admin' AND active;

-- And the audit log says where each holder's access came from. No actor: the
-- server did this on its own, as it does when it provisions from the
-- environment. `details.reason` reads in the log for what it was.
INSERT INTO audit_log (actor_id, actor_email, action, target_id, target_label, details)
SELECT NULL, NULL, 'finance.granted', id, email,
       jsonb_build_object('reason', 'held by every active administrator before the finance privilege existed')
FROM users
WHERE finance;
