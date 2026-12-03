---
title: France
intro: National road census (Cerema TMJA), street counts in ten cities, SNCF national and Transilien timetables, the tram timetables of seven networks and part of an eighth on the 2026 map. The other networks' trams and metros, Lyon's among them, on the class default; rail freight from the national train-kilometres.
---

## Roads

- Autoroutes and routes nationales: [Cerema TMJA census](https://www.data.gouv.fr/), 2024 for the concession motorways and 2019 for the rest of the national network (daily traffic and truck share per section). Where a section has no truck share (680 sections of 2019, including the A4 and A86 near Paris), the nearest section of the same road lends its share.
- Paris, Lyon, Lille, Bordeaux, Marseille, Toulouse, Grenoble, Rennes, Rouen, Montpellier: [EU city traffic dataset](https://github.com/XavB64/traffic-volume-data-EU-cities).

Routes départementales and other city streets have no counts. Uncounted streets carry the trips their buildings make. Uncounted motorways, trunk and primary roads follow one model of the trips made around them, fitted on counted roads, and secondary and tertiary roads a fit of the trips made within 5 km.

Vehicle mix: where not counted, a main road takes the medium and heavy shares of counted roads of its class, a street 1 % medium and 2 % heavy; motorcycles 1.1 % of a town street's traffic (WHO 2023); electric cars 3.1 % of cars, rolling noise only (IEA 2024); lorries and buses at most 90 km/h.

Unsigned roads: a primary road 50 km/h in towns, 80 outside (cars drive 68 on a two-way one), a motorway 130.

## Railways

Train counts: [SNCF timetables](https://data.sncf.com/) — on the 2026 map, in 82 of the 227 map squares that hold French railways, the national feed (TGV, Intercités, TER and the tram-trains of Nantes, Mulhouse and Sarreguemines, which run on railway track) as stored on 1 March 2026, 184 days to 31 August, and the Transilien feed (RER and Transilien of the Paris region), 33 days from 26 February 2026, each averaged over its days, weekends included, with the year's other days taking their mean. Those are the squares where, by an estimate on the prepared counts, the March feeds change a French line by half a decibel or more, and where every line keeps or gains a timetable as the map draws it. In the other 145 the trains of the September 2026 feeds' busiest Wednesday stand: in 92 of them, those of Paris, Lyon, Marseille, Bordeaux, Toulouse, Nantes, Lille, Strasbourg, Nice and Grenoble among them, some line, French or a neighbour's, would fall from its timetable to the class default, and in 53 no French line would change by half a decibel. On the 2024 map, four archived 2024 feeds (SNCF national, regional and intercity covering 31–91 days, and Île-de-France covering 33 of 366 days), averaged over 2024 with missing dates estimated from each operator's covered-day mean.

Trams and metros on the 2026 map: the timetables of Angers, Brest, Dijon, Le Havre, Montpellier, Rouen and Tours (Montpellier's and Tours's but for their outer ends) and of the southern part of Le Mans's lines, as [transport.data.gouv.fr](https://transport.data.gouv.fr/) stored them, in the squares that take SNCF's March feeds. Each is the stored version whose tram calendars span the most days of the year from September 2025 (of equals, the one stored nearest its middle); its trams are averaged over those days, weekends included, and the other days take their mean. The year's recipe holds the timetables of the other 21 networks too (Île-de-France Mobilités, Bordeaux, Toulouse, Marseille, Aubagne, Lille, Strasbourg, Nantes, Nice, Grenoble, Rennes, Orléans, Mulhouse, Saint-Louis, Reims, Caen, Clermont-Ferrand, Besançon, Saint-Étienne, Valenciennes and Avignon), but their squares keep the map's earlier counts, so their trams, the rest of Le Mans's and the Paris metro use the class default on the 2026 map; so do Lyon's, which publishes no open timetable for that year, the French ends of Basel's and Geneva's tram lines and tracks farther than 500 m from a stop. On the 2024 map no tram or metro timetable is loaded.

The timetables are passenger-only. Where no count exists, freight scales to the country's goods train-kilometres (Eurostat 2024), drawn to the TEN-T corridors, with the [European night share](/about/data-sources/europe#railways), and uncovered passenger defaults are lowered toward its passenger train-kilometres.

## Buildings and terrain

Terrain from IGN's [RGE ALTI](https://geoservices.ign.fr/rgealti) (© IGN, Licence Ouverte 2.0). Noise walls from OpenStreetMap and, on the 2026 map, IGN's [BD TOPO](https://geoservices.ign.fr/bdtopo) (© IGN, Licence Ouverte 2.0): its 1,815 walls in service, 530 km, of which OpenStreetMap maps 96 km. A wall of BD TOPO whose middle lies within 5 m of a mapped wall is that wall. BD TOPO records no height, so its walls stand 4 m.

## Homes and places

Homes mapped in OpenStreetMap: 20 heat pumps and 24 air conditioners per 100 homes. Church bells ring three times a day, with a Sunday peal. Mosques: only those with a mapped minaret call, once on Fridays. Bars without mapped hours close at 02:00.

## Checked against

Bruitparif identified train noise at 23 sites around Paris. Published street measurements in Paris
provide a separate check. [Railway noise](/about/validation#railway-noise) and [street measurements](/about/validation#map-against-microphone).

<!-- YEAR SOURCES -->
