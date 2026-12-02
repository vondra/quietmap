//! Publisher activity codes become NACE classes; unknown codes remain unknown.

use serde_json::Value;

pub fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn field(properties: &Value, names: &[impl AsRef<str>]) -> String {
    names
        .iter()
        .map(|n| text(&properties[n.as_ref()]))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

pub fn number(value: &str) -> Option<f64> {
    // Published numeric fields can include unit suffixes; no missing value becomes zero.
    let end = value
        .trim()
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit() && !matches!(c, '.' | '+' | '-' | 'e' | 'E'))
        .map_or(value.trim().len(), |(i, _)| i);
    value.trim()[..end]
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn gem_fuel(value: &str, explicit: bool) -> u16 {
    let value = value.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| value.contains(n));
    if value.is_empty() || value == "unknown" || has(&["wind"]) {
        0
    } else if !explicit && has(&["solar"]) {
        3599
    } else if has(&["hydro"]) || explicit && has(&["pump"]) {
        3512
    } else if has(&["solar"]) || explicit && has(&["csp", "photovolt", "pv"]) {
        3599
    } else if !explicit
        || has(&[
            "coal",
            "nuclear",
            "gas",
            "oil",
            "biomass",
            "bioenergy",
            "thermal",
            "fossil",
            "diesel",
            "peat",
        ])
    {
        3511
    } else {
        0
    }
}

fn eia_technology(value: &str) -> u16 {
    let value = value.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| value.contains(n));
    if value.is_empty() || value == "all other" || has(&["wind", "batter", "flywheel", "landfill"])
    {
        0
    } else if has(&["solar thermal"]) {
        // Concentrated solar power drives steam turbines and cooling towers rather than PV inverters.
        3511
    } else if has(&["hydro", "pumped", "geothermal"]) {
        3512
    } else if has(&["solar", "photovolt"]) {
        3599
    } else if has(&[
        "coal",
        "nuclear",
        "gas",
        "petroleum",
        "oil",
        "biomass",
        "wood",
        "solid waste",
        "steam",
        "combustion",
        "combined cycle",
    ]) {
        3511
    } else {
        0
    }
}

fn naics_one(code: &str) -> u16 {
    let digits: String = code.chars().take_while(char::is_ascii_digit).collect();
    let d = digits.as_str();
    if d.len() < 2 {
        return 0;
    }
    // Power (2211) and mining (212) are dropped or stripped by fetch/us_facilities.py so EIA-860
    // and MSHA own them. Printing (323 -> 1700), furniture (337 -> 1600), electronics (334 -> 2700)
    // and miscellaneous/medical manufacturing (339 -> 2800) map to the nearest profiled division.
    // Services, education, health and public administration (54, 61, 62, 92) stay unmapped: such
    // a permit says who holds it, not what the site does, and the 60 dB(A) office class it would
    // give made a foundry, a landfill and whole business parks 34 to 46 dB quieter. A public
    // body's landfill still reads as one by its waste code.
    let prefixes: &[(&str, u16)] = &[
        ("324191", 1920), // petroleum lubricating oil and grease
        ("324199", 1910), // coke and other petroleum/coal products
        ("32411", 1920),  // petroleum refineries
        ("32412", 2399),  // asphalt paving, roofing and saturated materials
        ("3251", 2011),
        ("3252", 2016),
        ("3253", 2015),
        ("32731", 2351),
        ("3274", 2352),
        ("3271", 2332),
        ("3272", 2311),
        ("3311", 2410),
        ("3312", 2410),
        ("3313", 2442),
        ("3314", 2444),
        ("3315", 2451),
        ("3361", 2910),
        ("3362", 2910),
        ("3363", 2910),
        ("3366", 3011),
        ("56292", 3832),
        ("5622", 3821),
        ("5621", 3811),
        ("2111", 610),
        ("22132", 3700), // sewage treatment only; excludes 22131 water supply and 22133 steam/AC
        ("3121", 1100),
        ("311", 1000),
        ("313", 1300),
        ("314", 1300),
        ("315", 1400),
        ("316", 1500),
        ("321", 1600),
        ("322", 1700),
        ("323", 1700),
        ("325", 2000),
        ("326", 2200),
        ("327", 2300),
        ("331", 2400),
        ("332", 2500),
        ("333", 2800),
        ("334", 2700),
        ("335", 2700),
        ("336", 3000),
        ("337", 1600),
        ("339", 2800),
        ("423", 4600),
        ("424", 4600),
        ("484", 5220),
        ("488", 5220),
        ("493", 5210),
        ("111", 100),
        ("112", 100),
        ("113", 200),
        ("114", 300),
    ];
    prefixes
        .iter()
        .filter(|(prefix, _)| d.starts_with(prefix))
        .max_by_key(|(prefix, _)| prefix.len())
        .map_or(0, |(_, code)| *code)
}

fn naics(value: &str) -> u16 {
    // ECHO lists NAICS codes alphabetically rather than primary-first:
    // 1. Core industrial processes (manufacturing 31-33, oil/gas 2111, sewage 22132) win first.
    // 2. Otherwise an institutional campus (R&D 5417, education 611, healthcare 621/622,
    //    veterinary 54194) stays unclassified, so its ancillary medical or hazardous-waste permit
    //    (5622) never turns a hospital, university or national laboratory into a waste plant.
    // 3. Otherwise take the loudest remaining mapped code.
    let tokens: Vec<String> = value
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .map(|t| {
            t.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|d| d.len() >= 2)
        .collect();
    let pick_loudest = |iter: &mut dyn Iterator<Item = u16>| {
        iter.filter(|&code| code > 0).max_by(|&a, &b| {
            let level = |code: u16| {
                physics::emission::industrial::nace_profile(code).map_or(0.0, |p| p.base_lw_dba)
            };
            level(a).total_cmp(&level(b)).then_with(|| a.cmp(&b))
        })
    };
    let mut core = tokens
        .iter()
        .filter(|d| {
            d.starts_with("31")
                || d.starts_with("32")
                || d.starts_with("33")
                || d.starts_with("2111")
                || d.starts_with("22132")
        })
        .map(|d| naics_one(d));
    if let Some(code) = pick_loudest(&mut core) {
        return code;
    }
    if tokens.iter().any(|d| {
        d.starts_with("5417")
            || d.starts_with("611")
            || d.starts_with("621")
            || d.starts_with("622")
            || d.starts_with("54194")
    }) {
        return 0;
    }
    let mut rest = tokens.iter().map(|d| naics_one(d));
    pick_loudest(&mut rest).unwrap_or(0)
}

fn msha_sic(p: &Value) -> u16 {
    let ind = field(p, &["COAL_METAL_IND"]).trim().to_uppercase();
    let sic = field(p, &["PRIMARY_SIC_CD"]).trim().to_owned();
    if ind == "C" || sic.starts_with("12") {
        510
    } else if sic.starts_with("10") {
        700
    } else if sic.starts_with("14") {
        810
    } else if sic.starts_with("3241") {
        2351
    } else if sic.starts_with("3274") {
        2352
    } else if sic.starts_with("32") {
        2300
    } else if sic.starts_with("13") {
        600
    } else if sic.starts_with("28") {
        2013
    } else if ind == "M" {
        800
    } else {
        0
    }
}

fn annex(value: &str) -> u16 {
    let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    let entries = [
        ("1(a)", 1920),
        ("1(b)", 1920),
        ("1(c)", 3511),
        ("1(d)", 1910),
        ("1(e)", 1920),
        ("1(f)", 1920),
        ("2(a)", 2410),
        ("2(b)", 2410),
        ("2(c)(i)", 2410),
        ("2(c)(ii)", 2550),
        ("2(c)(iii)", 2561),
        ("2(c)", 2410),
        ("2(d)", 2451),
        ("2(e)(i)", 2442),
        ("2(e)(ii)", 2453),
        ("2(e)", 2453),
        ("2(f)", 2561),
        ("3(a)", 810),
        ("3(b)", 812),
        ("3(c)(i)", 2351),
        ("3(c)(ii)", 2352),
        ("3(c)(iii)", 2352),
        ("3(c)", 2351),
        ("3(d)", 2399),
        ("3(e)", 2311),
        ("3(f)", 2399),
        ("3(g)", 2332),
        ("4(a)", 2011),
        ("4(b)", 2011),
        ("4(c)", 2015),
        ("4(d)", 2020),
        ("4(e)", 2120),
        ("4(f)", 2051),
        ("5(a)", 3822),
        ("5(b)", 3821),
        ("5(c)", 3821),
        ("5(d)", 3821),
        ("5(e)", 1011),
        ("5(f)", 3700),
        ("5(g)", 3700),
        ("6(a)", 1711),
        ("6(b)", 1712),
        ("6(c)", 1610),
        ("7(a)", 146),
        ("7(b)", 321),
        ("8(a)", 1011),
        ("8(b)", 1089),
        ("8(c)", 1051),
        ("9(a)", 1330),
        ("9(b)", 1511),
        ("9(c)", 2561),
        ("9(d)", 2399),
        ("9(e)", 3011),
    ];
    entries
        .into_iter()
        .filter(|(key, _)| compact.starts_with(key))
        .max_by_key(|(key, _)| key.len())
        .map_or(0, |(_, code)| code)
}

pub fn activity(parser: &str, p: &Value, constant: u16) -> anyhow::Result<u16> {
    let fuel = field(p, &["Type", "FuelType", "Fuel", "primary_fuel"]);
    Ok(match parser {
        "constant" => constant,
        "gppd" => match field(p, &["primary_fuel"]).trim() {
            "Hydro" | "Geothermal" => 3512,
            "Solar" => 3599,
            "Nuclear" | "Gas" | "Oil" | "Coal" | "Petcoke" | "Biomass" | "Waste" => 3511,
            _ => 0,
        },
        "annex" => annex(&field(p, &["EPRTRAnnexIMainActivity"])),
        "naics" => naics(&field(p, &["NAICS", "FAC_NAICS_CODES"])),
        "msha-sic" => msha_sic(p),
        "eia-technology" => eia_technology(&field(p, &["Technology"])),
        "gem-fuel" => gem_fuel(&fuel, false),
        "explicit-fuel" => gem_fuel(&fuel, true),
        "generation-type" => match field(p, &["Tipo"]).to_uppercase().as_str() {
            "HE" | "MICRO CENTRAL HIDROELECTRICA" => 3512,
            "SL" | "SOLAR FOTOVOTAICA" => 3599,
            "TG"
            | "BM"
            | "DO"
            | "TERMOELECTRICA DIESEL O GAS OIL"
            | "TERMOELECTRICA GAS NATURAL" => 3511,
            _ => 0,
        },
        "generation-fuel" => {
            let f = fuel.to_lowercase();
            if ["wind", "eolic", "eólic"].iter().any(|s| f.contains(s))
                || f.is_empty()
                || f.contains("unknown")
            {
                0
            } else if f.contains("hydro") {
                3512
            } else if ["solar", "photovolt", "fotovolt"]
                .iter()
                .any(|s| f.contains(s))
            {
                3599
            } else {
                3511
            }
        }
        "plant-category" => {
            let f = field(p, &["CATEGORY"]).to_lowercase();
            if f.contains("wind") {
                0
            } else if f.contains("hydro") || f.contains("pump") {
                3512
            } else if f.contains("csp") || f.contains("solar") {
                3599
            } else {
                3511
            }
        }
        "mineral-title" => {
            let f = field(p, &["MINERALES"]).to_uppercase();
            if ["CARBÓN", "CARBON", "ANTRACITA", "HULLA", "LIGNITO", "TURBA"]
                .iter()
                .any(|s| f.contains(s))
            {
                500
            } else if [
                "ORO",
                "COBRE",
                "HIERRO",
                "PLATA",
                "ZINC",
                "PLOMO",
                "NIQUEL",
                "PLATIN",
                "MOLIBDENO",
                "MANGANESO",
                "COBALTO",
                "ESTAÑO",
                "TUNGSTENO",
                "MERCURIO",
                "EMERALDA",
                "ESMERALDA",
            ]
            .iter()
            .any(|s| f.contains(s))
            {
                700
            } else if [
                "ARENA",
                "GRAVA",
                "ARCILLA",
                "CALIZA",
                "MARMOL",
                "GRANITO",
                "YESO",
                "FELDESPATO",
                "CAOLIN",
                "RECEBO",
                "ROCA",
                "CANTERA",
                "BENTONITA",
                "DOLOMITA",
                "ANHIDRITA",
                "FOSFORICA",
            ]
            .iter()
            .any(|s| f.contains(s))
            {
                800
            } else {
                700
            }
        }
        other => anyhow::bail!("unknown facility classifier {other}"),
    })
}
