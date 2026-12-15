---
title: Validation
intro: How close the map comes to real measurements.
---

We compare the map's 2026 outdoor noise levels with microphone readings. Each comparison below
gives the sound sources and hours. The map calculates at 4 m above ground. Microphone heights
vary. The Prague airport microphone positions are approximate.

In Barcelona, half the readings from 147 monitors whose coordinates fall outdoors on the map are within 4.3 dB
of the model. In Accra the map reads about 10 dB below the microphones, which also hear voices,
music and animals. Doubling the traffic on a road adds about 3 dB.

A gap is first traced to its cause. It can be the input data (traffic nobody counted, a flight no
receiver heard), a justified difference of method, or a defect of the model. Only a defect leads to
a fix. Each version of the map is checked this way before it goes live. Official strategic noise
maps are cross-checks, not targets the model is tuned to. One exception remains: industry's levels
by sector are calibrated on Czechia's strategic maps of 2022, for want of measured sound powers.

## Map against microphone

This table uses the monitoring coordinates where the map calculates an outdoor point. Some
coordinates come from a street address or an airport map. Heights and survey years can differ.
When a coordinate falls inside a mapped building, the map gives the average of its façades.
The table under “When the monitoring coordinates fall on a building” compares those readings.

**Model minus measured** is the median difference. In Barcelona the map reads 0.9 dB quieter.
**Half are within** gives the size of the difference for half the comparisons, whether the map
reads louder or quieter. In Barcelona half are within 4.3 dB. The values are
<abbr title="the day-evening-night level: a year's average, the evening 5 dB and the night 10 dB heavier">Lden</abbr>,
the averages of the hours given, or the US's
<abbr title="the day-night level: a year's average, the night 10 dB heavier">DNL</abbr>.
The map's values are those of its November 2026 version.

| Network | Measurements | Model minus measured | Half are within ± |
|---|---:|---:|---:|
| Paris near its airports: [Bruitparif](https://www.bruitparif.fr), Lden 2024 | 18 | −0.4 dB | 1.7 dB |
| Paris streets: [Ville de Paris](https://opendata.paris.fr/explore/dataset/bruit-evolution-de-l-indice-du-bruit-mesure-sur-des-stations-parisiennes) (ODbL), measured by Bruitparif, Lden 2025 | 9 | −1.5 dB | 1.6 dB |
| Barcelona: [Ajuntament de Barcelona](https://opendata-ajuntament.barcelona.cat/data/dataset/xarxasoroll-equipsmonitor-dades) (CC BY 4.0), Lden 2025 | 147 | −0.9 dB | 4.3 dB |
| Madrid: [Ayuntamiento de Madrid](https://datos.madrid.es/dataset/211356-0-contaminacion-acustica) (CC BY 4.0), Lden 2025 | 31 | +2.3 dB | 3.3 dB |
| Dublin: [Dublin City Council](https://data.smartdublin.ie/sonitus-api) (CC BY), Lden 2025 | 10 | −4.1 dB | 4.1 dB |
| Poland's roads: [GIOŚ continuous recordings](https://inspire.gios.gov.pl/portal/en/zbiory-inspire/the-noise-monitoring/), latest matched 06–22 h recording per position, 2018–2020 | 381 | −1.7 dB | 2.7 dB |
| Prague airport: [Letiště Praha](https://www.prg.aero/en/noise-air-traffic-and-noise-airport-operations), aircraft only, positions read from the airport map, 06–22 and 22–06 h, January 2026 | 13 and 12 | +0.1 and +1.6 dB | 1.8 and 2.0 dB |
| Minneapolis–St Paul airport: [Metropolitan Airports Commission](https://www.macnoise.com), aircraft only, DNL 2025–26 | 38 | +0.2 dB | 1.0 dB |
| Zurich airport: [Flughafen Zürich](https://report.flughafen-zuerich.ch/2024/ar/en/laerm), aircraft only, 06–22 h, 2024 | 1 | −0.9 dB | — |
| Accra: Clark et al. 2021 ([Zenodo](https://zenodo.org/records/11223686), CC BY 4.0), 24 h, 2019–2020 | 110 | −9.6 dB | 9.6 dB |

The city microphones hear all the sounds around them. In Accra the team sampled 136 sites for
a week and ten for a year. In Minneapolis–St Paul, 11 of the 38 outdoor monitors recorded less
than 70% of the year. For windows such as 06–22 h, the model uses the corresponding hours of
its day, evening and night averages.

<details>
<summary>When the monitoring coordinates fall on a building</summary>

In Accra, 36 of the 146 monitoring locations fall inside mapped buildings. The field records
put 16 microphones on poles or trees, 14 on roofs and six on balconies. At
[site s160](/#lat=5.58459&lng=-0.18627&z=16&d=5.58459,-0.18627&m=lden&calc=1)
the microphone was on a pole or tree, 4 m above ground. Its 24-hour level averaged 59.6 dB
over 10–16 July 2019. The map opens the building at those coordinates. Its façades average
49.4 dB over the same hours. Our earlier comparison used the building's loudest façade,
26 m from the published coordinates. It gives 54.6 dB. The distance between that wall
and the actual microphone is unknown.

The table uses what a click on each reported building gives, over the sources and hours
listed for its network above. A microphone at one side or on the roof can hear a different level.

| Network | Measurements | Model minus measured | Half are within ± |
|---|---:|---:|---:|
| Paris near its airports | 4 | −3.4 dB | 3.4 dB |
| Paris streets | 7 | −7.6 dB | 7.6 dB |
| Barcelona | 7 | −7.7 dB | 7.7 dB |
| Dublin | 4 | −8.8 dB | 8.8 dB |
| Poland's roads | 12 | −7.9 dB | 7.9 dB |
| Prague airport, day and night | 1 and 1 | −2.8 and −0.2 dB | — |
| Minneapolis–St Paul airport | 1 | −1.9 dB | — |
| Zurich airport | 3 | −3.4 dB | 3.4 dB |
| Accra | 36 | −14.7 dB | 14.7 dB |

In Zurich, the four points use the mast positions in [Empa's survey, table 12](https://www.aramis.admin.ch/Default?DocumentID=70193&Load=true).
One falls outdoors and three fall inside mapped buildings. The airport's [December 2024 bulletin](https://media.flughafen-zuerich.ch/-/jssmedia/airport/portal/dokumente/das-unternehmen/politics-and-responsibility/noise-and-sound-insulation/2412_lrmbulletin_dezember.pdf)
shows the sites and lists 9 to 12 months of daytime readings per mast during equipment replacement.

Across Accra's week-long sites, the researchers detected road transport in 64% of sampled
clips. In the low- and medium-density residential areas, they detected animals and insects
in 43%. A clip can contain several sources, and the meter recorded their combined level.
[Field study, table 2](https://www.nature.com/articles/s41598-021-90454-6#Tab2).

</details>

For Poland, 800 daytime levels in the national register match a continuous recording by station
name, coordinates, the 16-hour daytime period and corrected level. Its reference date must fall
within the campaign and identify just one observation. We use the latest matched recording at
each of 393 positions. Of the 381 that fall outdoors, 354 campaigns began and ended on the same or consecutive dates,
mostly on weekdays. The map gives a 2026 annual average over the same hours for all mapped
sources. Only 29 of those 381 readings were below 55 dB and one was below 45 dB. This comparison tells us
much less about quiet roads. The national table does not identify each microphone's mounting
height or window correction.

## Poland's road-noise register

The national register includes the state monitoring programme and other campaigns. Its files give
the purpose of each campaign. To identify a microphone at a particular address we use the
inspectorate's observation records or the original field report. The following daytime
levels cover 06:00–22:00 at 4,912 locations from 2018 to 2024.
[Chief Inspectorate of Environmental Protection (CC BY 4.0)](https://dane.gov.pl/pl/dataset/1404).

| Register | Periods | Model minus reported | Half are within ± |
|---|---:|---:|---:|
| Outdoor point at the register coordinate (4,544 locations) | 5,771 | +0.1 dB | 2.9 dB |
| Mean of the building's façades at the register coordinate (368 locations) | 420 | −1.4 dB | 3.1 dB |

The 6,191 periods above each have one reported daytime level, compared with all mapped sources. In 5,664
of these periods the start and end dates were the same or one day apart. In a further 427 periods
the national file lists several levels without dating the individual readings. The map fell below
their range in 193 periods, within it in 105 and above it in 129. In 286 cases it was inside the
range or within 3 dB of it.

In Zawiercie, the city identifies four places where a microphone recorded traffic on 11–12 August
2021. It also reports a combined measurement and calculation at 30 points on building façades.
At [245 Mrzygłodzka Street](/#lat=50.510036&lng=19.384731&z=17&d=50.510036,19.384731&m=lden&calc=1),
the 4 m microphone recorded 56.9 ± 1.4 dB from 06:00 to 22:00. The map opens at 69.5 dB Lden.
The day, evening and night levels in its detailed calculation give 67.3 dB for the measurement
hours. At the other three microphones, mounted 3 to 5 m high, the city subtracted 3 dB because
they were near closed windows.
[Zawiercie environmental programme, tables 19 and 20](https://zawiercie-docrepo-api.bip.net.pl/api/files/10739#page=71).

In Myszków, one of the 427 periods with several levels has a field report giving each day's reading.
On [Wolności Street in Myszków](/#lat=50.573972&lng=19.30375&z=17&d=50.573972,19.30375&m=lden&calc=1),
a microphone 4 m above ground recorded 62.3 to 66.2 dB by day from 13 to 19 June 2019.
Averaged by sound energy, those seven days gave 65.0 dB. The map opens at 66.5 dB Lden.
For the same hours, 06:00–22:00, the 2026 map gives 64.4 dB. [GIOŚ field report, table 4](https://www.gov.pl/attachment/8992c366-3f95-4177-8711-6b84daa782c5#page=21).

<details>
<summary>Two nearby monitoring points in Gdańsk</summary>

In 2020 the reported night levels on Słowackiego Street were 53.2 dB at
[number 253](/#lat=54.38515&lng=18.429874&z=18&d=54.38515,18.429874&m=lden&calc=1)
and 69.1 dB at [253D](/#lat=54.385109&lng=18.429993&z=18&d=54.385109,18.429993&m=lden&calc=1).
The links open the two register coordinates, 9 m apart. Number 253 falls inside a mapped
building and shows 67.9 dB Lden averaged over its façades. Number 253D falls outdoors
and shows 70.8 dB Lden. For the register's night (22:00–06:00), one evening hour and seven
night hours give 60.5 and 63.4 dB respectively from all mapped sources. Roads alone give
57.3 and 61.2 dB.
The register gives the campaign purpose as “other”. The method, height and mounting position at
each receiver are unknown. [GIOŚ road-noise register, 2020](https://dane.gov.pl/pl/dataset/1404/resource/33678).

</details>

## Loud flights

At Hunters Hill the microphone counted nearly three times as many loud flights as the map
estimated. At St Peters the annual counts were close. The table gives flights per day reaching
70 dB outdoors from September 2025 through August 2026. Open a neighbourhood to see its
**Flights a day** table.

| Sydney neighbourhood | Map | Microphone |
|---|---:|---:|
| [Hunters Hill](/#lat=-33.832806&lng=151.147197&z=15&d=-33.832806,151.147197&m=lden&popup=%7B%22rest%22%3Atrue%2C%22aircraft%22%3Atrue%7D) | 23 | 67.2 |
| [St Peters](/#lat=-33.912863&lng=151.176991&z=15&d=-33.912863,151.176991&m=lden&popup=%7B%22rest%22%3Atrue%2C%22aircraft%22%3Atrue%7D) | 107 | 110.6 |
| [Eastlakes](/#lat=-33.9324&lng=151.2084&z=15&d=-33.9324,151.2084&m=lden&popup=%7B%22rest%22%3Atrue%2C%22aircraft%22%3Atrue%7D) | 78 | 63.1 |

The map counted fewer loud flights at 11 of the 12 Sydney monitors. We included all four
reported categories (arrivals, departures, training and other operations) and divided by all 365 days,
including days with no recorded event. [Airservices Australia’s Sydney neighbourhood map](https://myneighbourhood.emsbk.com/syd5/).

At one Mexico City address the grid estimates 141 loud flights a day. Calculating the peak of
each tracked flight at the address gives 57. [Open the address on the map](/#lat=19.3940679&lng=-99.1378784&z=15&d=19.3940679,-99.1378784&m=lden&popup=%7B%22rest%22%3Atrue%2C%22aircraft%22%3Atrue%7D).
[How the grid works](/about/noise-at-a-point#what-the-popup-shows).

On a first-floor terrace in Lisbon the median landing peak was 91.9 dB. The modeled peaks
were typically 4.6 dB lower. Of 1,584 matched landings, 1,582 reached 70 dB at the microphone
and all 1,584 did in the model. Of 1,409 matched takeoffs, 1,287 reached 70 dB at the
microphone and 1,406 in the model. The median absolute difference for takeoffs was 3.2 dB.

We matched aircraft identifiers and times on ten dates in July and August 2026. The Type 2
meter used FAST time weighting and sat in a perforated enclosure. The operator reports agreement
within 1–2 dB with two other meters. The reference calibration took place in a new enclosure in October.
[Data and instrument details from Lisbon Finals (CC BY 4.0)](https://www.lisbonfinals.com/research.html).

## Railway noise

Bruitparif could distinguish trains from other sound at 23 of its 26 sites. It analysed one day
per site in November 2019. At the 21 locations that fall outdoors on the map, the median absolute
difference for the French night (22:00–06:00) was 5.3 dB against the map's 2026 annual averages.
At the other two sites the published coordinates fall on buildings, where the map averages
the railway levels across the façades.

The two largest differences were on opposite sides of Paris. In
[Villemomble](/#lat=48.87648&lng=2.52&z=16&d=48.87648,2.52&m=lden&ro=railway&calc=1) the railway noise
works out to 51.2 dB on the map against 64.9 dB measured. At
[Versailles](/#lat=48.80516&lng=2.15998&z=16&d=48.80516,2.15998&m=lden&ro=railway&calc=1)
it was 57.9 dB on the map against 42.1 dB measured. Both microphones recorded the hours
before 06:00 and after 22:00 on 5 November 2019.

At Villemomble the map estimates 4.7 trains across the two tracks during those hours.
Bruitparif recorded 42 train passages in those hours and identified freight as the main source of night noise.
SNCF supplied an annual average of 30 trains per night for this section.

Open either point and scroll to **Layers** in the detailed calculation. In the **Railways**
row at Versailles the evening level is 62.4 dB and the night level is 56.6 dB. To estimate
the French night we take one hour at the evening level and seven at the night level, averaged by sound energy.
Across the 21 outdoor points the signed median was +2.6 dB. Four of the 23 microphones were mounted
on façades. For those four we use Bruitparif's levels with the 3 dB façade reflection removed.
[Bruitparif field report, results and site photographs](https://www.bruitparif.fr/pages/En-tete/400%20Nos%20publications/700%20Rapports%20d%27%C3%A9tude/2020-06-07%20-%20Rapport%20-%20Campagne%20de%20mesure%20du%20bruit%20ferroviaire%20r%C3%A9alis%C3%A9e%20en%20novembre%202019.pdf#page=18).

Germany's 19 monitors tell us about the trains themselves. Each passing train is measured
7.5 m from its own track, using a different microphone for the other track. We use their train
data in the model. A resident beside the line hears both tracks from one place.
[German railway monitoring method](https://www.laerm-monitoring.de/Messverfahren).

## Quiet places

A place can have little human-made noise and still sound loud. On the
[North Fork Skokomish River Trail](/#lat=47.525142&lng=-123.339283&z=15&d=47.525142,-123.339283&m=lden&calc=1),
the sources we map average 23.4 dB over 24 hours, calculated from the day, evening and night
levels shown at that point. A microphone recording all sound averaged 51.7 dB in summer 2011.
Park staff heard mostly flowing water. [Skokomish field observations, p. 43](https://irma.nps.gov/DataStore/FileSource/Get/2287637?filename=2021_OLYM_Acoustic_Report.pdf#page=63).

At six sites in Olympic National Park, Washington, the National Park Service ran 13 seasonal
deployments in 2010–11. At five sites every campaign's 24-hour A-weighted average exceeded our
annual estimate for 2026. The microphones heard natural and human sounds together. At Hurricane Ridge the model gave
40.4 dB, higher than even the total sound measured in winter (37.8 dB) and summer (35.5 dB).
The map may overstate transport noise there. The popup attributes it to both roads and aircraft.
[Olympic acoustic report, tables 6 and 28](https://irma.nps.gov/DataStore/Reference/Profile/2287637).

In Europe, the Silenzi in Quota soundwalks recorded all sounds at 73 mountain stops. At the
typical stop the short recording was about 14 dB above the map's annual daytime level. One listening
stop at [Rifugio Auronzo](/#lat=46.61211111&lng=12.29613889&z=16&d=46.61211111,12.29613889&m=lden&calc=1)
falls on the mapped refuge. The recording there was 67.1 dB on 25 June 2023. The building's
façades average 37.2 dB by day. Of the 23 listeners who rated the sounds there, 13 said
human sounds dominated completely. The middle rating for traffic was “moderately”.
At 14 of the 73 stops
the map was higher. A road was the loudest modelled source at 13, aircraft at the other.
A short recording can fall between passing vehicles. In the
[woods at Linn of Dee](/#lat=56.990667&lng=-3.544250&z=15&d=56.990667,-3.544250&m=lden&calc=1)
in Scotland, the recording gave 31.3 dB on 28 May 2023. The map gives 30.5 dB by day at the forest
microphone and 24.1 dB at the peat-bog stop just 206 m away.
[Soundwalk data (CC BY 4.0)](https://zenodo.org/records/20719737) and
[Oberman and colleagues’ field study](https://doi.org/10.1038/s41598-025-08524-y).

Measured a quiet place? [Tell us](mailto:info@quietmap.org): it is the measurement we need most.
