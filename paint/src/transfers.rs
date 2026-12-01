//! How much of what a block's corners leave out reaches a pixel, by layer and direction, and where a pixel traces deeper for it.

use crate::blocks::{Block, Strata};
use crate::corner_sources::SECTORS;
use crate::exact::LAYERS;
use physics::bands::{PERIODS, lden_energy};

/// The most a direction's far sources may sound louder at a pixel than the corners' blend of them
/// (6 dB): corners behind walls are no measure of a pixel in the open (at most 1 put the ground
/// total 0.1-0.2 dB low, 2 and 4 alike).
const TRANSFER_MOST: f64 = 4.0;

/// The share of a pixel's loud ground sources' sound (Lden energy: what it traced and what reaches
/// it of the left out, without the hum) the transfers may change before an outdoor pixel traces
/// deeper (`crate::blocks::admit_deeper`). Raised from 0.3 to 0.6 so mild urban wall shadows use
/// the directional transfer directly while large embankment/barrier swings still trace deeper.
const DEEPER_FROM: f64 = 0.6;
/// Minimum share of post-transfer loud ground sound a single layer's transfer change must reach
/// before `admit_deeper` traces additional sources of that layer.
const DEEPER_LAYER_SHARE: f64 = 0.05;
/// Quiet pixels under 25 dB of ground Lden energy need no deeper trace.
const DEEPER_FLOOR: f64 = 316.227_766_016_837_95;

impl Block {
    /// How much of what each corner leaves out of each layer and direction reaches a pixel with
    /// bilinear `weights` of the corners: the block's far sources of that direction as the pixel
    /// hears them (`heard`: a source's Lden energy there, `None` where the pixel does not trace
    /// it) over the blend of them among the corners that hear them, at most [`TRANSFER_MOST`]: a
    /// corner beyond a source's reach knows nothing of it, and counted as silence it would raise
    /// what the other corners leave out, up to fourfold beside it. A direction without one
    /// takes its layer's, a layer without one every layer's, a block without one all. Against
    /// the blend, not against each corner: where a shadow's edge crosses the block the corners in
    /// the shadow hold little of a direction, in what is left out as in the far sources traced,
    /// and the ratio takes that out (each corner's own ratio read a pixel on the lit side of a
    /// suburb's block 4 phon quiet beside its neighbours). What a corner beyond their reach holds
    /// of none of them fades toward it with its weight: sources at the edge of their reach, of
    /// 20 dB at most there.
    pub fn transfers(
        &self,
        weights: [f64; 4],
        mut heard: impl FnMut(u32) -> Option<f64>,
    ) -> [Strata<f64>; 4] {
        let mut here = [[[0.0; SECTORS]; LAYERS]; 4];
        let mut there = [[[0.0; SECTORS]; LAYERS]; 4];
        for far in &self.far {
            let Some(energy) = heard(far.index) else {
                continue;
            };
            // Among the corners that hear the source: one beyond its reach knows nothing of it.
            let (mut blend, mut hearing) = (0.0, 0.0);
            for c in (0..4).filter(|&c| far.at_corners[c] > 0.0) {
                blend += weights[c] * far.at_corners[c];
                hearing += weights[c];
            }
            if hearing <= 0.0 {
                continue;
            }
            blend /= hearing;
            for c in 0..4 {
                here[c][far.layer as usize][far.sector[c] as usize] += energy;
                there[c][far.layer as usize][far.sector[c] as usize] += blend;
            }
        }
        let ratio =
            |here: f64, there: f64| (there > 0.0).then(|| (here / there).min(TRANSFER_MOST));
        let sum = |values: &[f64; SECTORS]| values.iter().sum::<f64>();
        // Every corner holds every far source once: the layers' sums are the same at each.
        let whole = ratio(
            here[0].iter().map(sum).sum(),
            there[0].iter().map(sum).sum(),
        );
        std::array::from_fn(|c| {
            std::array::from_fn(|layer| {
                let of_layer = ratio(sum(&here[c][layer]), sum(&there[c][layer]))
                    .or(whole)
                    .unwrap_or(1.0);
                std::array::from_fn(|sector| {
                    ratio(here[c][layer][sector], there[c][layer][sector]).unwrap_or(of_layer)
                })
            })
        })
    }

    /// What the block leaves out as it reaches a pixel with bilinear `weights` of the corners
    /// ([`Block::transfers`] by `heard`).
    pub fn reaching(&self, weights: [f64; 4], heard: impl FnMut(u32) -> Option<f64>) -> Reaching {
        let mut transfers = self.transfers(weights, heard);
        let mut energy = [[[0.0; 4]; PERIODS]; LAYERS];
        let mut moved_by_layer = [0.0; LAYERS];
        for c in 0..4 {
            for layer in 0..LAYERS {
                let strata = transfers[c][layer].iter_mut().zip(&self.left_out[c][layer]);
                for (transfer, left) in strata {
                    moved_by_layer[layer] += weights[c] * lden_energy(left) * (*transfer - 1.0).abs();
                    *transfer *= weights[c];
                    for p in 0..PERIODS {
                        energy[layer][p][c] += *transfer * left[p];
                    }
                }
            }
        }
        let moved = moved_by_layer.iter().sum();
        Reaching {
            transfers,
            energy,
            moved,
            moved_by_layer,
        }
    }
}

/// What a block leaves out as it reaches a pixel: each corner's transfers times the pixel's weight
/// of the corner; per layer, period and corner the energy arriving; and the Lden energy the
/// transfers changed (in total and per layer).
pub(crate) struct Reaching {
    pub transfers: [Strata<f64>; 4],
    pub energy: [[[f64; 4]; PERIODS]; LAYERS],
    moved: f64,
    moved_by_layer: [f64; LAYERS],
}

impl Reaching {
    /// Whether the transfers changed more than [`DEEPER_FROM`] of the pixel's loud ground sources'
    /// sound, `traced` the Lden energy of the sources it traced.
    #[cfg(test)]
    pub fn asks_deeper(&self, traced: f64) -> bool {
        self.deeper_layers(traced) != 0
    }

    /// Bitmask of layers needing a deeper trace at this point (bit `layer`), or `0` when no deeper
    /// trace is warranted: only layers whose own transfer shift exceeds [`DEEPER_LAYER_SHARE`] of
    /// the post-transfer loud ground sound are deepened.
    pub fn deeper_layers(&self, traced: f64) -> u8 {
        let left: f64 = (self.energy.iter())
            .map(|layer| lden_energy(&layer.map(|corners| corners.iter().sum())))
            .sum();
        let total = traced + left;
        if !(total + self.moved >= DEEPER_FLOOR && self.moved > DEEPER_FROM * total) {
            return 0;
        }
        let threshold = DEEPER_LAYER_SHARE * total;
        let mut mask = 0u8;
        for (layer, &layer_moved) in self.moved_by_layer.iter().enumerate() {
            if layer_moved > threshold {
                mask |= 1u8 << layer;
            }
        }
        if mask == 0 {
            (1u8 << LAYERS) - 1
        } else {
            mask
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deeper_floor_keeps_tracing_when_transfers_suppress_loud_corners() {
        let mut moved_by_layer = [0.0; LAYERS];
        moved_by_layer[0] = 10_000.0;
        let suppressed = Reaching {
            transfers: [[[[0.0; SECTORS]; LAYERS]; 4][0]; 4],
            energy: [[[0.0; 4]; PERIODS]; LAYERS],
            moved: 10_000.0, // 40 dB moved away by shadowing transfers
            moved_by_layer,
        };
        assert_eq!(suppressed.deeper_layers(150.0), 1u8 << 0);
        assert!(suppressed.asks_deeper(150.0)); // ~22 dB post-transfer, but 40 dB moved away
        let mut quiet_by_layer = [0.0; LAYERS];
        quiet_by_layer[0] = 100.0;
        let truly_quiet = Reaching {
            transfers: [[[[0.0; SECTORS]; LAYERS]; 4][0]; 4],
            energy: [[[0.0; 4]; PERIODS]; LAYERS],
            moved: 100.0, // 20 dB
            moved_by_layer: quiet_by_layer,
        };
        assert!(!truly_quiet.asks_deeper(100.0)); // 20 + 20 = 23 dB < 25 dB
    }

    #[test]
    fn deeper_layers_selects_only_layers_whose_transfer_shift_matters() {
        let mut moved_by_layer = [0.0; LAYERS];
        moved_by_layer[0] = 900.0; // road: 90 % of total=1000
        moved_by_layer[1] = 20.0; // railway: 2 % of total=1000 (below 5 % threshold)
        moved_by_layer[2] = 100.0; // industry: 10 % of total=1000 (above 5 % threshold)
        let reaching = Reaching {
            transfers: [[[[0.0; SECTORS]; LAYERS]; 4][0]; 4],
            energy: [[[0.0; 4]; PERIODS]; LAYERS],
            moved: 1_020.0,
            moved_by_layer,
        };
        assert_eq!(reaching.deeper_layers(1_000.0), (1u8 << 0) | (1u8 << 2));
    }
}
