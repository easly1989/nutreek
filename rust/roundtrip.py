#!/usr/bin/env python3
"""A database goes from Go to Rust and back (P04b, check 5).

    python3 rust/roundtrip.py                       # Go is built from this tree
    python3 rust/roundtrip.py --go-image <image>

perf/gen makes the file with the Go migrations. Rust (crates/nutreek-store/examples/roundtrip.rs)
opens a copy as the new app will: it adds the first migration and reads every account. On the file as
Go left it, Rust then checks it, searches it and writes rows. The Go app opens that one: it must show
those rows, find the same products in the same order, and write a row, which Rust reads back. Exit
status 1 on any difference.
"""

import argparse
import html
import json
import re
import secrets
import shutil
import sqlite3
import subprocess
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

from compare import EXE, REPO, Server, fail, generate, get, sign_in, the_day


def rust(mode, file):
    command = ["cargo", "run", "--quiet", "--locked", "-p", "nutreek-store", "--example", "roundtrip",
               "--", mode, str(file)]
    out = subprocess.run(command, cwd=REPO / "rust", check=True, stdout=subprocess.PIPE)
    return out.stdout.decode()


def expect(what, got, want):
    if got != want:
        fail(f"{what}: got {got!r}, want {want!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--go-image")
    image = parser.parse_args().go_image
    with tempfile.TemporaryDirectory(prefix="nutreek-roundtrip-", ignore_cleanup_errors=True) as tmp:
        tmp = Path(tmp)
        binary = tmp / f"nutreek-go{EXE}"
        if not image:
            subprocess.run(["go", "build", "-o", str(binary), "./cmd/nutreek"], cwd=REPO, check=True)
        source, data = tmp / "source.db", tmp / "data"
        [(_, email, password)] = generate(source, the_day())
        data.mkdir()
        file = data / "nutreek.db"
        shutil.copy(source, file)
        if image:  # the container does not run as this user
            data.chmod(0o777)
            file.chmod(0o666)

        adopted = tmp / "adopted"
        adopted.mkdir()
        shutil.copy(source, adopted / "nutreek.db")
        rust("adopt", adopted / "nutreek.db")

        found = [line.split("\t") for line in rust("write", file).splitlines()]
        expect("the product of Rust", dict(found)["crepe suzette"], "2999999999994")
        expect("the apostrophe", dict(found)["d'oliva dolce"], "2999999999987")
        expect("searches without a product", [q for q, barcodes in found if not barcodes], ["nothing at all"])
        db = sqlite3.connect(source)
        imported = {b for b, in db.execute("SELECT off_barcode FROM ingredients WHERE off_barcode IS NOT NULL")}
        db.close()

        go = Server("go", image or binary, bool(image), data, {
            "NUTREEK_ENV": "dev",
            "NUTREEK_SESSION_KEY": secrets.token_hex(32),
            "NUTREEK_OFF_SYNC_ENABLED": "false",
            "NUTREEK_RECONCILE_ENABLED": "false",
            "NUTREEK_UPDATE_CHECK": "false",
        })
        try:
            browser = sign_in(go.base, email, password)
            products = 0
            for query, barcodes in found:
                url = f"{go.base}/ingredients/search?{urllib.parse.urlencode({'q': query, 'off': 1})}"
                status, _, page = get(browser, url)
                got = re.findall(r'name="barcode" value="(\d+)"', page.decode())
                # The page leaves out what the user already imported.
                expect(f"search {query!r}", (status, got), (200, [b for b in barcodes.split() if b not in imported]))
                products += len(got)

            export = json.loads(get(browser, go.base + "/settings/export")[2])
            [weight] = [w for w in export["weight_logs"] if w["MeasuredAt"].startswith("2020-01-06")]
            expect("weight", (weight["WeightKg"], weight["Note"]), (0.1 + 71.2, 'perché "sì" 🍝'))
            expect("water", export["water_logs"]["2020-01-06"], 333)
            expect("recipe", [r["Servings"] for r in export["recipes"] if r["Name"] == "Dal lato Rust"], [3])

            page = get(browser, go.base + "/")[2].decode()
            token = html.unescape(re.search(r'name="csrf_token" value="([^"]*)"', page)[1])
            form = {"csrf_token": token, "date": "2020-01-06", "amount_ml": 123}
            request = urllib.request.Request(go.base + "/water", urllib.parse.urlencode(form).encode(),
                                             {"Origin": go.base})
            browser.open(request, timeout=30).close()
        finally:
            go.stop()
        rust("verify", file)
        print(f"roundtrip: Go reads what Rust wrote and the reverse; {len(found)} searches, {products} products"
              " in the same order")


if __name__ == "__main__":
    main()
