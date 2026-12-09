//! Which local streets are a shortcut between main roads: a street on the shortest way along local
//! streets from one junction with a main road to another, where the main roads offer no shorter way
//! between the two junctions. Traffic leaves the main roads where side streets save it distance; a
//! dead end, a loop, a crescent beside its main road and a street whose junctions the main roads
//! join more directly save none. One-way streets and roads are driven their way only, and a street
//! open only to its residents or by permission (private, destination, permissive, customers,
//! agricultural, forestry) carries nobody through. The graph is one square's: a street whose second
//! junction lies across the square's edge is no shortcut, and one whose main roads' way runs across
//! it is. A way through starts where a main road leads in and ends where one leads out; a main road
//! open to some only counts as no main road.

use super::Ordered;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// How far along local streets a shortcut is looked for from its first junction (m): a bound on the
/// work, beyond the longest side-street shortcut of the counted streets.
const LONGEST_SHORTCUT_M: f64 = 3_000.0;

/// One road row as the shortcut search reads it.
pub(super) struct ShortcutRow {
    pub ends: [u32; 2],
    pub length_m: f64,
    /// The roads' `oneway` code: 0 both ways, 2 against its geometry, else along it.
    pub direction: u8,
    /// A local street through traffic may use.
    pub local: bool,
    /// A main road anyone may drive.
    pub main: bool,
}

/// Per row, below `nodes` node ids: whether it is a shortcut between main roads.
pub(super) fn shortcut_rows(rows: &[ShortcutRow], nodes: usize) -> Vec<bool> {
    let arcs = |want: fn(&ShortcutRow) -> bool| {
        let mut out: Vec<Vec<(u32, u32)>> = vec![Vec::new(); nodes];
        for (index, row) in rows.iter().enumerate() {
            let [a, b] = row.ends;
            if !want(row) || a == b {
                continue;
            }
            if row.direction != 2 {
                out[a as usize].push((b, index as u32));
            }
            if matches!(row.direction, 0 | 2) {
                out[b as usize].push((a, index as u32));
            }
        }
        out
    };
    let local = arcs(|row| row.local);
    let main = arcs(|row| row.main);
    // A way through starts where a main road leads in and ends where one leads out.
    let (mut main_in, mut main_out) = (vec![false; nodes], vec![false; nodes]);
    for (n, arcs) in main.iter().enumerate() {
        for &(to, _) in arcs {
            main_out[n] = true;
            main_in[to as usize] = true;
        }
    }
    let on_main = |n: u32| main_in[n as usize] || main_out[n as usize];
    let lengths: Vec<f64> = rows.iter().map(|row| row.length_m.max(1.0)).collect();
    let mut shortcut = vec![false; rows.len()];
    let (mut local_search, mut main_search) = (Search::new(nodes), Search::new(nodes));
    for source in
        (0..nodes as u32).filter(|&n| main_in[n as usize] && !local[n as usize].is_empty())
    {
        // The local ways from this junction to the others, not running on past a main road.
        let reached = local_search.run(&local, &lengths, source, LONGEST_SHORTCUT_M, |n| {
            n != source && on_main(n)
        });
        let ends: Vec<(u32, f64)> = reached
            .iter()
            .filter(|&&n| n != source && main_out[n as usize])
            .map(|&n| (n, local_search.distance[n as usize]))
            .collect();
        if let Some(farthest) = ends.iter().map(|&(_, metres)| metres).reduce(f64::max) {
            // The main roads' ways from the junction, as far as the longest local way.
            let main_reached = main_search.run(&main, &lengths, source, farthest, |_| false);
            for &(end, metres) in &ends {
                if metres >= main_search.distance[end as usize] {
                    continue;
                }
                // Its local way back to the source, each arc taken once, up to a way already walked.
                let mut at = end;
                while at != source {
                    let row = std::mem::replace(&mut local_search.via[at as usize], u32::MAX);
                    if row == u32::MAX {
                        break;
                    }
                    shortcut[row as usize] = true;
                    let [a, b] = rows[row as usize].ends;
                    at = if a == at { b } else { a };
                }
            }
            main_search.clear(&main_reached);
        }
        local_search.clear(&reached);
    }
    shortcut
}

/// A bounded Dijkstra whose buffers are reused from source to source.
struct Search {
    distance: Vec<f64>,
    via: Vec<u32>,
    heap: BinaryHeap<Reverse<(Ordered, u32)>>,
}

impl Search {
    fn new(nodes: usize) -> Self {
        Search {
            distance: vec![f64::INFINITY; nodes],
            via: vec![u32::MAX; nodes],
            heap: BinaryHeap::new(),
        }
    }

    /// The nodes reached from `source` along `arcs` within `bound` metres, not going on from a
    /// node `stop` holds; their distances and arcs stay set until [`Search::clear`].
    fn run(
        &mut self,
        arcs: &[Vec<(u32, u32)>],
        lengths: &[f64],
        source: u32,
        bound: f64,
        stop: impl Fn(u32) -> bool,
    ) -> Vec<u32> {
        let mut reached = vec![source];
        self.distance[source as usize] = 0.0;
        self.heap.push(Reverse((Ordered(0.0), source)));
        while let Some(Reverse((Ordered(d), u))) = self.heap.pop() {
            if d > self.distance[u as usize] || stop(u) {
                continue;
            }
            for &(v, row) in &arcs[u as usize] {
                let next = d + lengths[row as usize];
                if next <= bound && next < self.distance[v as usize] {
                    if self.distance[v as usize].is_infinite() {
                        reached.push(v);
                    }
                    self.distance[v as usize] = next;
                    self.via[v as usize] = row;
                    self.heap.push(Reverse((Ordered(next), v)));
                }
            }
        }
        reached
    }

    fn clear(&mut self, reached: &[u32]) {
        for &n in reached {
            self.distance[n as usize] = f64::INFINITY;
            self.via[n as usize] = u32::MAX;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ends: [u32; 2], length_m: f64, kind: &str) -> ShortcutRow {
        ShortcutRow {
            ends,
            length_m,
            direction: if kind.ends_with('>') { 1 } else { 0 },
            local: kind.starts_with('l'),
            main: kind.starts_with('m'),
        }
    }

    /// Two main roads meet at a corner 0 (0-1 and 0-2, 400 m each); a street 1-3-2 cuts the corner
    /// in 300 m: a shortcut. A crescent 1-6-7 from 1 to the main road's point 7, 100 m on, is longer
    /// than the main road: no shortcut; nor a cul-de-sac 3-8, nor a way against a one-way street.
    #[test]
    fn a_street_cutting_a_corner_between_main_roads_is_a_shortcut_and_a_crescent_is_not() {
        let rows = vec![
            row([0, 1], 400.0, "m"),
            row([0, 2], 400.0, "m"),
            row([1, 3], 150.0, "l"),
            row([3, 2], 150.0, "l"),
            row([3, 8], 80.0, "l"),
            row([1, 7], 100.0, "m"),
            row([1, 6], 80.0, "l"),
            row([6, 7], 80.0, "l"),
        ];
        let shortcut = shortcut_rows(&rows, 9);
        assert_eq!(
            shortcut,
            [false, false, true, true, false, false, false, false]
        );
        // One way from 2 to 3 to 1 only: still a shortcut from 2 to 1; the wrong way, none.
        let mut one_way = rows;
        one_way[2] = row([3, 1], 150.0, "l>");
        one_way[3] = row([2, 3], 150.0, "l>");
        assert!(shortcut_rows(&one_way, 9)[2]);
        one_way[2] = row([1, 3], 150.0, "l>");
        assert!(!shortcut_rows(&one_way, 9).iter().any(|&s| s));
    }

    /// A street residents only may drive (or by permission) is never one, nor the way through it; nor
    /// a way that would have to leave by a one-way main road leading in, entered where one leads out.
    #[test]
    fn a_street_closed_to_through_traffic_is_no_shortcut() {
        let mut rows = vec![
            row([0, 1], 400.0, "m"),
            row([0, 2], 400.0, "m"),
            row([1, 3], 150.0, "l"),
            row([3, 2], 150.0, "l"),
        ];
        rows[3].local = false;
        assert!(!shortcut_rows(&rows, 4).iter().any(|&s| s));
        let one_way_mains = vec![
            row([1, 0], 400.0, "m>"),
            row([0, 2], 400.0, "m>"),
            row([1, 3], 150.0, "l>"),
            row([3, 2], 150.0, "l>"),
        ];
        assert!(!shortcut_rows(&one_way_mains, 4).iter().any(|&s| s));
    }
}
