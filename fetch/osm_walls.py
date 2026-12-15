"""OpenStreetMap's free-standing walls as screens for the obstacles (`barriers.sh osm`), one line each
in the barriers format: `osm height_m lat lon lat lon ...` (tab-separated). A wall is a way tagged
barrier=wall or city_wall that stands in the open air today, but one whose wall=* screens otherwise
or not at all: a noise barrier is the OSM classifier's own, a retaining wall a step in the ground, a
jersey barrier a road's divider, `no` none. Its height is its mapped one (a number of metres with at
most one `m`, as the build reads it; at most 828 m), else the median mapped height of its kind
weighed by wall length (half the length of the kind's walls mapping a height stands lower): its
barrier=* and wall=* where at least MAPPED_KIND walls of that wall=* map a height, else its
barrier=* alone. By count the median falls where many short low walls are mapped, by length the
planet of September 2026 reads 2.0 m for a wall saying nothing of its kind, 1.0 m for a dry-stone
wall and 4.0 m for a city wall (evidence 2026-12-15, walls). Reads osmium's GeoJSON sequence twice:
each way once, as its line or, a closed way osmium takes for an area only (id `a`, twice the
way's), as its outer ring.

    osmium export walls.osm.pbf -f geojsonseq -u type_id -o walls.geojsonseq
    python3 osm_walls.py walls.geojsonseq > barriers.txt
"""
import json
import math
import re
import sys
from collections import defaultdict

NOT_SCREENS = {'noise_barrier', 'retaining_wall', 'jersey_barrier', 'no'}
# A way with any of these tags but `no` stands indoors, is a building's outline (the classifier reads
# the building) or is not built yet or gone; with this location=* it stands out of the open air.
NOT_OUTDOORS_NOW = ('indoor', 'building', 'proposed', 'planned', 'demolished', 'destroyed')
NOT_IN_THE_OPEN = {'underground', 'indoor', 'underwater'}
# The least height the obstacles store, a decimetre (`tiles/src/obstacles.rs`): a wall mapped lower
# is no screen, as a noise barrier mapped 0 m is none.
LOWEST_SCREEN_M = 0.1
# The map's receiver height (`popup/src/answer.rs`): a wall whose foot stands as high screens no path.
RECEIVER_M = 4.0
# The walls of a wall=* kind that must map a height for the kind to have its own: the height model's
# least count of mapped walls (`build/src/structures/height_calibration.rs`).
MAPPED_KIND = 100
NUMBER = re.compile(r'[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?')
EARTH_M = 6_371_008.8


def parsed_metres(value):
    """A `height` as the build parses it (`osm/spill/site_tags.rs`): a number with at most one `m`."""
    value = (value or '').rstrip()
    if value.endswith('m'):
        value = value[:-1].rstrip()
    return float(value) if NUMBER.fullmatch(value) else None


def mapped_height_m(value):
    """A wall's mapped height within the build's bound of 828 m."""
    height = parsed_metres(value)
    return height if height is not None and height <= 828.0 else None


def is_wall(tags):
    height, foot = parsed_metres(tags.get('height')), parsed_metres(tags.get('min_height'))
    return tags.get('barrier') in ('wall', 'city_wall') and tags.get('wall') not in NOT_SCREENS \
        and tags.get('man_made') != 'noise_barrier' and tags.get('location') not in NOT_IN_THE_OPEN \
        and tags.get('tunnel') != 'yes' and all(tags.get(key, 'no') == 'no' for key in NOT_OUTDOORS_NOW) \
        and (height is None or height >= LOWEST_SCREEN_M) and (foot is None or foot < RECEIVER_M)


def length_m(points):
    total = 0.0
    for (lon1, lat1), (lon2, lat2) in zip(points, points[1:]):
        east = math.remainder(lon2 - lon1, 360) * math.cos(math.radians((lat1 + lat2) / 2))
        total += math.hypot(east, lat2 - lat1) * math.pi / 180 * EARTH_M
    return total


def walls(path):
    lines, areas = set(), {}
    with open(path) as features:
        for line in features:
            feature = json.loads(line.lstrip('\x1e'))
            identifier, geometry, tags = feature['id'], feature['geometry'], feature['properties']
            if not is_wall(tags):
                continue
            if identifier.startswith('w') and geometry['type'] == 'LineString':
                points = geometry['coordinates']
                if points[0] == points[-1]:  # only a closed way can come again as an area
                    lines.add(int(identifier[1:]))
                yield tags, points
            elif identifier.startswith('a') and int(identifier[1:]) % 2 == 0:
                polygons = [geometry['coordinates']] if geometry['type'] == 'Polygon' else geometry['coordinates']
                areas[int(identifier[1:]) // 2] = (tags, polygons[0][0])
    yield from (area for way, area in areas.items() if way not in lines)


def length_median_m(heights_and_lengths):
    ordered = sorted(heights_and_lengths)
    half = sum(length for _, length in ordered) / 2
    run = 0.0
    for height, length in ordered:
        run += length
        if run >= half:
            return height
    raise ValueError('no wall maps a height')


def kind(tags):
    return tags['barrier'], tags.get('wall', '')


def main():
    path = sys.argv[1]
    mapped = defaultdict(list)
    for tags, points in walls(path):
        if (height := mapped_height_m(tags.get('height'))) is not None:
            mapped[kind(tags)].append((height, length_m(points)))
    unmapped_m = {}
    for barrier in ('wall', 'city_wall'):
        unmapped_m[barrier, None] = length_median_m(
            [pair for (b, _), pairs in mapped.items() if b == barrier for pair in pairs])
    unmapped_m.update({key: length_median_m(pairs) for key, pairs in mapped.items() if len(pairs) >= MAPPED_KIND})
    count = 0
    for tags, points in walls(path):
        height = mapped_height_m(tags.get('height')) or unmapped_m.get(kind(tags)) \
            or unmapped_m[tags['barrier'], None]
        sys.stdout.write(f'osm\t{height:g}' + ''.join(f'\t{lat:.7f}\t{lon:.7f}' for lon, lat in points) + '\n')
        count += 1
    print(f'osm_walls: {count} walls, {sum(map(len, mapped.values()))} mapping a height; the others '
          + ', '.join(f'{b}{"" if w is None else "|" + (w or "(none)")} {height:g} m'
                      for (b, w), height in sorted(unmapped_m.items(), key=lambda kv: (kv[0][0], kv[0][1] or ''))),
          file=sys.stderr)


if __name__ == '__main__':
    main()
