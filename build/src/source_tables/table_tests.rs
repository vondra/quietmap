//! Tests for `table`.

use super::*;
#[test]
fn published_service_regions_are_medians_of_the_measured_members() {
    let table = CountryTable::<f64>::read(
        &YearInputs::product_tables(),
        crate::year::Kind::ServiceCooling,
    )
    .unwrap();
    assert_eq!(table.countries.len(), 28);
    for (members, median) in &table.regions {
        let mut measured = members
            .iter()
            .filter_map(|code| table.countries.get(code))
            .copied()
            .collect::<Vec<_>>();
        measured.sort_by(f64::total_cmp);
        assert!(!measured.is_empty());
        let middle = measured.len() / 2;
        let expected = if measured.len() % 2 == 1 {
            measured[middle]
        } else {
            (measured[middle - 1] + measured[middle]) / 2.0
        };
        assert_eq!((median * 1e4).round(), (expected * 1e4).round());
    }
}
