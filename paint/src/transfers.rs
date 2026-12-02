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
/// deeper (`crate::blocks::admit_deeper`). Where they change much, what a direction's traced
/// sources lose says little of the others: in a suburb's blocks half behind an embankment the
/// loudest road's pieces fell 25 dB from the lit corners to a pixel that the direction's other
/// sources still reached, and it read 2 dB quiet. On the pairs probe (1,003 blocks) 0.3 sent
/// 0.7-6 % of the pixels deeper and cut ground total errors over 1 dB from 2.8 to 1.1 % and over
/// 3 dB from 0.5 % to none (2026-11-12). Raising the outdoor threshold to 0.6 and deepening only
/// audible layers whose own shift exceeds 0.6 of that layer's post-transfer sound cuts deeper
/// passes in dense urban blocks while keeping 54-square popup clicks within the 95 % / 99.5 %
/// contract (2026-12-01).
const DEEPER_FROM: f64 = 0.6;
/// Quiet pixels (and individual layers) under 25 dB of ground Lden energy need no deeper trace.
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
                    moved_by_layer[layer] +=
                        weights[c] * lden_energy(left) * (*transfer - 1.0).abs();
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
    /// Bitmask of layers needing a deeper trace at this point (bit `layer`), or `0` when no deeper
    /// trace is warranted: the pixel's overall transfer shift must exceed [`DEEPER_FROM`] of its
    /// post-transfer loud ground sound (at [`DEEPER_FLOOR`] or above), and each deepened layer must
    /// itself exceed [`DEEPER_FROM`] of that layer's own post-transfer sound and reach
    /// [`DEEPER_FLOOR`]. Past the pixel's gate a railway shifted beside a louder road is deepened
    /// by its own measure and an unshifted or inaudible layer skipped; beside a road loud enough
    /// that the pixel's whole sound barely moved, the shifted railway is not deepened either.
    pub fn deeper_layers(&self, traced_by_layer: [f64; LAYERS]) -> u8 {
        let left_by_layer: [f64; LAYERS] = std::array::from_fn(|layer| {
            lden_energy(&self.energy[layer].map(|corners| corners.iter().sum()))
        });
        let total: f64 = traced_by_layer
            .iter()
            .zip(&left_by_layer)
            .map(|(t, l)| t + l)
            .sum();
        if !(total + self.moved >= DEEPER_FLOOR && self.moved > DEEPER_FROM * total) {
            return 0;
        }
        let mut mask = 0u8;
        for layer in 0..LAYERS {
            let layer_total = traced_by_layer[layer] + left_by_layer[layer];
            let layer_moved = self.moved_by_layer[layer];
            if layer_moved > DEEPER_FROM * layer_total && layer_total + layer_moved >= DEEPER_FLOOR
            {
                mask |= 1u8 << layer;
            }
        }
        mask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reaching_with(moved_by_layer: [f64; LAYERS]) -> Reaching {
        Reaching {
            transfers: [[[[0.0; SECTORS]; LAYERS]; 4][0]; 4],
            energy: [[[0.0; 4]; PERIODS]; LAYERS],
            moved: moved_by_layer.iter().sum(),
            moved_by_layer,
        }
    }

    #[test]
    fn deeper_floor_keeps_tracing_when_transfers_suppress_loud_corners() {
        let mut moved_by_layer = [0.0; LAYERS];
        moved_by_layer[0] = 10_000.0;
        let suppressed = reaching_with(moved_by_layer);
        let mut traced = [0.0; LAYERS];
        traced[0] = 150.0; // ~22 dB post-transfer, but 40 dB moved away
        assert_eq!(suppressed.deeper_layers(traced), 1u8 << 0);

        let mut quiet_by_layer = [0.0; LAYERS];
        quiet_by_layer[0] = 100.0; // 20 dB
        let truly_quiet = reaching_with(quiet_by_layer);
        traced[0] = 100.0; // 20 + 20 = 23 dB < 25 dB
        assert_eq!(truly_quiet.deeper_layers(traced), 0);
    }

    #[test]
    fn deeper_layers_checks_each_layer_against_its_own_energy_and_pins_threshold() {
        // Road: 650k / 1,000k = 65 % (> 0.6) -> deepened.
        // Railway: 10k / 10k = 100 % (only 1 % of pixel total, yet 40 dB >= floor) -> deepened.
        // Industry: 90k / 200k = 45 % (between old 0.3 and new 0.6) -> NOT deepened.
        // Ship: 100 / 50 = 200 %, but 150 < DEEPER_FLOOR (25 dB) -> NOT deepened.
        let mut traced = [0.0; LAYERS];
        traced[0] = 1_000_000.0;
        traced[1] = 10_000.0;
        traced[2] = 200_000.0;
        traced[4] = 50.0;
        let mut moved = [0.0; LAYERS];
        moved[0] = 650_000.0;
        moved[1] = 10_000.0;
        moved[2] = 90_000.0;
        moved[4] = 100.0;
        let reaching = reaching_with(moved);
        assert_eq!(reaching.deeper_layers(traced), (1u8 << 0) | (1u8 << 1));

        // Pixel whose total shift is 45 % (between old 0.3 and new 0.6) must not deepen.
        let mut mild_traced = [0.0; LAYERS];
        mild_traced[0] = 100_000.0;
        let mut mild_moved = [0.0; LAYERS];
        mild_moved[0] = 45_000.0;
        assert_eq!(reaching_with(mild_moved).deeper_layers(mild_traced), 0);
    }
}
