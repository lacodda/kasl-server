//! Exchange rates from a bank that publishes them (ADR 0036).
//!
//! Off until the operator names a bank in `KASL_RATES`: this is the one thing
//! the server asks somebody outside for, and an installation behind a closed
//! door has to go on working without it. What it asks is a table for some
//! dates, whole - never which currencies anybody here is paid in - so the bank
//! learns that a server exists, and nothing about its team.
//!
//! What a bank said for a day is kept as it said it and never asked for again.
//! The gaps are found from what is kept: from the newest table to today, and
//! from the oldest back to the first day anybody was paid for.

use std::{collections::BTreeSet, fmt, str::FromStr, time::Duration};

use anyhow::{Context, Result, ensure};
use chrono::{Days, NaiveDate, Utc};
use rust_decimal::Decimal;
use sqlx::PgPool;

use super::rates::{SCALE, Source};
use crate::metrics::{Recorder, Task};

/// How often the server looks for a table it does not have. A bank publishes
/// once a working day, at an hour of its own.
const INTERVAL: Duration = Duration::from_secs(3 * 60 * 60);

/// How long a bank is given to answer.
const TIMEOUT: Duration = Duration::from_secs(60);

/// How far back the first fetch goes at most: two years, which is a year of
/// comparing with the year before.
const FURTHEST_BACK_DAYS: u64 = 730;

/// The most days asked for at once, so that a fetch interrupted halfway keeps
/// what it had.
const CHUNK_DAYS: u64 = 92;

/// A run of days a bank publishes nothing on. A first table this close to the
/// first day wanted is not a gap: it is New Year.
const QUIET_DAYS: u64 = 12;

/// The pause between two requests to a bank that answers a day at a time.
const COURTESY: Duration = Duration::from_millis(250);

/// A bank whose tables the server can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    /// The European Central Bank: what a euro is worth in thirty currencies,
    /// every working day.
    Ecb,
    /// The Bank of Russia: what fifty currencies are worth in roubles, every
    /// working day, for the day after.
    Cbr,
}

impl Bank {
    pub const ALL: [Bank; 2] = [Bank::Ecb, Bank::Cbr];

    pub fn name(self) -> &'static str {
        match self {
            Bank::Ecb => "ecb",
            Bank::Cbr => "cbr",
        }
    }

    /// The currency every figure of its table is against.
    pub fn home(self) -> &'static str {
        match self {
            Bank::Ecb => "EUR",
            Bank::Cbr => "RUB",
        }
    }

    /// What its rates are recorded as.
    pub fn source(self) -> Source {
        match self {
            Bank::Ecb => Source::Ecb,
            Bank::Cbr => Source::Cbr,
        }
    }

    fn address(self) -> &'static str {
        match self {
            Bank::Ecb => "https://data-api.ecb.europa.eu",
            Bank::Cbr => "https://www.cbr.ru",
        }
    }
}

impl fmt::Display for Bank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.name())
    }
}

impl FromStr for Bank {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let named = text.trim().to_ascii_lowercase();
        Bank::ALL.into_iter().find(|bank| bank.name() == named).with_context(|| {
            let known: Vec<&str> = Bank::ALL.iter().map(|bank| bank.name()).collect();
            format!("{text:?} is not a bank this server reads rates from: {}", known.join(" or "))
        })
    }
}

/// One day's figures, each as the bank stated it: one unit of the first is
/// worth so much of the second.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub date: NaiveDate,
    pub rates: Vec<(String, String, Decimal)>,
}

/// A bank to ask, and where it answers.
#[derive(Debug, Clone)]
pub struct Feed {
    bank: Bank,
    address: String,
    client: reqwest::Client,
}

impl Feed {
    pub fn new(bank: Bank) -> Self {
        Self::at(bank, bank.address())
    }

    /// The bank's recorded answers, served from somewhere else: for a test.
    pub fn at(bank: Bank, address: impl Into<String>) -> Self {
        Self {
            bank,
            address: address.into(),
            client: crate::webhooks::client(),
        }
    }

    /// Every table for the days `from..=to`, oldest first. Days a bank
    /// publishes nothing on have none.
    async fn tables(&self, from: NaiveDate, to: NaiveDate) -> Result<Vec<Table>> {
        match self.bank {
            Bank::Ecb => {
                let url = format!(
                    "{}/service/data/EXR/D..EUR.SP00.A?startPeriod={from}&endPeriod={to}&format=csvdata&detail=dataonly",
                    self.address
                );
                parse_ecb(&self.ask(&url).await?).context("reading the European Central Bank's table")
            }
            Bank::Cbr => {
                // A day at a time, from the last: the answer for a Sunday is
                // the table in force on it, which names its own day, so the
                // next question is about the day before that one.
                let mut tables = Vec::new();
                let mut day = to;
                while day >= from {
                    let url = format!("{}/scripts/XML_daily_eng.asp?date_req={}", self.address, day.format("%d/%m/%Y"));
                    let table = parse_cbr(&self.ask(&url).await?).context("reading the Bank of Russia's table")?;
                    // The table for a later day than asked would walk the wrong
                    // way for ever.
                    ensure!(table.date <= day, "asked for {day}, the Bank of Russia answered with {}", table.date);
                    let Some(before) = table.date.pred_opt() else { break };
                    day = before;
                    if table.date >= from {
                        tables.push(table);
                    }
                    tokio::time::sleep(COURTESY).await;
                }
                tables.reverse();
                Ok(tables)
            }
        }
    }

    async fn ask(&self, url: &str) -> Result<String> {
        let response = self.client.get(url).timeout(TIMEOUT).send().await.context("asking for the rates")?;
        let status = response.status();
        let bytes = response.bytes().await.context("reading the rates")?;
        ensure!(status.is_success(), "the bank answered {status}");
        // Everything read out of either answer is ASCII - codes, digits,
        // dates - so a name in another encoding must not cost the table.
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Reads the European Central Bank's answer: a line per currency and day.
///
/// An empty answer is a stretch of days with no table, which is what a weekend
/// asked about alone comes to.
fn parse_ecb(body: &str) -> Result<Vec<Table>> {
    let mut lines = body.lines().filter(|line| !line.trim().is_empty());
    let Some(header) = lines.next() else { return Ok(Vec::new()) };
    let header: Vec<&str> = header.trim_start_matches('\u{feff}').split(',').collect();
    let column = |name: &str| {
        header
            .iter()
            .position(|column| *column == name)
            .with_context(|| format!("the answer has no {name} column"))
    };
    let (currency, home, day, value) = (column("CURRENCY")?, column("CURRENCY_DENOM")?, column("TIME_PERIOD")?, column("OBS_VALUE")?);

    let mut tables: std::collections::BTreeMap<NaiveDate, Table> = std::collections::BTreeMap::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        let cell = |index: usize| cells.get(index).copied().with_context(|| format!("a line is cut short: {line:?}"));
        // A day a currency was not quoted on is published as not a number.
        let figure = cell(value)?.trim();
        if figure.is_empty() || figure == "NaN" {
            continue;
        }
        let date: NaiveDate = cell(day)?.parse().with_context(|| format!("not a date in {line:?}"))?;
        // Units of the currency to one of the bank's own.
        tables
            .entry(date)
            .or_insert_with(|| Table { date, rates: Vec::new() })
            .rates
            .push((code(cell(home)?)?, code(cell(currency)?)?, decimal(figure)?));
    }
    Ok(tables.into_values().collect())
}

/// Reads the Bank of Russia's answer: one day's table.
fn parse_cbr(body: &str) -> Result<Table> {
    let date = between(body, "<ValCurs Date=\"", "\"").context("the answer carries no date")?;
    let date = NaiveDate::parse_from_str(date, "%d.%m.%Y").with_context(|| format!("{date:?} is not a date"))?;
    let mut rates = Vec::new();
    for quoted in body.split("<Valute ").skip(1) {
        let currency = between(quoted, "<CharCode>", "</CharCode>").context("a currency with no code")?;
        // The figure is for `Nominal` units - a hundred yen, ten thousand
        // rupiah. The bank's own figure for one is taken where it gives it:
        // dividing again would add digits it did not publish.
        let rate = match between(quoted, "<VunitRate>", "</VunitRate>") {
            Some(per_unit) => decimal(&per_unit.replace(',', "."))?,
            None => {
                let value = decimal(&between(quoted, "<Value>", "</Value>").context("a currency with no figure")?.replace(',', "."))?;
                let nominal = decimal(between(quoted, "<Nominal>", "</Nominal>").context("a currency with no nominal")?)?;
                value
                    .checked_div(nominal)
                    .with_context(|| format!("{currency} is quoted per nothing"))?
                    .round_dp(SCALE)
            }
        };
        rates.push((code(currency)?, Bank::Cbr.home().to_string(), rate));
    }
    ensure!(!rates.is_empty(), "the answer lists no currencies");
    Ok(Table { date, rates })
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let to = text[from..].find(end)? + from;
    Some(&text[from..to])
}

fn code(text: &str) -> Result<String> {
    let text = text.trim();
    ensure!(
        text.len() == 3 && text.chars().all(|c| c.is_ascii_uppercase()),
        "{text:?} is not a currency code"
    );
    Ok(text.to_string())
}

fn decimal(text: &str) -> Result<Decimal> {
    let figure: Decimal = text.trim().parse().with_context(|| format!("{text:?} is not a number"))?;
    ensure!(figure > Decimal::ZERO, "a rate of {figure}");
    Ok(figure)
}

/// The stretches of days to ask about, in the order to ask: from what is kept
/// up to today, and then back from it to the first day wanted, each in chunks
/// that leave no hole behind if the next one fails.
fn missing(kept: Option<(NaiveDate, NaiveDate)>, wanted_from: NaiveDate, today: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let mut stretches = Vec::new();
    // Nothing yet: all of it is behind tomorrow, so the newest days come first
    // and the money of this month is readable before that of two years ago.
    let (oldest, newest) = kept.unwrap_or((today + Days::new(1), today));
    let mut from = newest + Days::new(1);
    while from <= today {
        let to = (from + Days::new(CHUNK_DAYS - 1)).min(today);
        stretches.push((from, to));
        from = to + Days::new(1);
    }
    if kept.is_none() || wanted_from + Days::new(QUIET_DAYS) < oldest {
        let mut to = oldest - Days::new(1);
        while to >= wanted_from {
            let from = (to - Days::new(CHUNK_DAYS - 1)).max(wanted_from);
            stretches.push((from, to));
            to = from - Days::new(1);
        }
    }
    stretches
}

/// Fetches every table the server does not have, and answers how many days it
/// kept.
///
/// `today` is the server's date, like every "today" here (ADR 0003).
pub async fn fetch(pool: &PgPool, feed: &Feed, today: NaiveDate) -> Result<usize> {
    // The first day anybody's money is dated on, and the table in force on it,
    // which is an earlier day's. With no money there is nothing to convert,
    // and the last table is enough to show it works.
    let first: Option<NaiveDate> = sqlx::query_scalar(
        "SELECT least((SELECT min(greatest(t.effective_from, (SELECT min(date) FROM workdays))) FROM pay_terms t),
                      (SELECT min(date) FROM piece_work),
                      (SELECT min(date) FROM adjustments))",
    )
    .fetch_one(pool)
    .await?;
    let wanted_from = (first.unwrap_or(today).min(today) - Days::new(QUIET_DAYS)).max(today - Days::new(FURTHEST_BACK_DAYS));
    let kept: (Option<NaiveDate>, Option<NaiveDate>) = sqlx::query_as("SELECT min(effective_from), max(effective_from) FROM exchange_rates WHERE source = $1")
        .bind(feed.bank.source())
        .fetch_one(pool)
        .await?;

    let mut days = 0;
    for (from, to) in missing(kept.0.zip(kept.1), wanted_from, today) {
        let tables = feed.tables(from, to).await.with_context(|| format!("{} for {from} to {to}", feed.bank))?;
        days += keep(pool, feed.bank, &tables).await?;
    }
    Ok(days)
}

/// Writes tables down, whole or not at all.
async fn keep(pool: &PgPool, bank: Bank, tables: &[Table]) -> Result<usize> {
    let (mut dates, mut currencies, mut quotes, mut rates) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for table in tables {
        for (currency, quote, rate) in &table.rates {
            dates.push(table.date);
            currencies.push(currency.clone());
            quotes.push(quote.clone());
            rates.push(rate.round_dp(SCALE));
        }
    }
    let kept: Vec<NaiveDate> = sqlx::query_scalar(
        "INSERT INTO exchange_rates (effective_from, currency, quote, rate, source)
         SELECT date, currency, quote, rate, $5
         FROM unnest($1::date[], $2::text[], $3::text[], $4::numeric[]) AS t (date, currency, quote, rate)
         WHERE rate > 0
         ON CONFLICT (source, effective_from, currency, quote) WHERE source <> 'entered' DO NOTHING
         RETURNING effective_from",
    )
    .bind(dates)
    .bind(currencies)
    .bind(quotes)
    .bind(rates)
    .bind(bank.source())
    .fetch_all(pool)
    .await?;
    Ok(kept.into_iter().collect::<BTreeSet<_>>().len())
}

/// Keeps the tables of `bank` up to date for as long as the server runs.
pub fn run(pool: PgPool, bank: Bank, recorder: std::sync::Arc<Recorder>) {
    let feed = Feed::new(bank);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let fetched = fetch(&pool, &feed, Utc::now().date_naive()).await;
            recorder.record_run(Task::RateFetch, fetched.is_ok());
            match fetched {
                Ok(0) => {}
                Ok(days) => tracing::info!(%bank, days, "kept new exchange rates"),
                // The rates already kept go on being used, and the screen says
                // what day they are of.
                Err(error) => tracing::warn!(%bank, error = format!("{error:#}"), "could not fetch exchange rates; will ask again"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().expect("a calendar date")
    }

    #[test]
    fn a_bank_is_named_in_the_environment() {
        assert_eq!("ECB".parse::<Bank>().unwrap(), Bank::Ecb);
        assert_eq!(" cbr ".parse::<Bank>().unwrap(), Bank::Cbr);
        let error = "fed".parse::<Bank>().unwrap_err().to_string();
        assert!(error.contains("ecb or cbr"), "{error}");
    }

    #[test]
    fn the_european_table_is_units_to_a_euro() {
        let body = "KEY,FREQ,CURRENCY,CURRENCY_DENOM,EXR_TYPE,EXR_SUFFIX,TIME_PERIOD,OBS_VALUE\r\n\
                    EXR.D.JPY.EUR.SP00.A,D,JPY,EUR,SP00,A,2026-12-23,182.33\r\n\
                    EXR.D.JPY.EUR.SP00.A,D,JPY,EUR,SP00,A,2026-12-24,NaN\r\n\
                    EXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,2026-12-23,1.1786\r\n\
                    EXR.D.USD.EUR.SP00.A,D,USD,EUR,SP00,A,2026-12-24,1.1787\r\n";
        let tables = parse_ecb(body).unwrap();
        let euro = |quote: &str, rate: &str| ("EUR".to_string(), quote.to_string(), rate.parse::<Decimal>().unwrap());
        assert_eq!(
            tables,
            [
                Table {
                    date: date("2026-12-23"),
                    rates: vec![euro("JPY", "182.33"), euro("USD", "1.1786")]
                },
                Table {
                    date: date("2026-12-24"),
                    rates: vec![euro("USD", "1.1787")]
                },
            ]
        );
        assert_eq!(parse_ecb("").unwrap(), [], "a weekend has no table, which is not an error");
    }

    #[test]
    fn the_russian_table_is_roubles_to_one_unit() {
        let body = r#"<?xml version="1.0" encoding="windows-1251"?><ValCurs Date="30.12.2026" name="Foreign Currency Market"><Valute ID="R01035"><CharCode>GBP</CharCode><Nominal>1</Nominal><Value>107,9315</Value><VunitRate>107,9315</VunitRate></Valute><Valute ID="R01820"><CharCode>JPY</CharCode><Nominal>100</Nominal><Value>53,5948</Value></Valute></ValCurs>"#;
        let table = parse_cbr(body).unwrap();
        assert_eq!(table.date, date("2026-12-30"));
        let rouble = |currency: &str, rate: &str| (currency.to_string(), "RUB".to_string(), rate.parse::<Decimal>().unwrap());
        assert_eq!(table.rates, [rouble("GBP", "107.9315"), rouble("JPY", "0.535948")]);
    }

    #[test]
    fn an_answer_that_is_not_a_table_is_an_error() {
        // A maintenance page read as "nothing new" is how rates stop arriving
        // with nobody told.
        assert!(parse_ecb("<html>Service unavailable</html>").is_err());
        assert!(parse_cbr("<html>Service unavailable</html>").is_err());
        assert!(parse_cbr(r#"<ValCurs Date="30.12.2026" name="Foreign Currency Market"></ValCurs>"#).is_err());
    }

    #[test]
    fn what_is_missing_is_asked_for_without_leaving_a_hole() {
        let today = date("2026-12-30");
        // Nothing kept: the newest days first, and back from there.
        let all = missing(None, date("2026-07-01"), today);
        assert_eq!(all.first(), Some(&(date("2026-09-30"), today)));
        assert_eq!(all.last(), Some(&(date("2026-07-01"), date("2026-09-29"))));
        for pair in all.windows(2) {
            assert_eq!(pair[1].1 + Days::new(1), pair[0].0, "each ends where the one before began: {all:?}");
        }

        // Up to date, and it reaches back far enough.
        let kept = |from: &str, to: &str| Some((date(from), date(to)));
        assert_eq!(missing(kept("2026-07-01", "2026-12-30"), date("2026-07-01"), today), []);
        // A server that was off for a week.
        assert_eq!(
            missing(kept("2026-07-01", "2026-12-23"), date("2026-07-01"), today),
            [(date("2026-12-24"), today)]
        );
        // Somebody's older history was imported since.
        assert_eq!(
            missing(kept("2026-07-01", "2026-12-30"), date("2026-05-01"), today),
            [(date("2026-05-01"), date("2026-06-30"))]
        );
        // The first days of a year have no table, and are not asked about for
        // ever.
        assert_eq!(missing(kept("2026-01-12", "2026-12-30"), date("2026-01-01"), today), []);
    }
}
