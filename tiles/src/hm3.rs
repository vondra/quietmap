//! Shared HM3 (Nden) and HMD (Lden) 512x512 tile constants, cell conversions and decoder.

use crate::sources::Layer;

/// Pixels along each side of one served heatmap tile.
pub const TILE_PX: usize = 512;
/// Magic header of a version-7 Nden tile stream.
pub const HEADER: [u8; 5] = *b"HM3 \x07";
/// Magic header of a version-1 Lden tile stream.
pub const LDEN_HEADER: [u8; 5] = *b"HMD \x01";
/// A cell not assessed: a building with no exposed façade, or nothing painted there.
pub const NO_LEVEL: u8 = 255;
/// A cell assessed and silent: under 0 phon (Nden) or under 0 dB (Lden).
pub const SILENCE: u8 = 254;
/// Index of the total layer in HM3/HMD tile headers (after `Layer::ALL`).
pub const TOTAL_LAYER: usize = Layer::ALL.len();

/// The two quantities a heatmap holds: Nden in half-phon cells, Lden in half-decibel cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Nden,
    Lden,
}

impl Metric {
    pub fn header(self) -> [u8; 5] {
        match self {
            Self::Nden => HEADER,
            Self::Lden => LDEN_HEADER,
        }
    }

    /// A layer's archive name, `lden-road` beside `road`: one manifest names both quantities.
    pub fn archive_layer(self, layer: &str) -> String {
        match self {
            Self::Nden => layer.to_string(),
            Self::Lden => format!("lden-{layer}"),
        }
    }
}

/// Linear loudness (sone) of an Nden cell byte; `None` for [`NO_LEVEL`], `Some(0.0)` for [`SILENCE`].
pub fn cell_sone(byte: u8) -> Option<f64> {
    match byte {
        NO_LEVEL => None,
        SILENCE => Some(0.0),
        level => Some(2f64.powf((f64::from(level) - 80.0) / 20.0)),
    }
}

/// Linear Lden energy of an Lden cell byte; `None` for [`NO_LEVEL`], `Some(0.0)` for [`SILENCE`].
pub fn cell_lden_energy(byte: u8) -> Option<f64> {
    match byte {
        NO_LEVEL => None,
        SILENCE => Some(0.0),
        level => Some(10f64.powf(f64::from(level) / 20.0)),
    }
}

/// The cell of a loudness (sone): twice its loudness level in phon (40 + 10 log2 sone), so a step
/// is half a phon (3.5 % of loudness) and a doubling 20 steps; [`SILENCE`] under 0 phon.
pub fn sone_cell(sone: f64) -> u8 {
    let byte = 80.0 + 20.0 * sone.log2();
    if byte.is_nan() || byte < 0.0 {
        SILENCE
    } else {
        byte.round().min(f64::from(SILENCE - 1)) as u8
    }
}

/// The cell of an Lden energy: twice its level in dB, so a step is half a decibel; [`SILENCE`]
/// under 0 dB.
pub fn lden_energy_cell(energy: f64) -> Result<u8, String> {
    if !energy.is_finite() || energy < 0.0 {
        return Err(format!("invalid Lden energy {energy}"));
    }
    Ok(if energy < 1.0 {
        SILENCE
    } else {
        (2.0 * (10.0 * energy.log10()))
            .round()
            .min(f64::from(SILENCE - 1)) as u8
    })
}

/// PNG's Paeth predictor, including its left/above/corner tie order (PNG specification, filter 4).
pub fn paeth_prediction(cells: &[u8], at: usize) -> u8 {
    let has_left_pixel = !at.is_multiple_of(TILE_PX);
    let has_above_pixel = at >= TILE_PX;
    let left = if has_left_pixel { cells[at - 1] } else { 0 };
    let above = if has_above_pixel {
        cells[at - TILE_PX]
    } else {
        0
    };
    let upper_left = if has_above_pixel && has_left_pixel {
        cells[at - TILE_PX - 1]
    } else {
        0
    };
    let estimate = i16::from(left) + i16::from(above) - i16::from(upper_left);
    let left_distance = (estimate - i16::from(left)).abs();
    let above_distance = (estimate - i16::from(above)).abs();
    let corner_distance = (estimate - i16::from(upper_left)).abs();
    if left_distance <= above_distance && left_distance <= corner_distance {
        left
    } else if above_distance <= corner_distance {
        above
    } else {
        upper_left
    }
}

/// Encodes one 512x512 HM3 or HMD tile stream with PNG Paeth prediction and Brotli compression.
pub fn encode_metric_tile_fast(
    cells: &[u8],
    layer: usize,
    metric: Metric,
) -> Result<Vec<u8>, String> {
    if cells.len() != TILE_PX * TILE_PX || layer > TOTAL_LAYER {
        return Err("not one layer's 512 by 512 cells".into());
    }
    let mut predicted = Vec::with_capacity(HEADER.len() + 1 + cells.len());
    predicted.extend_from_slice(&metric.header());
    predicted.push(layer as u8);
    for (at, &cell) in cells.iter().enumerate() {
        predicted.push(cell.wrapping_sub(paeth_prediction(cells, at)));
    }
    let mut out = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut out, 4096, 4, 20);
        std::io::Write::write_all(&mut writer, &predicted).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Decodes one Brotli-compressed HM3 or HMD tile stream and validates its magic, version, layer
/// index and exact stream length.
pub fn decode_metric_tile(encoded: &[u8], layer: usize, metric: Metric) -> Result<Vec<u8>, String> {
    if layer > TOTAL_LAYER {
        return Err("unknown HM3 layer".into());
    }
    let expected = HEADER.len() + 1 + TILE_PX * TILE_PX;
    let mut bytes = vec![0; expected + 1];
    let (mut available_in, mut input_offset) = (encoded.len(), 0);
    let (mut available_out, mut output_offset, mut written) = (bytes.len(), 0, 0);
    let mut state = brotli::BrotliState::new(
        brotli::HeapAlloc::default(),
        brotli::HeapAlloc::default(),
        brotli::HeapAlloc::default(),
    );
    let result = brotli::BrotliDecompressStream(
        &mut available_in,
        &mut input_offset,
        encoded,
        &mut available_out,
        &mut output_offset,
        &mut bytes,
        &mut written,
        &mut state,
    );
    // Buffered readers can consume trailing garbage; the streaming API proves the exact range.
    if !matches!(result, brotli::BrotliResult::ResultSuccess)
        || input_offset != encoded.len()
        || output_offset != expected
        || bytes[..HEADER.len()] != metric.header()
        || bytes[HEADER.len()] as usize != layer
    {
        return Err("not this layer's HM3 tile".into());
    }
    bytes.truncate(expected);
    bytes.drain(..HEADER.len() + 1);
    for at in 0..bytes.len() {
        bytes[at] = bytes[at].wrapping_add(paeth_prediction(&bytes, at));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_conversions_handle_silence_missing_and_half_step_scales() {
        assert_eq!(cell_sone(NO_LEVEL), None);
        assert_eq!(cell_sone(SILENCE), Some(0.0));
        assert!((cell_sone(80).unwrap() - 1.0).abs() < 1e-12);
        assert!((cell_sone(100).unwrap() - 2.0).abs() < 1e-12);
        assert_eq!(cell_lden_energy(NO_LEVEL), None);
        assert_eq!(cell_lden_energy(SILENCE), Some(0.0));
        assert!((cell_lden_energy(0).unwrap() - 1.0).abs() < 1e-12);
        assert!((cell_lden_energy(120).unwrap() - 1e6).abs() < 1e-6);
    }
}
