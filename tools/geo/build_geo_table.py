#!/usr/bin/env python3
"""Build geo-country.csv from the DB-IP "IP to Country Lite" CSV.

Data: https://db-ip.com/db/download/ip-to-country-lite
Licence: CC BY 4.0. Anything that shows the result must credit DB-IP.com.

Usage: python build_geo_table.py dbip-country-lite-YYYY-MM.csv[.gz] geo-country.csv
Put the output beside the service executable.
"""
import csv
import gzip
import ipaddress
import sys

UNKNOWN = {"ZZ"}
MAX_RANGES = 1_000_000  # must match GeoTable


def rows(stream):
    for number, row in enumerate(csv.reader(stream), 1):
        if len(row) != 3:
            raise ValueError(f"line {number}: expected start,end,country")
        start, end = ipaddress.ip_address(row[0]), ipaddress.ip_address(row[1])
        code = row[2].strip().upper()
        if start.version != end.version or start > end:
            raise ValueError(f"line {number}: bad range")
        if len(code) != 2 or not code.isascii() or not code.isalpha():
            raise ValueError(f"line {number}: bad country code")
        if code not in UNKNOWN:
            yield start, end, code


def merge(ranges):
    """Joins touching ranges of one country and refuses overlaps."""
    out = []
    for start, end, code in sorted(ranges, key=lambda r: (r[0].version, int(r[0]))):
        if out and out[-1][0].version == start.version:
            previous_end = int(out[-1][1])
            if int(start) <= previous_end:
                raise ValueError("overlapping ranges in input")
            if int(start) == previous_end + 1 and out[-1][2] == code:
                out[-1][1] = end
                continue
        out.append([start, end, code])
    return out


def main(source, target):
    opener = gzip.open if source.endswith(".gz") else open
    with opener(source, "rt", encoding="utf-8", newline="") as stream:
        table = merge(rows(stream))
    if len(table) > MAX_RANGES:
        raise ValueError(f"{len(table)} ranges exceed the limit of {MAX_RANGES}")
    with open(target, "w", encoding="ascii", newline="\n") as out:
        out.write("# IP Geolocation by DB-IP (https://db-ip.com), CC BY 4.0\n")
        out.write("# Ranges merged; unknown (ZZ) ranges removed.\n")
        for start, end, code in table:
            out.write(f"{start},{end},{code}\n")
    print(f"wrote {len(table)} ranges to {target}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
