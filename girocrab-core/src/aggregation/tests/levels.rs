//! Categories with their subcategories, and "others" for the rows left out.

use super::*;
use crate::grouping::{Key, Lookup};

/// A row of a report over two levels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Row {
    Group(Key),
    /// The rows left out below a category; `None`: the categories left out.
    Others(Option<i64>),
}

/// The category and the subcategory of an entry. What is in the category itself has a row of
/// its own (`direct`), and so has what has no category.
pub(super) fn two_levels(lookup: &Lookup, e: &GroupedEntry<'_>) -> [Key; 2] {
    let top = lookup.category_key(None, e.category_id);
    let sub = match top {
        Key::Category { id, .. } => lookup.category_key(Some(id), e.category_id),
        _ => top.clone(),
    };
    [top, sub]
}

/// The same rows with "others" for those in `hidden`; a category left out takes its
/// subcategories with it.
pub(super) fn with_others(
    lookup: &Lookup,
    hidden: &HashSet<Key>,
    e: &GroupedEntry<'_>,
) -> Vec<Row> {
    let [top, sub] = two_levels(lookup, e);
    if hidden.contains(&top) {
        return vec![Row::Others(None)];
    }
    let sub = match top {
        Key::Category { id, .. } if hidden.contains(&sub) => Row::Others(Some(id)),
        _ => Row::Group(sub),
    };
    vec![Row::Group(top), sub]
}

pub(super) fn below(w: &World, name: &str, parent: i64) -> i64 {
    w.v.create_category(name.into(), Some(parent), "tag".into(), "#808080".into())
        .unwrap()
}

pub(super) fn figures(s: &Sums) -> Figures {
    [&s.income, &s.expenses, &s.invested].map(|m| (m.sum_cents(), m.booking_count()))
}

fn expenses<K>(groups: &HashMap<K, Sums>, key: &K) -> (i64, u32)
where
    K: Eq + Hash,
{
    figures(&groups[key])[1]
}

pub(super) fn whole(id: i64) -> Key {
    Key::Category { id, direct: false }
}

#[test]
fn a_split_booking_counts_once_in_its_category_and_in_each_subcategory() {
    let w = world("agg-levels");
    let (bread, fruit) = (below(&w, "Brot", w.food), below(&w, "Obst", w.food));
    let apples = below(&w, "Äpfel", fruit);
    w.book("2026-01-05", -1_00, w.food);
    w.book("2026-01-06", -2_00, bread);
    w.split(
        "2026-01-07",
        &[
            (bread, -10_00),
            (fruit, -20_00),
            (apples, -5_00),
            (w.food, -3_00),
            (w.fun, -4_00),
        ],
    );
    w.book_on(w.giro, "EUR", "2026-01-08", -7_00, None, "");

    let db = w.v.db().unwrap();
    let lookup = Lookup::load(&db, BookingGroupBy::Category).unwrap();
    let all = BookingFilter::default();
    let out =
        w.v.aggregate_bookings(&db, &all, &[DateSpan::default()], |e| {
            two_levels(&lookup, e)
        })
        .unwrap();
    let got = &out.spans[0];
    let direct = |id| Key::Category { id, direct: true };
    let want = [
        (whole(w.food), (41_00, 3)), // not the 5 its rows below add up to
        (direct(w.food), (4_00, 2)),
        (whole(bread), (12_00, 2)),
        (whole(fruit), (25_00, 1)),
        (whole(w.fun), (4_00, 1)),
        (direct(w.fun), (4_00, 1)),
        (Key::Uncategorized, (7_00, 1)), // named on both levels, counted once
    ];
    for (key, figures) in &want {
        assert_eq!(expenses(&got.groups, key), *figures, "{key:?}");
    }
    assert_eq!(got.groups.len(), want.len());
    assert_eq!(figures(&got.total)[1], (52_00, 4));
}

/// The second example of the request: A has two bookings, a third one lies in B, C and D.
#[test]
fn others_count_a_booking_split_across_them_once() {
    let w = world("agg-others");
    let category = |name| {
        let id =
            w.v.create_category(name, None, "tag".into(), "#808080".into());
        let id = id.unwrap();
        w.v.set_category_role(id, Some(CategoryRole::Consumption))
            .unwrap();
        id
    };
    let [a, b, c, d] = ["A", "B", "C", "D"].map(|n| category(n.to_string()));
    w.book("2026-01-05", -5_00, a);
    w.book("2026-01-06", -5_00, a);
    w.split("2026-01-07", &[(b, -10_00), (c, -10_00), (d, -10_00)]);

    let db = w.v.db().unwrap();
    let all = BookingFilter::default();
    let month = [DateSpan {
        from: "2026-01-01",
        to: "2026-01-31",
    }];
    let first =
        w.v.aggregate_bookings(&db, &all, &month, |e| [e.category_id])
            .unwrap();
    let first = &first.spans[0];
    // the largest by number of bookings stays
    let mut ranked: Vec<_> = first.groups.iter().collect();
    ranked.sort_by_key(|(_, s)| std::cmp::Reverse(s.expenses.booking_count()));
    let hidden: HashSet<_> = ranked[1..].iter().map(|(k, _)| **k).collect();
    assert_eq!(hidden, [b, c, d].map(Some).into());

    // either only the others, or every row again
    let others = w.v.aggregate_bookings(&db, &all, &month, |e| {
        hidden.contains(&e.category_id).then_some("others")
    });
    let others = &others.unwrap().spans[0];
    assert_eq!(others.groups.len(), 1);
    assert_eq!(expenses(&others.groups, &"others"), (30_00, 1));
    assert_eq!(expenses(&first.groups, &Some(a)), (10_00, 2));
    for total in [&first.total, &others.total] {
        assert_eq!(figures(total)[1], (40_00, 3));
    }
}

/// The entries behind each figure as the test itself finds them: booking, part, cents.
pub(super) type Cell = [Vec<(i64, String, i64)>; 3];

/// An entry of the vault with what the test needs to place it by itself.
struct Fact {
    id: i64,
    part: String,
    day: String,
    category: Option<i64>,
    share: i64,
    is_euro: bool,
}

/// Bookings of two levels, splits, refunds and dollars.
pub(super) struct Generated {
    pub(super) w: World,
    parents: HashMap<i64, i64>,
}

pub(super) const SPANS: [(&str, &str); 6] = [
    ("2025-11-25", "2025-12-24"),
    ("2025-12-25", "2026-01-24"),
    ("2026-01-01", "2026-01-31"),
    ("2026-01-10", "2026-01-10"),
    ("2026-03-01", "2026-03-31"),
    ("", ""),
];

pub(super) fn generated(name: &str) -> Generated {
    let w = world(name);
    let mut parents = HashMap::new();
    for (at, parent) in [w.food, w.food, w.food, w.fun, w.fun, w.funds, w.loan, w.pay]
        .into_iter()
        .enumerate()
    {
        parents.insert(below(&w, &format!("Unter {at}"), parent), parent);
    }
    let mut categories: Vec<i64> = parents.keys().copied().collect();
    categories.extend([w.food, w.food, w.fun, w.pay, w.funds, w.loan, w.own]);
    categories.sort_unstable();
    let mut seed = 4_711_u64;
    let mut next = |below: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % below
    };
    let (mut purchases, mut refunds) = (Vec::new(), Vec::new());
    for _ in 0..500 {
        let start = crate::dates::ymd(2025, 11, 20).unwrap();
        let day = crate::dates::iso(start + crate::dates::days(next(90) as i64));
        let mut entry = || {
            let cents = next(50_000) as i64 + 1;
            let category = categories[next(categories.len() as u64) as usize];
            (category, if next(4) == 0 { cents } else { -cents })
        };
        let parts: Vec<(i64, i64)> = (0..5).map(|_| entry()).collect();
        let (category, cents) = parts[0];
        let mut note = |id: i64, part: String, category: i64, cents: i64| {
            let top = parents.get(&category).unwrap_or(&category);
            if [w.food, w.fun].contains(top) {
                if cents < 0 {
                    &mut purchases
                } else {
                    &mut refunds
                }
                .push((id, part));
            }
        };
        match next(8) {
            0 => {
                w.book_on(w.dollar, "USD", &day, cents, Some(category), "");
            }
            1 => {
                w.book_on(w.giro, "EUR", &day, -cents.abs(), None, "");
            }
            2..=4 if parts.iter().map(|p| p.1).sum::<i64>() != 0 => {
                let id = w.split(&day, &parts);
                for p in w.v.list_transaction_splits(id).unwrap() {
                    note(id, p.uuid, p.category_id.unwrap(), p.amount_cents);
                }
            }
            _ => {
                let id = w.book(&day, cents, category);
                note(id, String::new(), category, cents);
            }
        }
    }
    // whole bookings and parts, on either side
    let (mut of_whole, mut of_part) = (0, 0);
    for ((refund, refund_part), (purchase, part)) in refunds.into_iter().zip(purchases) {
        let count = if part.is_empty() {
            &mut of_whole
        } else {
            &mut of_part
        };
        let link = w.v.link_refund(refund, refund_part, purchase, part);
        *count += u32::from(link.is_ok());
    }
    assert!(of_whole > 10 && of_part > 10, "{of_whole} {of_part}");
    Generated { w, parents }
}

impl Generated {
    fn facts(&self) -> Vec<Fact> {
        let db = self.w.v.db().unwrap();
        let kept = self
            .w
            .v
            .kept_entries(&db, &BookingFilter::default())
            .unwrap();
        let facts = kept.into_iter().map(|e| {
            let (day, category) = db
                .query_row(
                    "SELECT booking_date, CASE ?2 WHEN '' THEN category_id ELSE \
                     (SELECT category_id FROM transaction_splits WHERE uuid = ?2) END \
                     FROM transactions WHERE id = ?1",
                    params![e.booking_id, e.part_uuid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            Fact {
                id: e.booking_id,
                part: e.part_uuid,
                day,
                category,
                share: e.share,
                is_euro: e.currency == "EUR",
            }
        });
        facts.collect()
    }

    /// Every row of a period, and the total under `None`, without the code under test.
    pub(super) fn expected(
        &self,
        hidden: &HashSet<Key>,
        (from, to): (&str, &str),
    ) -> HashMap<Option<Row>, Cell> {
        let w = &self.w;
        let mut out: HashMap<Option<Row>, Cell> = [(None, Cell::default())].into();
        for f in self.facts() {
            let is_inside = *f.day >= *from && (to.is_empty() || *f.day <= *to);
            if !f.is_euro || !is_inside {
                continue;
            }
            let top = f.category.map(|c| *self.parents.get(&c).unwrap_or(&c));
            let (at, cents) = match top {
                Some(t) if t == w.pay => (0, f.share),
                Some(t) if t == w.food || t == w.fun => (1, -f.share),
                Some(t) if t == w.loan && f.share < 0 => (1, -f.share),
                Some(t) if t == w.funds && f.share < 0 => (2, -f.share),
                None => (1, -f.share),
                _ => continue,
            };
            let mut rows = vec![None];
            match (top, f.category) {
                (Some(t), _) if hidden.contains(&whole(t)) => rows.push(Some(Row::Others(None))),
                (Some(t), Some(c)) => {
                    let own = Key::Category {
                        id: c,
                        direct: c == t,
                    };
                    rows.push(Some(Row::Group(whole(t))));
                    rows.push(Some(match hidden.contains(&own) {
                        true => Row::Others(Some(t)),
                        false => Row::Group(own),
                    }));
                }
                _ if hidden.contains(&Key::Uncategorized) => rows.push(Some(Row::Others(None))),
                _ => rows.push(Some(Row::Group(Key::Uncategorized))),
            }
            for row in rows {
                out.entry(row).or_default()[at].push((f.id, f.part.clone(), cents));
            }
        }
        out
    }

    /// What a report with few rows leaves out: all but the two categories and the one
    /// subcategory of each with the largest expenses, over all periods.
    pub(super) fn hidden(&self, lookup: &Lookup) -> HashSet<Key> {
        let db = self.w.v.db().unwrap();
        let filter = BookingFilter::default();
        let everything = [DateSpan::default()];
        let run = |keys: &dyn Fn(&GroupedEntry<'_>) -> Option<Key>, keep: usize| {
            let out = self.w.v.aggregate_bookings(&db, &filter, &everything, keys);
            let mut groups: Vec<_> = out.unwrap().spans.remove(0).groups.into_iter().collect();
            groups.sort_by_key(|(_, s)| std::cmp::Reverse(s.expenses.sum_cents()));
            groups
                .into_iter()
                .skip(keep)
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        let mut out: HashSet<Key> = run(&|e| Some(two_levels(lookup, e)[0].clone()), 2)
            .into_iter()
            .collect();
        for top in [self.w.food, self.w.fun, self.w.loan] {
            let below = |e: &GroupedEntry<'_>| {
                let [parent, sub] = two_levels(lookup, e);
                (parent == whole(top)).then_some(sub)
            };
            out.extend(run(&below, 1));
        }
        out
    }
}

pub(super) fn money_and_bookings(cell: &Cell) -> Figures {
    [0, 1, 2].map(|at| {
        let ids: HashSet<i64> = cell[at].iter().map(|p| p.0).collect();
        (cell[at].iter().map(|p| p.2).sum(), ids.len() as u32)
    })
}

#[test]
fn generated_bookings_add_up_on_two_levels_and_in_others() {
    let g = generated("agg-levels-generated");
    let mut sums = Vec::new();
    for net_refunds in [false, true] {
        g.w.v.set_net_refunds_in_stats(net_refunds).unwrap();
        let lookup = Lookup::load(&g.w.v.db().unwrap(), BookingGroupBy::Category).unwrap();
        let some = g.hidden(&lookup);
        assert!(some.len() > 5, "{some:?}");
        for hidden in [HashSet::new(), some] {
            let spans = SPANS.map(|(from, to)| DateSpan { from, to });
            let db = g.w.v.db().unwrap();
            let all = BookingFilter::default();
            let keys = |e: &GroupedEntry<'_>| with_others(&lookup, &hidden, e);
            let got = g.w.v.aggregate_bookings(&db, &all, &spans, keys).unwrap();
            drop(db);
            for (got, span) in got.spans.iter().zip(SPANS) {
                let want = g.expected(&hidden, span);
                assert_eq!(got.groups.len() + 1, want.len(), "{span:?}");
                for (row, cell) in &want {
                    let sums = row.as_ref().map_or(&got.total, |r| &got.groups[r]);
                    assert_eq!(figures(sums), money_and_bookings(cell), "{row:?} {span:?}");
                    for (one, other) in [(0, 1), (1, 2), (2, 0)] {
                        let named = [Figure::Income, Figure::Expenses, Figure::Invested];
                        let both = [named[one], named[other]];
                        let ids: HashSet<i64> =
                            cell[one].iter().chain(&cell[other]).map(|p| p.0).collect();
                        assert_eq!(
                            sums.booking_count(&both),
                            ids.len() as u32,
                            "{row:?} {both:?}"
                        );
                    }
                }
            }
            let last = &got.spans[5];
            assert_eq!(
                last.groups.contains_key(&Row::Others(None)),
                !hidden.is_empty()
            );
            // a refund moves to the month of its purchase
            sums.push(got.spans[1].total.expenses.sum_cents());
        }
    }
    assert_eq!(sums[0], sums[1]);
    assert_ne!(sums[0], sums[2], "nothing was netted");
}
