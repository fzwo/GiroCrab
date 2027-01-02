//! Adds up the bookings of a filter per period and group: which entries count, as what and in
//! which currency, and how many bookings they come from; and names the entries behind a number.
//! The periods, what a group is, its name and the order of the groups are the caller's
//! (`grouping.rs`).

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use crate::error::CoreError;
use crate::merchants::FlowKind;
use crate::models::{BookingFilter, FlowSide, KpiSide, kpi_side};
use crate::vault::Vault;
use crate::vault::bookings::{GroupedEntry, net_currency, totals_set};

/// Counts bookings whose entries follow each other.
#[derive(Default)]
pub(crate) struct Distinct {
    last: Option<i64>,
    pub(crate) count: u32,
}

impl Distinct {
    fn add(&mut self, id: i64) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.count += 1;
        }
    }
}

/// Counts bookings with neutral entries only; the entries of a booking follow each other.
#[derive(Default)]
pub(crate) struct Neutral {
    last: Option<i64>,
    is_counted: bool,
    pub(crate) count: u32,
}

impl Neutral {
    fn see(&mut self, id: i64, is_neutral: bool) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.is_counted = is_neutral;
            self.count += u32::from(is_neutral);
        } else if self.is_counted && !is_neutral {
            self.is_counted = false;
            self.count -= 1;
        }
    }
}

/// A period with both days in it. Its bounds work like `date_from` and `date_to` of a
/// `BookingFilter`, so it holds the bookings that filter lists; an empty one is open.
#[derive(Clone, Copy, Default)]
pub(crate) struct DateSpan<'a> {
    pub(crate) from: &'a str,
    pub(crate) to: &'a str,
}

impl DateSpan<'_> {
    fn holds(&self, date: &str) -> bool {
        self.from <= date && (self.to.is_empty() || date <= self.to)
    }
}

/// The figures an entry can count in, in one at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Figure {
    Income,
    Expenses,
    Invested,
}

/// What an entry is in the sums.
#[derive(Clone, Copy)]
enum Role {
    /// Left out: not in the currency of the sums.
    OtherCurrency,
    Neutral,
    /// In this figure, with the cents it adds.
    Counted(Figure, i64),
}

impl Role {
    fn of(e: &GroupedEntry<'_>) -> Self {
        match (kpi_side(e.flow, e.share), e.flow) {
            (KpiSide::Neutral, _) => Self::Neutral,
            (KpiSide::Income, _) => Self::Counted(Figure::Income, e.share),
            (KpiSide::Expense, FlowKind::Investment) => Self::Counted(Figure::Invested, -e.share),
            (KpiSide::Expense, _) => Self::Counted(Figure::Expenses, -e.share),
        }
    }
}

/// An entry behind a number (`Vault::counted_parts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CountedPart {
    pub(crate) booking_id: i64,
    /// Empty: the whole booking.
    pub(crate) part_uuid: String,
    /// Its share with the sign it has in the number: spending is positive, a refund negative.
    pub(crate) cents: i64,
}

/// Counts bookings by the figures their entries are in; the entries of a booking follow each
/// other. So every choice of figures has its number of different bookings.
#[derive(Default)]
struct ByFigures {
    last: Option<i64>,
    /// The figures of `last`, a bit each.
    figures: usize,
    /// Bookings per combination of figures.
    counts: [u32; 8],
}

impl ByFigures {
    fn add(&mut self, id: i64, figure: Figure) {
        if self.last != Some(id) {
            self.last = Some(id);
            self.figures = 0;
        } else {
            self.counts[self.figures] -= 1;
        }
        self.figures |= 1 << figure as usize;
        self.counts[self.figures] += 1;
    }

    fn any_of(&self, figures: &[Figure]) -> u32 {
        let asked = figures.iter().fold(0, |bits, f| bits | 1 << *f as usize);
        let counts = self.counts.iter().enumerate();
        counts.filter(|(of, _)| of & asked != 0).map(|c| c.1).sum()
    }
}

/// One figure: its money and the bookings it comes from.
#[derive(Default)]
pub(crate) struct Measure {
    bookings: Distinct,
    sum: i64,
    /// Date and id of the newest booking.
    newest: (String, i64),
}

impl Measure {
    fn add(&mut self, e: &GroupedEntry<'_>, cents: i64) {
        self.bookings.add(e.booking_id);
        self.sum += cents;
        if (e.date, e.booking_id) > (self.newest.0.as_str(), self.newest.1) {
            self.newest.0.clear();
            self.newest.0.push_str(e.date);
            self.newest.1 = e.booking_id;
        }
    }

    /// Bookings with an entry in it; a split booking counts once.
    pub(crate) fn booking_count(&self) -> u32 {
        self.bookings.count
    }

    pub(crate) fn sum_cents(&self) -> i64 {
        self.sum
    }

    /// Date and id of its newest booking; `None` if nothing counts in it. The larger one is the
    /// newest of two measures.
    pub(crate) fn newest(&self) -> Option<(&str, i64)> {
        (self.bookings.count > 0).then_some((self.newest.0.as_str(), self.newest.1))
    }
}

/// What the entries of a selection add up to. A split booking can be in several measures, so
/// their counts do not add up to a number of bookings; `booking_count` has it.
#[derive(Default)]
pub(crate) struct Sums {
    pub(crate) income: Measure,
    /// Spending and loan instalments, positive. Refunds reduce it, also below zero.
    pub(crate) expenses: Measure,
    /// Money put into investments, positive. Sale proceeds are neutral and do not reduce it.
    pub(crate) invested: Measure,
    bookings: ByFigures,
}

/// `Sums` of one side.
pub(crate) struct SideSums {
    pub(crate) booking_count: u32,
    pub(crate) sum_cents: i64,
    pub(crate) newest_booking: i64,
}

impl Sums {
    fn add(&mut self, e: &GroupedEntry<'_>, figure: Figure, cents: i64) {
        self.bookings.add(e.booking_id, figure);
        let measure = match figure {
            Figure::Income => &mut self.income,
            Figure::Expenses => &mut self.expenses,
            Figure::Invested => &mut self.invested,
        };
        measure.add(e, cents);
    }

    /// Bookings with an entry in any of `figures`, each once.
    pub(crate) fn booking_count(&self, figures: &[Figure]) -> u32 {
        self.bookings.any_of(figures)
    }

    /// The sums as `FlowSide` splits them: what is invested is an expense there.
    pub(crate) fn side(&self, side: FlowSide) -> SideSums {
        let (expenses, invested) = (&self.expenses, &self.invested);
        match side {
            FlowSide::Income => SideSums {
                booking_count: self.income.booking_count(),
                sum_cents: self.income.sum_cents(),
                newest_booking: self.income.newest().map_or(0, |n| n.1),
            },
            FlowSide::Expenses => SideSums {
                booking_count: self.booking_count(&[Figure::Expenses, Figure::Invested]),
                sum_cents: expenses.sum_cents() + invested.sum_cents(),
                newest_booking: expenses.newest().max(invested.newest()).map_or(0, |n| n.1),
            },
        }
    }
}

/// What `Vault::aggregate_bookings` adds up.
pub(crate) struct Aggregation<K> {
    /// The only currency added up (`net_currency`), in upper case; the same for every period.
    pub(crate) currency: String,
    /// Bookings of any period that count nowhere with any entry: once, however many periods they
    /// are in. Those in no period or in a left-out currency are not among them.
    pub(crate) neutral: Neutral,
    /// One for every asked period, in their order.
    pub(crate) spans: Vec<SpanSums<K>>,
}

/// What one period adds up to.
pub(crate) struct SpanSums<K> {
    /// The whole selection: a booking in several groups counts once.
    pub(crate) total: Sums,
    /// Only groups with an entry that counts. In each a booking counts once, also where its parts
    /// lie in several groups below it; so the counts of those do not add up to this one.
    pub(crate) groups: HashMap<K, Sums>,
    neutral: Neutral,
    /// Bookings left out because their currency is not the one of the sums (#569), by that
    /// currency in upper case.
    pub(crate) other_currencies: BTreeMap<String, Distinct>,
}

impl<K> SpanSums<K> {
    fn new() -> Self {
        Self {
            total: Sums::default(),
            groups: HashMap::new(),
            neutral: Neutral::default(),
            other_currencies: BTreeMap::new(),
        }
    }

    /// Bookings that count on neither side with any entry.
    pub(crate) fn neutral_count(&self) -> u32 {
        self.neutral.count
    }

    /// All bookings of `other_currencies`; the parts of a split one share its currency.
    pub(crate) fn other_currency_count(&self) -> u32 {
        self.other_currencies.values().map(|d| d.count).sum()
    }
}

impl Vault {
    /// Adds up the entries of `filter`, each in every group `keys` names, for every period of
    /// `spans`. Each is what its period gives alone, also where they overlap. The dates of
    /// `filter` apply, too; they also limit what is read. A side in `filter` drops entries
    /// before anything is counted, the neutral ones included.
    ///
    /// Several levels: `keys` names the group of each, `[category, subcategory]`. A name that
    /// means something else below another group has to contain that group. The same key twice
    /// counts once. A key that is an `Option` belongs in an array as well: alone, its `None` is no
    /// group at all.
    ///
    /// "Others": which groups are left out is known only after a first run. In a second one
    /// `keys` names one common key for them, and for the rest nothing or what it did before. The
    /// sums of a single run cannot be added up instead: a split booking would count repeatedly.
    pub(crate) fn aggregate_bookings<K: Eq + Hash, I: IntoIterator<Item = K>>(
        &self,
        db: &rusqlite::Connection,
        filter: &BookingFilter,
        spans: &[DateSpan<'_>],
        keys: impl Fn(&GroupedEntry<'_>) -> I,
    ) -> Result<Aggregation<K>, CoreError> {
        let mut out = Aggregation {
            currency: String::new(),
            neutral: Neutral::default(),
            spans: spans.iter().map(|_| SpanSums::new()).collect(),
        };
        let mut named: Vec<K> = Vec::new();
        out.currency = self.visit_roles(db, filter, spans, |i, e, role| {
            let sums = &mut out.spans[i];
            let is_neutral = match role {
                Role::OtherCurrency => {
                    let currency = e.currency.to_ascii_uppercase();
                    let bookings = sums.other_currencies.entry(currency).or_default();
                    bookings.add(e.booking_id);
                    return;
                }
                Role::Neutral => true,
                Role::Counted(..) => false,
            };
            sums.neutral.see(e.booking_id, is_neutral);
            // the same entry in the next period changes nothing
            out.neutral.see(e.booking_id, is_neutral);
            if let Role::Counted(figure, cents) = role {
                sums.total.add(e, figure, cents);
                for key in keys(e) {
                    if !named.contains(&key) {
                        named.push(key);
                    }
                }
                for key in named.drain(..) {
                    sums.groups.entry(key).or_default().add(e, figure, cents);
                }
            }
        })?;
        Ok(out)
    }

    /// The entries behind one number of `aggregate_bookings`: what `group` has in any of `figures`
    /// in `span`, without a group the total. Each comes once. Their cents add up to the number,
    /// and their different bookings are its count (`Sums::booking_count`).
    ///
    /// Pass the same `keys` and `filter` as for the number, for "others" those of the second run:
    /// with others the list is a different or an empty one, without an error. Entries of one
    /// booking follow each other, otherwise in no set order.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "for the reports; remove with them")
    )]
    pub(crate) fn counted_parts<K: Eq, I: IntoIterator<Item = K>>(
        &self,
        db: &rusqlite::Connection,
        filter: &BookingFilter,
        span: DateSpan<'_>,
        keys: impl Fn(&GroupedEntry<'_>) -> I,
        group: Option<&K>,
        figures: &[Figure],
    ) -> Result<Vec<CountedPart>, CoreError> {
        let mut out = Vec::new();
        self.visit_roles(db, filter, &[span], |_, e, role| match role {
            Role::Counted(f, cents)
                if figures.contains(&f)
                    && group.is_none_or(|g| keys(e).into_iter().any(|k| k == *g)) =>
            {
                out.push(CountedPart {
                    booking_id: e.booking_id,
                    part_uuid: e.part_uuid.to_string(),
                    cents,
                });
            }
            _ => {}
        })?;
        Ok(out)
    }

    /// Calls `visit` with every entry of `filter` that is in the totals, for each of `spans` that
    /// has its day: the index of the period, the entry and what it is there. Decides alone what
    /// counts, for the sums and for the entries behind them. Returns the currency of the sums.
    fn visit_roles(
        &self,
        db: &rusqlite::Connection,
        filter: &BookingFilter,
        spans: &[DateSpan<'_>],
        mut visit: impl FnMut(usize, &GroupedEntry<'_>, Role),
    ) -> Result<String, CoreError> {
        let scope = totals_set(db, filter)?;
        let currency = net_currency(db, filter)?.to_ascii_uppercase();
        // which periods hold the day of the last entry, looked up again when the day changes
        let periods_of = |day: &str, at: &mut Vec<usize>| {
            at.clear();
            at.extend((0..spans.len()).filter(|&i| spans[i].holds(day)));
        };
        let (mut day, mut at) = (String::new(), Vec::new());
        periods_of(&day, &mut at);
        self.visit_kept_entries(db, filter, |e| {
            if !scope.has(e.account_id) {
                return;
            }
            // also within one account: a loan lists rates paid in another currency
            let is_other = !e.currency.is_empty() && !e.currency.eq_ignore_ascii_case(&currency);
            let role = if is_other {
                Role::OtherCurrency
            } else {
                Role::of(&e)
            };
            if day != e.date {
                day.clear();
                day.push_str(e.date);
                periods_of(&day, &mut at);
            }
            for &i in &at {
                visit(i, &e, role);
            }
        })?;
        Ok(currency)
    }
}

#[cfg(test)]
mod tests;
