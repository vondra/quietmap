#!/usr/bin/env bash
# The screens of one database for the obstacles (a manifest `barriers` input), one per line: `source height_m lat lon lat lon ...`
# (tab-separated; height 0 when the database gives none): a national topographic database's noise
# screens, or OpenStreetMap's free-standing walls. Needs curl, unzip and GDAL's ogr2ogr, for osm
# osmium-tool and Python 3; the downloads stay in OUT_DIR, and one already there is not fetched again.
#
#   barriers.sh bdot10k|bdtopo OUT_DIR
#   barriers.sh osm OUT_DIR PLANET.osm.pbf
#
# bdot10k: Poland's BDOT10k (GUGiK; "dostępna bezpłatnie i możliwa do dowolnego wykorzystania"):
# every county's package (about 17 GB), found by trying each TERYT code, and of it the lines of
# class OT_OIKM_L of kind "ekran akustyczny" (a screen's axis). OpenStreetMap maps 839 of their
# 1,160 km beside Poland's motorways (evidence 2026-10-08, Poland).
#
# bdtopo: France's BD TOPO (IGN, Licence Ouverte 2.0) from the Géoplateforme's WFS: the lines of
# `BDTOPO_V3:construction_lineaire` of nature "Mur anti-bruit" that are in service, a thousand a
# page. The class has no height attribute; a vertex's altitude is dropped (the wall's top to
# 1.5 m, absent on 508 of the 1,817 walls). OpenStreetMap maps 96 of their 530 km (2 December 2026).
#
# osm: the planet's garden, cemetery, field and city walls (`osm_walls.py`; ODbL), which the OSM
# classifier leaves out as it reads only noise barriers.
set -euo pipefail
database=$1 out=$2

# CSV rows whose first field is a line's WKT (longitude first), as one screen a part.
screens() {
    awk -F'\t' -v source="$1" '$1 ~ /LINESTRING/ {
        wkt = $1; gsub(/"|MULTILINESTRING|LINESTRING|\(\(|\)\)/, "", wkt); gsub(/^ *\(|\) *$/, "", wkt)
        n = split(wkt, parts, /\), ?\(/)
        for (k = 1; k <= n; k++) {
            m = split(parts[k], points, ","); line = source "\t0"
            for (i = 1; i <= m; i++) { split(points[i], xy, " "); line = line "\t" xy[2] "\t" xy[1] }
            if (m >= 2) print line
        }
    }'
}

bdot10k() {
    local base=https://opendata.geoportal.gov.pl/bdot10k/schemat2021/SHP province county code zip status
    for province in 02 04 06 08 10 12 14 16 18 20 22 24 26 28 30 32; do
        for county in $(seq -w 1 80); do
            code=$province$county zip=$out/bdot10k/${code}_SHP.zip
            if [ ! -s "$zip" ]; then
                # A code without a county answers 404; any other failure stops the fetch.
                status=$(curl -sS -L --retry 3 -o "$zip.part" -w '%{http_code}' "$base/$province/${code}_SHP.zip")
                case $status in
                    200) mv "$zip.part" "$zip" ;;
                    404) rm "$zip.part"; continue ;;
                    *) echo "$code: HTTP $status" >&2; exit 1 ;;
                esac
            fi
            rm -rf "$out/bdot10k/$code" && mkdir "$out/bdot10k/$code"
            # A county without the class has no screens.
            unzip -j -o -q "$zip" '*__OT_OIKM_L.*' -d "$out/bdot10k/$code" || continue
            ogr2ogr -f CSV /vsistdout/ "$out/bdot10k/$code"/*__OT_OIKM_L.shp -t_srs EPSG:4326 \
                -where "RODZAJ = 'ekran akustyczny'" -select RODZAJ -lco GEOMETRY=AS_WKT -lco SEPARATOR=TAB
        done
    done
}

bdtopo() {
    local base=https://data.geopf.fr/wfs/wfs first=0 page
    while :; do
        page=$out/bdtopo/page-$first.geojson
        if [ ! -s "$page" ]; then
            curl -sS -f --retry 3 -G -o "$page.part" "$base" \
                -d SERVICE=WFS -d VERSION=2.0.0 -d REQUEST=GetFeature -d OUTPUTFORMAT=application/json \
                -d TYPENAMES=BDTOPO_V3:construction_lineaire -d SORTBY=cleabs -d COUNT=1000 \
                -d "STARTINDEX=$first" --data-urlencode "CQL_FILTER=nature='Mur anti-bruit'"
            mv "$page.part" "$page"
        fi
        ogr2ogr -f CSV /vsistdout/ "$page" -dim XY -where "etat_de_l_objet = 'En service'" \
            -select nature -lco GEOMETRY=AS_WKT -lco SEPARATOR=TAB
        # The last page is the first that is not full.
        [ "$(grep -o '"cleabs"' "$page" | wc -l)" -eq 1000 ] || break
        first=$((first + 1000))
    done
}

osm() {
    osmium tags-filter "$planet" w/barrier=wall,city_wall -o "$out/osm/walls.osm.pbf" --overwrite
    osmium export "$out/osm/walls.osm.pbf" -f geojsonseq -u type_id -o "$out/osm/walls.geojsonseq" --overwrite
    python3 "$(dirname "$0")/osm_walls.py" "$out/osm/walls.geojsonseq"
}

case $database in
    bdot10k) minimum=5000 ;;
    bdtopo) minimum=1500 ;;
    osm) minimum=1000000 planet=$3 ;;
    *) echo "usage: barriers.sh bdot10k|bdtopo OUT_DIR, barriers.sh osm OUT_DIR PLANET" >&2; exit 2 ;;
esac
mkdir -p "$out/$database"
if [ "$database" = osm ]; then
    osm > "$out/barriers.txt.part"
else
    "$database" | screens "$database" > "$out/barriers.txt.part"
fi
test "$(wc -l < "$out/barriers.txt.part")" -gt "$minimum"
mv "$out/barriers.txt.part" "$out/barriers.txt"
