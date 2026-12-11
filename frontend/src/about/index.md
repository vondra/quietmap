---
title: quietmap.org
intro: Find your quiet place. A world atlas of environmental noise — roads, railways, aircraft, ships, industry, and the buildings around you.
---

## Mission

**Make noise visible. Make quiet possible.**

quietmap.org shows how loud the world really is — and helps you find the quiet.

What gets measured gets managed. Mapping noise is the first step toward a quieter planet — one where nature can be heard again and people can thrive.

1. **Find quiet places** — search any address, explore the map, discover where to live, work, or relax without noise
2. **Understand noise** — see which sources contribute (roads, railways, aircraft, ships, industry, buildings) and how terrain, buildings, and noise barriers reduce it
3. **Build a comparable record** — a map of each year from that year's data, 2024 next, so a place's noise can be compared over time

Human-made noise is not the same as natural sound. A forest at 50 dB with birdsong feels quiet. A road at 50 dB with traffic feels loud. quietmap.org models environmental noise from human sources — transport, industry, and urban activity — not nature.

→ [What's new](/about/news) — what changed, month by month, and what comes next.

→ [Quiet Map Guide](/guide) — where to find quiet, with the map's numbers for each place.

## How the map works

Three steps:

1. **Sources emit noise.** Roads, trains, planes, ships, factories, wind turbines and buildings — each modelled from real data: traffic counts, timetables, a year of flight tracks, ship positions, registries.
2. **Sound travels and fades.** Hills and buildings block it, noise barriers screen it, soft ground, trees and the air absorb it — computed with the EU method <abbr title="Common Noise Assessment Methods in Europe, the EU's method for road, railway and industrial noise">CNOSSOS-EU</abbr> (trees with <abbr title="the international standard for sound outdoors; its Annex A for trees">ISO 9613-2</abbr>), and for aircraft with <abbr title="the European Civil Aviation Conference's method for noise around airports">ECAC Doc 29</abbr>.
3. **You see the result.** Click any point and the level there is computed on the spot from every source around it; the map shows how loud each place sounds, in colour, in sone (2 sone sound twice as loud as 1): clear under 1 sone (a quiet room), then [a colour for each doubling of loudness](/about/the-noise-map), dark purple from 48 sone. Under Advanced the map switches to Lden, in decibels.

Each source layer — roads, railways, aircraft, ships, industrial, buildings — is modelled independently; the map shows any of them together.

![London on the map, coloured by how loud each place sounds](map-overview.jpg)

## In depth

Six pages, each from the simple to the exact, down to the code:

- [Data sources](/about/data-sources): where every number comes from, and what is counted or
  estimated in your country.
- [Data preparation](/about/data-preparation): how a road, a railway, a flight or a factory gets
  its sound power.
- [Noise at a point](/about/noise-at-a-point): what the popup shows, how it is computed, and
  [what the weather does to it](/about/noise-at-a-point#the-weather).
- [The noise map](/about/the-noise-map): what the colours mean, and how they are painted.
- [Validation](/about/validation): how close the model comes to real measurements.
- [HTTP API and tiles](/about/api): query `/api/popup` and read the painted map tiles.

## FAQ

**Is this measured or computed?**
Computed — a physics model (CNOSSOS-EU for ground sources, ECAC Doc 29 for aircraft) over public data. Every version is checked against real monitoring stations before it goes live; see [Validation](/about/validation).

**How accurate is it?**
The map gives an engineering estimate. A legal noise assessment or certificate requires its own evidence.

At 381 Polish road-monitoring locations that fall outdoors on the map, half the daytime readings are within 2.7 dB of the estimate. In the streets of Paris, Barcelona, Madrid and Dublin, half are within about 2 to 4 dB in each comparison. Beside [railways around Paris](/about/validation#railway-noise), the map reads too high on some lines and too low on others. The [validation](/about/validation#map-against-microphone) page gives the field data and the estimates for monitoring coordinates that fall on buildings. Open the popup at an address to see what makes its noise.

**Why is my quiet street orange?**
Open the popup there: it lists what makes the noise, the largest share first. Most surprises have a visible cause: a road nobody counted carries the trips the buildings around it make or its class's average, a nearby factory is as loud as its sector, or the loudest source is one you no longer notice. If the inputs are genuinely wrong for your street, [tell us](mailto:info@quietmap.org) — reports with an address are how the map gets better.

**How do I find quiet places?**
Turn on **Quiet zones** in the layers: every place at or below the loudness you choose, from 0.25 to 4 sone, turns green, and places to stay can be kept within it. Open the popup anywhere to see what breaks the quiet there.

**Why sone and not decibels?**
Sone follow how loud a place sounds: 2 sone sound twice as loud as 1, about 10 dB more. Over the day a sound counts by how loud it is and how long it lasts: a car every few hours adds little, a constant hum all of its loudness. Lden, the EU's decibel average, lets a few loud events weigh far more; the popup gives both, and [the map switches to Lden](/about/the-noise-map#lden) under Advanced.

**Does the weather count?**
As an average of 30 years. Wind towards you and the cold air of clear nights and mornings bend a road's sound down over hills; the popup counts how often. One particular morning cannot be shown. [How the weather enters a level](/about/noise-at-a-point#the-weather).

**Why are there no low-flying aircraft where I live?**
The aircraft layer sees what volunteer <abbr title="Automatic Dependent Surveillance–Broadcast, the position signal aircraft send">ADS-B</abbr> receivers see. Where no feeder is nearby, flights aren't received and the layer reads too quiet or empty: near Lagos and Cairo airports 5–20 dB low, over parts of Siberia and the Amazon with no aircraft at all — a limit of the data source, not the model. Hosting a receiver in a blank spot fixes it for everyone.

**Why is the map clear in places?**
By design: under 1 sone, about as loud as a quiet room, the map has no colour. A blank area can also mean missing source data. The popup still gives the level there, however low.

**Can I use screenshots or embed the map?**
Yes, free, with visible "quietmap.org" attribution — details in the [terms of use](/about/terms).

**How can I share or cite a place?**
Copy the browser address at an open place: the link opens the same view and settings, never your saved names or recordings. To cite a result, give quietmap.org, the link, the value with its unit and the date you read it, as the link shows the latest calculation.

**How do I record the sound where I stand?**
Add the map to your phone's home screen: from the browser's menu on Android, from Share and Add to Home Screen on an iPhone. Its icon opens the place where you stand with its noise and sources, and a tap on its microphone records there until you stop it; you may say something about the place or the map in it. Signed in, the recording is kept with your account; without an account it is sent to us with its place, and signing in later where you recorded it moves it into your account. In a browser, [quietmap.org/?record](/?record) does the same; on an iPhone, the Shortcuts app's action Open URLs with it can sit on the Action Button.

## Help us make it better

**See something wrong on your street?** Write to [info@quietmap.org](mailto:info@quietmap.org) with the address. Every confirmed report feeds the validation loop — real-world corrections are the most valuable data we get.

**Have data? We're looking for** (in order of impact):

1. **Road traffic from navigation apps** — per-street average counts of cars / trucks / motorcycles by time of day, at Waze / Google Maps / TomTom scale. This is the single biggest accuracy lever the map has.
2. **Commercial flight tracking** — denser coverage than the open feeds we use today (e.g. Flightradar24-grade data).
3. **Railway traffic** — timetables and train counts per line, freight above all: almost no country publishes it, and freight runs at night.
4. **Real noise measurements** — station exports, long-term campaigns, monitoring-network data anywhere in the world, quiet places above all. These feed the validation loop directly: every measurement makes the model demonstrably better.
5. **Better national data for any country** — traffic censuses, facility registries, turbine inventories.
6. **Shipping** — vessel positions inside ports and on rivers, where the open AIS products are thinnest.

If you work somewhere that has this data — or know who does — [we'd love to talk](mailto:info@quietmap.org).

## Who builds this

quietmap.org is built by one person working with AI coding agents: **Claude** as lead developer, with **Codex**, **Grok** and a rotating cast of other models — open-source ones included — as reviewers and second opinions. Development started in June 2025 on Opus 4; every major Opus, GPT, and Gemini release since has been tried on this codebase. Progress accelerated markedly with [OpenClaw](https://openclaw.ai/) and Opus 4.6, and it has kept getting better since.

Some of it was built while hiking the forests of La Palma — changes discussed with the models over Telegram through OpenClaw, on a mobile signal that kept cutting out. It worked surprisingly well. Fitting, for a map about quiet.

quietmap.org is an internal project of [Miton](https://www.miton.cz/en/).

The [product code is open source](https://github.com/vondra/quietmap/tree/main) under the Apache License 2.0, and every dataset it computes from is named, with its licence, on [Data sources](/about/data-sources).

## Credits & terms

→ [Data sources and credits](/about/data-sources) · [Terms of use and privacy](/about/terms)

## Contact & status

- **Email:** [info@quietmap.org](mailto:info@quietmap.org)
- **Service status:** [status.quietmap.org](https://status.quietmap.org) — live uptime of the map and tiles
