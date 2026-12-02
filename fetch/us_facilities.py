#!/usr/bin/env python3
"""Convert US federal facility registers (EPA ECHO, MSHA mines, EIA-860 generators) to GeoJSON."""

import argparse
import csv
import datetime as dt
import io
import json
import math
import os
from pathlib import Path
import urllib.request
import xml.etree.ElementTree as ET
import zipfile

URLS = {
    "echo": "https://echo.epa.gov/files/echodownloads/echo_exporter.zip",
    "msha": "https://arlweb.msha.gov/OpenGovernmentData/DataSets/Mines.zip",
    "eia860": "https://www.eia.gov/electricity/data/eia860/xls/eia8602025.zip",
}
OUTPUT_NAMES = {
    "echo": "us-epa-echo-facilities.geojson",
    "msha": "us-msha-mines.geojson",
    "eia860": "us-eia-860-generators.geojson",
}
ECHO_MAX_ACCURACY_M = 500.0
ECHO_BAD_METHOD_TOKENS = (
    "ZIP",
    "COUNTY",
    "STATE",
    "PLACE",
    "CENTROID",
    "CITY",
    "UNKNOWN",
)
EIA_UTILITY_SECTORS = frozenset(
    {
        "Electric Utility",
        "IPP Non-CHP",
        "IPP CHP",
    }
)
SKIP_EIA_TECH = frozenset(
    {
        "",
        "All Other",
        "Batteries",
        "Flywheels",
        "Landfill Gas",
        "Offshore Wind Turbine",
        "Onshore Wind Turbine",
    }
)
XLSX_NS = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
REL_NS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def parse_coords(lat_raw, lon_raw):
    """Return finite non-zero (lat, lon) or None."""
    try:
        lat = float((lat_raw or "").strip())
        lon = float((lon_raw or "").strip())
    except ValueError:
        return None
    if not (math.isfinite(lat) and math.isfinite(lon)):
        return None
    if lat == 0.0 or lon == 0.0 or abs(lat) > 90.0 or abs(lon) > 180.0:
        return None
    return lat, lon


def is_whole_minute_placeholder(lat, lon):
    """Return True when both coordinates sit on exact whole minutes (e.g. MSHA degree/minute stubs)."""
    return abs(lat * 60.0 - round(lat * 60.0)) < 1e-4 and abs(lon * 60.0 - round(lon * 60.0)) < 1e-4


def echo_location_accurate(method_raw, accuracy_raw):
    """Keep only site-geocoded ECHO rows (drop centroids, unknown methods, and > 500 m accuracy)."""
    method = (method_raw or "").strip().upper()
    if not method or any(tok in method for tok in ECHO_BAD_METHOD_TOKENS):
        return False
    try:
        accuracy = float((accuracy_raw or "").strip())
    except ValueError:
        return False
    return math.isfinite(accuracy) and 0.0 <= accuracy <= ECHO_MAX_ACCURACY_M


def parse_us_date(value):
    """Convert M/D/YYYY, MM/DD/YYYY or YYYY-MM-DD to YYYY-MM-DD, or empty string if invalid."""
    text = (value or "").strip()
    if not text:
        return ""
    try:
        if len(text) >= 10 and text[4] == "-" and text[7] == "-":
            return dt.date.fromisoformat(text[:10]).isoformat()
        if "/" in text:
            parts = text.split("/")
            if len(parts) == 3 and all(part.isdigit() for part in parts):
                return dt.date(int(parts[2]), int(parts[0]), int(parts[1])).isoformat()
    except ValueError:
        return ""
    return ""


def parse_year(value):
    """Return a plausible 4-digit year string (1850..2100) or empty string."""
    text = (value or "").strip()
    if text.endswith(".0"):
        text = text[:-2]
    if len(text) == 4 and text.isdigit() and 1850 <= int(text) <= 2100:
        return text
    return ""


def write_geojson(features, out_path):
    """Write a GeoJSON FeatureCollection atomically."""
    out_path = Path(out_path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = out_path.with_suffix(out_path.suffix + ".tmp")
    with open(tmp, "w", encoding="utf-8") as fh:
        fh.write('{"type":"FeatureCollection","features":[\n')
        for idx, feat in enumerate(features):
            if idx:
                fh.write(",\n")
            fh.write(json.dumps(feat, ensure_ascii=False, separators=(",", ":")))
        fh.write("\n]}\n")
    os.replace(tmp, out_path)


def filter_echo_naics(raw_naics):
    """Drop power-plant (2211) and mining (212) rows unless they also carry manufacturing (31-33)."""
    tokens = []
    for token in (raw_naics or "").replace(",", " ").replace(";", " ").split():
        digits = "".join(ch for ch in token if ch.isdigit())
        if len(digits) >= 2 and digits not in tokens:
            tokens.append(digits)
    has_power_or_mine = any(d.startswith(("2211", "212")) for d in tokens)
    has_manufacturing = any(d.startswith(("31", "32", "33")) for d in tokens)
    if has_power_or_mine and not has_manufacturing:
        return ""
    kept = [d for d in tokens if not d.startswith(("2211", "212"))]
    return " ".join(kept)


def iter_echo_features(csv_stream):
    """Yield active, site-geocoded GeoJSON features from EPA ECHO_EXPORTER.csv."""
    reader = csv.DictReader(csv_stream)
    for row in reader:
        # ECHO's FAC_ACTIVE_FLAG tracks federal permit records rather than physical site closure
        # (inactive permits routinely coexist with working plants), so keep only active rows.
        if (row.get("FAC_ACTIVE_FLAG") or "").strip() != "Y":
            continue
        if not (
            row.get("AIR_FLAG") == "Y"
            or row.get("TRI_FLAG") == "Y"
            or row.get("GHG_FLAG") == "Y"
            or row.get("FAC_MAJOR_FLAG") == "Y"
        ):
            continue
        if not echo_location_accurate(
            row.get("FAC_COLLECTION_METHOD"), row.get("FAC_ACCURACY_METERS")
        ):
            continue
        coords = parse_coords(row.get("FAC_LAT"), row.get("FAC_LONG"))
        if coords is None:
            continue
        naics = filter_echo_naics(row.get("FAC_NAICS_CODES"))
        if not naics:
            continue
        lat, lon = coords
        yield {
            "type": "Feature",
            "geometry": {"type": "Point", "coordinates": [round(lon, 6), round(lat, 6)]},
            "properties": {
                "REGISTRY_ID": (row.get("REGISTRY_ID") or "").strip(),
                "FAC_NAME": (row.get("FAC_NAME") or "").strip(),
                "NAICS": naics,
                "Status": "operating",
            },
        }


def iter_msha_features(txt_stream):
    """Yield stationary, accurately located GeoJSON features from pipe-delimited MSHA Mines.txt."""
    reader = csv.DictReader(txt_stream, delimiter="|")
    for row in reader:
        if (row.get("PORTABLE_OPERATION") or "").strip().upper() == "Y":
            continue
        coords = parse_coords(row.get("LATITUDE"), row.get("LONGITUDE"))
        if coords is None:
            continue
        lat, lon = coords
        if is_whole_minute_placeholder(lat, lon):
            continue
        raw_status = (row.get("CURRENT_MINE_STATUS") or "").strip()
        retired_date = ""
        if raw_status in ("Active", "Intermittent"):
            status = "operating"
        elif raw_status in ("Abandoned", "Abandoned and Sealed"):
            status = "retired"
            retired_date = parse_us_date(row.get("CURRENT_STATUS_DT"))
        else:
            status = "idle"
        yield {
            "type": "Feature",
            "geometry": {"type": "Point", "coordinates": [round(lon, 6), round(lat, 6)]},
            "properties": {
                "MINE_ID": (row.get("MINE_ID") or "").strip(),
                "CURRENT_MINE_NAME": (row.get("CURRENT_MINE_NAME") or "").strip(),
                "COAL_METAL_IND": (row.get("COAL_METAL_IND") or "").strip(),
                "PRIMARY_SIC_CD": (row.get("PRIMARY_SIC_CD") or "").strip(),
                "Status": status,
                "Retired_date": retired_date,
            },
        }


def iter_xlsx_rows(xlsx_bytes, sheet_name):
    """Stream rows of an XLSX worksheet using only the Python standard library."""
    with zipfile.ZipFile(io.BytesIO(xlsx_bytes)) as xz:
        strings = []
        if "xl/sharedStrings.xml" in xz.namelist():
            root = ET.fromstring(xz.read("xl/sharedStrings.xml"))
            for si in root.findall(f"{{{XLSX_NS}}}si"):
                strings.append("".join(t.text or "" for t in si.iter(f"{{{XLSX_NS}}}t")))
        wb = ET.fromstring(xz.read("xl/workbook.xml"))
        rels = ET.fromstring(xz.read("xl/_rels/workbook.xml.rels"))
        rel_map = {rel.attrib["Id"]: rel.attrib["Target"] for rel in rels}
        target = None
        for sheet in wb.findall(f".//{{{XLSX_NS}}}sheet"):
            if sheet.attrib.get("name") == sheet_name:
                raw_target = rel_map[sheet.attrib[f"{{{REL_NS}}}id"]].lstrip("/")
                target = raw_target if raw_target.startswith("xl/") else f"xl/{raw_target}"
                break
        if target is None:
            return
        headers = None
        with xz.open(target) as sf:
            for _, elem in ET.iterparse(sf, events=("end",)):
                if elem.tag != f"{{{XLSX_NS}}}row":
                    continue
                row = {}
                for cell in elem:
                    col = "".join(ch for ch in cell.attrib.get("r", "") if ch.isalpha())
                    v = cell.find(f"{{{XLSX_NS}}}v")
                    if v is not None and v.text is not None:
                        row[col] = strings[int(v.text)] if cell.attrib.get("t") == "s" else v.text
                elem.clear()
                if headers is None:
                    if "Plant Code" in row.values():
                        headers = row
                    continue
                yield {headers[k]: row.get(k, "") for k in headers}


def iter_eia860_features(plant_rows, operable_rows, retired_rows):
    """Yield utility and IPP GeoJSON features joining EIA-860 plants with operable/retired units."""
    plants = {}
    for row in plant_rows:
        code = (row.get("Plant Code") or "").strip()
        coords = parse_coords(row.get("Latitude"), row.get("Longitude"))
        if code and coords is not None:
            plants[code] = (
                coords,
                (row.get("Plant Name") or "").strip(),
                (row.get("Sector Name") or "").strip(),
            )
    for is_retired, rows in ((False, operable_rows), (True, retired_rows)):
        for row in rows:
            code = (row.get("Plant Code") or "").strip()
            plant = plants.get(code)
            if plant is None:
                continue
            (lat, lon), plant_name, plant_sector = plant
            sector = (row.get("Sector Name") or "").strip() or plant_sector
            if sector not in EIA_UTILITY_SECTORS:
                continue
            tech = (row.get("Technology") or "").strip()
            if tech in SKIP_EIA_TECH:
                continue
            raw_status = (row.get("Status") or "").strip().upper()
            if is_retired:
                if raw_status != "RE":
                    continue
                status = "retired"
            elif raw_status == "OP":
                status = "operating"
            else:
                # Standby (SB), out-of-service (OS/OA) backup diesels are not baseload power plants.
                status = "out_of_service"
            op_year = parse_year(row.get("Operating Year"))
            ret_year = parse_year(row.get("Retirement Year")) if is_retired else ""
            if op_year and ret_year and int(ret_year) < int(op_year):
                op_year = ""
            gen_id = (row.get("Generator ID") or "").strip()
            cap = (row.get("Nameplate Capacity (MW)") or "").strip()
            yield {
                "type": "Feature",
                "geometry": {"type": "Point", "coordinates": [round(lon, 6), round(lat, 6)]},
                "properties": {
                    "Unit_ID": f"{code}-{gen_id}" if gen_id else code,
                    "Plant_Name": (row.get("Plant Name") or "").strip() or plant_name,
                    "Technology": tech,
                    "Capacity_MW": cap,
                    "Status": status,
                    "Operating_Year": op_year,
                    "Retirement_Year": ret_year,
                },
            }


def convert_archive(source, zip_path, out_path):
    """Convert one downloaded zip archive into its normalized GeoJSON file."""
    with zipfile.ZipFile(zip_path) as zf:
        names = zf.namelist()
        if source == "echo":
            member = next(n for n in names if n.lower().endswith(".csv"))
            with zf.open(member) as raw:
                feats = iter_echo_features(io.TextIOWrapper(raw, encoding="utf-8", errors="replace"))
                write_geojson(feats, out_path)
        elif source == "msha":
            member = next(n for n in names if n.lower().endswith(".txt"))
            with zf.open(member) as raw:
                feats = iter_msha_features(io.TextIOWrapper(raw, encoding="latin-1"))
                write_geojson(feats, out_path)
        elif source == "eia860":
            plant_file = next(n for n in names if "2___Plant_" in n and n.endswith(".xlsx"))
            gen_file = next(n for n in names if "3_1_Generator_" in n and n.endswith(".xlsx"))
            plant_rows = iter_xlsx_rows(zf.read(plant_file), "Plant")
            gen_bytes = zf.read(gen_file)
            operable_rows = iter_xlsx_rows(gen_bytes, "Operable")
            retired_rows = iter_xlsx_rows(gen_bytes, "Retired and Canceled")
            write_geojson(iter_eia860_features(plant_rows, operable_rows, retired_rows), out_path)
        else:
            raise ValueError(f"unknown source {source}")


def download(url, dest):
    """Download an official public-domain archive if not already present."""
    dest = Path(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    req = urllib.request.Request(url, headers={"User-Agent": "quietmap-fetch/1 (+https://quietmap.org)"})
    tmp = dest.with_suffix(dest.suffix + ".part")
    with urllib.request.urlopen(req, timeout=300) as resp, open(tmp, "wb") as out:
        while chunk := resp.read(1 << 20):
            out.write(chunk)
    os.replace(tmp, dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", choices=("echo", "msha", "eia860", "all"), default="all")
    parser.add_argument("--raw-dir", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    sources = ("echo", "msha", "eia860") if args.source == "all" else (args.source,)
    for src in sources:
        zip_path = args.raw_dir / Path(URLS[src]).name
        if args.download and not zip_path.exists():
            download(URLS[src], zip_path)
        convert_archive(src, zip_path, args.out_dir / OUTPUT_NAMES[src])


if __name__ == "__main__":
    main()
