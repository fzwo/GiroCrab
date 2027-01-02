//! The entries behind a number.

use super::levels::{Cell, Row, SPANS, generated, money_and_bookings, whole, with_others};
use super::*;
use crate::grouping::{BookingGroupKey, Key, Lookup};

const FIGURES: [Figure; 3] = [Figure::Income, Figure::Expenses, Figure::Invested];

fn sorted(parts: Vec<CountedPart>) -> Vec<(i64, String, i64)> {
    let mut out: Vec<_> = parts
        .into_iter()
        .map(|p| (p.booking_id, p.part_uuid, p.cents))
        .collect();
    out.sort();
    out
}

fn part_uuids(w: &World, booking: i64) -> Vec<String> {
    let splits = w.v.list_transaction_splits(booking).unwrap();
    splits.into_iter().map(|s| s.uuid).collect()
}

/// The second example of the request: "others" is one booking and three parts of it.
#[test]
fn behind_others_are_the_parts_of_the_split_booking() {
    let w = world("agg-parts-others");
    let first = w.book("2026-01-05", -5_00, w.fun);
    let second = w.book("2026-01-06", -5_00, w.fun);
    let parts = [
        (w.food, -10_00),
        (w.loan, -10_00),
        (w.food, -10_00),
        (w.funds, -7_00),
    ];
    let split = w.split("2026-01-07", &parts);
    w.book("2026-02-01", -9_00, w.food);
    let uuids = part_uuids(&w, split);

    let db = w.v.db().unwrap();
    let all = BookingFilter::default();
    let month = DateSpan {
        from: "2026-01-01",
        to: "2026-01-31",
    };
    let behind = |group: Option<&bool>, figure| {
        let is_other = |e: &GroupedEntry<'_>| [e.category_id != Some(w.fun)];
        let parts =
            w.v.counted_parts(&db, &all, month, is_other, group, &[figure]);
        sorted(parts.unwrap())
    };
    let named = |range: std::ops::Range<usize>, cents| {
        let mut out: Vec<_> = uuids[range]
            .iter()
            .map(|u| (split, u.clone(), cents))
            .collect();
        out.sort();
        out
    };
    let plain = [(first, String::new(), 5_00), (second, String::new(), 5_00)];
    assert_eq!(behind(Some(&true), Figure::Expenses), named(0..3, 10_00));
    assert_eq!(behind(Some(&true), Figure::Invested), named(3..4, 7_00));
    assert_eq!(behind(Some(&false), Figure::Expenses), plain);
    assert_eq!(behind(Some(&true), Figure::Income), []);
    let both = [plain.to_vec(), named(0..3, 10_00)].concat();
    assert_eq!(behind(None, Figure::Expenses), both);
}

/// A refund is behind the expenses with the other sign; what is neutral, in another currency or
/// outside the totals is behind nothing.
#[test]
fn behind_a_number_is_only_what_it_counts() {
    let w = world("agg-parts-counted");
    let club = insert_account(&w.v, "Verein", AccountKind::Checking, "EUR", 0, "", None);
    w.v.set_account_include_in_total(club, false).unwrap();
    let pay = w.book("2026-01-02", 1_000_00, w.pay);
    let bought = w.book("2026-01-03", -80_00, w.food);
    let back = w.book("2026-01-04", 20_00, w.food);
    let plan = w.book("2026-01-05", -100_00, w.funds);
    w.book("2026-01-06", -200_00, w.own);
    w.book("2026-01-07", 300_00, w.funds);
    w.book_on(w.dollar, "USD", "2026-01-08", -40_00, Some(w.food), "");
    w.book_on(club, "EUR", "2026-01-08", -3_00, Some(w.food), "");
    w.v.link_refund(back, String::new(), bought, String::new())
        .unwrap();
    let filter = BookingFilter {
        respect_in_total: true,
        ..Default::default()
    };
    for (net_refunds, food) in [(false, [80_00, -20_00]), (true, [60_00, 0])] {
        w.v.set_net_refunds_in_stats(net_refunds).unwrap();
        let db = w.v.db().unwrap();
        let got = FIGURES.map(|figure| {
            let everything = DateSpan::default();
            let parts =
                w.v.counted_parts(&db, &filter, everything, |_| [()], None, &[figure]);
            sorted(parts.unwrap())
        });
        let whole = |id, cents| (id, String::new(), cents);
        assert_eq!(got[0], [whole(pay, 1_000_00)]);
        assert_eq!(got[1], [whole(bought, food[0]), whole(back, food[1])]);
        assert_eq!(got[2], [whole(plan, 100_00)]);
    }
}

/// For every cell of a report: the entries the test finds itself, and they add up to the number.
#[test]
fn the_entries_behind_every_generated_number_add_up_to_it() {
    let g = generated("agg-parts-generated");
    let (mut cells, mut splits) = (0, 0);
    for net_refunds in [false, true] {
        g.w.v.set_net_refunds_in_stats(net_refunds).unwrap();
        let lookup = Lookup::load(&g.w.v.db().unwrap(), BookingGroupBy::Category).unwrap();
        for hidden in [HashSet::new(), g.hidden(&lookup)] {
            let keys = |e: &GroupedEntry<'_>| with_others(&lookup, &hidden, e);
            let spans = SPANS.map(|(from, to)| DateSpan { from, to });
            let all = BookingFilter::default();
            let db = g.w.v.db().unwrap();
            let sums = g.w.v.aggregate_bookings(&db, &all, &spans, keys).unwrap();
            let mut got: Vec<HashMap<Option<Row>, Cell>> = Vec::new();
            for (sums, span) in sums.spans.iter().zip(spans) {
                let rows = sums.groups.iter().map(|(row, s)| (Some(row.clone()), s));
                let rows = rows.chain([(None, &sums.total)]);
                let cells = rows.map(|(row, sums)| {
                    let cell = FIGURES.map(|figure| {
                        let group = row.as_ref();
                        let parts = g.w.v.counted_parts(&db, &all, span, keys, group, &[figure]);
                        sorted(parts.unwrap())
                    });
                    let numbers = super::levels::figures(sums);
                    assert_eq!(money_and_bookings(&cell), numbers, "{row:?}");
                    (row, cell)
                });
                got.push(cells.collect());
            }
            drop(db);
            for (got, span) in got.iter().zip(SPANS) {
                let mut want = g.expected(&hidden, span);
                want.values_mut().flatten().for_each(|parts| parts.sort());
                assert_eq!(*got, want, "{span:?}");
                cells += want.len() * 3;
                let parts = want[&None].iter().flatten();
                splits += parts.filter(|p| !p.1.is_empty()).count();
            }
            // a group nothing is in
            let nothing = Row::Group(whole(-1));
            let parts = {
                let db = g.w.v.db().unwrap();
                let (span, figure) = (DateSpan::default(), Figure::Expenses);
                g.w.v
                    .counted_parts(&db, &all, span, keys, Some(&nothing), &[figure])
            };
            assert_eq!(parts.unwrap(), []);
        }
    }
    assert!(cells > 500 && splits > 500, "{cells} {splits}");
}

/// A key named on two levels is one group, and its entries are behind it once.
#[test]
fn an_entry_is_behind_a_key_named_twice_only_once() {
    let w = world("agg-parts-twice");
    let id = w.book_on(w.giro, "EUR", "2026-01-08", -7_00, None, "");
    let db = w.v.db().unwrap();
    let lookup = Lookup::load(&db, BookingGroupBy::Category).unwrap();
    let keys = |e: &GroupedEntry<'_>| super::levels::two_levels(&lookup, e);
    let (all, span) = (BookingFilter::default(), DateSpan::default());
    let group = Some(&Key::Uncategorized);
    let parts =
        w.v.counted_parts(&db, &all, span, keys, group, &[Figure::Expenses]);
    assert_eq!(sorted(parts.unwrap()), [(id, String::new(), 7_00)]);
}

/// Keys repeated with another between them are one group each; without any key an entry is still
/// in the total and behind it.
#[test]
fn repeated_keys_count_once_and_no_key_counts_in_the_total() {
    let w = world("agg-parts-keys");
    w.split(
        "2026-01-05",
        &[(w.food, -3_00), (w.food, -3_00), (w.own, -1_00)],
    );
    let db = w.v.db().unwrap();
    let (all, span) = (BookingFilter::default(), DateSpan::default());
    for named in [vec![1, 2, 1], vec![]] {
        let keys = |_: &GroupedEntry<'_>| named.clone();
        let out =
            w.v.aggregate_bookings(&db, &all, &[span, span], keys)
                .unwrap();
        for sums in &out.spans {
            assert_eq!(sums.groups.len(), if named.is_empty() { 0 } else { 2 });
            for sums in sums.groups.values().chain([&sums.total]) {
                assert_eq!(super::levels::figures(sums)[1], (6_00, 1));
            }
        }
        for group in named.iter().map(Some).chain([None]) {
            let parts =
                w.v.counted_parts(&db, &all, span, keys, group, &[Figure::Expenses]);
            let cents: Vec<_> = parts.unwrap().iter().map(|p| p.cents).collect();
            assert_eq!(cents, [3_00, 3_00], "{group:?} of {named:?}");
        }
    }
}

/// The expense side of the app's groups is expenses and invested together: one call, each entry
/// once, also where a booking has parts in both.
#[test]
fn several_figures_are_behind_the_expense_side_of_a_group() {
    let g = generated("agg-parts-side");
    let (v, all) = (&g.w.v, BookingFilter::default());
    v.set_net_refunds_in_stats(true).unwrap();
    let (side, both) = (FlowSide::Expenses, [Figure::Expenses, Figure::Invested]);
    let mut mixed = 0;
    for by in [BookingGroupBy::Category, BookingGroupBy::Account] {
        let groups = v.group_bookings(all.clone(), by, side).unwrap().groups;
        assert!(!groups.is_empty());
        let db = v.db().unwrap();
        let lookup = Lookup::load(&db, BookingGroupBy::Category).unwrap();
        let keys = |e: &GroupedEntry<'_>| {
            [
                lookup.category_key(None, e.category_id),
                Key::Account(e.account_id),
            ]
        };
        for group in groups {
            let key = match group.key {
                BookingGroupKey::Category { category_id, .. } => whole(category_id),
                BookingGroupKey::Account { account_id } => Key::Account(account_id),
                _ => Key::Uncategorized,
            };
            let behind = |figures: &[Figure]| {
                let span = DateSpan::default();
                let parts = v.counted_parts(&db, &all, span, keys, Some(&key), figures);
                sorted(parts.unwrap())
            };
            let parts = behind(&both);
            let bookings: HashSet<i64> = parts.iter().map(|p| p.0).collect();
            let cents: i64 = parts.iter().map(|p| p.2).sum();
            let number = (group.sum_cents, group.booking_count);
            assert_eq!((cents, bookings.len() as u32), number, "{key:?}");
            let entries: HashSet<_> = parts.iter().map(|p| (p.0, &p.1)).collect();
            assert_eq!(entries.len(), parts.len());
            let [spent, invested] = both.map(|figure| behind(&[figure]).len());
            assert_eq!(spent + invested, parts.len());
            mixed += u32::from(spent > 0 && invested > 0);
            assert_eq!(behind(&[]), []);
            assert_eq!(behind(&[Figure::Expenses; 2]).len(), spent, "asked twice");
        }
    }
    assert!(mixed > 0);
}
