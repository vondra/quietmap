//! Tests for `temporal`.

use super::*;

#[test]
fn an_operating_site_cites_the_working_units_identity_and_interval_in_both_orders() {
    use super::super::records::Facility;
    let active = Facility {
        evidence_identity: "working".into(),
        operating_from: Some("1990".into()),
        observed_on: "2001-01-01".into(),
        operating_state: 1,
        ..Default::default()
    };
    for other in [
        Facility {
            evidence_identity: "retired".into(),
            operating_until: Some("2000".into()),
            observed_on: active.observed_on.clone(),
            operating_state: 2,
            ..Default::default()
        },
        Facility {
            evidence_identity: "unreported".into(),
            observed_on: "2001-12-31".into(),
            ..Default::default()
        },
    ] {
        for observations in [[&other, &active], [&active, &other]] {
            let mut evidence = OperatingEvidence::new(observations[0], "2002-01-01").unwrap();
            evidence.merge(OperatingEvidence::new(observations[1], "2002-01-01").unwrap());
            let mut site = Facility::default();
            evidence.stamp_operation(&mut site);
            assert_eq!(site.operating_state, 1);
            assert_eq!(site.operation_identity, "working");
            assert_eq!(site.operating_from.as_deref(), Some("1990"));
            assert_eq!(site.operating_until, None);
            assert_eq!(site.observed_on, active.observed_on);
        }
    }
}

#[test]
fn snapshots_do_not_invent_history_and_intervals_cover_the_exclusive_state() {
    let at =
        |start, end, state, cutoff| operation_at(start, end, "2006-06-01", state, cutoff).unwrap();
    assert_eq!(at(None, None, 1, "2005-01-01"), Operation::Unknown);
    assert_eq!(at(None, None, 2, "2005-01-01"), Operation::Unknown);
    assert_eq!(
        at(Some("2001-01-01"), Some("2005-01-01"), 2, "2005-01-01"),
        Operation::Operating
    );
    assert_eq!(
        at(Some("2001-01-01"), Some("2004-12-31"), 2, "2005-01-01"),
        Operation::Inactive
    );
    assert_eq!(
        at(Some("2005-01-01"), None, 1, "2005-01-01"),
        Operation::Inactive
    );
    assert!(
        operation_at(
            Some("2005-01-01"),
            Some("2004-01-01"),
            "2006-01-01",
            1,
            "2007-01-01"
        )
        .is_err()
    );
}

mod precision_tests {
    use super::super::*;
    #[test]
    fn year_precision_allows_opening_and_retirement_in_one_year_without_inventing_a_day() {
        assert_eq!(
            operation_at(Some("2000"), Some("2000"), "2001-01-01", 2, "2001-01-01").unwrap(),
            Operation::Inactive
        );
        assert_eq!(
            operation_at(Some("1999"), Some("2000"), "2001-01-01", 2, "2000-01-01").unwrap(),
            Operation::Operating
        );
        assert_eq!(
            operation_at(Some("1999"), Some("2000"), "2001-01-01", 2, "2000-07-01").unwrap(),
            Operation::Unknown
        );
        assert_eq!(
            operation_at(Some("2000"), None, "2001-01-01", 1, "2000-07-01").unwrap(),
            Operation::Unknown
        );
        assert_eq!(
            operation_at(None, Some("2005"), "2006-06-01", 2, "2005-01-01").unwrap(),
            Operation::Operating
        );
        assert_eq!(
            operation_at(None, Some("2005-06-01"), "2006-06-01", 2, "2005-01-01").unwrap(),
            Operation::Operating
        );
        assert_eq!(
            operation_at(None, Some("2005"), "2006-06-01", 2, "2005-07-01").unwrap(),
            Operation::Unknown
        );
        assert!(!opens_after(None, "2005-01-01").unwrap());
        assert!(!opens_after(Some("2004"), "2005-01-01").unwrap());
        assert!(!opens_after(Some("2004-12-31"), "2005-01-01").unwrap());
        assert!(opens_after(Some("2005-01-01"), "2005-01-01").unwrap());
        assert!(opens_after(Some("2005"), "2005-01-01").unwrap());
        assert!(!opens_after(Some("2005"), "2005-07-01").unwrap());
    }
}
