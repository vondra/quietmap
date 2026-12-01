"""Check road-count recipes against documented survey provenance for every map year."""
import json
import unittest
from pathlib import Path
from urllib.parse import urlsplit


def harmonised_collection(url):
    origin = urlsplit(url)
    path = origin.path.casefold().strip('/').removesuffix('.git')
    if origin.hostname in {'github.com', 'raw.githubusercontent.com'}:
        return path.split('/')[:2] == ['xavb64', 'traffic-volume-data-eu-cities']
    if origin.hostname in {'doi.org', 'dx.doi.org'}:
        return path in {'10.5281/zenodo.15796948', '10.1038/s41597-025-05698-y'}
    return origin.hostname == 'zenodo.org' and path.split('/')[:2] in (
        ['records', '15796948'], ['record', '15796948'])


class RoadCountSources(unittest.TestCase):
    def test_british_dft_counts_keep_their_original_road_identity(self):
        years = Path(__file__).resolve().parents[1] / 'years'
        checked = []
        for manifest_path in sorted(years.glob('[0-9][0-9][0-9][0-9].json')):
            manifest = json.loads(manifest_path.read_text())
            inputs = {item['id']: item for item in manifest['inputs']}
            conversions = [item for item in inputs.values() if item['kind'] == 'road-conversion']
            if not conversions:
                continue
            checked.append(manifest_path.stem)
            recipe = json.loads((years / 'tables' / manifest_path.stem / 'road-conversion.json').read_text())
            selected = {obj.get('source', obj)['input_id'] for obj in recipe['objects']}
            selected.update(name for conversion in conversions for name in conversion['depends_on'] if name in inputs)
            cited = {name for row in recipe.get('sampling', []) if harmonised_collection(row['citation']) for name in row['inputs']}
            for name in sorted(selected):
                source = inputs[name]
                if source['region'].partition(':')[0] == 'GB':
                    # The collection's UK notebook takes its counts from DfT and changes the road assignment.
                    with self.subTest(year=manifest_path.stem, source=source['id']):
                        self.assertFalse(name in cited or harmonised_collection(source['url']) or
                                         'eu harmonized traffic volumes' in source['publisher'].casefold(),
                                         'Read this survey from the original DfT count points.')
        self.assertTrue(checked, 'No annual road recipes were checked.')


if __name__ == '__main__':
    unittest.main()
