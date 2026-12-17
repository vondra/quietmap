//! Tests for `datum`.

use super::*;

#[test]
fn an_exactly_missing_vertical_node_does_not_abort_valid_neighbours() {
    use gdal::Metadata;
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("vertical.tif");
    let mut dataset = gdal::DriverManager::get_driver_by_name("GTiff")
        .unwrap()
        .create_with_band_type::<f32, _>(&path, 4, 4, 1)
        .unwrap();
    dataset
        .set_geo_transform(&[-0.5, 1.0, 0.0, 3.5, 0.0, -1.0])
        .unwrap();
    dataset.set_projection("EPSG:4326").unwrap();
    dataset
        .set_metadata_item("TYPE", "VERTICAL_OFFSET_GEOGRAPHIC_TO_VERTICAL", "")
        .unwrap();
    let mut values = vec![-32768.0f32; 16];
    values[6] = 12.0;
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(-32768.0)).unwrap();
    band.write(
        (0, 0),
        (4, 4),
        &mut gdal::raster::Buffer::new((4, 4), values),
    )
    .unwrap();
    dataset.flush_cache().unwrap();
    drop(dataset);
    let mut crs = SpatialRef::from_epsg(4326).unwrap();
    crs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    let operation = std::ffi::CString::new(format!(
        "+proj=pipeline +step +proj=unitconvert +xy_in=deg +xy_out=rad +step +proj=vgridshift +grids={} +multiplier=1 +step +proj=unitconvert +xy_in=rad +xy_out=deg",path.display()
    )).unwrap();
    let transform = unsafe {
        let options = gdal_sys::OCTNewCoordinateTransformationOptions();
        assert!(!options.is_null());
        assert_ne!(
            gdal_sys::OCTCoordinateTransformationOptionsSetOperation(
                options,
                operation.as_ptr(),
                0
            ),
            0
        );
        let handle =
            gdal_sys::OCTNewCoordinateTransformationEx(crs.to_c_hsrs(), crs.to_c_hsrs(), options);
        gdal_sys::OCTDestroyCoordinateTransformationOptions(options);
        assert!(!handle.is_null());
        DatumTransform(handle)
    };
    let mut longitude = [1.0, 1.25];
    let mut latitude = [2.0, 2.0];
    let mut height = [10.0, 10.0];
    transform
        .row(&mut longitude, &mut latitude, &mut height)
        .unwrap();
    assert!(height[0].is_nan());
    assert_eq!(height[1], 22.0);
}

#[test]
fn heights_beyond_the_datums_reach_are_missing_not_an_abort() {
    // CA-MRDEM-30's Alaskan pixels (no operation), RGE ALTI's in Andorra and MDT05's over the sea
    // off Galicia stopped z9 squares 55:116, 55:148, 258:189 and 241:186-189 and their whole run.
    for code in [2051, 2052, 2053] {
        let mut height = 100.0;
        assert_eq!(node_height(code, -150.0, 64.0, &mut height), Ok(()));
        assert!(height.is_nan());
    }
    assert!(node_height(2049, -150.0, 64.0, &mut 100.0).is_err());
}

#[test]
fn finite_heights_do_not_hide_an_invalid_coordinate() {
    let mut from = SpatialRef::from_epsg(4326).unwrap();
    let mut to = SpatialRef::from_epsg(3857).unwrap();
    for crs in [&mut from, &mut to] {
        crs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    }
    let transform = DatumTransform::new(&from, &to, None).unwrap();
    let mut longitude = [0.0, 0.0];
    let mut latitude = [0.0, 100.0];
    let mut height = [12.0, 12.0];
    assert!(
        transform
            .row(&mut longitude, &mut latitude, &mut height)
            .is_err()
    );
    assert_eq!(height[0], 12.0);
}
