//! Export mapped routes, activities and lodgings with the same retained osmium/Python converters.
use crate::year::{Kind, YearInputs};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

pub fn build(kind: &str, inputs: &YearInputs, out: &Path, scratch: &Path) -> Result<(), String> {
    let (filters, script, relations_only): (&[&str], &str, bool) = match kind {
        "bus" => (
            &["r/route=bus,trolleybus,coach"],
            include_str!("../../fetch/bus-ways.py"),
            true,
        ),
        "worship" => (
            &[
                "nwr/amenity=place_of_worship",
                "nwr/tower:type=bell_tower,minaret",
                "nwr/building=church,cathedral,chapel,bell_tower,mosque,minaret",
                "nwr/man_made=minaret",
            ],
            include_str!("../../fetch/worship.py"),
            false,
        ),
        "venues" => (
            &[
                "nwr/amenity=bar,pub,nightclub,biergarten,restaurant,cafe,fast_food",
                "nwr/leisure=outdoor_seating",
            ],
            include_str!("../../fetch/venues.py"),
            false,
        ),
        // Every object that states rooms; the converter keeps the lodgings among them.
        "lodgings" => (
            &["nwr/rooms"],
            include_str!("../../fetch/lodgings.py"),
            false,
        ),
        other => return Err(format!("unknown mapped inventory {other}")),
    };
    fs::create_dir(scratch).map_err(|e| e.to_string())?;
    let extract = scratch.join("selected.osm.pbf");
    let mut filter = Command::new("osmium");
    filter
        .arg("tags-filter")
        .args(["-F", "pbf"])
        .arg(inputs.required(Kind::PrepareOsm)?)
        .args(filters)
        .arg("-o")
        .arg(&extract)
        .stdin(Stdio::null());
    if relations_only {
        filter.arg("-R");
    }
    if !filter.status().map_err(|e| e.to_string())?.success() {
        return Err(format!("{kind}: osmium tags-filter failed"));
    }
    let mut export = Command::new("osmium");
    if relations_only {
        export.arg("cat").arg(&extract).args(["-f", "opl"]);
    } else {
        export.arg("export").arg(&extract).args([
            "-f",
            "geojsonseq",
            "--geometry-types=point,polygon",
            "--attributes=type,id",
            "-o",
            "-",
        ]);
    }
    let mut export = export
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let converted = Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .arg(out)
        .stdin(Stdio::from(export.stdout.take().unwrap()))
        .status();
    let exported = export.wait().map_err(|e| e.to_string())?;
    if !converted.map_err(|e| e.to_string())?.success() || !exported.success() {
        return Err(format!("{kind}: mapped inventory conversion failed"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "osm_auxiliary_tests.rs"]
mod tests;
