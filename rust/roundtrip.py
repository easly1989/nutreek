#!/usr/bin/env python3
"""A database goes from Go to Rust and back (P04b, check 5).

    python3 rust/roundtrip.py                       # Go is built from this tree
    python3 rust/roundtrip.py --go-image <image>

perf/gen makes the file with the Go migrations. Rust (crates/nutreek-store/examples/roundtrip.rs)
opens a copy as the new app will: it adds the first migration and reads every account. On the file as
Go left it, Rust then checks it, searches it and writes rows. The Go app opens that one: it must show
those rows, find the same products in the same order, and write a row, which Rust reads back. The Go
app also works out a shopping list on the copy with the migrations (DV-51). There, Rust signs in an
account of Go and registers one, which signs in to Go; no app takes the session of the other. An
authenticator app set up in one signs in to the other, and so do its recovery codes, a passkey and an
identity of a sign-in provider (rust/provider.py) that was linked there. A code
that one mails and the link it mails for a new password work in the other.
Exit status 1 on any difference.
"""

import argparse
import html
import json
import os
import re
import secrets
import shutil
import sqlite3
import subprocess
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

from authenticator import ORIGIN
from compare import (EXE, REPO, SECURITY, Server, Sink, Visitor, add_passkey, fail, generate, get, mailed_code,
                     mailed_link, new_password, next_code, recovery_codes, sign_in, the_day, turn_on, use_passkey,
                     with_provider)
from provider import Provider


def rust(mode, file):
    command = ["cargo", "run", "--quiet", "--locked", "-p", "nutreek-store", "--example", "roundtrip",
               "--", mode, str(file)]
    out = subprocess.run(command, cwd=REPO / "rust", check=True, stdout=subprocess.PIPE)
    return out.stdout.decode()


def expect(what, got, want):
    if got != want:
        fail(f"{what}: got {got!r}, want {want!r}")


def regenerate(go, adopted, email, password):
    """Go shows and works out a shopping list of the migrated file, and leaves the columns of Rust empty."""
    query = ("SELECT s.ingredient_id, s.total_quantity, s.base_quantity, s.typed_quantity FROM shopping_list_items s"
             " JOIN shopping_lists l ON l.id = s.shopping_list_id WHERE l.week_start LIKE ? ORDER BY 1")
    db = sqlite3.connect(adopted / "nutreek.db")
    [week] = db.execute("SELECT substr(max(week_start), 1, 10) FROM shopping_lists").fetchone()
    want = db.execute(query, (week + "%",)).fetchall()
    # As the new app leaves a corrected row.
    db.execute("UPDATE shopping_list_items SET base_quantity = total_quantity, typed_quantity = 20,"
               " total_quantity = total_quantity + 20")
    db.commit()
    db.close()
    server = go(adopted)
    try:
        browser = sign_in(server.base, email, password)
        url = f"{server.base}/shopping-list?week={week}"
        status, _, page = get(browser, url)
        expect("the list on the migrated file", status, 200)
        token = html.unescape(re.search(r'name="csrf_token" value="([^"]*)"', page.decode())[1])
        form = urllib.parse.urlencode({"csrf_token": token, "week": week}).encode()
        request = urllib.request.Request(server.base + "/shopping-list/generate", form, {"Origin": server.base})
        browser.open(request, timeout=30).close()
    finally:
        server.stop()
    db = sqlite3.connect(adopted / "nutreek.db")
    got = db.execute(query, (week + "%",)).fetchall()
    db.close()
    expect("rows of the list", bool(got), True)
    expect("the list Go works out", [(i, round(q, 6), *own) for i, q, *own in got],
           [(i, round(q, 6), *own) for i, q, *own in want])


def accounts(go, adopted, email, password, secret_key, sink, provider):
    """The accounts and the passwords are the same for both apps, the sessions are not (DV-10)."""
    subprocess.run(["cargo", "build", "--locked", "-p", "nutreek"], cwd=REPO / "rust", check=True)
    binary = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "rust/target")) / f"debug/nutreek{EXE}"
    ips = iter(range(1, 250))
    new = {"email": "rust@example.com", "display_name": "Rust", "password": "perché \"sì\" 🍝"}

    def visit(server, form, path, want):
        visitor = Visitor(server.base, f"198.51.101.{next(ips)}")  # each address has its limits
        status, location, _ = visitor.post(path, form)
        expect(f"{path} of {form['email']}", (status, location), (303, want))
        expect("a sign-in page for who is signed in", visitor.ask("/login")[0], 303)
        return visitor

    def with_app(server, name):
        """An account of the server that has an authenticator app."""
        form = {"email": f"{name}-app@example.com", "display_name": "App", "password": new["password"]}
        key, last, answer = turn_on(visit(server, form, "/register", "/onboarding"), form["password"])
        codes = recovery_codes(answer)
        expect(f"the recovery codes of {name}", len(codes), 10)
        return form, key, last, codes[0]

    def second_step(server, form, key, last, recovery):
        """Signs in with a code of the app, then with a recovery code; the recovery code works once."""
        for method, want in (("totp", (303, "/")), ("recovery", (303, "/")), ("recovery", (401, None))):
            visitor = Visitor(server.base, "198.51.100.2")
            expect("the password", visitor.post("/login", form)[:2], (303, "/login/2fa"))
            code = next_code(key, last)[0] if method == "totp" else recovery
            status, location, _ = visitor.post("/login/2fa", {"method": method, "code": code})
            expect(f"{method} code of {form['email']}", (status, location if status == 303 else None), want)

    def with_passkey(server, name):
        """The passkey of a new account of the server."""
        form = {"email": f"{name}-key@example.com", "display_name": "Key", "password": new["password"]}
        key, answer = add_passkey(visit(server, form, "/register", "/onboarding"), form["password"])
        expect(f"a passkey added in {name}", answer[0], 200)
        return key

    def passkey(server, key, what):
        """Signs in twice, the second time with what the first one wrote; then an old count is refused."""
        for _ in range(2):
            visitor = Visitor(server.base, "198.51.100.3")
            status, _, body = use_passkey(visitor, key)
            expect(what, (status, json.loads(body)), (200, {"redirect": "/"}))
            expect(f"{what}: signed in", visitor.ask("/login")[0], 303)
        key.count -= 1
        expect(f"{what}, an old count", use_passkey(Visitor(server.base, "198.51.100.3"), key)[0], 401)

    def with_identity(server, name):
        """Somebody at the provider, linked to a new account of the server."""
        form = {"email": f"{name}-sso@example.com", "display_name": "SSO", "password": new["password"]}
        visit(server, form, "/register", "/onboarding")
        person = {"sub": f"{name} person", "email": form["email"], "email_verified": True}
        identity(server, person, "/auth/oidc/link", form["password"])
        return person

    def identity(server, person, want="/", password=None):
        """Comes from the provider; `password` links it."""
        visitor = Visitor(server.base, f"198.51.101.{next(ips)}")
        expect(f"{person['sub']} from the provider", with_provider(visitor, provider, person)[:2], (303, want))
        if password:
            page = visitor.ask(want)[2]
            expect(f"{person['sub']} linked", visitor.post(want, new_password(page, password))[:2], (303, "/"))
        expect(f"{person['sub']} signed in", visitor.ask("/login")[0], 303)

    def with_mails(server, name):
        """Two accounts of the server: one has a code by mail to confirm, one a link for a new password."""
        code, link = ({"email": f"{name}-{what}@example.com", "display_name": "Mail", "password": new["password"]}
                      for what in ("code", "link"))
        visitor = visit(server, code, "/register", "/onboarding")
        expect("a code by mail", visitor.post(SECURITY + "/email/start", {})[:2], (303, SECURITY + "/email"))
        visit(server, link, "/register", "/onboarding")
        visitor = Visitor(server.base, f"198.51.101.{next(ips)}")
        expect("a link by mail", visitor.post("/forgot", {"email": link["email"]})[:2], (303, "/forgot/sent"))
        return code, mailed_code(server, code["email"]), link, mailed_link(server, link["email"])

    def use_mails(server, code, typed, link, path):
        """The other server takes both. Then the account of the code signs in with one of this server."""
        visitor = visit(server, code, "/login", "/")
        status, _, page = visitor.post(SECURITY + "/email/confirm", {"code": typed, "password": code["password"]})
        expect(f"the code of {code['email']}", (status, len(recovery_codes((0, 0, page)))), (200, 10))
        by_mail(server, code, 2)
        visitor = Visitor(server.base, "198.51.100.4")
        status, to, page = visitor.ask(path)
        expect(f"the link of {link['email']}", status in (200, 303), True)
        link["password"] = "another made-up one"
        if status == 303:
            path, page = to, visitor.ask(to)[2]
        answer = visitor.post(path, new_password(page, link["password"]))
        expect(f"the new password of {link['email']}", answer[:2], (303, "/login"))
        visit(server, link, "/login", "/")

    def by_mail(server, form, count):
        visitor = Visitor(server.base, "198.51.100.5")
        expect("the password", visitor.post("/login", form)[:2], (303, "/login/2fa?m=email"))
        typed = mailed_code(server, form["email"], count)
        expect("a code by mail", visitor.post("/login/2fa", {"method": "email", "code": typed})[:2], (303, "/"))

    server = go(adopted)
    try:
        mails_of_go = with_mails(server, "go")
        identity_of_go = with_identity(server, "go")
        key_of_go, unused_of_go = with_passkey(server, "go"), with_passkey(server, "go-unused")
        passkey(server, key_of_go, "a passkey of Go in Go")
        app_of_go = with_app(server, "go")
        of_go = visit(server, {"email": email, "password": password}, "/login", "/")
    finally:
        server.stop()
    server = Server("rust", binary, False, adopted, {
        "NUTREEK_ENV": "dev", "NUTREEK_SESSION_KEY": secrets.token_hex(32), "NUTREEK_SECRET_KEY": secret_key,
        "NUTREEK_BASE_URL": ORIGIN, **provider.settings}, sink)
    try:
        use_mails(server, *mails_of_go)
        mails_of_rust = with_mails(server, "rust")
        identity(server, identity_of_go)
        identity_of_rust = with_identity(server, "rust")
        of_go.base = server.base
        expect("a session of Go in Rust", of_go.ask("/login")[0], 200)
        visit(server, {"email": email, "password": password}, "/login", "/")
        of_rust = visit(server, new, "/register", "/onboarding")
        second_step(server, *app_of_go)
        app_of_rust = with_app(server, "rust")
        passkey(server, key_of_go, "a passkey of Go in Rust")
        passkey(server, unused_of_go, "a passkey of Go, never used, in Rust")
        key_of_rust, unused_of_rust = with_passkey(server, "rust"), with_passkey(server, "rust-unused")
        passkey(server, key_of_rust, "a passkey of Rust in Rust")
    finally:
        server.stop()
    server = go(adopted)
    try:
        use_mails(server, *mails_of_rust)
        identity(server, identity_of_rust)
        identity(server, identity_of_go)
        by_mail(server, mails_of_go[0], 3)
        visit(server, mails_of_go[2], "/login", "/")
        of_rust.base = server.base
        expect("a session of Rust in Go", of_rust.ask("/login")[0], 200)
        visit(server, new, "/login", "/")
        second_step(server, *app_of_rust)
        passkey(server, key_of_rust, "a passkey of Rust in Go")
        passkey(server, unused_of_rust, "a passkey of Rust, never used, in Go")
        passkey(server, key_of_go, "a passkey of Go in Go again")
    finally:
        server.stop()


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

        if image:
            adopted.chmod(0o777)
            (adopted / "nutreek.db").chmod(0o666)

        secret_key = secrets.token_hex(32)
        sink, provider = Sink(bool(image)), Provider(bool(image))

        def start(folder):
            return Server("go", image or binary, bool(image), folder, {
                "NUTREEK_ENV": "dev",
                "NUTREEK_SESSION_KEY": secrets.token_hex(32),
                "NUTREEK_SECRET_KEY": secret_key,
                "NUTREEK_BASE_URL": ORIGIN,
                **provider.settings,
                "NUTREEK_OFF_SYNC_ENABLED": "false",
                "NUTREEK_RECONCILE_ENABLED": "false",
                "NUTREEK_UPDATE_CHECK": "false",
                # A container sees the gateway: without this, all sign-ins count against one address.
                **({"NUTREEK_TRUSTED_PROXIES": "172.16.0.0/12,192.168.0.0/16"} if image else {}),
            }, sink)

        regenerate(start, adopted, email, password)
        accounts(start, adopted, email, password, secret_key, sink, provider)
        go = start(data)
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
              " in the same order; accounts sign in to both")


if __name__ == "__main__":
    main()
