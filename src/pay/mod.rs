//! The finance milestone: what people earn for the hours the agents send.
//!
//! Its position was set when it was planned. The money is computed from the
//! tracker's hours, not from a timesheet taken on trust, and this is not
//! bookkeeping: no taxes, no holiday pay at average earnings, no sick pay. It
//! answers what the hours earned under the terms in force, and says so wherever
//! the law would compute something else.
//!
//! Three inputs make the money. Two existed before this module: the hours
//! worked on each date (`workday_figures`, ADR 0023) and the norm each date
//! owed (ADR 0017). The third is how each person is paid, kept here as a
//! history of versions (ADR 0027) - a basis, and two layers over it:
//! piecework (ADR 0031) and one-off bonuses and deductions (ADR 0032).
//!
//! The money is derived on every read until its pay period is closed; from
//! then on it is what the close froze (ADR 0032). It stays in the currency it
//! was earned in; where an installation has chosen a base currency, the same
//! money is also read in that one (ADR 0036).
//!
//! Each person reads their own. Everybody's is read and written by whoever
//! holds the finance privilege - one person at a time, or the team at once
//! (ADR 0034) - and by no role on its own - not a
//! department's manager, who sees the days, and not an administrator, who
//! runs the installation (ADR 0033).

pub mod access;
pub mod accrual;
pub mod adjustment;
pub mod bulk;
pub mod currency;
pub mod earnings;
pub mod feed;
pub mod overtime;
pub mod overview;
pub mod period;
pub mod piece;
pub mod rates;
pub mod terms;
