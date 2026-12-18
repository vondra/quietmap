//! Regression coverage for frequency boundaries and publisher CSV normalization.

#[test]
fn a_departure_before_the_exclusive_end_is_not_rounded_away() {
    assert_eq!(super::frequency_departures(0, 601, 300), 3);
    assert_eq!(super::frequency_departures(0, 600, 300), 2);
}

#[test]
fn missing_shapes_stay_unknown_and_identical_vertices_do_not_conflict() {
    let directory = tempfile::tempdir().unwrap();
    let required = ["route".to_owned()].into_iter().collect();
    let read = || super::super::gtfs_tables::read_shapes(directory.path(), &required);
    assert!(read().unwrap().is_empty());
    let path = directory.path().join("shapes.txt");
    std::fs::write(
        &path,
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nother,50,14,1\n",
    )
    .unwrap();
    assert!(read().unwrap().is_empty());
    std::fs::write(
        &path,
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nroute,50,14,1\nroute,50,14,1\n",
    )
    .unwrap();
    assert_eq!(read().unwrap()["route"].len(), 2);
    std::fs::write(
        &path,
        "shape_id,shape_pt_lat,shape_pt_lon,shape_pt_sequence\nroute,50,14,1\nroute,51,15,1\n",
    )
    .unwrap();
    assert!(read().unwrap_err().contains("repeated sequence"));
}
#[test]
fn padded_tram_csv_without_sequences_keeps_every_departure() {
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("routes.txt", "route_id, route_type\nr,0\n"),
        ("trips.txt", "route_id,service_id,trip_id\nr,s,t\n"),
        (
            "calendar_dates.txt",
            "service_id,date,exception_type\ns,20240101,1\n",
        ),
        ("stops.txt", "stop_id, stop_lat, stop_lon\np,50,14\n"),
        ("stop_times.txt", "trip_id, stop_id\nt   ,p   \n"),
        (
            "frequencies.txt",
            "trip_id,start_time,end_time,headway_secs\nt,00:00:00,00:10:01,300\n",
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fixture",
        source_id: 1,
        country: "CZ",
        rail_types: &[],
        tram_types: &[0],
        excluded_names: &[],
        excluded_agency_names: &[],
        excluded_trip_id_fields: &[],
        excluded_stop_id_prefixes: &[],
        ignore_feed_window: false,
        fallback_vintage: None,
    };
    let start = super::super::calendar::compact_date("20240101").unwrap();
    let end = super::super::calendar::compact_date("20240103").unwrap();
    let rows = super::convert(directory.path(), &options, start, end).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].passenger, Some(1.5));
    assert_eq!(rows[0].coverage.missing_fraction(), 0.5);
    std::fs::write(
        directory.path().join("stop_times.txt"),
        "trip_id,stop_id\nt,missing\n",
    )
    .unwrap();
    let unlocated = super::convert(directory.path(), &options, start, end).unwrap();
    assert!(matches!(
        unlocated[0].location,
        crate::railways::movements::Location::Unlocated { .. }
    ));
    assert_eq!(unlocated[0].passenger, Some(1.5));
    std::fs::write(
        directory.path().join("routes.txt"),
        "route_id,route_type\nr,2\n",
    )
    .unwrap();
    std::fs::write(
        directory.path().join("stop_times.txt"),
        "trip_id,stop_id,stop_sequence\nt,p,1\n",
    )
    .unwrap();
    let rail = super::Options {
        rail_types: &[2],
        tram_types: &[],
        ..options
    };
    let unlocated = super::convert(directory.path(), &rail, start, end).unwrap();
    assert!(matches!(
        unlocated[0].location,
        crate::railways::movements::Location::Unlocated { .. }
    ));
    assert_eq!(unlocated[0].passenger, Some(1.5));
    std::fs::write(
        directory.path().join("stop_times.txt"),
        "trip_id,stop_id,stop_sequence\nt,missing,1\nt,p,2\n",
    )
    .unwrap();
    let unlocated = super::convert(directory.path(), &rail, start, end).unwrap();
    assert!(matches!(
        unlocated[0].location,
        crate::railways::movements::Location::Unlocated { .. }
    ));
    assert_eq!(unlocated[0].passenger, Some(1.5));
}

#[test]
fn publisher_codeshares_do_not_remove_distinct_regional_services() {
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        (
            "agency.txt",
            "agency_id,agency_name\nalias,Intercity (Codesharing)\nregional,Regional trains\n",
        ),
        (
            "routes.txt",
            "route_id,agency_id,route_type,route_short_name\na,alias,2,RE17\nb,regional,2,RE17\n",
        ),
        (
            "trips.txt",
            "route_id,service_id,trip_id\na,s,alias\nb,s,original\n",
        ),
        (
            "calendar_dates.txt",
            "service_id,date,exception_type\ns,20240101,1\n",
        ),
        (
            "stops.txt",
            "stop_id,stop_lat,stop_lon\nx,50,14\ny,50.1,14.1\n",
        ),
        (
            "stop_times.txt",
            "trip_id,stop_id,stop_sequence\nalias,x,1\nalias,y,2\noriginal,x,1\noriginal,y,2\n",
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fixture",
        source_id: 1,
        country: "DE",
        rail_types: &[2],
        tram_types: &[],
        excluded_names: &[],
        excluded_agency_names: &["Intercity (Codesharing)".into()],
        excluded_trip_id_fields: &[],
        excluded_stop_id_prefixes: &[],
        ignore_feed_window: false,
        fallback_vintage: None,
    };
    let start = super::super::calendar::compact_date("20240101").unwrap();
    let end = super::super::calendar::compact_date("20240103").unwrap();
    let rows = super::convert(directory.path(), &options, start, end).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].passenger, Some(0.5));
    assert_eq!(rows[0].id, "fixture/original");
    let mut writer = Vec::new();
    super::super::write_movement(&mut writer, rows[0].clone()).unwrap();
    let crate::railways::movements::Record::Movement(converted) =
        serde_json::from_slice(&writer).unwrap()
    else {
        panic!("not a movement")
    };
    assert_eq!(converted.passenger, Some(0.5));
    assert_eq!(converted.missing_calendar_estimate, [0.5, 0.0]);
}

#[test]
fn mixed_national_archive_does_not_turn_freight_into_passenger_trains() {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../../years/2026.json")).unwrap();
    let input = manifest["railways"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["input"] == "fi-timetable-fi-finland-digitraffic")
        .unwrap();
    let selected: Vec<u16> = serde_json::from_value(input["rail_route_types"].clone()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        (
            "routes.txt",
            "route_id,route_type,route_short_name\nfreight,100,T 55345\npassenger,109,T\n",
        ),
        (
            "trips.txt",
            "route_id,service_id,trip_id\nfreight,s,freight\npassenger,s,passenger\n",
        ),
        (
            "calendar_dates.txt",
            "service_id,date,exception_type\ns,20240101,1\n",
        ),
        (
            "stops.txt",
            "stop_id,stop_lat,stop_lon\nx,60,25\ny,60.1,25.1\n",
        ),
        (
            "stop_times.txt",
            "trip_id,stop_id,stop_sequence\nfreight,x,1\nfreight,y,2\npassenger,x,1\npassenger,y,2\n",
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fixture",
        source_id: 1,
        country: "FI",
        rail_types: &selected,
        tram_types: &[],
        excluded_names: &[],
        excluded_agency_names: &[],
        excluded_trip_id_fields: &[],
        excluded_stop_id_prefixes: &[],
        ignore_feed_window: false,
        fallback_vintage: None,
    };
    let start = super::super::calendar::compact_date("20240101").unwrap();
    let end = super::super::calendar::compact_date("20240103").unwrap();
    let rows = super::convert(directory.path(), &options, start, end).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].passenger, Some(0.5));
    assert_eq!(rows[0].id, "fixture/passenger");
}

/// SNCF files its TER coaches under its train routes, marked only by the trip id's mode field: the
/// recipe's excluded fields leave such a trip out, and the calendar only it uses.
#[test]
fn coaches_filed_under_train_routes_are_not_counted_as_trains() {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../../years/2026.json")).unwrap();
    let input = manifest["railways"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["input"] == "fr-timetable-fr-sncf-national")
        .unwrap();
    let rail_types: Vec<u16> = serde_json::from_value(input["rail_route_types"].clone()).unwrap();
    let excluded: Vec<String> =
        serde_json::from_value(input["excluded_trip_id_fields"].clone()).unwrap();
    let train = "OCESN1F1187_F:TER:FR:Line::a::87000001:87000002:2:600:20240101";
    let coach = "OCESN2F1187_F:CTE:FR:Line::a::87000001:87000002:2:610:20240101";
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("routes.txt", "route_id,route_type\na,2\n".to_owned()),
        (
            "trips.txt",
            format!("route_id,service_id,trip_id\na,trains,{train}\na,coaches,{coach}\n"),
        ),
        (
            "calendar_dates.txt",
            "service_id,date,exception_type\ntrains,20240101,1\ncoaches,20240101,1\ncoaches,20240102,1\n"
                .to_owned(),
        ),
        (
            "stops.txt",
            "stop_id,stop_lat,stop_lon\nx,48,2\ny,48.1,2.1\n".to_owned(),
        ),
        (
            "stop_times.txt",
            format!("trip_id,stop_id,stop_sequence\n{train},x,1\n{train},y,2\n{coach},x,1\n{coach},y,2\n"),
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fixture",
        source_id: 100,
        country: "FR",
        rail_types: &rail_types,
        tram_types: &[],
        excluded_names: &[],
        excluded_agency_names: &[],
        excluded_trip_id_fields: &excluded,
        excluded_stop_id_prefixes: &[],
        ignore_feed_window: false,
        fallback_vintage: None,
    };
    let start = super::super::calendar::compact_date("20240101").unwrap();
    let end = super::super::calendar::compact_date("20240103").unwrap();
    let rows = super::convert(directory.path(), &options, start, end).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, format!("fixture/{train}"));
    assert_eq!(rows[0].passenger, Some(0.5));
    assert_eq!(rows[0].coverage.covered_days(), 1);
}

/// SNCF's 2024 national timetable marks its TER coaches only by their stop points (`StopPoint:OCECar
/// ...`), some under train routes: the recipe's excluded stop prefix leaves such a trip out, and the
/// calendar only it uses; a train with one such alias among its stops stays.
#[test]
fn coaches_marked_only_by_their_stops_are_not_counted_as_trains() {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../../years/2024.json")).unwrap();
    let input = manifest["railways"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["input"] == "gtfs-archive-gtfs-fr-mdb-1205-202406100014-zip")
        .unwrap();
    let rail_types: Vec<u16> = serde_json::from_value(input["rail_route_types"].clone()).unwrap();
    let excluded: Vec<String> =
        serde_json::from_value(input["excluded_stop_id_prefixes"].clone()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("routes.txt", "route_id,route_type\na,2\n"),
        (
            "trips.txt",
            "route_id,service_id,trip_id\na,trains,OCESN1F1:2024\na,coaches,OCESN2R2:2024\na,trains,OCESN3F3:2024\n",
        ),
        (
            "calendar_dates.txt",
            "service_id,date,exception_type\ntrains,20240101,1\ncoaches,20240101,1\ncoaches,20240102,1\n",
        ),
        (
            "stops.txt",
            "stop_id,stop_lat,stop_lon\nStopPoint:OCETrain TER-87000001,48,2\nStopPoint:OCETrain TER-87000002,48.1,2.1\nStopPoint:OCECar TER-87000001,48,2\nStopPoint:OCECar TER-87000002,48.1,2.1\n",
        ),
        (
            "stop_times.txt",
            "trip_id,stop_id,stop_sequence\nOCESN1F1:2024,StopPoint:OCETrain TER-87000001,1\nOCESN1F1:2024,StopPoint:OCETrain TER-87000002,2\nOCESN2R2:2024,StopPoint:OCECar TER-87000001,1\nOCESN2R2:2024,StopPoint:OCECar TER-87000002,2\nOCESN3F3:2024,StopPoint:OCETrain TER-87000001,1\nOCESN3F3:2024,StopPoint:OCECar TER-87000002,2\n",
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fixture",
        source_id: 100,
        country: "FR",
        rail_types: &rail_types,
        tram_types: &[],
        excluded_names: &[],
        excluded_agency_names: &[],
        excluded_trip_id_fields: &[],
        excluded_stop_id_prefixes: &excluded,
        ignore_feed_window: false,
        fallback_vintage: None,
    };
    let start = super::super::calendar::compact_date("20240101").unwrap();
    let end = super::super::calendar::compact_date("20240103").unwrap();
    let rows = super::convert(directory.path(), &options, start, end).unwrap();
    let mut ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["fixture/OCESN1F1:2024", "fixture/OCESN3F3:2024"]);
    assert_eq!(rows[0].coverage.covered_days(), 1);
}

/// A tram stop's departures count at its station: two directions' platforms of one name 25 m
/// apart are one station (Muni files each direction at its own corner), so are the platforms of
/// one parent; a stop of the same name 2 km away is another, two parents of one name 100 m apart
/// stay two, and a stop whose parent has no position keeps its own.
#[test]
fn tram_departures_count_by_station() {
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("routes.txt", "route_id,route_type\nr,0\n"),
        (
            "trips.txt",
            "route_id,service_id,trip_id\nr,s,north\nr,s,south\nr,s,far\nr,s,in\nr,s,out\nr,s,lone\nr,s,east\nr,s,west\n",
        ),
        (
            "calendar_dates.txt",
            "service_id,date,exception_type\ns,20240101,1\n",
        ),
        (
            "stops.txt",
            "stop_id,stop_name,stop_lat,stop_lon,parent_station\n\
             a,Square,50.0000,14.0000,\nb,Square,50.0002,14.0002,\nc,Square,50.0180,14.0000,\n\
             P,Station,51.0000,15.0000,\np1,Platform 1,51.0001,15.0000,P\np2,Platform 2,51.0002,15.0000,P\n\
             Q,Unplaced,,,\nq,Platform,52.0000,16.0000,Q\n\
             H1,Hub,53.0000,17.0000,\nh1,Hub,53.0000,17.0000,H1\nH2,Hub,53.0009,17.0000,\nh2,Hub,53.0009,17.0000,H2\n",
        ),
        (
            "stop_times.txt",
            "trip_id,stop_id\nnorth,a\nsouth,b\nfar,c\nin,p1\nout,p2\nlone,q\neast,h1\nwest,h2\n",
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fixture",
        source_id: 1,
        country: "CZ",
        rail_types: &[],
        tram_types: &[0],
        excluded_names: &[],
        excluded_agency_names: &[],
        excluded_trip_id_fields: &[],
        excluded_stop_id_prefixes: &[],
        ignore_feed_window: false,
        fallback_vintage: None,
    };
    let day = super::super::calendar::compact_date("20240101").unwrap();
    let rows = super::convert(directory.path(), &options, day, day.succ_opt().unwrap()).unwrap();
    let mut stations: Vec<(String, f64)> = rows
        .iter()
        .map(|row| match &row.location {
            crate::railways::movements::Location::Station { stop } => {
                (stop.id.clone(), row.passenger.unwrap())
            }
            other => panic!("{other:?}"),
        })
        .collect();
    stations.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        stations,
        [
            ("H1".into(), 1.0),
            ("H2".into(), 1.0),
            ("P".into(), 2.0),
            ("a".into(), 2.0),
            ("c".into(), 1.0),
            ("q".into(), 1.0)
        ]
    );
}

#[test]
fn fallback_vintage_gtfs_annualizes_over_its_own_covered_days_without_shifted_bitmaps_or_zeros() {
    let directory = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("routes.txt", "route_id,route_type\nr,2\n"),
        (
            "trips.txt",
            "route_id,service_id,trip_id\nr,active,t1\nr,inactive,t2\n",
        ),
        (
            "calendar.txt",
            "service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
             active,1,0,1,0,0,0,0,20260907,20260910\n\
             inactive,0,0,0,0,0,0,0,20260907,20260910\n",
        ),
        (
            "stops.txt",
            "stop_id,stop_lat,stop_lon\nx,50,14\ny,50.1,14.1\n",
        ),
        (
            "stop_times.txt",
            "trip_id,stop_id,stop_sequence\nt1,x,1\nt1,y,2\nt2,x,1\nt2,y,2\n",
        ),
    ] {
        std::fs::write(directory.path().join(name), text).unwrap();
    }
    let options = super::Options {
        identity: "fallback-feed",
        source_id: 2066,
        country: "PL",
        rail_types: &[2],
        tram_types: &[],
        excluded_names: &[],
        excluded_agency_names: &[],
        excluded_trip_id_fields: &[],
        excluded_stop_id_prefixes: &[],
        ignore_feed_window: false,
        fallback_vintage: Some("2026-09-07..2026-09-12"),
    };
    let start = super::super::calendar::compact_date("20260907").unwrap();
    let end = super::super::calendar::compact_date("20260913").unwrap();
    let rows = super::convert(directory.path(), &options, start, end).unwrap();
    // Inactive 0.0 trip is dropped; active trip runs 2 of 4 covered days -> 0.5/day directly,
    // default coverage (no shifted bitmap), zero missing_calendar_estimate, stamped attribute.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].passenger, Some(0.5));
    assert_eq!(
        rows[0].coverage,
        crate::railways::coverage::Coverage::default()
    );
    assert_eq!(rows[0].missing_calendar_estimate, [0.0, 0.0]);
    assert_eq!(
        rows[0]
            .attributes
            .get("fallback_vintage")
            .map(String::as_str),
        Some("2026-09-07..2026-09-12")
    );
    let mut writer = Vec::new();
    super::super::write_movement(&mut writer, rows[0].clone()).unwrap();
    let crate::railways::movements::Record::Movement(converted) =
        serde_json::from_slice(&writer).unwrap()
    else {
        panic!("not a movement")
    };
    assert_eq!(converted.missing_calendar_estimate, [0.0, 0.0]);
    // Undeclared, a timetable whose service ended before the window gives no train: the builder
    // never reads it over its own span by itself.
    let undeclared = super::Options {
        fallback_vintage: None,
        ..options
    };
    let later = super::super::calendar::compact_date("20270101").unwrap();
    let after = super::super::calendar::compact_date("20280101").unwrap();
    assert!(
        super::convert(directory.path(), &undeclared, later, after)
            .unwrap()
            .is_empty()
    );
}
