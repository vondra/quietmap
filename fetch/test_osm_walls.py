"""Which OpenStreetMap walls screen and how high: the mapped height, else the length-weighted median."""
import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock

import osm_walls


def way(tags, *points, identifier=None):
    identifier = identifier or f'w{abs(hash(points)) % 10**9}'
    return json.dumps({'type': 'Feature', 'id': identifier, 'properties': tags,
                       'geometry': {'type': 'LineString', 'coordinates': [list(p) for p in points]}}) + '\n'


def area(tags, ring, identifier):
    return json.dumps({'type': 'Feature', 'id': identifier, 'properties': tags,
                       'geometry': {'type': 'MultiPolygon', 'coordinates': [[[list(p) for p in ring]]]}}) + '\n'


def ring(lon):
    return ((lon, 50.0), (lon + 0.0001, 50.0), (lon + 0.0001, 50.0001), (lon, 50.0))


class OsmWallsTest(unittest.TestCase):
    def test_free_walls_take_their_height_or_the_length_median(self):
        north = 0.0009  # about 100 m of latitude
        lines = [
            way({'barrier': 'wall', 'height': '5 m'}, (14.0, 50.0), (14.0, 50.0 + north / 10)),  # 10 m
            way({'barrier': 'wall', 'height': '2.5'}, (14.1, 50.0), (14.1, 50.0 + north)),  # 100 m
            way({'barrier': 'city_wall', 'height': '6 ft'}, (14.2, 50.0), (14.2, 50.0 + north)),
            way({'barrier': 'city_wall', 'height': '8'}, (14.25, 50.0), (14.25, 50.0 + north)),
            way({'barrier': 'wall'}, (14.3, 50.0), (14.3, 50.0 + north)),
            way({'barrier': 'wall', 'wall': 'retaining_wall', 'height': '3'}, (14.4, 50.0), (14.4, 50.1)),
            way({'barrier': 'wall', 'wall': 'noise_barrier'}, (14.5, 50.0), (14.5, 50.1)),
            way({'barrier': 'wall', 'man_made': 'noise_barrier'}, (14.6, 50.0), (14.6, 50.1)),
            way({'barrier': 'fence', 'height': '2'}, (14.7, 50.0), (14.7, 50.1)),
            # A wall that is no screen in the open air today is left out before the medians.
            *(way({'barrier': 'wall', 'height': '9', **tags}, (16 + k / 100, 50.0), (16 + k / 100, 50.0 + north))
              for k, tags in enumerate([{'wall': 'no'}, {'indoor': 'yes'}, {'location': 'underground'},
                                        {'tunnel': 'yes'}, {'building': 'yes'}, {'proposed': 'yes'},
                                        {'demolished': 'yes'}, {'min_height': '4'}, {'height': '0'},
                                        {'height': '0.04 m'}])),
            # A closed wall exported as a line and as an area counts once; one exported as an
            # area only counts by its ring.
            way({'barrier': 'wall', 'height': '3'}, *ring(14.8), identifier='w7'),
            area({'barrier': 'wall', 'height': '3'}, ring(14.8), 'a14'),
            area({'barrier': 'wall', 'height': '4', 'area': 'yes'}, ring(14.9), 'a18'),
            area({'barrier': 'wall', 'landuse': 'cemetery'}, ring(15.0), 'a19'),
            # Two dry-stone walls map 1 m: with two a kind enough, the third stands 1 m too.
            way({'barrier': 'wall', 'wall': 'dry_stone', 'height': '1'}, (15.1, 50.0), (15.1, 50.0 + north)),
            way({'barrier': 'wall', 'wall': 'dry_stone', 'height': '1'}, (15.2, 50.0), (15.2, 50.0 + north)),
            way({'barrier': 'wall', 'wall': 'dry_stone'}, (15.3, 50.0), (15.3, 50.0 + north)),
        ]
        with tempfile.TemporaryDirectory() as root:
            path = os.path.join(root, 'walls.geojsonseq')
            with open(path, 'w') as f:
                f.writelines(lines)
            out, err = io.StringIO(), io.StringIO()
            with mock.patch('sys.argv', ['osm_walls.py', path]), mock.patch.object(osm_walls, 'MAPPED_KIND', 2), \
                    redirect_stdout(out), redirect_stderr(err):
                osm_walls.main()
        rows = [line.split('\t') for line in out.getvalue().splitlines()]
        # Of the walls saying nothing of their kind the 100 m one of 2.5 m outweighs the 10 m one of 5 m
        # and the rings of 3 and 4 m (by count 3 m): such a wall stands 2.5 m; a city wall takes the
        # city walls'.
        self.assertEqual([(r[0], r[1], r[3]) for r in rows],
                         [('osm', '5', '14.0000000'), ('osm', '2.5', '14.1000000'),
                          ('osm', '8', '14.2000000'), ('osm', '8', '14.2500000'),
                          ('osm', '2.5', '14.3000000'), ('osm', '3', '14.8000000'),
                          ('osm', '1', '15.1000000'), ('osm', '1', '15.2000000'),
                          ('osm', '1', '15.3000000'), ('osm', '4', '14.9000000')])
        self.assertEqual(rows[0][2:4], ['50.0000000', '14.0000000'])
        self.assertIn('10 walls, 7 mapping a height; the others city_wall 8 m, wall 1 m, '
                      'wall|(none) 2.5 m, wall|dry_stone 1 m', err.getvalue())

    def test_a_height_parses_as_the_build_reads_it(self):
        self.assertEqual(osm_walls.mapped_height_m('4 m'), 4.0)
        self.assertEqual(osm_walls.mapped_height_m('4.5'), 4.5)
        self.assertIsNone(osm_walls.mapped_height_m('2000mm'))
        self.assertIsNone(osm_walls.mapped_height_m('6 ft'))
        self.assertIsNone(osm_walls.mapped_height_m('tall'))

    def test_a_wall_across_the_antimeridian_is_as_long_as_it_is(self):
        self.assertAlmostEqual(osm_walls.length_m([[179.9999, 0.0], [-179.9999, 0.0]]), 22.2, delta=0.1)


if __name__ == '__main__':
    unittest.main()
