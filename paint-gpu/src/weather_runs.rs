//! The mixtures' blocks, one a pixel's period and group of hours with a warp each of the period's
//! distinct weather states, read from the pixels' packed floats (kernels/distribution.cuh's layout).

use paint::exact::LAYERS;
use paint::sone::PACKED_LINE_FLOATS as LINE_FLOATS;
use physics::bands::PERIODS;
use popup::percentiles::WEATHER_STATES;
use rayon::prelude::*;

/// Bytes stored in `runs` per mixtures task: `WEATHER_STATES` state heads, `WEATHER_STATES` run
/// lengths, and one bitmask byte marking layers whose line means are identical across all states.
pub(crate) const RUN_BYTES: usize = 2 * WEATHER_STATES + 1;

/// A pixel's packed weather: per period the first state of each run of states in which every line
/// of every layer has the same mean (as the card reads them), a bitmask of layers whose line means
/// do not vary across weather states, and whether any line follows the hours.
fn pixel_runs(pixel: &[f32]) -> ([([u8; WEATHER_STATES], usize, u8); PERIODS], bool) {
    let mut layer_lines: [Vec<&[f32]>; LAYERS] = std::array::from_fn(|_| Vec::new());
    let mut at = 0;
    for lines in &mut layer_lines {
        let count = pixel[at + PERIODS] as usize;
        let start = at + PERIODS + 1;
        for i in 0..count {
            lines.push(&pixel[start + i * LINE_FLOATS..start + (i + 1) * LINE_FLOATS]);
        }
        at = start + count * LINE_FLOATS;
    }
    let profiled = layer_lines.iter().any(|lines| {
        lines
            .iter()
            .any(|line| line[2 * PERIODS + PERIODS * WEATHER_STATES] >= 0.0)
    });
    let heads = std::array::from_fn(|period| {
        let base = PERIODS + period * WEATHER_STATES;
        let mut const_mask = 0u8;
        for (l, lines) in layer_lines.iter().enumerate() {
            let invariant = lines.iter().all(|line| {
                let first = line[base];
                (1..WEATHER_STATES).all(|state| line[base + state] == first)
            });
            if invariant {
                const_mask |= 1u8 << l;
            }
        }
        let mut h = [0u8; WEATHER_STATES];
        let mut len = 1usize;
        if const_mask != (1u8 << LAYERS) - 1 {
            for state in 1..WEATHER_STATES {
                let changed = layer_lines.iter().enumerate().any(|(l, lines)| {
                    ((const_mask >> l) & 1 == 0)
                        && lines
                            .iter()
                            .any(|line| line[base + state] != line[base + state - 1])
                });
                if changed {
                    h[len] = state as u8;
                    len += 1;
                }
            }
        }
        (h, len, const_mask)
    });
    (heads, profiled)
}

/// The blocks of `pixels` (`offsets` into `input`) by their number of states: per count n (1 to
/// WEATHER_STATES) where its blocks begin in `tasks` and `runs` and how many; `tasks` each block's
/// pixel * period groups + its index in `period_groups`; `runs` per block its first states, then the
/// runs' lengths (WEATHER_STATES bytes each, unused zero), then its weather-invariant layer mask.
/// A pixel none of whose lines follows the hours has one group a period.
pub(crate) fn mixture_blocks(
    input: &[f32],
    offsets: &[u64],
    period_groups: &[(usize, usize)],
) -> (Vec<(usize, usize)>, Vec<u32>, Vec<u8>) {
    let per_pixel: Vec<_> = offsets
        .par_iter()
        .map(|&at| pixel_runs(&input[at as usize..]))
        .collect();
    let mut by_states: Vec<Vec<(u32, [u8; RUN_BYTES])>> = vec![Vec::new(); WEATHER_STATES + 1];
    for (pixel, (heads, profiled)) in per_pixel.into_iter().enumerate() {
        for (k, &(period, group)) in period_groups.iter().enumerate() {
            if group > 0 && !profiled {
                continue;
            }
            let (heads, count, const_mask) = heads[period];
            let mut run = [0u8; RUN_BYTES];
            for i in 0..count {
                let head = heads[i];
                let end = if i + 1 < count {
                    heads[i + 1]
                } else {
                    WEATHER_STATES as u8
                };
                run[i] = head;
                run[WEATHER_STATES + i] = end - head;
            }
            run[2 * WEATHER_STATES] = const_mask;
            by_states[count].push(((pixel * period_groups.len() + k) as u32, run));
        }
    }
    let (mut spans, mut tasks, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for blocks in &by_states {
        spans.push((tasks.len(), blocks.len()));
        for (task, run) in blocks {
            tasks.push(*task);
            runs.extend_from_slice(run);
        }
    }
    (spans, tasks, runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packed pixel of one line in the first layer (`means` its ten state means every period,
    /// `profile` -1 for none), the other layers empty.
    fn pixel(means: [f32; WEATHER_STATES], profile: f32) -> Vec<f32> {
        let mut line = [f32::NAN; LINE_FLOATS];
        for period in 0..PERIODS {
            line[PERIODS + period * WEATHER_STATES..][..WEATHER_STATES].copy_from_slice(&means);
        }
        line[2 * PERIODS + PERIODS * WEATHER_STATES] = profile;
        one_layer(1, &line)
    }

    /// A packed pixel whose first layer holds `count` lines (`lines` their floats), the other
    /// layers empty.
    fn one_layer(count: usize, lines: &[f32]) -> Vec<f32> {
        let mut floats = vec![0.0; PERIODS];
        floats.push(count as f32);
        floats.extend(lines);
        for _ in 1..LAYERS {
            floats.extend([0.0; PERIODS]);
            floats.push(0.0);
        }
        floats
    }

    /// The runs read every line as the host packs it (a packed line grew by its passes in
    /// progress while this reader kept its own count of a line's floats, and read past the pixel).
    #[test]
    fn the_runs_read_the_lines_the_host_packs() {
        let mut passes = popup::aircraft::FlightPasses::default();
        for class in [20, 21] {
            passes.energy[0][class] = 1.0;
            passes.passing[0][class] = 0.1;
        }
        let lines = popup::percentiles::Line::flight_passes(&passes);
        let mut packed = Vec::new();
        for line in &lines {
            paint::sone::pack_line(line, &mut packed);
        }
        assert_eq!(packed.len(), 2 * LINE_FLOATS);
        let (heads, profiled) = pixel_runs(&one_layer(lines.len(), &packed));
        // Flights sound alike in every weather state and follow no hourly profile.
        assert!(!profiled);
        let all_const = (1u8 << LAYERS) - 1;
        assert!(
            heads
                .iter()
                .all(|&(h, len, mask)| len == 1 && h[0] == 0 && mask == all_const)
        );
    }

    /// Equal consecutive states share a block's warp with their run's length; a pixel without
    /// hourly profiles takes only each period's first group of hours.
    #[test]
    fn a_block_takes_a_warp_for_each_run_of_equal_states() {
        let groups = [(0, 0), (0, 1), (1, 0), (2, 0), (2, 1)];
        let runs = pixel([3.0, 3.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.5], -1.0);
        let steady = pixel([1.0; WEATHER_STATES], 0.0);
        let mut input = runs.clone();
        let offsets = [0u64, input.len() as u64];
        input.extend_from_slice(&steady);
        let (spans, tasks, bytes) = mixture_blocks(&input, &offsets, &groups);
        // The first pixel: four runs in each of its three periods' first groups; layer 0 varies,
        // the other five empty layers stay weather-invariant.
        let all_const = (1u8 << LAYERS) - 1;
        assert_eq!(spans[4], (5, 3));
        assert_eq!(&tasks[5..8], &[0, 2, 3]);
        assert_eq!(
            &bytes[5 * RUN_BYTES..5 * RUN_BYTES + RUN_BYTES],
            &[
                0,
                2,
                5,
                9,
                0,
                0,
                0,
                0,
                0,
                0,
                2,
                3,
                4,
                1,
                0,
                0,
                0,
                0,
                0,
                0,
                all_const & !1u8,
            ]
        );
        // The second, profiled: one state in every group of hours, all layers invariant.
        assert_eq!(spans[1], (0, 5));
        assert_eq!(&tasks[0..5], &[5, 6, 7, 8, 9]);
        assert_eq!(bytes[10], 10);
        assert_eq!(bytes[2 * WEATHER_STATES], all_const);
    }
}
