//! `qm-popup --prepared DIR --year YYYY --lat LAT --lon LON [--exact 1] [--address 1] [--source
//! KEY,... [--piece K]] [--surroundings-nden PATH [--surroundings-lden PATH] [--surroundings-zoom
//! Z]]`: answers one click and prints each streamed update as a line of JSON (the benchmark's and
//! the server's reference); `--address 1` answers a house-number search result, which opens the
//! building beside it; `--source` adds the sound path of the sources with those group ids (16 hex
//! digits, an opened row's parts) to the final update, `--piece` only its Kth loudest piece with
//! the ground and walls under each of its rays.
//!
//! `qm-popup surroundings-tile --prepared DIR --year YYYY --archive PATH --metric nden|lden
//! --z Z --x X --y Y`: one map tile of the surroundings layer on stdout, the
//! heatmap's own stream (the total's layer byte): at every pixel the surroundings a click there
//! answers, from the quantity's archive of the total. Nothing is written for a tile with no level.

use popup::answer::{Options, answer};
use popup::json::update_line;
use popup::release::Release;
use popup::surroundings::tile::{TileRequest, cells};
use popup::surroundings::{SURROUNDINGS_DEFAULT_ZOOM, SurroundingsArchives};
use std::io::Write;
use std::path::PathBuf;
use tiles::hm3::{Metric, TOTAL_LAYER, encode_metric_tile_fast};

fn value<'a>(arguments: &'a [String], key: &str) -> Option<&'a str> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == format!("--{key}"))
        .map(|pair| pair[1].as_str())
}

fn surroundings_tile(arguments: &[String]) -> Result<Vec<u8>, String> {
    let required = |key: &str| value(arguments, key).ok_or_else(|| format!("missing --{key}"));
    let number = |key: &str| {
        required(key)?
            .parse::<u32>()
            .map_err(|_| format!("--{key} is not a number"))
    };
    let release = Release::open(&PathBuf::from(required("prepared")?), required("year")?)?;
    let metric = match required("metric")? {
        "nden" => Metric::Nden,
        "lden" => Metric::Lden,
        other => return Err(format!("--metric {other} is neither nden nor lden")),
    };
    let request = TileRequest {
        archive: &PathBuf::from(required("archive")?),
        metric,
        zoom: u8::try_from(number("z")?).map_err(|_| "--z is no zoom")?,
        x: number("x")?,
        y: number("y")?,
    };
    match cells(&release.year_root, &request)? {
        Some(cells) => encode_metric_tile_fast(&cells, TOTAL_LAYER, metric),
        None => Ok(Vec::new()),
    }
}

fn run(arguments: &[String]) -> Result<(), String> {
    if arguments.first().map(String::as_str) == Some("surroundings-tile") {
        return (std::io::stdout().write_all(&surroundings_tile(arguments)?))
            .map_err(|error| error.to_string());
    }
    let required = |key: &str| value(arguments, key).ok_or_else(|| format!("missing --{key}"));
    let number = |key: &str| {
        required(key)?
            .parse::<f64>()
            .map_err(|_| format!("--{key} is not a number"))
    };
    let release = Release::open(&PathBuf::from(required("prepared")?), required("year")?)?;
    let surroundings = value(arguments, "surroundings-nden").and_then(|nden| {
        let zoom = match value(arguments, "surroundings-zoom") {
            Some(raw) => match raw.parse::<u8>() {
                Ok(z) => z,
                Err(_) => {
                    eprintln!("qm-popup: ignoring surroundings: invalid --surroundings-zoom {raw}");
                    return None;
                }
            },
            None => SURROUNDINGS_DEFAULT_ZOOM,
        };
        Some(SurroundingsArchives {
            zoom,
            nden: PathBuf::from(nden),
            lden: value(arguments, "surroundings-lden").map(PathBuf::from),
        })
    });
    let options = Options {
        exact: value(arguments, "exact") == Some("1"),
        source: value(arguments, "source")
            .map(|keys| {
                keys.split(',')
                    .map(|key| u64::from_str_radix(key, 16))
                    .collect::<Result<Vec<u64>, _>>()
                    .map_err(|_| "--source is not a list of group ids")
            })
            .transpose()?
            .unwrap_or_default(),
        piece: value(arguments, "piece")
            .map(|rank| rank.parse().map_err(|_| "--piece is not a rank"))
            .transpose()?,
        surroundings,
        address: value(arguments, "address") == Some("1"),
    };
    let (lat, lon) = (number("lat")?, number("lon")?);
    let mut stdout = std::io::stdout().lock();
    let mut sequence = 0;
    answer(&release, lat, lon, &options, &mut |update| {
        sequence += 1;
        writeln!(stdout, "{}", update_line(update, sequence)?)
            .map_err(|error| error.to_string())?;
        stdout.flush().map_err(|error| error.to_string())
    })
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = run(&arguments) {
        eprintln!("qm-popup: {error}");
        std::process::exit(1);
    }
}
