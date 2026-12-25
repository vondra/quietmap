---
title: The noise map
intro: What the colours mean, and how close the painted map comes to the popup.
---

<!-- SECTIONS -->

The colours show how loud each place sounds, as the popup there would answer. Kenwood's lawn on
Hampstead Heath in London is yellow; Soho Square is red. For the exact answer at a
place and what makes it, open the popup there. They hold the noise of roads, railways, aircraft,
industry, buildings and ships; music, events, building sites and deliveries are not on the map.

## Colours

One colour for each doubling of loudness: each sounds twice as loud as the one before it. The places
are clicked in the popup, November 2026.

| Colour | Sone | A place like it (sone, Lden) |
|---|---|---|
| clear | under 1, a quiet room | The summit of Scafell Pike in the Lake District (0.45, 36&nbsp;dB) |
| <span style="white-space:nowrap"><span style="display:inline-block;width:14px;height:14px;border-radius:3px;vertical-align:middle;border:1px solid rgba(0,0,0,.15);background:#ffeeae"></span> yellow</span> | 3 | Kenwood's lawn on Hampstead Heath, London (3.8, 47&nbsp;dB) |
| <span style="white-space:nowrap"><span style="display:inline-block;width:14px;height:14px;border-radius:3px;vertical-align:middle;border:1px solid rgba(0,0,0,.15);background:#ffac6a"></span> orange</span> | 6 | Hyde Park by the Serpentine, London (6.2, 50&nbsp;dB) |
| <span style="white-space:nowrap"><span style="display:inline-block;width:14px;height:14px;border-radius:3px;vertical-align:middle;border:1px solid rgba(0,0,0,.15);background:#e85953"></span> red</span> | 12 | Soho Square, London (10.8, 60&nbsp;dB) |
| <span style="white-space:nowrap"><span style="display:inline-block;width:14px;height:14px;border-radius:3px;vertical-align:middle;border:1px solid rgba(0,0,0,.15);background:#9e57a3"></span> purple</span> | 24 | The end of Heathrow's runway 27L, London (25.7, 79&nbsp;dB) |
| <span style="white-space:nowrap"><span style="display:inline-block;width:14px;height:14px;border-radius:3px;vertical-align:middle;border:1px solid rgba(0,0,0,.15);background:#592d6b"></span> dark purple</span> | 48 and more | The Hanger Lane gyratory on the A40, London (63.0, 85&nbsp;dB) |

The colours blend smoothly in between. A quiet place stays clear on every base map, satellite and
terrain too; the loud ones grow dark and opaque. The swatches show them over a white map. What a sone is, and how it
differs from a decibel, is on [Noise at a point](/about/noise-at-a-point#what-the-numbers-mean).

The hover reads “Below map range” when the selected sources fall below the map's scale,
which starts at 1/16 sone or 0 dB Lden, or when none is near enough to be heard.
An occasional plane can still be audible, and voices or running water can be much louder.
A building without an outdoor wall shows “—” and
stays clear when quiet zones are switched on. Click or tap either place for the point calculation.

### Lden

The switch Noise in, under Advanced in the layers, shows everything in Lden instead: the map, its
hover, the quiet zones, the popup's level and its sources' shares, and the places you opened. Open
Layers, then Advanced, and choose Lden dB; Nden sone switches back.

![Layers, then Advanced, then Lden dB](lden-db.gif)

Lden is
the EU's day-evening-night level, the sound's energy averaged over the day with the evening 5 dB and
the night 10 dB louder. A short loud event weighs more in it than in sone: a few loud flights a day raise
Lden far more than they raise how loud the place sounds over the day. The same colours stand at decibels the EU's noise maps and the
WHO use: clear under 35 dB, yellow from 45 (the WHO's guideline for aircraft), orange from 55 (the
lowest band the EU's maps report; the WHO's guideline for roads is 53), red from 65, purple from 70
and dark purple from 75 dB, the EU's top band. The map and the popup give Lden everywhere.

<details>
<summary>Why these colours</summary>

The colours are the air-quality index's, in its order: yellow, orange, red and purple, and a darker
purple for the loudest, where the index has maroon; its green is the clear map. The darkest marks
the loudest places: 48 sone and more is 0.3 % of London's painted map, the lanes of its busiest
roads and junctions. Lighter colours read as calmer and more saturated ones as more urgent, and the lightness falls
with loudness, so the scale still reads in grey and with red-green colour blindness. The colours are
blended in CIELAB by the logarithm of the loudness; their opacity rises from 0.45 at 3 sone to 0.94
at 48 sone (`frontend/src/lib/heatmap-palette.ts`).

</details>

## Layers and quiet zones

The map shows any of the noise layers together: roads, railways, industry, buildings, ships and
aircraft. All six show the painted total, one alone its own loudness, and two to five an estimate
from each layer's own. Quiet zones wash green every place where the total stays at or below a
chosen loudness, from 0.25 to 4 sone, or a chosen Lden, from 20 to 55 dB.
At the same zoom, phones and computers use the same grid for quiet zones. Green means the
six mapped sources together stay within your limit in that cell. Zooming in shows smaller
areas, so the green boundary can move.

Dublin protects [Blessington Street Basin](/#lat=53.357153&lng=-6.270895&z=13&d=53.357153,-6.270895&m=lden&qc=1&qt=55).
In the [regional view](/#lat=53.357153&lng=-6.270895&z=8&m=lden&qc=1&qt=55&panel=none),
the cell over the park microphone reads 54.5 dB and turns green at a 55 dB limit.
At the microphone itself, the six mapped sources give 52 dB Lden for 2026.
The microphone records all outdoor sound that reaches it. From Dublin City Council's
7,777 hourly measurements there we calculate 59.7 dB Lden for 2025.
[Dublin's quiet areas](https://dublincityairandnoise.ie/information/dublin-noise-management) ·
[Monitoring site](https://dublincityairandnoise.ie/monitor/DCC-012) ·
[Hourly data (CC BY)](https://data.gov.ie/dataset/sonitus).

<details>
<summary>How two to five layers are combined</summary>

Loudness does not add like energy, so each layer's loudness is raised to a power that grows with
the loudest layer's level (1.0 at 22 phon, 1.9 at 62, 3.1 at 87 phon), summed and taken back.
Against the painted total of all six this is within 1 phon at 90 % of the places where two layers
or more sound, and within 2 phon at 98 %. Lden adds as energy, so its layers are summed exactly.

</details>

Advanced shows the data the popup computes over; each layer switched on shows its legend:

- elevation, forest and hard ground;
- buildings by height, and noise barriers;
- road traffic (vehicles a day) and trains a day;
- the other sources: turbines, bells, terraces, car parks, airports.

Data layers stay above the green quiet zones. On the standard and satellite maps, labels do too.

## Places to stay

Set a maximum price per night in euros for the selected dates and guests. Turn on Quiet zones to
keep stays within its total-noise limit. A reachable area shows how far you can travel; stays
beyond it remain visible. The area keeps its starting point while you open stays; Clear in Layers
removes it. A place without a quote is excluded by a price limit. The quiet filter hides a stay in
a building without an outdoor wall, where the noise map has no level; clicking the map still calculates noise at that point.

The noise filter reads the map at its finest resolution, even when zoomed out. It describes outdoor
noise averaged over the year, not the room or the dates of the stay. Until a square is repainted
with the building-mean painter, a stay pin inside a building reads that building's earlier
loudest-façade tile colour. Open a stay for the detailed
calculation at its point. The offers returned for each view are a selection, not a complete list.

## How close it comes to the popup

The map's target is to stay within 1 phon of the popup, about 7 % of loudness, at 95 % of the
points where the popup gives at least 1 sone, and within 3 phon at 99.5 %. Buildings, individual
noise layers and points quieter than the map's first colour can differ more.

On 2 December 2026, newly calculated tiles were within 1 phon at 97.29 % of sampled points where
the popup gave at least 1 sone, and within 3 phon at 99.98 %, across 54 squares around the world.
These checks compare computations; [Validation](/about/validation) compares the model with
microphone measurements.

<details>
<summary>The limits and the last check</summary>

The independent popup check samples 300 random pixel centres in each of 54 squares, including
buildings. The squares were drawn from groups with different numbers of sources and calculation
costs across the world's land and coastal grid, including already painted areas. Each popup uses
its own source selection, façade choice and finer loudness calculation. The sample covers all
continents except Antarctica, but its percentages are not a population-weighted global error rate.
Existing tiles can predate the computation tested here.

On 2 December 2026, of 16,200 sampled points, 5,902 have a stored popup total of at least 1 sone.
At those points, 97.29 % lie within 1 phon (160 differ by more than 1 phon), 99.98 % lie within
3 phon (one differs by more than 3 phon, worst 4.5 phon) and none by more than 6 phon. The mean
signed difference is +0.24 phon. There are 85 crossings of the 1-sone boundary beyond its half-phon
rounding band, and no sampled point is missing from the map. By layer:

| Layer | Popup points ≥ 1 sone | More than 1 phon apart |
|---|---:|---:|
| Roads | 5,168 | 4.30 % |
| Railways | 818 | 0.86 % |
| Industry | 911 | 3.95 % |
| Buildings | 477 | 5.24 % |
| Ships | 123 | 3.25 % |
| Aircraft | 359 | 0.56 % |
| Total | 5,902 | 2.71 % |

Total Lden lies within 1 dB at 99.78 % of the 5,835 points where the popup gives at least 35 dB
(13 differ by more than 1 dB, none by more than 3 dB, worst 2.0 dB, mean -0.01 dB, four boundary
crossings). For comparison, the earlier painter checked on 26 November 2026 was within 1 phon at
97.68 % and within 3 phon at 99.97 % (mean +0.24 phon), and the 18 November 2026 painter was within
1 phon at 98.19 % and within 3 phon at 99.97 %.

The target follows what the map shows (12 November 2026). Where the popup gives at least 1 sone,
the total must lie within 1 phon at 95 % of the points and within 3 phon at 99.5 %, with a mean
signed difference within ±0.3 phon; Lden has the same limits in decibels where the popup gives at
least 35 dB. Below the first colour, at 1 sone and 35 dB, a difference shows only at the edge of
the quiet zones; there a patch is interpolated only when its total agrees within 0.5 phon from
0.8 to 1.4 sone and within 0.85 dB from 32 dB (and within 0.1 sone and 3 dB below that). The
layers have no limit of their own. This sample meets the target.

A second check isolates the painting approximations in four squares in central Bohemia. Its
outdoor reference evaluates every retained loud ground source and the flights at one pixel in each
4 × 4 cell, skipping pixels inside buildings. When run on a graphics card, it shares the map's
background hum, flight spectra, aircraft box kernel, and map-resolution loudness folding and
weather grouping, so it cannot reveal an error common to those parts of both computations. The
independent popup check is needed alongside it. On 18 November 2026 (the earlier painter before
the 26 November approximations), the outdoor total differed by more than 1 phon at 260 of the
227,890 reference pixels of at least 1 sone (0.11 %), with a mean difference of +0.05 phon and a
largest difference of 6.5 phon; total Lden differed by more than 1 dB at 115 of 257,377 reference
pixels (largest 5 dB); and a layer alone differed by more than 1 phon at 0.48 % of its pixels of
at least 1 sone for roads, 0.70 % for railways, 1.67 % for industry and 3.81 % for buildings.

</details>

## How it is painted

The map is painted ahead of time from the popup's data and physics, at pixels 6 m apart in London.
A building has one colour: the mean of its exposed façades by wall length, the number a click
inside it answers. A square painted before this change keeps each building's loudest façade until
it is repainted. Quiet zones and the
places-to-stay noise filter read the painted map colour; outdoor surroundings mask buildings out and
read the outdoor cells directly.

**Surroundings (200 m)** in the layers colours each place by the noise around it instead of the
noise at it: the mean of the outdoor levels within 200 m, the nearest counting most, the number a
click there shows as its surroundings. A house on a quiet street 150 m from a motorway is quiet at
its door and louder in its surroundings, and the two maps show which is which. A building is one
colour, its surroundings measured from its walls. This map is not painted ahead: each tile is
computed from the painted one and the buildings when you first look at it, which takes about a
second. Zoomed out, where a pixel is wider than a house, it is the same mean over the pixels shown
there, buildings among them.

<details>
<summary>How a tile is painted</summary>

The map is painted in squares of 1,024 × 1,024 pixels. Every loud source is computed exactly at the
corners of blocks 16 pixels wide and at the pixels it is near, or blended from exact samples there
where the sound is smooth. Of the far sources, a pixel computes the loudest of each direction; the
rest is blended between the corners and follows them. The faint hum of far, quiet sources is
computed on a coarser grid.

A square is a tile of the web map's zoom 12, in blocks of 16 × 16 pixels (95 m in London). A ground
source counts as loud at a point where its upper bound there reaches 20 dB.

- At every block corner, each loud source is computed exactly.
- A block's computed pixels (the others are interpolated, below) compute exactly, of the sources
  loud at the pixel, those that cross the block or one of the eight around it, and those its
  corners select. A corner selects, for each layer, its
  loudest far source in each of 8 directions that holds at least 2 % of the layer's far energy
  there, then its loudest sources until at most 65 % of the layer's energy there, and 65 % of its
  far sources' energy, is left out (20 % for the railways, whose few lines differ more), or
  what is left out is under 25 dB.
- What is left out is blended between the block's four corners by layer and direction. At a pixel
  it is scaled by how the block's computed far sources of that direction arrive there, against
  their own blend between the corners that hear them: weakened behind a house, as they are.
- Where an outdoor pixel's post-transfer loud ground sound plus the absolute energy that scaling
  changed reaches 25 dB and that absolute change exceeds 60 % of the post-transfer loud ground
  sound, the pixel also computes, for each layer whose own post-transfer sound plus shift reaches
  25 dB and whose own shift exceeds 60 % of that layer's post-transfer sound, the loudest sources
  at the block's corners until what each corner leaves out weighs at most 20 % of the layer at the
  block's quietest corner, 5 % for the railways: blended between the corners, a railway's few
  trains are heard at the wrong loudness. Regular façade receivers do not run this second pass:
  their walls deliberately shadow half the sky and the building averages all exposed walls by
  length.
- The hum, the sources under 20 dB, is estimated with the popup's physics at points 64 pixels
  apart (380 m in London), as closely as it can be heard, and blended between them in decibels:
  it falls off steeply from its nearest sources, and a blend in energy read quiet places by their
  loudest point.

An open block hearing only the hum and flights takes its loudness from shared corners, without
constructing a receiver at every pixel. A block whose corner-to-corner extent no screening edge
crosses first computes one probe pixel in each quarter. Where all four agree with the block's
four corners interpolated, the corners paint the block: they hear every loud source. Otherwise
the block computes a 3 × 3 grid of pixel receivers (its edges and middle) and is interpolated
from that grid under the same test. The remaining blocks use a 5 × 5 grid, the first grid's
pixels among it, with one further pixel probe for each of its sixteen patches. A patch is
interpolated only when no screening edge crosses its pixel centres, and its probe agrees as far as the map shows: the total within 0.85 phon from 1.4
sone (half a phon between 0.8 and 1.4 sone, around the 1-sone quiet-zone edge) and 0.85 dB from
32 dB, a layer within 2.5 phon from 1 sone and 2.5 dB from 35 dB. Quieter values may differ more,
a total by 0.1 sone and 3 dB, a layer by 0.5 sone and, from 32 dB, by 6 dB, where the loudest of
the exact points interpolated is as quiet: a quiet probe does not vouch for the louder pixels
painted from the same points.

Between exact points, a source that crosses the block or one of the eight around it is not
interpolated itself. Its sound by distance alone, the source and the pixel at their altitudes, is
computed at each pixel, and what the ground, the air and the terrain make of it, measured at the
exact points as a ratio per layer, is interpolated in the logarithm: beside a road the level
follows the distance to it, which an interpolation between points misses. The rest of each
layer is interpolated in the logarithm, and the loudness is the exact points' moved to the
pixel's energies along the block's measured relation between loudness and energy. A pixel whose
energies lie more than half a decibel outside the exact points' range, or where such sources'
sound by distance alone, summed per layer, could reach 20 dB and lies more than half a decibel
above every exact point's around it, keeps its ray computations; there the exact lattice results
are reused.
Where the probe of a patch that is not interpolated confirms it and the patch's outdoor lattice
points stay within 7.5 dB of one another in every layer (and the total) reaching 32 dB, those
pixels take their loudness from the patch's lattice points in the same way, instead of a loudness
calculation of their own; a pixel whose total, or any layer reaching 20 dB at the pixel or its
lattice points, lies more than 1.5 dB outside the lattice points' range keeps its own calculation.
A probe pixel is painted as its patch is.
Between samples, a shadow cast from outside the patch can still change sharply.
Buildings are not interpolated across patches: every exposed façade receiver of a building is
evaluated with its block's exact and residual sound (below), while a building crossing a square
boundary — and the rare interior home with an excluded plant outside its block's 3 × 3
neighbourhood — computes every loud ground source directly (a boundary building also sums its
flights directly from the aircraft boxes).

<figure style="margin: 1.75rem 0; color: var(--foreground)">
<svg viewBox="0 0 400 354" role="img" aria-label="A part of a painted tile around a computed pixel P: road A crosses the blocks around P and is computed exactly at P; road B is computed at the corners of P's block, its loudest pieces there exactly at P too, past a house, the rest of it blended between the corners; the hum comes from points 64 pixels apart" style="display: block; width: 100%; max-width: 440px; height: auto; margin: 0 auto" font-size="12">
<rect x="40" y="136" width="96" height="96" fill="#2f7fd8" fill-opacity=".14"/>
<path d="M40 8V264M72 8V264M104 8V264M168 8V264M200 8V264M232 8V264M8 40H264M8 72H264M8 104H264M8 168H264M8 200H264M8 232H264" fill="none" stroke="currentColor" stroke-opacity=".16" stroke-width=".75"/>
<path d="M136 8V264M8 136H264" fill="none" stroke="currentColor" stroke-opacity=".45"/>
<rect x="8" y="8" width="256" height="256" fill="none" stroke="currentColor" stroke-opacity=".6"/>
<path d="M14 250L120 120" fill="none" stroke="#d9622b" stroke-width="3" stroke-linecap="round"/>
<path d="M318 18L365 262" fill="none" stroke="#d9622b" stroke-width="3" stroke-linecap="round"/>
<rect x="196" y="160" width="22" height="18" fill="currentColor" fill-opacity=".2" stroke="currentColor" stroke-opacity=".7"/>
<path d="M344 154L90 184" fill="none" stroke="#2f7fd8" stroke-width="1.6"/>
<g fill="currentColor"><circle cx="72" cy="168" r="2.4"/><circle cx="104" cy="168" r="2.4"/><circle cx="72" cy="200" r="2.4"/><circle cx="104" cy="200" r="2.4"/></g>
<g fill="none" stroke="currentColor" stroke-width="1.3"><circle cx="8" cy="8" r="7"/><circle cx="136" cy="8" r="7"/><circle cx="264" cy="8" r="7"/><circle cx="8" cy="136" r="7"/><circle cx="136" cy="136" r="7"/><circle cx="264" cy="136" r="7"/><circle cx="8" cy="264" r="7"/><circle cx="136" cy="264" r="7"/><circle cx="264" cy="264" r="7"/></g>
<rect x="86" y="180" width="8" height="8" fill="#2f7fd8"/>
<g fill="currentColor" font-weight="600"><text x="98" y="196">P</text><text x="34" y="250">A</text><text x="330" y="36">B</text></g>
<rect x="8" y="280" width="14" height="14" fill="#2f7fd8" fill-opacity=".14" stroke="#2f7fd8" stroke-opacity=".5"/>
<circle cx="15" cy="305" r="2.4" fill="currentColor"/>
<path d="M8 323H22" fill="none" stroke="#2f7fd8" stroke-width="1.6"/>
<circle cx="15" cy="341" r="6" fill="none" stroke="currentColor" stroke-width="1.3"/>
<g fill="currentColor"><text x="30" y="291">exact: loud sources in P's 3 × 3 blocks</text><text x="30" y="309">block corners (16 px, 95 m): every loud source</text><text x="30" y="327">a piece the corners admit, exact at P</text><text x="30" y="345">hum points (64 px, 380 m): quiet sources</text></g>
</svg>
<figcaption style="margin-top: 0.5rem; font-size: 0.8125rem; line-height: 1.45; color: var(--muted-foreground)">Part of a tile painted at 1,024 pixels, distances in London, around a pixel P that is computed, not interpolated. Road A crosses the blocks around P and is computed exactly there. Road B is computed at the corners of P's block; its loudest pieces there are computed exactly at P too, their rays here passing a house, and the rest of it is blended between the corners. The quiet sources come from the hum points.</figcaption>
</figure>

At its computed pixels each block blends only the sources it leaves out, so neighbouring blocks
blend different remainders; at the corners they share, the exact and the blended sound together
meet. Aircraft
boxes are summed at the hum's 17 × 17 points; their near share, within three hum spacings, is
computed with the runway rolls every second block corner, and between those where the energy varies
by more than 1 dB. Their spectra use 33 × 33 points:
alternating points and cell centres are computed, others blended only where the spectra change
little and their centre agrees. The square's edges are computed. Cruise boxes use 5 × 5 points
where screening does not apply, every corner reads the same boxes within reach, and their pieces
and average flight lines stay at least 8 km away. Their energies are blended to the block corners
in the popup's classes of the level a flight has while it passes, 3 dB apart, each with the share
of the time its flights are passing, and the runway rolls with them. At a corner, eight
neighbouring classes then form one stream of passes that keeps their energy and, by the loudness
curve of a spectrum flat over the third octaves, their loudness while they pass; a pixel hears
the streams blended from its corners. Against every class as a stream of its own, as the popup
takes them, the aircraft layer alone reads 0.3 phon louder. The
quiet sources may be omitted only when their summed bounds can change a layer's exact loud
energy by at most 0.1 dB in every period. Otherwise the painter uses the popup's bound-proportional
sampling, from 64 draws, until two standard errors lie within 0.05 dB of the layer's sound there
or, as Lden, under 15 dB, which no layer of the map shows; it batches the selected rays on the
graphics card and applies the sampling weights to their spectra.
A pixel inside a building shows the mean of the building's façades, as a click inside it answers.
Of the click's 5 m receivers 0.1 m in front of its walls, a party wall's left out, the map keeps
each contiguous exposed run along a wall in pairs up to 30 m (six receivers) and widens
monotonically to balanced groups of up to four receivers (up to 20 m) on longer walls, taking one
receiver at the middle of each group (the upper middle of an even group) for the group's full wall
length. Each is computed like a
pixel, without the building's
own reflection and without a home's own modelled plant among the exact sources or corner residuals
(or with every loud ground source directly when an interior home's excluded plant reaches outside
its block's 3 × 3 neighbourhood; the shared background hum still holds the faint quiet remainder
across the lattice). A receiver hears the flights through its own horizons: its wall hides the
sky behind it, which the block corners' flights, heard in the open, do not know. Summing every
aircraft box again at every receiver would take several times a square's painting. Instead the
boxes' energy is summed at lattice points around the receivers, on the cores, before any horizon:
the near boxes at the hum's lattice and the others at one four times as wide, weighed as the
corners' lattices weigh them, by direction (32
bearings by 14 elevations of the point each box's horizons are asked about, the energy before
lateral attenuation and after it) and by level (the passes' classes in steps of 12 dB, as a
place's loudest moments come from where the aircraft pass closest and its quiet ones from all
around). A receiver takes the blend of the lattice points around it and hears each direction
through its horizons' loss toward it, the lesser of the energy before lateral attenuation less
that loss and the energy with the attenuation, as screening and lateral attenuation do not add for
a box either. Of the corners' blended flights it then takes, level by level and period by period,
what that energy is of the same sums heard as the corners' flights were, through the horizons of
the points where the corners' lattices summed those boxes, never more than all of it: the share that comes past no obstacle keeps
its passes as they are, and the other passes stay as long and are lowered by what the obstacles
take, so a wall quietens the flights behind it without removing them. The runways' rolls in the
blend go as the boxes of their level. Where the corners' blend holds the flights under 25 dB Lden
it is taken as it is: the two to three decibels a wall takes of them move no total of 32 dB or
more by half a decibel.
The receivers' Lden energies by layer and their loudness in sone, by
layer and in total, are then averaged by the wall length each receiver stands for.
A building crossing a painting square's boundary computes its receivers with every loud ground
source directly and sums their flights directly from the aircraft boxes (on the card in
single-precision transfer math with double-precision geometry, or on the cores); only its
background hum and flight spectrum use the nearest pixel's fields. Both squares paint the complete
building, so its two halves agree to within a step of the map's scale (each square places the
receivers in its own frame and brings its own hum). Separate
buildings listed together in the source map each take their own mean.
At 300 buildings in each of nine squares (Prague's centre, the surroundings of Heathrow, a
Czech town, New York, Colombo and Bamako) the map lies within 1 phon of the click at 96.3 to
99.7 % of the buildings a square and within 1 dB at 98.9 to 100 %; the aircraft layer alone within
1 dB at 98.0 to 100 % of the buildings in Prague and beside Heathrow. Existing squares keep each
building's loudest façade until they are repainted.

A pixel's loudness is computed as the popup computes it, at a coarser grain: the levels over time
in steps of 2 dB and four groups of the day's hours, one of the
evening's and three of the night's, where the popup takes 0.5 dB and every hour. Both use the same
ten weather states, preserving how long favourable propagation lasts. Minor on-off sources whose
on-state stays under 12 % of the layer and whose combined standard deviation stays under 8 % of the
layer, and sparse traffic lines whose 1-in-1,000 peak stays under 5 % of the layer's held energy,
are folded into the layer's steady energy before grouping weather states. For each period the map
groups consecutive states in which every kept source group's mean energy varies by at most 1.5 dB
and gives each group its average energy over the run, keeping the run's full time and the group's
energy; the popup keeps the ten states' own means. New painting uses this rule; existing squares
keep their earlier weather calculation until repainted. Each
layer and the total are stored in steps of half a phon, 3.5 % of loudness; zoomed out, a pixel is
the mean loudness of the pixels under it.

</details>

## In the code

<details>
<summary>The painter's code: paint/ and paint-gpu/, the tiles it writes and its checks</summary>

[`paint/`](https://github.com/vondra/quietmap/tree/main/paint) is the method and [`paint-gpu/`](https://github.com/vondra/quietmap/tree/main/paint-gpu) (`qm-paint`) runs it by squares of zoom 12 in three stages:
the cores read the next square's tiles once, to the reach of its farthest pixel, give the card the
fine terrain of every land tile among them, and take its corners, hum and aircraft lattices. In one painter process, two squares with up to 600,000 candidate ground sources each can paint
their pixels together, and three can paint their pixels together if they have at most 600,000
candidates between them; preparation reads the next square on the host and waits for room on the
card before uploading its device scene and taking its corners, while a square over 600,000
candidates is admitted and painted alone before the next square is read. Two
writers publish the squares before. The exact pairs, the hum's sampled pairs, the aircraft boxes'
sums (at the block corners' lattices and at boundary façades) and each non-carried pixel's
loudness synthesis run on
the first CUDA card (`paint-gpu/kernels/`, the popup's
physics in single precision, with fast math except the loudness; a ray's crossing of a building's
edge wherever single precision cannot rule it out, and aircraft reach, horizon range, slant
geometry, sector bearing and pass-class boundary geometry, run in double; each function cites its
Rust) or
on the cores. The runway rolls, the flight spectra and the façade receivers' flights by direction
stay on the cores. A square's samples, then its pixels, then its
façades run in passes, eight at once, at most two launching their pairs on the card while the
others list and sound their pixels on the cores beside them; a pass gathers its next launch's pairs while the card evaluates the
one before. Each launch of source pairs or pixel sounds copies its own inputs and clears its
temporary working sums in a pooled queue on the card; aircraft uploads stay on the default stream.
The point-band sums that span a pass's launches are zeroed in the first launch's queue, added to
in each launch's queue and downloaded in the last launch's queue.
The cores assemble sounds directly into chunks of at most 8,192 pixels, preparing the next chunk
while the card computes the current chunk's loudness.
Each file's header says what it does; the sources a corner selects are
`paint/src/corner_sources.rs`, the blocks `blocks.rs`, what reaches a pixel of the sources left
out `transfers.rs`, the pixels' rays `traced.rs`, the interpolation `quiet.rs`,
`quiet_corners.rs`, `block_samples.rs`, `quiet_samples.rs`, `visible.rs` and `lattice_blend.rs`,
the hum
`paint/src/hum.rs` and `hum_samples.rs`, the aircraft boxes `paint/src/flights.rs` and
`flight_boxes.rs` (on the card `paint-gpu/src/aircraft.rs`), their streams of passes
`paint/src/flight_streams.rs`, the aircraft spectra `paint/src/flight_spectra.rs`, a
building's façades `paint/src/buildings.rs` and their flights `paint/src/flight_directions.rs`, a pixel's loudness `paint/src/sone.rs` at
`popup::percentiles::Resolution::MAP`, and the tiles `paint/src/hm3.rs` and `hm3_square.rs`: per layer and the total,
four tiles of zoom 13 of 512 × 512 cells of 80 + 20 log₂ of the loudness in sone, twice the loudness
level in phon from 1 sone up (80 at one sone, a doubling 20). Code 254 means below 1/16 sone,
and 255 means the cell has no assessment. Each tile is compressed when painted: PNG's Paeth predictor uses
the left, above and upper-left cells (zero outside the tile), and the cell minus that prediction,
modulo 256, enters one lossless Brotli stream with a 512 KiB window. The painter uses quality 10
for new tiles; existing streams at other quality settings decode in the same way.
The browser's HTTP stack decompresses, and `frontend/src/lib/hm3-decoder.ts` restores the
original byte for every cell. The run leaves out a square that holds no source and hears none; the
decoder reads a square without any level, and a tile absent from the archive, as silence.

The square format supports one atomic bundle containing these Nden streams and Lden
in decibels for each layer and the total. Lden comes from the same propagated energies, summed before taking
the logarithm, and is stored in half-decibel steps from 0 to 126.5 dB, capped above that range:
254 means below 0 dB, 255 not assessed. It is
compressed with the same predictor and lossless Brotli at quality 9. In open background blocks,
Lden uses the original hum and aircraft energy fields at each pixel, while Nden keeps its shared
corner blend. A sampled source patch must also agree with its exact probe in Lden, within the
limits above; otherwise its remaining pixels are calculated individually.
The bundle's directory points at compressed tile streams, identical tile grids encoded and stored
once. Container version 8 holds both quantities; already painted version-7 bundles contain only
Nden and remain complete. The Nden tile streams keep HM3 version 7; Lden streams use HMD version 1,
so decibels cannot be mistaken for loudness. Verification decodes both quantities, checks their
assessment masks and Lden totals, and refuses any cell of 120 phon or 120 dB and more. Two
writers compress and publish the bundles while the next squares are painted. In each painter
process, at most seven squares have cell buffers in memory at once: up to three with the painters,
two waiting and two with the writers. A writer reports a square complete once its bundle is safely
on disk
(`paint-gpu/src/square_writer.rs`). `qm-paint merge` copies
independent painters' bundles into one tree atomically, without decoding or replacing completed
squares. Identical completed copies are skipped on retry; conflicting squares stop the merge.
`paint/src/pyramid.rs` reads each compressed square once a quantity and carries the assessed-pixel counts and
the unrounded mean through the same means, the branches on all cores at once; it compresses each lower
tile once. A lower zoom's cell is the mean over its assessed pixels of what each quantity averages
over the day: the loudness in sone for Nden, the energy for Lden. Lden's pyramid covers only the
squares that hold it, and the map would read the others as silent, so the archives are published once
every painted square holds both; at zoom 2, where a cell spans four squares, it is the mean of those that hold Lden.
A region of 16 × 16 squares (a tile of zoom 8) is packed as soon as it is painted
(`qm-paint pack-region`, `paint/src/region.rs`): its tiles from zoom 12 to 8 and its exact means are
kept for each quantity (`12_34.region`, `12_34.lden.region`), and the pack reuses them while the
region's bundles are unchanged.
`pack.rs` copies these streams into one immutable PMTiles archive per layer and quantity (`road`,
`lden-road`), zooms down to 2,
ordered by zoom and Hilbert tile id. It copies a square's finest tiles into every layer's archive
while that square is open. Identical streams share an archive range; gzip compresses its
index. An archive is read by byte range, so a tile needs no scan or server decompression, and the
same files support object storage. The manifest appears only after every archive is complete; the
server sends the stored stream with `Content-Encoding: br`. The manifest URL belongs to the tile
format's version, so an open page with an earlier decoder keeps its last compatible immutable build
until the page is refreshed.

Loud is one rule for the painter, its reference and the hum: `popup::candidates::loud`, a bound reaching
`physics::bound::REACH_EDGE_LDEN_DB` (20 dB). `qm-paint-gpu check` measures the card against the
cores on random pairs, `check-loudness` on random pixels' loudness and `check-flights` on a square's
aircraft lattices; `etalon` paints the reference,
`compare` scores a map against it, and `popup` writes the popup's loudness at random pixels as a
sparse reference.

</details>
