//! Tests for `numpy`.

use super::*;

#[test]
fn numpy_statistics_preserve_shape_dtype_and_exact_values() {
    let mut archive = ZipArchive::new(std::io::Cursor::new(include_bytes!(
        "../../test-data/weather-numpy.zip"
    )))
    .unwrap();
    let counts = Array::read(&mut archive, "counts.npy").unwrap();
    counts.require("<u4", &[1, 3]).unwrap();
    assert_eq!(
        (0..3).map(|index| counts.value(index)).collect::<Vec<_>>(),
        [12.0, 4.0, 8.0]
    );
    let means = Array::read(&mut archive, "means.npy").unwrap();
    means.require("<f8", &[1, 3, 8]).unwrap();
    assert_eq!(means.value(23), 23.0);
    assert!(counts.require("<f8", &[1, 3]).is_err());
    assert!(counts.require("<u4", &[3, 1]).is_err());
    assert!(Array::read(&mut archive, "absent.npy").is_err());
}

#[test]
fn numpy_payload_must_pass_the_archive_crc_at_eof() {
    let mut bytes = include_bytes!("../../test-data/weather-numpy.zip").to_vec();
    let directory = bytes.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
    // The first central-directory entry is counts.npy; its CRC starts at byte 16.
    assert_eq!(&bytes[directory + 46..directory + 56], b"counts.npy");
    bytes[directory + 16] ^= 1;
    let mut archive = ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert!(Array::read(&mut archive, "counts.npy").is_err());
}
