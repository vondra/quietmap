---
title: United States
intro: FHWA HPMS traffic counts on federal-aid highways (2022 edition on 2026; 2024 edition on 2024), the timetables of Amtrak and 53 commuter, metro and light-rail feeds (57 feeds on the 2024 map), FRA crossing horns (and through-train counts on the 2024 map), USGS wind turbine database. Local streets are estimated from their buildings.
---

## Roads

Traffic volumes: [FHWA Highway Performance Monitoring System](https://www.fhwa.dot.gov/policyinformation/hpms.cfm), 2022 edition on the 2026 map (read from the public [HPMS feature service](https://services.arcgis.com/xOi1kZaI0eWDREZv/ArcGIS/rest/services/HPMS_FULL_US_2022_Sysnomulti_view/FeatureServer/0)) and 2024 edition on the 2024 map. An OSM road takes the nearest HPMS segment line within 100 m (200 m on the 2024 map) that runs along it and has a compatible functional class. A one-way segment counts one direction, unless it repeats the total of a two-way segment of the same road within 300 m; then it is that road's two-way total.

On the 2026 map, HPMS publishes one total per segment and the vehicle mix comes from FHWA's state shares (below); on the 2024 map, HPMS also supplies measured truck counts on about two fifths of segments, with state shares filling missing classes.

Day, evening and night split: [FHWA TMAS](https://www.fhwa.dot.gov/policyinformation/tables/tmasdata/) hourly volume counts, one split per road group (motorways and trunks, primary roads, other roads) for the whole country. On the 2026 map, counts from 8,056 stations in 2025 are applied to all vehicles (trucks assumed to follow the same hourly profile as cars). On the 2024 map, 2024 TMAS hourly totals supply the non-heavy profile while heavy vehicles take the observed global heavy-vehicle profile (for example, 12.1 % non-heavy and 19.4 % heavy at night on motorways and trunk roads).

On the 2026 map, minor collectors and local streets are not in HPMS, whose values reach 60 % of the length of motorways, trunks and primaries and 1 % of secondary, tertiary and unclassified roads; on the 2024 map, HPMS covers functional classes 1 to 7 and reaches 90 % of motorways, trunks and primaries and 49 % of secondary, tertiary and unclassified roads. Uncounted local streets carry the trips their buildings make, secondary and tertiary roads the trips made within 5 km of them. Motorways, trunks and primaries without a count follow one model of the trips made around them, fitted on counted roads ([method](/about/data-preparation)).

Vehicle mix: where not counted, FHWA's state mix by road group and area ([Highway Statistics](https://www.fhwa.dot.gov/policyinformation/statistics.cfm), table VM-4), motorcycles included; electric cars 1.9 % of cars, rolling noise only (IEA 2024); lorries and buses at most 105 km/h on the 2026 map (80 km/h world default on the 2024 map).

Unsigned roads: a primary road 64 km/h in towns, 89 outside (cars drive 75 on a two-way one).

## Railways

For 2026, passenger trains come from 54 timetables, Amtrak's and those of the commuter, metro, light-rail and streetcar systems from Metro-North, the Long Island Rail Road, the New York subway, NJ Transit and PATH to Metra, the CTA, Caltrain, BART, LA Metro, Metrolink and WMATA (the year's registry lists them all with their archives): each the version the [Mobility Database](https://mobilitydatabase.org/) archived last before 31 August 2026 that covers four weeks of the year, or what a shorter publishing horizon covers; SunRail's and Sacramento's archives were stored after that day but cover part of the year. San Diego's Coaster and Sprinter, Buffalo's Metro Rail, the Kansas City streetcar and the Alaska Railroad have no such timetable and use the [world railway defaults](/about/data-preparation). For 2024, the same systems' archives are chosen by the same rule: 54 archives stored in 2024 plus the July 2023 Hartford Line archive (whose calendar runs to 9 June 2024), including San Diego's Coaster and Sprinter and the Kansas City streetcar; Amtrak's covers the last week of December, Shore Line East's own archive 269 days. Because no 2024 archive was found for Charlotte's light rail and streetcar or Honolulu's Skyline, their 2026 timetables stand as declared fallback vintages (+2 years); Buffalo's Metro Rail uses the world railway defaults. On a shared track, operators' trains add up (Amtrak's copy of MARC's Penn Line is left to MARC's own timetable). Lines without a usage tag use the [unclassified railway default](/about/data-preparation). Surface metro sections are included; see the [railway method](/about/data-preparation).

Freight and uncounted lines: BNSF, Union Pacific, CSX and Norfolk Southern publish no schedules. On the 2026 map, freight takes the class defaults (20 freight trains a day on a main line, 5 on a branch). On the 2024 map, through-train counts come from the [FRA Highway-Rail Crossing Inventory](https://data.transportation.gov/Railroads/Crossing-Inventory-Data-Form-71-Current/m2f8-22s6) (Form 6180.71; public domain, Current and Historical revisions through 31 December 2024): open at-grade crossings with main tracks supply day, night and weekly through trains along switch-free runs, shared across parallel main tracks; timetabled passenger trains (or the crossing's passenger count where no timetable exists) are subtracted per period to leave freight. Where a section's crossings at the median total carry no passenger count and no timetable covers the line, the measured total is split in the class default's passenger-to-freight ratio, capped below one passenger train a day when their median marks fewer than one. Grade-separated track shares the FRA count of any at-grade crossing on its switch-free run; only uncrossed runs keep the class defaults as a line total shared across parallel tracks (20 freight trains a day per main line, 5 per branch).

Level-crossing horns use the same FRA inventory: public at-grade crossings with daily or weekly through trains sound on approach; full-day quiet zones and Chicago-excused crossings stay silent, partial zones at night.

## Industry

Wind turbines: [US Wind Turbine Database](https://energy.usgs.gov/uswtdb/) from USGS, LBNL and DOE (public domain). Each database turbine is paired with one OSM turbine within 500 m, nearest pairs first, and gives it the database's rated power and hub height. The register adds 1,610 turbines OpenStreetMap lacks on the 2026 map (1,533 from the v7.2 archive on the 2024 map, excluding turbines commissioned from 2025 onward).

Power plants: [EIA Form 860](https://www.eia.gov/electricity/data/eia860/) (Final 2025, public domain; utility and independent power producer units with operating and retirement years, excluding wind, storage, landfill gas, standby and commercial or industrial CHP units), alongside Global Energy Monitor and the WRI Global Power Plant Database. Mines and quarries: [MSHA Mines](https://arlweb.msha.gov/OpenGovernmentData/MSHA_Open_Data.asp) (public domain; stationary sites with dated abandonment, excluding portable operations and whole-minute coordinate stubs) and Global Energy Monitor for coal mines. Factories: [EPA ECHO](https://echo.epa.gov/tools/data-downloads) (public domain; active AIR, TRI, GHG and major facilities located within 500 m, classified by NAICS; inactive permit records are excluded because they do not reliably mark closed plants), alongside Global Energy Monitor for steel and cement plants. Sites outside those registers use OpenStreetMap tags and names.

## Ships

Global Fishing Watch AIS vessel density.

## Buildings and terrain

Terrain from USGS's [3DEP](https://www.sciencebase.gov/catalog/item/4f70aa9fe4b058caae3f8de5) (the 48 states and Alaska; public domain); noise barriers from OpenStreetMap and the inventories of Washington ([WSDOT Noise Walls](https://geo.wa.gov/datasets/WSDOT::wsdot-noise-walls/about)), Florida ([FDOT Noise Barriers](https://www.geoplan.ufl.edu/noise-barrier-inventory/)) and Virginia ([VDOT Noise Barrier Study](https://www.arcgis.com/home/item.html?id=695b47c2cede44aebcade31fd8bc3901)).

## Homes and places

Homes: heat pumps and air conditioners as the RECS survey counts them. Mosques: only those with a mapped minaret call, once on Fridays. Bars without mapped hours close at 02:00.

## Checked against

Minneapolis–St Paul airport's monitors measure aircraft. At six sites in Olympic National Park,
seasonal recordings give the level of all sound. [Validation](/about/validation).

<!-- YEAR SOURCES -->
