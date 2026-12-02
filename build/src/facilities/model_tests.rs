//! The shipped facility tables read real site names and site kinds as the map needs them.

use super::{
    model::Model,
    records::{Facility, INDUSTRY},
};

fn shipped(year: &str) -> Model {
    Model::read(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../years/tables/{year}/facility-model.json")),
    )
    .unwrap()
}

fn named(name: &str) -> Facility {
    Facility {
        role: INDUSTRY,
        name: Some(name.into()),
        ..Default::default()
    }
}

#[test]
fn shipped_name_rules_keep_mines_and_mills_and_drop_words_that_only_contain_a_keyword() {
    let names = [
        // A mill is named by what it makes; "Mill" alone says nothing.
        ("Sinton Steel Mill", 2400),
        ("Blandin Paper Mill", 1600),
        ("Riceland Rice Mill", 1000),
        ("Somerset Mill", 0),
        ("Windmill Lane Industrial Estate", 0),
        // A short keyword starts a word and may be its stem.
        ("Minera Escondida", 700),
        ("Brunswick Mines", 700),
        ("Mineração Oriente Novo", 700),
        ("Dow Plaquemine Complex", 0),
        ("Kamenolom Mokrá", 700),
        ("Lom Mokrá", 700),
        ("Starý lom", 700),
        ("La Mina", 700),
        ("Lomas Industrial", 0),
        ("Sullom Voe Oil Terminal", 0),
        ("Huta Pokój", 2400),
        ("Centro Industrial La Chutana", 0),
        ("Johnson Tiles", 2300),
        ("Destilería YPF", 0),
        ("PT Pertamina EP", 0),
    ];
    for year in ["2024", "2026"] {
        let mut sites = names.map(|(name, _)| named(name));
        shipped(year).infer_names(&mut sites);
        for (site, (name, activity)) in sites.iter().zip(names) {
            assert_eq!(site.activity, activity, "{name} on the {year} table");
        }
    }
}

#[test]
fn shipped_office_sites_are_a_fallback_that_any_register_overrides() {
    for year in ["2024", "2026"] {
        let model = shipped(year);
        let mut office = named("Example Stahlwerk GmbH");
        office.site_subtype = 11;
        assert!(model.accepts(&office, 2410), "{year}");
        let mut plant = named("Example Station");
        plant.site_subtype = physics::emission::industrial::SUBTYPE_POWER;
        assert!(
            model.accepts(&plant, 3511) && !model.accepts(&plant, 6200),
            "{year}"
        );
    }
}
