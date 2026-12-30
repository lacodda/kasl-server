-- What share of their pay reaches a person, by their own reckoning (ADR 0037).
--
-- Set by them and answered to them alone. The server knows no taxes: this is a
-- number somebody read off their payslip, not one worked out here.
ALTER TABLE users ADD COLUMN take_home_percent numeric(5, 2) CHECK (take_home_percent > 0 AND take_home_percent <= 100);
