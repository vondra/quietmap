"""Tests for US federal facility register converters (EPA ECHO, MSHA mines, EIA-860)."""

import io
import unittest

import us_facilities


class UsFacilitiesTest(unittest.TestCase):
    def test_echo_keeps_active_accurate_rows_and_drops_centroids_inactive_and_power_only(self):
        csv_text = (
            "REGISTRY_ID,FAC_NAME,FAC_LAT,FAC_LONG,FAC_ACTIVE_FLAG,FAC_NAICS_CODES,"
            "FAC_COLLECTION_METHOD,FAC_ACCURACY_METERS,"
            "AIR_FLAG,TRI_FLAG,GHG_FLAG,FAC_MAJOR_FLAG\n"
            "110055718709,LAWRENCE BERKELEY NATIONAL LABORATORY,37.877117,-122.249379,Y,"
            "445110 541713 541714 541715 999999,ADDRESS MATCHING-HOUSE NUMBER,30,Y,N,N,Y\n"
            "110000483245,PONCA CITY REFINERY,36.685,-97.087,Y,"
            "221112 324110 325180,INTERPOLATION-PHOTO,50,Y,Y,Y,Y\n"
            "110000610287,HAYDEN POWER STATION,40.491,-107.189,Y,"
            "221112 541330 424710,ADDRESS MATCHING-HOUSE NUMBER,30,Y,N,Y,Y\n"
            "110000777777,ZIP CENTROID PLANT,40.33452,-104.43005,Y,"
            "331110,Zip Code Centroid,12000,Y,N,N,Y\n"
            "110000888888,INACCURATE PLANT,40.1,-80.1,Y,"
            "331110,INTERPOLATION-MAP,2500,Y,N,N,Y\n"
            "110072123352,RESIDENCE,37.876529,-122.255842,Y,56299,"
            "ADDRESS MATCHING-HOUSE NUMBER,10,N,N,N,\n"
            "110099999999,INACTIVE PERMIT MILL,40.0,-80.0,,331110,"
            "ADDRESS MATCHING-HOUSE NUMBER,30,Y,N,N,Y\n"
        )
        feats = list(us_facilities.iter_echo_features(io.StringIO(csv_text)))
        self.assertEqual(len(feats), 2)
        self.assertEqual(feats[0]["properties"]["NAICS"], "445110 541713 541714 541715 999999")
        self.assertEqual(feats[0]["geometry"]["coordinates"], [-122.249379, 37.877117])
        self.assertEqual(feats[1]["properties"]["FAC_NAME"], "PONCA CITY REFINERY")
        self.assertEqual(feats[1]["properties"]["NAICS"], "324110 325180")

    def test_msha_drops_portable_and_whole_minute_placeholders_and_parses_short_dates(self):
        txt = (
            "MINE_ID|CURRENT_MINE_NAME|COAL_METAL_IND|CURRENT_MINE_STATUS|CURRENT_STATUS_DT|"
            "PRIMARY_SIC_CD|PORTABLE_OPERATION|LATITUDE|LONGITUDE\n"
            "0405189|Inland Rock Plant|M|Abandoned|3/2/2012|144200|N|34.146944|-117.543055\n"
            "0200024|Morenci|M|Active|12/03/1971|102100|N|33.063333|-109.335\n"
            "9999991|Portable Crusher|M|Active|01/01/2020|144200|Y|40.1234|-105.1234\n"
            "9999992|Placeholder Stub|C|Abandoned|01/01/1990|122100|N|37.0|-82.0\n"
            "1000001|Idled Pit|M|Temporarily Idled|05/01/2025|144200|N|40.1234|-105.2345\n"
        )
        feats = list(us_facilities.iter_msha_features(io.StringIO(txt)))
        self.assertEqual(len(feats), 3)
        self.assertEqual(feats[0]["properties"]["Status"], "retired")
        self.assertEqual(feats[0]["properties"]["Retired_date"], "2012-03-02")
        self.assertEqual(feats[1]["properties"]["Status"], "operating")
        self.assertEqual(feats[1]["properties"]["Retired_date"], "")
        self.assertEqual(feats[1]["geometry"]["coordinates"], [-109.335, 33.063333])
        self.assertEqual(feats[2]["properties"]["Status"], "idle")

    def test_eia860_keeps_utility_ipp_op_and_retired_and_drops_standby_commercial_and_landfill(self):
        plants = [
            {"Plant Code": "360", "Plant Name": "San Onofre", "Sector Name": "Electric Utility", "Latitude": "33.3688", "Longitude": "-117.5549"},
            {"Plant Code": "6099", "Plant Name": "Diablo Canyon", "Sector Name": "Electric Utility", "Latitude": "35.2115", "Longitude": "-120.8555"},
            {"Plant Code": "7001", "Plant Name": "Hospital Backup", "Sector Name": "Commercial Non-CHP", "Latitude": "37.8", "Longitude": "-122.2"},
            {"Plant Code": "7002", "Plant Name": "Paper Mill CHP", "Sector Name": "Industrial CHP", "Latitude": "37.9", "Longitude": "-122.1"},
        ]
        operable = [
            {"Plant Code": "6099", "Plant Name": "Diablo Canyon", "Sector Name": "Electric Utility", "Generator ID": "1", "Technology": "Nuclear", "Nameplate Capacity (MW)": "1159", "Status": "OP", "Operating Year": "1985"},
            {"Plant Code": "6099", "Plant Name": "Diablo Canyon", "Sector Name": "Electric Utility", "Generator ID": "D1", "Technology": "Petroleum Liquids", "Nameplate Capacity (MW)": "5", "Status": "SB", "Operating Year": "1985"},
            {"Plant Code": "6099", "Plant Name": "Diablo Canyon", "Sector Name": "Electric Utility", "Generator ID": "L1", "Technology": "Landfill Gas", "Nameplate Capacity (MW)": "2", "Status": "OP", "Operating Year": "2010"},
            {"Plant Code": "6099", "Plant Name": "Diablo Canyon", "Sector Name": "Electric Utility", "Generator ID": "B1", "Technology": "Batteries", "Nameplate Capacity (MW)": "50", "Status": "OP", "Operating Year": "2023"},
            {"Plant Code": "7001", "Plant Name": "Hospital Backup", "Sector Name": "Commercial Non-CHP", "Generator ID": "1", "Technology": "Petroleum Liquids", "Nameplate Capacity (MW)": "3", "Status": "OP", "Operating Year": "2010"},
        ]
        retired = [
            {"Plant Code": "360", "Plant Name": "San Onofre", "Sector Name": "Electric Utility", "Generator ID": "2", "Technology": "Nuclear", "Nameplate Capacity (MW)": "1127", "Status": "RE", "Operating Year": "1983", "Retirement Year": "2013"},
            {"Plant Code": "360", "Plant Name": "San Onofre", "Sector Name": "Electric Utility", "Generator ID": "4", "Technology": "Solar Photovoltaic", "Nameplate Capacity (MW)": "5", "Status": "CN", "Operating Year": "", "Retirement Year": ""},
            {"Plant Code": "7002", "Plant Name": "Paper Mill CHP", "Sector Name": "Industrial CHP", "Generator ID": "1", "Technology": "Wood/Wood Waste Biomass", "Nameplate Capacity (MW)": "20", "Status": "RE", "Operating Year": "1980", "Retirement Year": "2015"},
        ]
        feats = list(us_facilities.iter_eia860_features(plants, operable, retired))
        self.assertEqual(len(feats), 3)
        self.assertEqual(feats[0]["properties"]["Unit_ID"], "6099-1")
        self.assertEqual(feats[0]["properties"]["Status"], "operating")
        self.assertEqual(feats[0]["geometry"]["coordinates"], [-120.8555, 35.2115])
        self.assertEqual(feats[1]["properties"]["Unit_ID"], "6099-D1")
        self.assertEqual(feats[1]["properties"]["Status"], "out_of_service")
        self.assertEqual(feats[2]["properties"]["Unit_ID"], "360-2")
        self.assertEqual(feats[2]["properties"]["Status"], "retired")
        self.assertEqual(feats[2]["properties"]["Retirement_Year"], "2013")
        self.assertEqual(feats[2]["geometry"]["coordinates"], [-117.5549, 33.3688])


if __name__ == "__main__":
    unittest.main()
