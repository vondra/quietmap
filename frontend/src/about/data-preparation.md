---
title: Data preparation
intro: How loud each road, railway, flight, ship, factory and building is, and where the numbers come from.
---

<!-- SECTIONS -->

Every source of noise on the map has a sound power: how much noise it gives off by day, evening and
night. Where somebody counted, the count is used. At Baker Street, London's Marylebone Road carries
the Department for Transport's count of 47,531 vehicles a day (2024). Where nobody counted, an
estimate stands in, and the [country pages](/about/data-sources) say which is which.

## A map year

A map year names the state immediately before its cutoff and the interval over which movements
are averaged. An input's observed interval describes the data; its publication date says when
it was released. A count for 2024 published in 2025 remains a 2024 observation. A snapshot at
the cutoff itself belongs to the next state. Movement intervals include their first day and
exclude their last.

Every input follows one uniform admission rule by kind:

- **World snapshots** (OpenStreetMap and Overture building footprints) are strictly pre-cutoff.
- **Physical structures and static inventories** (terrain and rasters, noise barriers, building
  heights and attributes, wind turbines, industrial registers, rail and road network geometry,
  station lookups, boundaries and climate) stand for the map date even when observed later:
  items carrying opening or closure dates are filtered to the map cutoff, post-cutoff removals are
  restored to standing, and undated items stand as they are without inventing historical operation.
- **Activity and flows** (traffic counts, timetables, hourly counts, level crossings, flights,
  ships, airport operations and corridor assumptions) take the target year or an earlier vintage
  by default. Laws and practices apply over their documented validity intervals (church bells,
  calls to prayer, venue hours, implicit speed-limit rules); standing practices measured later
  still apply to earlier years unless dated evidence shows a different practice. Where no
  activity dataset covers the target year, the nearest vintage, later or earlier (a timetable whose
  service ended before the year's window), may be declared explicitly as a **fallback vintage**, read over
  its own observed span: its signed vintage gap is derived from the manifest and shown on the
  source pages alongside its reason (and in popup citations for datasets cited in the popup).

A fitted table is admitted only when every input used to derive it is admitted. For example,
traffic counts divided by a newer mapped road length cannot supply an earlier year's rate. A
table fitted on the year's own mapped state, such as the building heights by floors and footprint
area, the posted-speed medians, the railway country factors, a hotel's trips per floor area, the
seats outside bars and restaurants or the buses on uncounted roads, is fitted by the year's build
after that state is prepared and published with the year. A required model table that is missing
stops the build. Where a country has no counts, the documented world model still applies. Source
lists appear only for maps that have been built.

<details>
<summary>The year manifest and input tables</summary>

Each manifest in `years/` records the state cutoff, movement window and public source metadata.
Inputs are resolved by id below the year's own source root; public manifests contain no local
file paths. Tables in `years/tables/` use one JSON row format and record their derivation beside
the data. The completed output carries its manifest, its hash and its cutoff; readers verify
them before accepting the year. The website and popup read their citations from the same
manifest, using the builder's admission result.

Ships are prepared from the named vessel-density and presence reports on their native grids.
Coverage takes priority even where no vessel was observed. Each cell keeps its source grid’s
coordinate system and dimensions. Weather is built from the admitted climatology’s completed
occurrence counts and absorption means, pinned by their digest. Missing inputs or incomplete
ship coverage stop the build; another year’s observations are never substituted silently.
Preparing the other source data remains a separate step. A manifest does not establish that a
map or its derived tables already exist.

</details>

<details>
<summary>Preparing the mapped geography</summary>

`qm-build osm` reads the manifest's OSM snapshot and normalized country polygons. It first
records relation membership and shared transport nodes, then loads the coordinates needed by
the selected features, including untagged relation-member ways. A final pass assembles the
footprints and transport chains. Original node identities, route-member order and each split
piece's position on its source way remain available to the traffic builders. Missing nodes
break transport chains; they never create an invented connecting transport segment. Footprints
retain the original outer-ring assembly, which can omit missing vertices or incomplete relations.

The output contains the OSM-derived roads, railways, industrial sites, leisure features,
transport controls, airports, buildings and barriers for the requested squares. Country
ownership follows the declared polygons, including their holes; a coastal transport point is
assigned only when exactly one country boundary is within 2 km. Where country interiors disagree,
the identity remains unknown instead of depending on polygon order. Industrial sites use their
original centroid on land. `qm-build osm-regions` converts the declared boundary edition and
country identities into this common polygon format. Explicit speed tags are decoded directly;
implicit legal tokens need a dated table in the manifest and remain unknown without it. Numeric
zone tokens also need the admitted unit convention; a standalone number or an explicit unit
remains usable without that table. Country columns and the country record are retained; the old
metro lookup and unused row-level city and continent columns are not produced. A selected square
gets its geographic record even when it contains no OSM features. The global topology files
`<out>.railway-ways.arrow` and `<out>.train-routes.arrow` are written beside the square tree.
Buildings and walls are merged in the following step. Traffic counts and facility observations
have their own preparation steps.

The implementation is in `build/src/osm/`; the boundary converter is in `build/src/inputs/osm_regions.rs`.

</details>

<details>
<summary>Preparing buildings and noise walls</summary>

Buildings can block sound even where OpenStreetMap has no building record. Preparation matches
OSM buildings to Overture footprints by overlap and keeps the remaining footprints, including
their courtyards. The original OSM outline and activity attributes remain separate from the
outline used to screen sound. A car park or playing field does not borrow a nearby roof.

A measured building height takes precedence over a raster roof measurement, a mapped height,
a floor count, an Overture height and finally the year's height-by-area table. Roofs sampled
from a raster need at least three valid pixels and 30% valid coverage of the footprint.
Registry floor counts fill gaps in mapped counts. A surveyed wall replaces a mapped wall only
where its start, middle and end coincide within 5 m; crossing walls remain separate.

The height-by-area table and the metres a floor are the year's own. The year's build fits them
after the buildings and surveys are prepared, from every mapped building a survey measures, such
as Prague's height raster, the Dutch 3DBAG or Japan's PLATEAU cities. Each such building takes
the roof preparation would read, the raster's mean replaced by a matched survey footprint's height;
a surveyed roof below 2 m counts as none. Floors give metres a floor by least squares; buildings
mapping neither height nor floors give a median roof for each fifth of footprint areas.

The year manifest selects the observations. Shared survey caches require a publisher edition,
and normalized observations carry the year. A missing historical survey leaves the next available
height estimate. Preparing these inputs does not establish that the historical map is complete or
that changes between years are validated.

`qm-build structure-observations` converts publisher objects; `qm-build structure-height-model`
fits the height table; `qm-build structures` writes the single building-and-wall table. The
implementation is in `build/src/structures/` and the publisher converters in
`build/src/inputs/structure_observations/`. The height table's format and derivation are in `years/tables/`. The
obsolete footprint lookup index is not produced.

</details>

## Roads

A road gets louder with more vehicles, more lorries and higher speed: twice the traffic adds about
3 dB. Speed is the signed limit, else the country's legal limit for the road's class.

Traffic is where the map is least sure. On the 2026 map, of the world's 5.8 million km of
motorways, trunk and primary roads, 31 % have official traffic figures: counts cover 18 %, such as
the 148,831 vehicles a day the
[<abbr title="Highway Performance Monitoring System, the US federal road traffic database">HPMS</abbr>](https://www.fhwa.dot.gov/policyinformation/hpms.cfm)
gives New York's Brooklyn–Queens Expressway (2022), and national estimates cover the rest, in
China, India and a few other countries; another 14 % take their traffic from a model trained on the
counted roads (predicting traffic from the trips buildings within 1, 5 and 15 km make), and the
remaining 54 % have only an average for their road class in their country (October 2026). On the
2024 map (the annual builder below), national road classifications are not used as traffic counts
and manually drawn city boxes are not used: located counts give the strongest local evidence,
route-wide counts are less precise, and
where no admitted count reaches a road, the global road model and nearby buildings supply the
estimate. In both years, a side street nobody counted carries the trips its own buildings make, and
in a town a residential street that a bus line runs along carries at least what an unclassified
street there carries; on the 2024 map so does a two-way residential street that is a shortcut between
main roads. The country’s source page identifies which counts, tables and
models apply in each year.

<details>
<summary>Road observations and historical traffic</summary>

The annual road builder below prepares the 2024 map and subsequent annual builds (the served 2026
map kept the earlier country tables and network estimates documented on the country pages).

A road observation keeps the period actually counted, its location or route, the direction and count scope, the source, and a separate value or missing flag for each vehicle class. A reported zero stays zero; a missing class is inferred and remains marked estimated. A published group, such as all trucks, keeps its total while the selected year’s class model estimates its parts. Measured vehicle classes retain that status even when the count is shared between carriageways or continued along the road. A count of one direction, both directions and a whole street cross-section have different meanings when divided between mapped carriageways.

Each map year selects explicit publisher editions and converter definitions. A later publication can supply earlier observations, and rows dated on or after the year’s cutoff are filtered out unless the input is an explicitly declared fallback vintage (such as Prague’s 2025 workbook or New Zealand’s 2026 carriageway snapshot for 2024). The country’s source section states both coverage and any fallback vintage gap; where no road count is used, the global road model and mapped buildings provide the estimate. Road classifications and manually drawn city boxes are not traffic measurements. Each publisher also declares, from its own documentation, how it chose where to count: every section of its network, a random sample of locations, or sites it selected, such as a city's busy streets or permanent stations. Where no document says so, a national authority's table of its own network is taken as the whole network and any other set of counts as selected sites; the recipe marks the design as assumed.

One matcher uses the observation’s declared route, geometry, direction and source priority. At an equally near survey endpoint, the road’s two endpoints distinguish which surveyed section it follows. Conflicting counts with equally good support remain unassigned. Compatible counts can continue along a road through its original mapped nodes, including across a country border or a gap in the coastline data; a branch or conflicting count stops that continuation. Allocation shares a physical cross-section between parallel carriageways and preserves the published total. The final road reader applies the selected year’s vehicle shares, period fractions and speed tables.

Historical class priors and vehicle shares use admitted measured counts. Motorways, trunk and primary roads and their ramps take the 2026 map’s priors instead: the 2024 counts that would fit them come from the United States, whose trunk roads are freeways and expressways. So do tracks: the counted local roads are public roads, which most field and forest tracks are not. A main road without a count outside the United States takes the 2026 map’s vehicle mix, the medians of 16 countries’ counts: the 2024 sections are the United States’ alone, whose heavy class holds only combination trucks (1.1 % on an urban secondary road, where the 16 countries count 5.5 %). Period shares use complete station-days; where only an all-vehicle hourly series exists, it is the proxy for the non-heavy profile. The weekday conversion is fitted from the same year’s complete days. A legal speed applies only within its documented validity; a posted-speed fit reads numeric limits from the admitted OpenStreetMap state and uses the same settlement and building-density classification as the road model. A fitted cell needs at least 30 mapped pieces. An unavailable local-street background fit leaves the global class estimate. The historical training populations and sample counts accompany the model tables.

</details>

<details>
<summary>How a road's sound power is computed</summary>

The emission follows <abbr title="Common Noise Assessment Methods in Europe, the EU's method for road, railway and industrial noise">CNOSSOS-EU</abbr>
from the traffic, the vehicle mix, the speed, the surface and the gradient, with acceleration at
junctions and the place's yearly air temperature.

- **Traffic without a count.** On the 2026 map, secondary and tertiary roads with only a class
  estimate follow a model of the trips nearby buildings make fitted on 13 European countries (and
  where a country's default stands instead — Russia, Turkey, Japan, Iran, Ukraine — it is kept),
  and in a town an unclassified street or a residential street that a bus, trolleybus or coach line
  runs along carries at least what Great Britain's, France's and Sweden's counted unclassified
  streets carry among as many trips within 2 km. On the 2024 map, secondary and tertiary roads with
  only a class estimate (and, as a floor in towns, unclassified roads and residential streets with a
  bus line) follow a law of the trips their buildings make within 1, 2 or 5 km, whichever predicts
  the counts best, fitted with every country weighed alike and the trips held at the counted
  roads' 90th percentile on the year's random samples and on the whole networks that cover most
  of their class's mapped length in their country. A network's counts covering less, and counts at
  sites a publisher selected, carry their own roads but stay out of this law: Germany's federal
  and Poland's voivodeship roads, under 1 % of their countries' tertiary length, average 7 to 8 dB
  above it, where Sweden's state roads, 86 % of Sweden's, average 0.9 dB below it (mean absolute
  difference 3.7 dB). A rural road network
  counted on its own,
  Thailand's, follows its own law. Motorways, trunk and primary roads follow one law of the trips
  within 1, 5 and 15 km, their lanes and one-way carriageways, fitted on counts of every design
  (stations on major roads read within the whole networks' range), in the countries whose counts it
  predicts better, held out, than the other countries' class constants do; elsewhere the class
  estimate stays. No country's law is shifted to its own counts. A street carries the trips its
  buildings make, OpenStreetMap's and Overture's, routed along the street network to the nearest
  main road. A hotel makes 2.45 car trips a room a day: ITE's measured 8.17 vehicle trips a room
  (Trip Generation, 9th edition, land use 310) at an assumed half occupancy and 60 % by car, two
  factors without a measured source. Its rooms come from its floor, at the floor a room of the
  year's mapped hotels, hostels, motels and guest houses that state their rooms: 85 m² in 2026
  (75 m² in 2024).
  On the 2024 map, in a town, an unclassified street, a residential street that a bus, trolleybus or
  coach line runs along, and a two-way residential street that is a shortcut between main roads carry
  at least what counted unclassified streets that stand for their class (Great Britain's random
  sample) carry among as many trips around it (a one-way street with a line what a two-way one
  carries). A street is a shortcut when it lies on the shortest way along side streets from one
  junction with a main road to another and the main roads offer no way as short between the two:
  traffic leaves the main roads where the side streets save it distance. One-way streets and roads
  are driven their way only, and a street or main road mapped private, destination, permissive,
  customers, agricultural or forestry carries nobody through (a street mapped for residents or by
  permit is not yet told apart). The streets are read within one square of the preparation's grid:
  a street whose second junction lies in the next square is no shortcut, and one whose main roads'
  way runs through the next square is one. Without a line, a dead end, a loop, a crescent beside its
  main road and a street whose junctions the main roads join more directly carry their own
  buildings' trips. The same sample's residential streets, which no step of the model reads (its
  unclassified streets fit the law), chose the rule and measure it: the 1,717 urban two-way ones that
  are a shortcut carry 907 vehicles a day in the median; the trips routed down them read 8.5 dB low
  (mean absolute error 8.7 dB), this rule 0.8 dB low (3.1 dB), and 3.9 % of them more than 6 dB
  high. The more a shortcut saves, the more it carries: 677 a day where the main roads' way is up to
  a quarter longer, 1,120 where it is twice as long or more, against one level of the law. The 1,248
  others between two main roads carry 469 a day and the 480 dead ends and loops 372; their routed
  trips read 5.5 and 4.7 dB low, a gap that through traffic does not explain. Living streets,
  service roads and one-way streets without a line keep their routed trips; no counts of them stand
  for their class. On the 2026 map's sample (2 km radius), 592 residential streets with a line carry
  1,820 vehicles a day in the median; the trips routed down them read 8.2 dB low, the line's rule
  0.5 dB.
- **A count beside its road.** A count that a dataset put on a service road, side lane, street or
  ramp beside the counted road, within 10 % of that road's own and within 30 m of it, or on a side
  lane of the road's name with its very count, belongs to the road: the way takes the model of its
  class (a ramp the major roads'), and where none gives it a count it carries only its mapped buses.
  At London's Baker Street the service road beside Marylebone Road carried the road's 43,031
  vehicles a day a second time. A tunnel, which emits nothing and keeps no traffic in the data,
  counts as its road at its portals: in Brno, Kohoutova over the Husovice tunnel carried the
  tunnel's 44,000 vehicles a day; in Madrid the avenues over the buried M-30 carried the
  motorway's. A main road running alongside a busier one with its count, and a two-way lane between
  a freeway's carriageways with their two directions' count, are copies too: San Francisco's
  Bayshore Boulevard carried US 101's 223,000 vehicles a day, Houston's and Atlanta's car-pool and
  reversible lanes 270,000 to 320,000 on one or two lanes.
- **A count held against its road.** Where road pieces meet end to end and no other road joins
  them, no vehicle can enter or leave: a counted road carries one count there, the one most of its
  length carries (on Argentina's Ruta 40 in La Rioja consecutive pieces carried 17,400, 58,222 and
  200 vehicles a day from three stations). No lane carries more than the busiest counted lanes do,
  29,400 vehicles a day on a one-way carriageway and 14,000 on a two-way road (for this, a road that
  tags no lanes takes those of the piece whose count it carries; where that tags none either, a
  two-way road has two and a one-way carriageway carries at most 72,900, as the counted untagged ones
  do): a count or a publisher's estimated road count
  above that takes the model of its class, bounded by it (or is cut to lane capacity where mapped
  buildings are too sparse to predict), while a class-median fallback (or a national-table
  estimate retained on the 2026 map, such as India's 70,000 vehicles a day on two-lane trunk roads)
  is cut to it. A count under a
  fortieth of what the major roads' model predicts for its class, lanes and surroundings is not the
  road's (Warsaw's Trasa Łazienkowska carried 32 vehicles a carriageway a day, another road's count
  joined by its route number), nor is a national table's value or a country's default far under
  where the counts of its class and surroundings lie around that model (Riyadh's King Fahd Road 7,346
  a carriageway): those take the model too. The lane capacities and these fractions of the model were
  measured on the counts of the 2026 map and hold for every year; the model they are held against is
  each year's own.
- **Vehicle mix.** A count's own mix where it gives one; otherwise a main road takes the counted
  median of its class, a local street 1 % medium and 2 % heavy vehicles, a US road its state's mix
  ([<abbr title="the US Federal Highway Administration">FHWA</abbr>](https://www.fhwa.dot.gov/policyinformation/statistics.cfm),
  table VM-4). Day, evening and night shares are measured in the United States, Japan, Germany, the
  Netherlands, Great Britain, Spain and Thailand, elsewhere taken from the region's median or a
  default.
- **Electric cars, trolleybuses and motorcycles.** Battery-electric cars, at their country's 2024
  share
  ([<abbr title="International Energy Agency">IEA</abbr>](https://www.iea.org/data-and-statistics/data-tools/global-ev-data-explorer)),
  make rolling noise only, and on the 2024 map so do the trolleybuses among a street's buses: by
  CNOSSOS-EU's coefficients a trolleybus at 50 km/h emits 4.6 dB less than a diesel two-axle bus and
  4.0 dB less than an articulated one. Motorcycles run 3.8 dB louder than cars, 2.9 dB pulling away (ASJ
  RTN-Model 2018), at shares from counts and national fleets (WHO 2023).
- **Speed.** An unsigned road takes its country's legal limit for its class, else 100 km/h on a
  motorway and 70 on a trunk road; on primary, secondary, tertiary and unclassified roads the
  median signed speed of the class in the country replaces it where that is lower or no legal limit
  is known. A residential street takes 30 km/h and a living street, service road or track 20, or
  the class's lower median sign (a German living street 10). A main road signed slower than walking
  pace or faster than any country's limit (140 km/h) counts as unsigned: Barcelona's Passeig de
  Maragall was signed 4. On a two-way road outside towns, other than a motorway, at or above its
  country's open-road limit of 80 km/h or more (or at 80 km/h or more where no national rural limit
  is listed), cars drive at 0.845 of it; on the 2024 map, medium and heavy vehicles (lorries and
  buses) also drive at 0.799 of it (still under their cap) — DfT's measured free-flow shares on
  60 mph national-limit single carriageways for cars (Great Britain) and for heavy goods vehicles
  (England and Wales only, where HGVs over 7.5 t have a 50 mph limit; Scotland did not raise that
  limit), applied to medium and heavy vehicles including buses as a proxy (the 2026 map applies the
  0.845 rural factor to cars only). Lorries and buses drive at most 80 km/h, or 90 to 100 in ten
  countries in the 2024 map (90 to 105 in thirteen countries in the 2026 map).
- **Buses and bridges.** Uncounted roads also carry the buses of the lines mapped on them, a line at
  most twice, for its two directions, however many of its variants are mapped. One line direction
  carries 30 buses a day where 100,000 trips a day begin or end within 2 km; a street's buses grow
  with the 0.67 power of its line directions and the 0.47 power of those trips up to 600,000, and
  never fall below 12.5 % of that. A trolleybus line counts as 2.75 bus lines (6 on the 2024 map,
  whose timetables run 52 km of trolleybus rows); on the 2024 map the buses that weight runs are
  trolleybuses, and a line that tags its interval counts as buses. Where the buildings are not
  mapped, the trips' part is 0.43 outside built-up areas and 1.40 inside. A line that tags
  its interval runs its shortest one for 18 hours in each direction, a coach line 4 times a day.
  The law is fitted on the
  <abbr title="General Transit Feed Specification, the format of public timetables">GTFS</abbr>
  timetables of 35 cities and rural areas in 14 countries, where it reads the buses 0.4 dB high in
  the median place, from 7.1 dB low in Tel Aviv to 3.2 dB high on the Setúbal peninsula; in eight
  German cities left out of the fit, 2.2 dB high. Buses keep the timetables' shares of their stop
  calls: 73 % by day, 16 % in the evening and 11 % at night. A road on a bridge emits from its deck,
  straight between the ground at the bridge's two ends.
- **Each year's bus law.** The numbers above are the 2026 map's. A year's build fits them again on
  26 of those places in 11 countries, the ones with a timetable of that year: each place's bus trips
  of one ordinary week, a trip's shape running along an uncounted road where it passes within 15 m
  of the road's middle within 30 degrees of its direction (a one-way road only in its direction),
  against the year's mapped lines and the trips its buildings make within 2 km. The bound on those
  trips (in steps of 100,000) and the trolleybus weight (in quarters) are the pair that fits best;
  the floor is where the timetables stop falling with the trips, the geometric mean of the roads
  of fewest trips that run at least their share; where the buildings are not mapped, the trips'
  part is the law's geometric mean on each kind of road where they are; the period shares are the
  places' medians, and a coach line runs the median of the coach routes its timetables run through
  the places. The 2026 law came before these rules: its bound was read off the binned residuals, a
  coach line's 4 a day was a judgment, and its places included Denmark's, New South Wales's and
  Sofia's, which keep no timetable of 2024.

</details>

<details>
<summary>Default traffic by road class</summary>

The 2026 map uses these global class priors, and the 2024 map those of motorways, trunk and primary
roads and tracks. Local counts, the fitted traffic models and national class medians come first; these global
priors are not the September 2026 national fit.
Motorways, trunk and primary roads with 1 to 6 lanes take these vehicles a day per lane (a
three-lane urban one-way motorway: 3 × 12,543 = 37,629):

| Road | Direction | Rural | Urban | Surroundings unknown |
|---|---|---:|---:|---:|
| Motorway | One-way | 6,174 | 12,543 | 7,331 |
| Motorway | Two-way | 2,305 | 4,396 | 2,305 |
| Trunk | One-way | 2,950 | 6,188 | 3,652 |
| Trunk | Two-way | 1,959 | 4,000 | 2,205 |
| Primary | One-way | 3,314 | 4,980 | 4,579 |
| Primary | Two-way | 1,977 | 4,136 | 2,636 |

Without a plausible lane count, and on secondary and tertiary roads, the whole carriageway takes
these vehicles a day:

| Road | Direction | Rural | Urban | Surroundings unknown |
|---|---|---:|---:|---:|
| Motorway | One-way | 5,208 | 30,980 | 6,008 |
| Motorway | Two-way | 6,297 | 7,640 | 6,297 |
| Trunk | One-way | 5,061 | 9,744 | 6,652 |
| Trunk | Two-way | 4,260 | 8,289 | 4,840 |
| Primary | One-way | 4,966 | 7,963 | 7,103 |
| Primary | Two-way | 3,644 | 9,322 | 4,500 |
| Secondary | One-way | 1,030 | 3,222 | 1,500 |
| Secondary | Two-way | 2,061 | 6,445 | 3,000 |
| Tertiary | One-way | 2,266 | 4,298 | 4,132 |
| Tertiary | Two-way | 1,002 | 2,562 | 1,506 |

A track carries 5 vehicles a day times its access: 0.5 where it is untagged, open to all, private or
agricultural, 0.4 for forestry, 1.5 for customers, 2.5 for destination traffic, 4.5 where driving is
permitted, none where it is barred. A one-way track carries half.

In squares with too few mapped buildings, uncounted roads keep the fixed estimate for their class or
country, and local streets the estimate of the prepared road tables.

<!-- NATIONAL CLASS PRIORS -->

Directional counts are kept as published; counts of both directions are shared between
carriageways, and a divided main road whose other carriageway is missing takes half.

</details>

## Railways

A railway is as loud as its trains: how many pass, how long and heavy they are and how fast they
run. Passenger trains come from public timetables. Freight, which almost no country publishes,
is estimated, and much of it runs at night. Where no timetable is published, as for the railways of
Japan, Korea, Great Britain and Brazil, a line takes its class's default: in their cities, where
trains run every few minutes, the railway reads 5 to 10 dB too quiet.

Train counts come from <abbr title="General Transit Feed Specification, the format of public timetables">GTFS</abbr>
feeds and national timetables, every train routed along the track network and every tram and
metro counted at its stops: on the 2026 map, outside the United States, the trains of each
timetable's busiest Wednesday (Wednesday 8 April 2026 for Czechia's national timetable; and in the
United States, and in France on every line of 82 of the 227 map squares that hold French railways
and on the tracks elsewhere that the September timetables left to the class estimate and the March
versions time whole, the mean of the days of the year to 31 August 2026 that their archived
timetables cover, weekends included); on the 2024
map, the mean over all 366 days of 2024, weekends included, with missing calendar dates estimated
from each operator's covered-day mean (while declared fallback-vintage timetables average over
their own published service calendar). Freight
comes from defaults calibrated in 28 European countries (32 on the 2024 map) and Turkey against
official goods train-kilometres
([Eurostat](https://ec.europa.eu/eurostat/web/transport/database) 2024; the United Kingdom 2019;
on the 2024 map, each country's latest published Eurostat year up to 2024), and on the 2024 map in
the United States and Canada from
[<abbr title="US Federal Railroad Administration">FRA</abbr>](https://data.transportation.gov/Railroads/Crossing-Inventory-Data-Form-71-Current/m2f8-22s6)
and [Transport Canada](https://open.canada.ca/data/en/dataset/d0f54727-6c0b-4e5a-aa04-ea1463cf9f4c)
level-crossing counts after subtracting passenger trains (class defaults on the 2026 map). At
public level crossings in the United States and Canada, locomotives sound their horns.

<details>
<summary>How timetables become annual train counts</summary>

The calendar-averaging rules below apply to the 2024 map and, on the 2026 map, to the 54 United
States timetables and, in France, to SNCF's national and Transilien timetables and the trams and
metros of 27 networks: on every line of 82 of France's 227 railway squares, with the neighbours'
timetables on the lines of those squares, and elsewhere on the tracks that the September timetables
left to the class estimate, that the March versions time whole and whose taking changes no other
track as the map draws it. The 82 are the squares where, by an estimate on the prepared counts,
France's March versions change a French line by half a decibel or more, and where no line loses its
timetable as the map draws it. The other French tracks keep the September timetables' busiest
Wednesday, or the class estimate where no timetable reaches them. SNCF files coach trips among its
trains (5,594 of the 49,772 trips of its national timetable of 1 March 2026, most under train
routes): the 2024 map leaves out the 8,090 coach trips of its June 2024 timetable, while the 2026
map still counts them as trains. The other timetables of the 2026
map give the trains of their busiest Wednesday
(Wednesday 8 April 2026 for Czechia's national timetable), so DELFI, Denmark and Luxembourg all
supply scheduled counts on the 2026 map.

Where calendar averaging applies, service calendars and their additions and cancellations are
counted for every day of the observation window, including weekends. The sum is divided by the
number of days in that window. A timetable that covers only part of the window contributes its
recorded departures. For the missing dates, the map uses that same timetable's mean daily service
on its covered dates and, on the 2024 map, keeps this estimated part separate. On a matched line, a covered day
with no scheduled service counts as zero. A service with no departure on an incomplete calendar
has no annual timetable estimate and keeps the declared class or corridor model. Zero service
remains zero when the calendar covers the entire observation window. Lines with no matched
timetable also retain their class or corridor estimates.

Each operator keeps its own observation horizon and its own estimate, even when several
operators share one feed. Without a complete declared feed window, its horizon runs from the
first to the last date defined by its selected service calendars. Seasonal and weekday patterns
from the same operator share that horizon; separately extending each pattern would count
seasonal alternatives together.
A complete published feed window can establish zero service outside an operator's active dates,
such as a concession handover. Where that metadata overstates the archive's actual coverage,
the input uses its service-calendar bounds instead; the source description records why.
A calendar's date range cannot prove that an archive retained every earlier service.
Even a horizon spanning the whole year can omit trains that no longer run. The estimated
share identifies missing calendar dates; it is not a measure of overall completeness.

A future-only path makes no zero claim unless the publisher's declared feed window covers
the entire observation window. Overlapping alternative feeds follow source priority; they
are not summed or stitched into one calendar. Missing dates in the winning feed remain estimated.
The available months may have a different service mix from the rest of the year, so an incomplete
calendar cannot establish the actual full-year mean.
Where no timetable archive exists for the selected year, either a declared fallback vintage or
the map's class and corridor estimates apply.
The train details show how much of a mixed count comes from dates without timetable data.

Observed and calendar-estimated trains use the same modelled day, evening and night shares
and the same source factor. Class estimates keep their national factors; the annual result
is not forced to a national total.

For 2026 in the United States, the window is 1 September 2025 through 31 August 2026:
Amtrak's and 53 commuter, metro and light-rail feeds are archives of the Mobility Database — the
last stored before the window's end that covers four weeks of it, or the days a shorter publishing
horizon covers, or for SunRail and Sacramento a later archive that still covers part of it.
France's timetables are versions kept by transport.data.gouv.fr: of those it stored first in each
month from June 2025 to August 2026, the one whose calendars (of the trains, or of the trams and
metro) span the most days of the window and, of equals, the one stored nearest the window's
middle, so that a network publishing a month ahead is not read in August.

For 2024, the window is the calendar year. The United States' timetables are the same systems'
archives chosen by the same rule: 54 archives stored in 2024 plus the July 2023 Hartford Line
archive (whose calendar runs through 9 June 2024), including San Diego's Coaster and Sprinter and
the Kansas City streetcar, supplemented by 2026 fallback vintages for Charlotte's light rail and
Honolulu's Skyline where no 2024 archive exists; Buffalo's Metro Rail keeps class estimates. Poland's trains combine the 2024
archives of PolRegio, PKP Intercity, SKM Warszawa (from Warsaw ZTM) and four regional railways with
a 2026 fallback vintage of the joint Polish Trains feed restricted strictly to the six remaining
operators without 2024 archives; the Silesian trams cover 23 days of the summer. Fallback-vintage
timetables average daily service over their own published calendar window without shifting dates
into the target year and without asserting zero-service absences.

Calendar dates, additions and removals follow the
[GTFS schedule specification](https://gtfs.org/documentation/schedule/reference/).
The [publisher converters](https://github.com/vondra/quietmap/tree/main/build/src/inputs/rail_movements)
and [network matcher](https://github.com/vondra/quietmap/tree/main/build/src/railways)
implement the same year-selected movement format for timetables and other rail observations.

Passenger and freight evidence are selected separately. Domestic national sources take priority
over general feeds; cross-border services do not replace another country's national counts.
On the 2026 map counts are assigned to their original track intervals, then shared across parallel
tracks once for the line. On the 2024 map a train is routed from stop to stop. At a stop it may use the nearest track and that track's line
beside it: a track with the same line number, or the same name where either has no number, within
50 m and 20 degrees of its heading; one with neither within 15 m and 10 degrees; no other line's,
and none mapped for freight only unless it is the nearest. Between stops it takes the
shortest way, kept to its trip's drawn path where the timetable draws one. Where the timetable draws
no path and a second way at most a fifth longer parts from the first, the train counts only where
the two run side by side, within 50 m and 20 degrees whichever line each is on: there either makes
nearly the same noise. Where what it counts is longer than two and a
half times the distance between the stops (along the drawn path, where there is one) plus 2 km, the
cheapest route between other tracks of its line at its stops that fits is taken, else the
cheapest from any passenger track passing each stop (where another line's track lies nearest the
stop, as on a station's other level); if none fits, the train stays off the map there rather than
counting on a long way round. At each point of its way a
passage is shared equally among its line's tracks there, the track it runs on and those beside it
within the same distances (a passing loop from switch to switch, a hairpin's two arms as two
tracks), so a double-track line carries
half its trains on each track and a line's tracks carry exactly the trains that passed; no later
step spreads them again. A track mapped for freight only, or taken by a yard's outline, takes no
share of another track's passage; a passage over a track mapped for freight only goes to its line's
tracks beside it, and stays on it only where it runs alone.
Station-to-station counts are routed and shared the same way, their freight trains among the
tracks that take freight, and a counted crossing keeps each track's share. The annual sum retains repeated passages and
changes of direction. Trams, light
rail and metros are not routed: each track within 500 m of a station takes the station's
departures in both directions (a station is a stop's topmost parent in the timetable, else the
stops of its name within 150 m), and the line carries each station once, shared by its tracks; a
track farther from every station keeps its estimate. A route type a publisher files under the other kind of track than
the one its trains run on is counted as that track's (St. Louis files MetroLink as rail).

</details>

<details>
<summary>How a train's sound power is computed</summary>

- **The train.** Each kind of train (passenger, freight, tram, light rail) has one sound power
  spectrum, its rolling noise growing with speed, set to a typical train by CNOSSOS-EU's
  per-vehicle computations: a passenger train is the mean of Germany's railway noise monitoring in
  2023 (26 axles, 176 m) up to 200 km/h and nears a 16-car high-speed set at 300; freight in the
  EU, Switzerland, Norway and Great Britain is the EU fleet's, quieter than elsewhere; light rail,
  with no typical train of its own, takes the regional train's correction. A heavy train's sound
  power is taken at no less than 50 km/h, a light-rail train's at 30, and freight runs at no more
  than 89 km/h; the trains of a period are spread along the line as CNOSSOS-EU spreads them.
- **The counts.** A stretch of track between two switches carries one count. Each year's build
  scales the default trains on its own prepared network. Default freight is scaled so that a
  country's lines carry its goods train-kilometres less the counted freight; on the 2026 map,
  Belgium and Greece publish no 2024 figure and keep the defaults' total, while on the 2024 map
  each country uses its latest published Eurostat year up to 2024 (including Belgium 2011 and
  Greece 2017). In the countries of the
  <abbr title="Trans-European Transport Network, the EU's main transport corridors">TEN-T</abbr>
  maps, a line takes the tier of its own country's TEN-T line, and freight is weighted 4 on a core
  corridor, 2 on another TEN-T line and 0.5 off them within the country's total. Default passenger
  trains are lowered, never raised, to the passenger train-kilometres the timetables leave of the
  national total; on the 2026 network the timetables of the median country they cover run within
  8 % of its national total (11 % on the 2024 network across the 14 countries where timetables
  cover at least three quarters of mapped passenger train-kilometres). Where the timetables run at
  least three quarters of a country's passenger train-kilometres, a line that a passenger train
  route mapped in OpenStreetMap runs on takes that remainder first, up to its default, and may also
  take the national figure's own error past the total: the median change of the country's Eurostat
  passenger train-kilometres from one year to the next over its last four reported years outside
  2020 to 2022, times one plus the figure's age in years. The lines no such route runs on take what
  is left, never less than none; elsewhere every line without a timetable takes the same factor.
  The 2026 factors
  were fitted before this, on the earlier prepared network, to 1.2 times the passenger
  train-kilometres and without Switzerland. In the EU, Switzerland, Norway and Great Britain
  37.6 % of freight runs between 22 and 06 h, as counted at the German monitors (36.8 % between 23
  and 07 h). Lines mapped as
  passenger-only take no default freight, nor do lines run at 250 km/h or more that are not mapped
  as carrying freight: high-speed lines carry passengers. Where parallel tracks share a corridor,
  default freight is divided only among the tracks that take it, and a passenger-only segment does
  not inherit default freight from a joined run. A high-speed line that posts no speed
  runs at its line's posted speed, else at 250 km/h, the median of the world's posted high-speed
  lines.
- **Metro and crossings.** Above-ground metro uses the light-rail model; track underground emits
  nothing outdoors. On the 2024 map, in the United States and Canada, open at-grade crossings in
  FRA Form 6180.71 and Transport Canada's inventory also supply through-train counts along
  junction-free heavy-rail runs, shared across physical main tracks; passenger trains from
  timetables or the crossing record are subtracted to leave freight. At a level crossing, horns
  sound over up to a quarter mile before the crossing, for half the crossing's trains in each
  direction; US quiet zones stay silent, and partial ones at night.

</details>

<details>
<summary>Default trains a day</summary>

Where no count or national estimate exists, tracks start from the world defaults below; on the
2026 map, six countries have main-line freight defaults of their own (Germany 24.5 trains a day,
Switzerland 31.4), while on the 2024 map every country starts from the world 20. The country
factors above then scale them: on the 2026 map, a French main line carries 23 passenger trains a
day; on the 2024 map, where France's timetables pass its national total, a French main line
without a timetable keeps its 80 default passenger trains if a mapped passenger route runs on it,
and carries none otherwise. A German main line carries 7 to 54 freight
trains by its TEN-T tier (7 to 55 on the 2024 map). Main, branch
and industrial use must be mapped; other lines take the unclassified row. Parallel tracks share
their line's count: on the 2024 map at each point it is divided among the line's tracks abreast
there, within the distances a train's route uses, so together they carry it once.

| Railway | Passenger | Freight |
|---|---:|---:|
| Main line | 80 | 20 |
| Branch | 30 | 5 |
| Industrial | 0 | 15 |
| Unclassified | 40 | 10 |
| Tram | 120 | 0 |
| Light rail or metro | 80 | 0 |
| Narrow gauge | 10 | 0 |
| Funicular | 40 | 0 |

</details>

## Aircraft

Aircraft noise comes from a year of real flights, recorded by volunteers' receivers of the
<abbr title="Automatic Dependent Surveillance–Broadcast, the position signal aircraft send">ADS-B</abbr>
signal aircraft send. Each flight is as loud as its type at its height, its thrust and its flaps
and gear. Where no receiver is near, low flights are missing and the map reads too quiet.
Military jets mostly do not send the signal, so near their air bases the map reads far too quiet:
on the airfield of Naval Air Station Oceana in Virginia Beach it gives 55 dB, where the Navy's own
[noise zones](https://cnrma.cnic.navy.mil/Installations/NAS-Oceana/Operations-and-Management/Air-Operations/Sound/)
reach 75 dB and more.

<!-- AIRCRAFT WINDOW -->

Each type flies on its noise tables from the
<abbr title="European Union Aviation Safety Agency">EASA</abbr>
[<abbr title="Aircraft Noise and Performance">ANP</abbr> database](https://www.aircraftnoisemodel.org)
by <abbr title="the European Civil Aviation Conference's method for noise around airports">ECAC</abbr>
[Doc 29](https://www.ecac-ceac.org/activities/environment/doc-29), 4th edition. Near nine of 59 large
airports the low flights read 5 to 23 dB too quiet: Beijing, Shanghai Pudong, Cairo, Casablanca,
Riyadh, Tehran, Accra, Moscow Sheremetyevo and Lagos. At Pudong, official monthly counts now supply
the take-offs and landings on its runways, but not the flights above them.

<details>
<summary>How a flight's noise is computed</summary>

- **The flight.** Height above the geoid, thrust from the observed climb and acceleration, flaps
  and gear on approach; a type the database lacks takes its nearest match or the anchor of its ICAO
  Doc 8643 class and wake category. Helicopters take their type's certification level, or the light
  or heavy default by their wake category. A database type contradicted by the aircraft's own
  broadcast registration callsign or transponder category is cleared. A flight of unknown type flies
  on the anchor of its transponder's category (helicopter, Cessna 172, business jet, medium jet, 757
  or heavy jet), as a Cessna 172 when its median speed in the air is under 140 kt and it carries no
  airline flight number, else as a generic jet.
- **Its phases.** On the ground: take-off and landing rolls as Doc 29 computes them, one for each
  runway direction, operation and aircraft class with its movements of an average day. A mapped
  runway belongs to the identified aerodrome whose boundary covers the greatest length of it.
  Where the boundaries do not identify its airport, the nearest identified aerodrome stands in.
  A boundary without a name or code cannot establish that identity on its own. A take-off
  runs from the runway's end at take-off thrust and is loudest beside its start, where the
  aircraft is slowest, and heard behind it too; a landing runs from 291 m past the threshold and
  slows to 15 m/s on reverse thrust. Taxiing runs on the runways and taxiways, mapped or found
  where the flights' ground tracks run. Airborne: up to 7,620 m (25,000 ft) above
  the ground, the last distance of the noise tables; a flight turns to cruise at 8,000 m and back
  below 7,200 m. Cruise: above it.
- **The year in boxes.** The flights are summed into boxes of airspace: a cell of the map's grid
  and a slab of height above the highest ground around it. A box holds its flights' sound energy by
  day, evening and night at the ten distances of the noise tables, and its two loudest flights for
  the popup's list; a box's Lden reads back within 0.25 dB of its flights summed one by one, and so
  does each period.
- **Missing runway movements.** Published monthly operation counts supplement the take-off and
  landing rolls where receivers missed traffic. Each input gives the airport, month, reported
  aircraft class, number of operations and source, including its scope and reuse rights. Classes
  must not overlap within a month. Each provider's monthly rate uses its own sampled days;
  without a sample that month, it retains its rate over the window. Published arrivals and
  departures are compared separately. Where only their total is known, added movements first
  reduce the imbalance between observed arrivals and departures: aircraft arriving must
  eventually depart. Changes in aircraft parked between months remain unknown.
  Added operations retain the observed runway directions, aircraft types and local periods
  of that operation in the month, then over the window if the month has none. If only the
  opposite operation was seen, its runway, class and period mixture over the observation window
  supplies the missing side. An entirely unseen
  airport or aircraft class remains unallocated. A small sample can misrepresent the airport's
  runway use, fleet and time of day even when its total count is known. Observed traffic is never removed. The annual estimate retains the original sampling weights, so it can differ from the official
  count in either direction; monthly sampling variation can also add excess movements. Taxiing and airborne
  tracks retain their observations; these counts do not establish their missing paths.
  An identifier shared by geographically separate mapped aerodromes cannot locate a published
  count: its supplement stays unallocated until the mapped identifiers distinguish them.

The monthly inputs include fixed-wing air transport from the
[UK CAA](https://www.caa.co.uk/data-and-analysis/uk-aviation-market/airports/uk-airport-data/),
reported airport totals from [CAAC East China](https://hd.caac.gov.cn/HD_XXGK/HD_TJSJ/),
[AAI](https://www.aai.aero/en/business-opportunities/aai-traffic-news),
[ACSA](https://www.airports.co.za/airports/or-tambo-international-airport/statistics/aircraft),
public air transport stages from [ANAC](https://www.anac.gov.br/acesso-a-informacao/dados-abertos/areas-de-atuacao/voos-e-operacoes-aereas/dados-estatisticos-do-transporte-aereo), and
[EUROCONTROL IFR arrivals and departures](https://ansperformance.eu/reference/dataset/airport-traffic/).
Engine-class itinerant counts are adapted from Statistics Canada,
[Table 23-10-0300-01](https://www150.statcan.gc.ca/t1/tbl1/en/tv.action?pid=2310030001),
September 2025–August 2026 on the 2026 map (calendar year 2024 on the 2024 map). This does not constitute an endorsement by Statistics Canada of this
product.
Civil international movements come from [Hong Kong CAD](https://www.cad.gov.hk/english/pdf/Stat%20Webpage.xlsx).
Civil arrivals and departures at Changi contain information from
[SingStat/CAAS aircraft movements](https://data.gov.sg/datasets/d_98e2567a033e812081b78aabe250fc13/view),
accessed 3 November 2026, under the [Singapore Open Data Licence v1.0](https://developers.data.gov.sg/open-data-licence).
A broad total uses the observed fixed-wing fleet mixture, which may miss aircraft types.
Helicopters have no runway-roll model: where a published total includes them, their unknown share
can overstate the fixed-wing rolls and does not supply the missing helicopter noise.

</details>

## Ships

Ships are counted where their
<abbr title="Automatic Identification System, the position signal ships send">AIS</abbr>
signals are: at sea, on rivers and in harbours. A large ship gives off 108 dB(A), a work boat 98
and a leisure boat 88 ([Fredianelli et al. 2020](https://doi.org/10.3390/su12051740),
[Schiavoni et al. 2022](https://pmc.ncbi.nlm.nih.gov/articles/PMC9518360/)).

For the 2026 map, vessel density comes from [EMODnet](https://emodnet.ec.europa.eu/en/human-activities) 2024 in
European seas (a 1 km grid) and [Global Fishing Watch](https://globalfishingwatch.org) elsewhere
(a grid of 0.01°). Leisure boats are counted only in European seas. The data say how many hours ships
spent in a cell, not where in it they sailed, so a cell's ships fade from its centre to its
neighbours' centres along its own grid, which in Europe turns away from north with the distance from
10° E (15° at the Canary Islands): neighbouring cells blend without edges, and each keeps its ships.
They are spread over the 90 m cells of [ESA WorldCover](https://worldcover2021.esa.int/) 2021 that
hold water, by their share of it (the open sea where it maps no land), never over a dry one. At coasts,
a cell's activity can move onto neighbouring water outside its original footprint. South of 60° S
and north of 82.75° N it maps no land at all, so there the land reads as water. Speed is not modelled, so ships under way may be a
few decibels louder. Activity is constant over the day, which overstates leisure boats at night.
On the 2026 map, outside European seas every vessel that is not a work boat counts as a large ship,
moored yachts too: a marina can read as loud as a port, up to 75 dB Lden at Marina del Rey. On the
2024 map, Global Fishing Watch groups cargo, tanker, carrier, bunker and passenger ships as large
ships and fishing, support, gear, seismic and other vessels as work boats; it has no separate
leisure-boat class, so pleasure craft with an AIS transmitter are not separated from work boats,
while boats without AIS are missing.

## Industry

A factory, a quarry or a power plant is as loud as its sector and its size. Its sound power is
spread over the site, a point every 75 m. In the 2024 map the part of a site that lies on water is
silent, as in a port's anchorage, unless the site works it: a quarry, a mine, a sewage works, a
shipyard or a dock; the 2026 map takes this at its next rebuild. A point inside one of the site's buildings emits from that building, which does not screen it. A
building on the site known to the data only as a building or a block of flats is the site's, not a
home. Wind turbines, solar farms and substations each have a model of their own.

Sites and their kind are [OpenStreetMap](https://www.openstreetmap.org)'s. A site mapped as a
research office or institute, a hospital, a school or barracks takes the office level, 60 dB(A) a
hectare, unless a register or a more specific tag says otherwise; a firm's office tag on its own
works does not make them an office. A site whose industrial or power
use is mapped as disused, abandoned, ruined, razed, demolished, under construction or proposed
emits nothing, and neither does bare industrial land that was a power station or a works; whatever
is mapped there now keeps running, as a solar farm on a former landfill does.

A registered plant gives its sector to the smallest mapped site that contains it. Three things
keep one record from painting the wrong place:

- An industrial estate with many tenants does not become a refinery or a steelworks because one
  stands in it. Two kinds of generic site count as one: a site of 25 ha or more whose name says
  estate and names no heavy industry, and an unnamed site over 100 ha without an `operator`. On
  either, a heavy sector, power or sewage needs at least three separate plants of that sector
  that are also at least half of all the plants registered there, as the chemical plants of
  Industriepark Höchst are. One case needs only the half: a heavy sector on the unnamed site,
  which is as often one works drawn as a single outline as it is an estate. A steelworks or a
  mine that is its site's only record gives the site its sector; a smelter among several other
  trades does not.
- A power plant's record applies to a site mapped or named as a power plant, or to an unnamed
  site of up to 100 ha (larger with an `operator`), never to a named factory, warehouse, port or
  data centre. On an unnamed site its units must also be large enough to be the site: together
  at least half of what the site would hold at the usual density of mapped plants, 0.55 MW a
  hectare for solar panels and 25 MW a hectare for thermal plants (the median of 3,726 mapped
  ones). A megawatt on a 50 ha distribution centre is its roof, and 30 MW on a 96 ha sugar
  factory are its boiler house. Hydro plants and registers without capacities are taken as they
  are.
- A closed mine or well silences only a mine or a quarry, and a closed tenant never silences an
  estate.

Four groups of registers add the sector:
[<abbr title="European Pollutant Release and Transfer Register">E-PRTR</abbr>](https://industry.eea.europa.eu)
in Europe, the [Global Power Plant Database](https://datasets.wri.org/dataset/globalpowerplantdatabase),
[Global Energy Monitor](https://globalenergymonitor.org)'s trackers (power, steel, cement, coal)
and national registers (in the United States EPA ECHO's active permits located on their site,
MSHA's stationary mines and EIA-860's utility and independent power units). An office's, a
laboratory's, a school's, a hospital's or a public body's permit code does not say what a site does
and classifies nothing; a waste code beside it does (a town's landfill), except on a research,
school or hospital campus. The levels per sector and area are calibrated on the Czech strategic noise
maps of 2022.

A dated operating interval or an earlier observed status determines a site's operating state. A
facility that opens on or after the map cutoff is skipped before matching so it neither classifies
nor silences an earlier mapped tenant. A site retired after the cutoff, or scheduled only for a
future planned retirement where prior operation is dated, was operating at the cutoff (an undated
planned retirement does not invent prior operation), and a newer closure record cannot silence
another tenant described by a different register.
Conflicting evidence stays unknown. An undated record from a later structure register still
classifies a matching earlier mapped footprint while its operation remains unknown
(never inventing confirmation that the site was running). Names can suggest a sector but do not
measure its sound. The registers are listed under [sources by year](/about/data-sources#sources-by-year).

The year manifest selects the facility model and its registers. `qm-build facility-observations`
converts publisher formats in `build/src/inputs/facility_observations/`; `qm-build facilities` joins those observations
to the shared OSM geography in `build/src/facilities/`. Industry, leisure and displayed site outlines
read that same facility input.

<details>
<summary>Hours, turbines, solar farms and substations</summary>

- **Hours.** Coal and lignite mines run day and night; other mines, quarries and offices run 5 to
  8 dB quieter in the evening and 20 dB at night, warehouses 3 and 8 dB; inactive sites are silent.
- **Wind turbines.** The standing ones of OpenStreetMap and eight registers (the United States,
  Canada, Germany, Denmark, Sweden, Norway, Castilla-La Mancha, the Netherlands with Belgium), which
  add the turbines OpenStreetMap lacks and remove those they call dismantled. Each emits its annual
  operating level: the published maximum for its rated power, about 2 dB less for calm and
  part-load hours.
- **Solar farms and substations.** Solar farms hum from their inverters by day (88 dB(A) a MW at
  full output; 0.55 MW a hectare where untagged), substations from their transformers around the
  clock (<abbr title="the International Electrotechnical Commission's standard for transformer noise">IEC 551</abbr>).
- **Military ranges and training areas.** Active open-air polygons tagged `military=range` or
  `military=training_area` in OpenStreetMap (excluding barracks, bases, offices, disused or historic
  sites, roofed buildings and offshore sea-chart zones) and the official boundaries of 33 Norwegian
  fields ([Forsvarsbygg](https://kartkatalog.geonorge.no/metadata/21d93ab2-868f-4ef9-986b-bf362746f4bd))
  emit their shots a year: each shot the energy of its weapon class in
  [RIVM](https://www.rivm.nl/documenten/emissiegegevens-wapens-defensie-10102024)'s table (a rifle
  139 dB(A)), spread over the field's outline and the hours it fires in. A field is every part of
  one mapped site and emits once: a range mapped inside a larger field or inside an official
  boundary is a part of it.
  Two fields have a count. Frigård's permit application gives 650,000 shots a year; Vatne's noise
  zones, the only ones drawn in Lden alone, put it at 3.0 million. Every other field takes the
  typical range these two make: 1.4 million rifle shots a year by day on 0.5 km², the same count
  for a larger field and fewer in proportion for a smaller one (a lane of 0.01 km² about 28,000).
  Its row says "typical range". Two Norwegian ranges are all it rests on, their counts 7 dB apart;
  real ranges differ by more than we can state. Jince's row adds the 166 firing days and the hours
  of its regiment's notices to a typical count.
  Rounds of artillery, mortars and blasts are published nowhere, so they are not in the level;
  where a record names them, the row estimates one round's level at the place.
  A `military=danger_area` emits nothing and has no row: the ones with the most homes nearby are
  Gaza's ceasefire lines and the Korean demilitarised zone. Bare `landuse=military` polygons stay
  silent too, so barracks and depots are not ranges.
</details>

## Buildings and places

In the 2026 map, homes, shops and schools hum too: heat pumps and air conditioners, a car park's cars, the guests
on a bar's terrace, church bells. Each is modelled from what its country owns and uses, at the hours
it runs; a Bangkok home gives off 51 dB(A) by day. These are estimates, not measurements.

Buildings and noise walls also block sound. Their heights come from measured surveys where they
exist, then mapped heights and floor counts, then the typical height for the footprint. Walls come
from official inventories and OpenStreetMap. The country pages name the surveys and inventories.

Not modelled: roads and railways in tunnels, rail yards, heritage lines, curve squeal, motorsport,
artillery, mortars and blasts (their rounds a year are not published), deliveries,
building sites, garden machinery, music and festivals.

<details>
<summary>Each kind of building and place</summary>

- **Homes** emit the outdoor units of the heat pumps and air conditioners their country's
  households own (surveys in 35 countries, the United States, Canada and the Gulf), for the hours
  their climate asks. A home's own modelled emission counts outdoors and at neighbouring buildings,
  not at its own façade. Buildings known only from Overture's footprints emit nothing.
- **Food shops and supermarkets** emit their rooftop refrigeration by their footprint, day and
  night, 2 dB quieter in the evening and at night.
- **Other shops and offices** emit their cooling plant: sized by their floor and their climate, as
  [Heat Roadmap Europe](https://heatroadmap.eu/wp-content/uploads/2018/11/HRE4_D3.2.pdf) sizes
  and runs the cooling of the service sector, in the share of floor it finds cooled in each EU
  country (Czechia 10 %, Spain 73 %; Europe's other countries their region's middle, Norway 8 %;
  the rest of the world where cooling saturates, 85 %), at the sound power manufacturers declare
  for units of that capacity. A shop's ground mapped without a building counts at most a large
  store's floor, 6,190 m² (the 99th percentile footprint of the commercial and hospitality buildings
  mapped in 2026, for every year). It runs
  in business hours, Monday to Saturday 09-20, for the hours
  of full load the climate asks, and is heard while it runs, silent at night: in Czechia, where
  summers are cool, about 30 hours a year.
- **Buildings of restaurants, cafés and bars** emit their cooling while their places are open, and
  a restaurant's kitchen extract while its kitchen runs, an hour either side of its hours: the
  fan law over the footprint, at the 72 dB(A) measured at a fast-food restaurant's exhaust of
  316 m2, up to the size of a large restaurant. One with no place mapped in it keeps the hours of
  the kind the most such buildings of the year's map hold, a restaurant.
- **Schools, hotels and other buildings** emit by type, area and assumed hours; the data often
  cannot tell a warehouse from a workshop.
- **Sports pitches** radiate [Sport England](https://www.sportengland.org)'s typical in-use level
  (58 dB LAeq,1h at 10 m) for their hours of play, a grass pitch 4 hours a week by day for 40
  weeks; courts, playgrounds, pools and terraces their active level for about an eighth of the day,
  stadiums on match days. A pitch counts at most 10 ha, a court, playground, pool or terrace at
  most the 99th percentile of its kind mapped in 2026 (for every year: a playground 6,280 m², a
  terrace 760 m²): a 46 ha dog run mapped as a playground is a large playground. Each is heard while in use, not as a steady hum at its mean. Civilian outdoor
  shooting ranges fire 20,000 shots a year by day; military ranges are [industry](#industry).
- **Car parks** follow the [Bavarian parking study](https://www.lfu.bayern.de/publikationen/get_pdf.htm?art_nr=lfu_lae_00045&pdf_nr=0)
  (LfU 2007): 63 dB(A) for one movement an hour, 0.4 movements a space an hour from 06 to 22 h and
  0.05 at night at most; where the buildings are mapped, a car park carries no more cars than
  the trip ends of the buildings around it: street parking those of the cars that park on the
  street, 15 % of a house's (up to four dwellings) and 55 % of a block of flats' and of the
  visitors', the lots the other 45 %, a house's other cars on its plot; each trip end parks once;
  elsewhere every space carries the study's rate. A movement sounds as 4 seconds at the peak of a
  car pulling away (the study's 67 dB(A) at 7.5 m; SEL 71 dB against LAmax 65 dB at 10 m in
  [Hepworth Acoustics](https://www.hepworth-acoustics.co.uk)'s measured car parks); a lot's search
  for a space makes it longer. A shooting range's shots sound a second each at their energy; a real
  shot is shorter, so a range reads somewhat loud.
- **Church bells** ring in Europe and Cyprus: prayer bells three times a day and a Sunday peal;
  Orthodox churches, and in 11 Orthodox countries every church of unmapped denomination, ring only
  before Saturday's vespers and Sunday's liturgy. German and Swiss church clocks strike the hours
  and quarters, Swiss ones at night too. A peal is 114 dB(A), a cathedral's 122.
- **Calls to prayer** sound at the place's prayer times, five a day at 118 dB(A) at every mapped
  mosque, from its minaret's horns or 10 to 15 m up; where mosques rarely call aloud, as in most of
  Europe, the Americas, Australia and East Asia, only a mosque with a mapped minaret calls, at
  Friday noon at 100 dB(A). In China, Tajikistan and Singapore no call sounds outside.
- **Terraces and doors.** People sit on the terraces of bars, cafés and restaurants and stand at the
  doors of bars and pubs from 19 h and of nightclubs, by their mapped opening hours, else the
  country's custom. Terrace seats come from the year's census of Madrid's premises and terraces
  (bars, nightclubs, restaurants, cafés and fast-food places) and of Melbourne's land use (pubs):
  a place whose terrace is mapped has the median of its kind's surveyed venues with seats, one
  mapped neither with nor without a terrace the mean over all of them, those without seats too; a
  beer garden 0.7 seats a square metre of its outline, else of the year's median mapped one. On weekend evenings
  and nights three quarters of the seats are taken (ÖNORM's design value), on weekdays fewer by
  Melbourne's and Paris's counts; the daytime 30 % is an assumption. The guests are heard while
  they are there, the seats in the terrace season and the opening hours, the door crowd whenever
  the place is open, all year, not as a murmur all year at their mean; a bar's, pub's,
  nightclub's or beer garden's last hour is heard again 5 dB down in the night hour after it
  closes, as its guests leave. A terrace mapped within 30 m of a place is that place's seats,
  unless the place is tagged without outdoor seating. The guests sit 1.5 m in front of the nearest
  wall of the building the place is mapped in where that spot lies in no building (in front of a
  party wall it lies in the neighbour); walled in on every side, in front of the nearest wall.
- **What screens.** A wall without a height stands 4 m; a greenhouse, or a mapped garage or shed,
  without a measured or mapped height stands at most 3 m, and a point inside a greenhouse or under a
  grandstand is outdoors. Open car parks, carports, canopies, open roofs and underground footprints
  do not screen.

</details>

## Terrain, ground and weather

On its way to a point, sound crosses the terrain, the ground, the trees and the air:

- the terrain's height comes from national laser surveys in 17 countries and from a world model
  elsewhere;
- the ground is hard where it is sealed, built over or water, and soft elsewhere;
- the trees count by their cover and height;
- the weather is the climate of 1991–2020: what it does to a level is told on
  [Noise at a point](/about/noise-at-a-point#the-weather).

The map's Advanced layers show the terrain, the trees and the hard ground.

<details>
<summary>Terrain, ground and weather in detail</summary>

- **Terrain** is the bare earth of the national models, most from laser surveys, and elsewhere of
  the [GEDTM30](https://zenodo.org/records/18887460) world model, which keeps part of the forest
  canopy and of dense city blocks: around Prague it stood about 10 m above Czechia's national model
  in forests and 12.5 m in dense blocks, and the Old Town read 2 dB quieter on it. Cities without a
  national model, such as São Paulo, keep that bias. A national model counts only in its own
  country and at sea: France's mosaic reaches over Belgium, Switzerland and Spain with fill, up to
  400 m off, and there the neighbour's model or GEDTM30 holds; each model fades in from the border
  over about 8 km, as from any edge of its survey on land; at the shore it holds to its last node.
- **Near a ray's two ends**, a national model of 5 m or finer adds what the one-arc-second grid
  misses: in Czechia, Germany, Switzerland, the Netherlands, Belgium and part of Portugal.
- **Weather** is the 1991–2020 climatology of
  [<abbr title="the fifth reanalysis of the European Centre for Medium-Range Weather Forecasts">ERA5</abbr>](https://www.ecmwf.int/en/forecasts/dataset/ecmwf-reanalysis-v5)
  every half degree: how often sound bends down to the ground from each of 16 directions by day,
  evening and night, and what the air absorbs in each octave
  ([how it enters a level](/about/noise-at-a-point#the-weather)).

The datasets are credited on [Data sources](/about/data-sources).

</details>

## The files

For the 2026 map, everything the popup and the painter read is one tree of files: 1.09 TB for the world, in 381,625
files.

<details>
<summary>The squares and their files</summary>

The world is cut into squares 49 km wide in London (zoom 9 of the web map's tiles). Each square
keeps one file for each kind of data: the terrain, the buildings and walls, the sound sources and
three of flights. The popup reads only the tiles around its point, each with one read.

<figure style="margin: 1.75rem 0; color: var(--foreground)">
<svg viewBox="0 0 400 244" role="img" aria-label="A zoom-9 square of eight by eight tiles with tile 2046/1362 of central London marked, and the square's directory holding its six files, one a kind of data, beside the year's weather table and flight tracks" style="display: block; width: 100%; max-width: 440px; height: auto; margin: 0 auto" font-size="12">
<rect x="8" y="34" width="128" height="128" fill="none" stroke="currentColor" stroke-width="1.2"/>
<path d="M24 34V162M40 34V162M56 34V162M72 34V162M88 34V162M104 34V162M120 34V162M8 50H136M8 66H136M8 82H136M8 98H136M8 114H136M8 130H136M8 146H136" fill="none" stroke="currentColor" stroke-opacity=".3" stroke-width=".75"/>
<rect x="104" y="66" width="16" height="16" fill="#2f7fd8"/>
<text x="8" y="22" fill="currentColor" font-weight="600">z9 square 255/170</text>
<text x="8" y="180" fill="currentColor" fill-opacity=".7">8 × 8 tiles of zoom 12,</text>
<text x="8" y="196" fill="currentColor" fill-opacity=".7">each 6.1 km in London</text>
<path d="M165 27V36M165 36H171M181 45V230M181 54H187M181 72H187M181 230H187" fill="none" stroke="currentColor" stroke-opacity=".45"/>
<rect x="198" y="83" width="192" height="106" rx="4" fill="#2f7fd8" fill-opacity=".13"/>
<g fill="currentColor" font-family="ui-monospace, SFMono-Regular, Menlo, Consolas, monospace">
<text x="160" y="22">release/</text>
<text x="176" y="40">YEAR/</text>
<text x="192" y="58">weather</text>
<text x="192" y="76">255/170/</text>
<g font-size="11.5">
<text x="206" y="99">terrain</text>
<text x="206" y="115">obstacles</text>
<text x="206" y="131">sources</text>
<text x="206" y="147">aircraft</text>
<text x="206" y="163">aircraft-far</text>
<text x="206" y="179">aircraft-events</text>
</g>
<text x="192" y="234">aircraft-tracks/</text>
</g>
<text x="206" y="206" fill="currentColor" fill-opacity=".7" font-size="11">each the square's 64 tiles of its kind</text>
<text x="314" y="234" fill="currentColor" fill-opacity=".7" font-size="11.5">256 files</text>
</svg>
<figcaption style="margin-top: 0.5rem; font-size: 0.8125rem; line-height: 1.45; color: var(--muted-foreground)">Tile 2046/1362 in central London lies in zoom-9 square 255/170, whose directory keeps the square's 64 tiles of each kind of data in one file, a directory of where each begins first. London has no finer national terrain, so no terrain-fine file. The year's weather table and flight tracks lie beside the squares.</figcaption>
</figure>

</details>

<details>
<summary>Each kind of file</summary>

A square with nothing of a kind has no file of it, and a tile with nothing takes no bytes: the open
sea has no terrain. A tile holds its kind's records, most numbers in the fewest bytes their meaning
needs, to a step below what moves an answer, read in place without decoding: no general compressor,
a value or a name repeated in a tile kept once in a table of it. Only the terrain carries a coder:
a smooth field's information is the residual of a planar prediction of its heights, stored in zstd.

| Kind | A tile holds | The world |
|---|---|---|
| `terrain` | the ground's height every arc-second (31 m north to south), how much of it is sealed, its tree cover and how tall the trees stand | 202 GB, 7.1 million tiles in 117,491 files |
| `terrain-fine` | where a 5 m national model exists, what the arc-second grid misses, every sixth of an arc-second | 6.2 GB, 15,299 tiles in 301 files |
| `obstacles` | the outlines and heights of buildings and walls, listed by cells 48 m wide in London | 130 GB, 1.4 million tiles in 37,434 files |
| `sources` | every ground source, as points and straight pieces | 184 GB, 2.3 million tiles in 70,797 files |
| `aircraft` | a year of flights, summed into boxes of airspace | 466 GB, 2.6 million tiles in 57,670 files |
| `aircraft-far` | the same in boxes four times larger, read beyond 3 km | 64 GB, 2.6 million tiles in 57,670 files |
| `aircraft-events` | per cell 380 m wide in London, the flights of a day whose loudest moment reaches 50, 60 and 70 dB | 9.6 GB, 1.6 million tiles in 35,830 files |
| `aircraft-rolls` | the take-off and landing rolls that start in the tile, one for each runway direction, operation and aircraft class | 26 bytes a roll, 13,102 tiles in 4,173 files |

Beside the squares lie the year's flight tracks, 28 GB in 256 files, read only to draw a listed
flight, and its weather table, 16.6 MB for every half degree: a 30-year climatology, the same in
every year. Industrial site boundaries are kept in `source-outlines.sqlite`, indexed by the same
source id as their sound. Opening a site's row reads its whole input boundary; sources without a
mapped boundary keep their computed points. The file does not enter the noise calculation.

</details>

<details>
<summary>A tile's sources</summary>

A tile's sources are pieces and the records they share. A piece is a point or a straight line —
its two ends, to 19 cm in London — and the number of its record. A record holds what the pieces of
one source have in common: its layer and group, its height above the ground, the ground under it,
its sound power in eight octave bands by day, evening and night, and what the popup shows of it, such as a road's vehicles a day, speed and surface. A piece on a bridge also stores the deck's
altitude at its two ends.

<figure style="margin: 1.75rem 0; color: var(--foreground)">
<svg viewBox="0 0 400 240" role="img" aria-label="A road's way drawn as straight pieces, a long segment split in two and the way cut at the tile edge; in the tile's sources five pieces point to two records, and both records to one display" style="display: block; width: 100%; max-width: 440px; height: auto; margin: 0 auto" font-size="12">
<defs><marker id="hiw-arrow-records" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto"><path d="M0 0L8 4L0 8z" fill="currentColor"/></marker></defs>
<path d="M262 6V122" fill="none" stroke="currentColor" stroke-opacity=".55" stroke-dasharray="4 3"/>
<text x="254" y="16" text-anchor="end" fill="currentColor" fill-opacity=".7" font-size="11.5">tile 2046/1362</text>
<text x="270" y="16" fill="currentColor" fill-opacity=".7" font-size="11.5">2047/1362</text>
<path d="M16 100L64 96L112 88L166 70L220 56L262 50" fill="none" stroke="#d9622b" stroke-width="3" stroke-linejoin="round"/>
<path d="M262 50L316 44L388 40" fill="none" stroke="#d9622b" stroke-opacity=".35" stroke-width="3" stroke-linejoin="round"/>
<g fill="currentColor"><circle cx="16" cy="100" r="2.6"/><circle cx="64" cy="96" r="2.6"/><circle cx="112" cy="88" r="2.6"/><circle cx="166" cy="70" r="2.6"/><circle cx="220" cy="56" r="2.6"/><circle cx="262" cy="50" r="2.6"/><circle cx="316" cy="44" r="2.6"/><circle cx="388" cy="40" r="2.6"/></g>
<g fill="currentColor" fill-opacity=".75" font-size="11" text-anchor="middle"><text x="40" y="91">0</text><text x="87" y="85">0</text><text x="136" y="72">1</text><text x="190" y="56">1</text><text x="240" y="46">0</text></g>
<text x="160" y="108" text-anchor="middle" fill="currentColor" fill-opacity=".7" font-size="11.5">split into pieces ≤ 250 m</text>
<text x="268" y="72" fill="currentColor" fill-opacity=".7" font-size="11.5">cut at the tile edge</text>
<g fill="none" stroke="currentColor" stroke-opacity=".5" marker-end="url(#hiw-arrow-records)"><path d="M46 160Q117 110 187 159"/><path d="M70 160Q129 118 187 159"/><path d="M142 160Q165 142 187 159"/><path d="M94 160Q170 106 245 159"/><path d="M118 160Q182 114 245 159"/><path d="M189 184Q262 222 334 186"/><path d="M247 184Q291 206 334 186"/></g>
<g fill="#d9622b" fill-opacity=".15" stroke="currentColor" stroke-opacity=".6"><rect x="34" y="160" width="24" height="24"/><rect x="58" y="160" width="24" height="24"/><rect x="82" y="160" width="24" height="24"/><rect x="106" y="160" width="24" height="24"/><rect x="130" y="160" width="24" height="24"/></g>
<g fill="currentColor" fill-opacity=".08" stroke="currentColor" stroke-opacity=".6"><rect x="160" y="160" width="58" height="24"/><rect x="218" y="160" width="58" height="24"/><rect x="284" y="160" width="108" height="24"/></g>
<g fill="currentColor" text-anchor="middle" font-size="11.5"><text x="46" y="176">0</text><text x="70" y="176">0</text><text x="94" y="176">1</text><text x="118" y="176">1</text><text x="142" y="176">0</text><text x="189" y="176">record 0</text><text x="247" y="176">record 1</text><text x="338" y="176">display</text></g>
<g fill="currentColor" fill-opacity=".7" text-anchor="middle" font-size="11.5"><text x="94" y="232">pieces, 12 bytes</text><text x="218" y="232">records, 32 bytes</text><text x="338" y="232">display</text></g>
</svg>
<figcaption style="margin-top: 0.5rem; font-size: 0.8125rem; line-height: 1.45; color: var(--muted-foreground)">A way's straight segments become pieces of at most 250 m, cut where the way leaves the tile. In the tile's sources the five pieces point to two records, the stretch on a slope having its own, and both records point to one display: what the popup shows of the road, its fields typed by the roads' schema, its name kept once in the tile's table of texts.</figcaption>
</figure>

| Layer | A piece | A source in the popup's list |
|---|---|---|
| Roads | a straight stretch of an OpenStreetMap way, at most 250 m, cut at tile edges | a road by name, else number; with neither, its way |
| Railways | the same along a track | a line by name, else number; with neither, its way (unnamed tram tracks have no route or street identity) |
| Industry | a point, or a point every 75 m over a site above 5,000 m²; a turbine at its hub | a site; a turbine |
| Buildings | a point, or a point every 30 m over a building above 2,000 m² and every 75 m over a pitch or car park above 5,000 m² | a building; a pitch or car park; the guests of a bar; a church's bells |
| Ships | a point every 250 m over the water of a cell of vessel density | a cell |
| Airports | a straight stretch of a runway or taxiway with taxiing, at most 250 m | an airport's ground operations, in the aircraft row |

Three tiles of central London, from Hammersmith to Bermondsey, hold 69,475 road pieces, half of
them shorter than 18 m; 5,932 railway pieces; 2,514 industrial points, 153,965 points of the
buildings layer and 589 of ships on the Thames. Flights are not pieces: they are the boxes
described under Aircraft, and the runways' rolls.

</details>

## In the code

Year admission and paths: `build/src/year.rs`; dated tables: `build/src/source_tables/`; source-page generation: `frontend/scripts/year-sources.ts`.

Raster preparation: `build/src/rasters/` reads the year's named GDAL rasters. The manifest gives
each band's projection, vertical datum, missing-data value and overlap priority. A national
terrain model holds no height on another country's land in the year's country polygons
(`osm-regions`); terrain is averaged before conversion to EGM2008 and tile-seam trenches are filled
from their rims; coverage edges on land, borders among
them, blend continuously, and a model holds to its last node at the shore. Tree density is
area-averaged; a newer survey takes precedence over the older baseline where available. Each
survey loses only forest cleared after its observation year and before the map's cutoff.
A missing loss observation leaves that survey unchanged; it does not establish that no loss occurred. Crown height averages only
positive native heights. `fetch/rasters.py` converts explicitly listed publisher files into
these inputs, preserving their native grids and longitude continuity across the antimeridian.
The builder links GDAL. Raster preparation verifies the manifest's GDAL and PROJ versions and
the checksums of its datum grids and PROJ database, with no system-grid or network fallback.

<details>
<summary>The builder's code: fetch/, build/, physics/ and tiles/</summary>

- [`fetch/`](https://github.com/vondra/quietmap/tree/main/fetch) downloads datasets and prepares some of them in Python before the builder reads them. The downloads
  include vessel-presence reports, noise barriers, national
  terrain models, wind turbines, WorldClim and the
  <abbr title="Trans-European Transport Network">TEN-T</abbr> rail network. The readers of the
  publishers' own formats, from road counts and timetables to facility registers, ship reports
  and weather files, are Rust and live in
  [`build/src/inputs/`](https://github.com/vondra/quietmap/tree/main/build/src/inputs).
- [`build/`](https://github.com/vondra/quietmap/tree/main/build) turns the inputs into the tiles and every source's sound power. The `year` command
  runs the steps in dependency order. `bus`, `worship`, `venues` and `lodgings` extract mapped
  routes, activities and the lodgings that state their rooms from that year's OpenStreetMap state;
  `structure-height-model` fits the building heights from the surveyed buildings,
  `tagged-speed-table` the posted-speed medians and `hotel-trip-rate` a hotel's trips per
  floor area from the same state, `train-scale-table` the railway country factors from the
  prepared railways, `venue-seating-table` the seats outside its bars and restaurants from the
  dated seating surveys (`fetch/terrace_surveys.py`) and its mapped places, `building-road-models`
  the laws of counted roads over the trips their buildings make, `road-reference-counts`
  Thailand's highway means per province from them, and `bus-model-table` the buses on uncounted
  roads from the year's timetables. Other steps include
  `ships` (monthly occupancy with completed coverage), `weather`, `terrain-fine`, `traffic` (the trips buildings make), `airport-traffic`, `geoid`, the
  aircraft chain and `complete`, the marker written last.
- [`physics/`](https://github.com/vondra/quietmap/tree/main/physics) holds the emission models the builders run, with the standards' test cases.
- [`tiles/`](https://github.com/vondra/quietmap/tree/main/tiles) holds each kind's tile format, writer and reader, and the square files that hold the
  tiles (`tiles/src/square.rs`): the only code that knows the bytes, but for the GPU painter's
  kernel, which reads the obstacles tiles as stored (`paint-gpu/kernels/scene.cuh`).

</details>

<details>
<summary>What the readers rely on</summary>

| kind | module | contract |
|---|---|---|
| `terrain` | `tiles/src/terrain.rs` | the one-arc-second node window that brackets the tile: neighbours share their seam nodes; a sample touching a node without data is refused, never guessed; height, sealing, tree cover and crown height a node |
| `terrain-fine` | `tiles/src/terrain_fine.rs` | a national model's detail on the 1/6" lattice, its height less its own 1" average, faded towards its edges and voids; blocks of 128 x 128 cells, each one zstd frame behind a directory, so a point decodes only the blocks its rays' ends touch |
| square files | `tiles/src/square.rs` | `<year>/<x9>/<y9>/<kind>`: a zoom-9 square's 64 tiles of a kind behind a 536-byte directory, the format's magic, the square's x9 and y9 and the 65 offsets where each tile begins, row-major from the north-west; a tile with nothing of the kind takes no bytes; written to a temporary file of its own, synced and renamed into place |
| `obstacles` | `tiles/src/obstacles.rs` | outlines stored whole, listed per z19 cell (128 x 128 a tile): a bitmap marks the occupied cells and counts them before every 64, so a cell finds its runs in place; an outline's footprint id is its square's row in the tile's table and its ordinal |
| `sources` | `tiles/src/sources.rs` | 12-byte lines and 8-byte points, 32-byte records, each distinct emission row (per octave band and period a u16 in 0.01 dB) and display once, 8-byte deck entries (a bridge line's deck altitude at its ends); a display is its layer's fields typed by one schema (`tiles/src/sources/display.rs`: texts in the tile's table, numbers as whole counts of their field's decimal step, a railway's trains a day, a turbine's hub height and rating and an airport's movements as 8-byte reals), as the builder wrote them |
| `aircraft`, `aircraft-far` | `tiles/src/aircraft.rs` | the boxes, each with only the periods it is heard in and its loudest flight pieces, its slab a row of the tile's band table, its flights a day as a 16-bit rate; the tile's flight table; a piece's ends from its box's centroid (the farthest exact); a box finds its periods and pieces from the counts every 32 boxes |
| `aircraft-events` | `tiles/src/aircraft_events.rs` | 16 x 16 z16 cells a tile, the flights a day as 16-bit rates; no tile where no flight reaches 50 dB |
| `aircraft-rolls` | `tiles/src/aircraft_rolls.rs` | 26 bytes a roll: its start in tile steps, its heading in 2^-16 of a turn, its length (m), its lift-off or touchdown speed (0.01 m/s), its runway's elevation (m), its aircraft class, take-off or landing, its movements a day per period as 32-bit reals |
| `aircraft-tracks` | `tiles/src/aircraft_tracks.rs` | 256 files by the address's low byte, each sorted by address and start behind a fence of every 256th part's key, so a listed flight reads one 4 KB page of the directory; a part's points as 2-byte steps at 1e-5 deg |
| `weather` | `physics/src/weather.rs` | 0.5 deg nodes: favourable probability per period and 16 sectors in percent, absorption per octave in 0.01 dB/km |

- Tiles are numbered in the standard web-map XYZ numbering (y grows southwards), a square holding
  the 8 x 8 tiles of its zoom-9 number. Coordinates are int16 relative to the tile centre, step = tile width / 32,768: the
  tile spans +-16,384 steps and half a tile of margin fits on every side.
- Every emission piece lives in exactly one tile: a line is split at tile edges, a point lies in
  the tile holding it, so the sources of a ring never reach into a ring not yet read. An outline is
  stored whole in every tile whose cells it crosses; a wall longer than the frame is clipped into
  parts within it. A building part that cannot fit whole in every crossed tile is omitted everywhere,
  with its holes, and reported by the builder. Storing only some copies would turn outdoor points
  into false indoor points. Footprint and source ids are global and stable across tiles;
  the holes of a stored part are kept.
- A release is complete when its builder wrote the completion marker last, binding the square
  files’ layout to the exact manifest and state cutoff. Only then does a missing file or tile mean "empty"; an unfinished build
  or a tree of another layout is never served.
- The physics tables (NPD, CNOSSOS coefficients, the Doc 29 classes) are compiled into the
  programs. Ground rays take the place's absorption; the NPD curves are moved to the place's air
  from the AIR-1845 atmosphere they come in (Doc 29 Appendix D, with the impedance adjustment), a
  box's at the middle of its z9 square; roads roll at the place's yearly air temperature
  (WorldClim 2.1, CNOSSOS-EU Eq. 2.2.10), with the gradient and junction terms.
- Tiles are read whole, a ring's asked for together: each square file's directory once, then
  every tile with one read of its bytes, one task a read; a fine terrain tile is read whole when a
  ray's end first needs it and its blocks are decoded on first use. The exceptions read by
  position: the weather table's nodes and the flight tracks (a file's fence, then for each listed
  flight a 4 KB page of the directory and its points).

</details>

<details>
<summary>The aircraft chain</summary>

The first step turns a year of ADS-B traces into flight segments per day (`build/src/aircraft`):
altitudes above EGM2008, each segment's Doc 29 phase and operation (A.3.2), and each flight's class,
decided once: its designator's ANP aircraft (55 classes, `scripts/aircraft-classes.py`) or Doc 8643
class and wake anchor (`physics/src/doc29/icao-aircraft-types.json`) unless the aircraft's own
broadcast registration or category contradicts the database header, else by its transponder category
or slow flight, else a fallback; surface vehicles are ground traffic.
`aircraft-shuffle` sorts the window's segments into z9 squares once; `aircraft-boxes` builds a
square at a time and gives each segment its power by the force balance with the observed climb and
acceleration (`physics/src/doc29/thrust.rs`; an arrival's flap and gear below the landing
configuration height, B11); a power past the NPD rows reads the edge row, as Doc 29 gives Eq. 4-3
between tabulated powers only. A box is a web-map cell x a clearance slab above the highest terrain
within one edge; the edge grows with clearance so that it spans D = 3 dB of the steepest NPD slope
of 15 common classes there, and up to 3.8 dB of a few rarer, steeper curves (first layer about
50 m).

A segment is cut at tile edges, then into the pieces of the boxes it crosses; a box sums its pieces
per period at the ten NPD distances (an average day of the window: primary flights over the
baseline days, flights only the secondary provider saw over the increment days) with the geometry
of one average piece, read as two at the gradient plus and minus the spread of its pieces'
gradients, counts its flights and installation mix per period, and keeps its two loudest pieces for
the flight list (by LAmax at their height above the box's ground, one per flight). Far boxes, read
beyond 3 km, span D = 12 dB.

`aircraft-events` counts at every z16 cell each flight once, at its loudest moment there, with the
boxes' day weights. `aircraft-tracks` keeps every flight of the year flat, its segments' ends within
20 m by Douglas-Peucker, broken at the antimeridian and at any step over 300 km. `aircraft-check`
holds the boxes against every segment, the list against the exact ten loudest and the events
against exact counts. Airport ground operations (`build/src/airport`) put the window's ground legs
on the aeroway lines. A leg rolling along a runway, a take-off's or one of 40 kt or more, is its
flight's take-off or landing roll, once for each stretch on the ground (every touch-and-go of a
circuit rolls again; a stop's legs up to its slowest land, those after it take off). A movement no
leg was seen making rolls where the flight was lost descending or found climbing below 150 m along
a runway: at its first and last segments in the air and on both sides of every stop, also one
nobody saw on the ground, a gap between a descent and a climb (where no receiver sees the ground,
an arrival and the next departure stay one flight). Each movement counts once, at the weight of
the provider that saw it. The rolls take their class's typical length and speed and go to the
`aircraft-rolls` tiles on the terrain under them; every other leg taxis or drives on its line.

</details>
