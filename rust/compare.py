#!/usr/bin/env python3
"""Compares pages of the Rust app with the Go app's: Today of the walking skeleton (P04a), those
before the sign-in and the settings of the account (P10), the You page and the other settings (P11).

    python3 rust/compare.py                                       # builds both from this tree
    python3 rust/compare.py --go-image <image> --rust-image <image>
    python3 rust/compare.py --shard 2                             # one of the parts CI runs side by side

Both apps read their own copy of a synthetic database made by perf/gen. Every day of the last
13 weeks is requested from both, and the two pages must be the same: every element, attribute,
script and text, so every number too. Then a second time with an Italian and an English user and
with what perf/gen does not write (macro targets, no targets, reminders, variations, skipped rows,
names with HTML in them, a week across two years).

Then both apps run as they are, without the skeleton: home, sign-in and registration in both languages
and in several themes, with and without a mail server, a provider and passkeys, and each form with
everything that can be wrong in it: page, status and address must be the same. So must the settings of
the account, with the change of its password, its tokens for the API and its end, the second step of the
sign-in with its settings, the passkeys, made by rust/authenticator.py, the link for a new password and the
sign-in with a provider, rust/provider.py, which both apps ask. So must the You page, the index of Settings, its
sections, their switches and the meal times, and the food of the meals: what is added, searched for, changed,
moved, replaced and removed; and the shopping list, with the state of its rows and what is added to it by hand; and the library of ingredients
and the recipes; and the profile, the weigh-ins and the setup of an account; and the templates, what fills a week
and its files; and the statistics and the people of the household; and the nutrition plan. Go asks an OpenFoodFacts that is here.
Each app has a mail server here that keeps what it gets: the mails must be the same too. /healthz and
/static must answer the same, and the file the Rust app read must not change. Exit status 1 on any
difference.

Response headers are not compared, except Content-Type; for /static not even that one when Go runs
on Windows, which takes the type of .js from the registry.

Only the standard library. Needs Go and cargo; Docker for the images. Everything it writes is in a temporary
directory outside the repository; passwords and keys are random and never printed.
"""

import argparse
import base64
import datetime as dt
import email
import email.policy
import hashlib
import hmac
import html.parser
import http.client
import http.cookiejar
import http.cookies
import http.server
import itertools
import json
import os
import re
import secrets
import shutil
import socket
import socketserver
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from authenticator import ORIGIN, Key
from provider import Provider

REPO = Path(__file__).resolve().parent.parent
STATIC = REPO / "internal/web/static"
EXE = ".exe" if os.name == "nt" else ""
WEEKS = 13
CROSS_YEAR = "2025-12-29"  # the Monday of a week across two years

VARIED = f"""
INSERT OR IGNORE INTO weekly_plans (user_id, week_start) SELECT id, '{CROSS_YEAR}' FROM users;
INSERT INTO meals (weekly_plan_id, day_of_week, name, start_time)
    SELECT id, 0, 'Cross-year', '12:00' FROM weekly_plans WHERE week_start = '{CROSS_YEAR}';
INSERT INTO meal_items (meal_id, ingredient_id, quantity)
    SELECT id, (SELECT min(id) FROM ingredients), 150 FROM meals WHERE name = 'Cross-year';
UPDATE users SET target_kcal = 1500, target_protein = 120.5, target_carbs = 90, target_fat = 60,
    workouts_in_goal = 1, keep_awake = 1, water_target_ml = 1750,
    display_name = 'è <b>"Lù" & ''co''</b> + {{{{.Name}}}}' WHERE locale = 'it';
UPDATE users SET target_kcal = NULL, water_target_ml = 0, display_name = 'ßam' WHERE locale = 'en';
UPDATE recipes SET name = name || ' <i>&"''`' WHERE id % 3 = 0;
UPDATE meals SET start_time = NULL, end_time = NULL WHERE id % 5 = 0;
INSERT INTO meals (weekly_plan_id, day_of_week, name, sort_order, start_time, is_reminder, note)
    SELECT id, 1, 'Vitamina <D>', 9, '08:00', 1, 'a & b' FROM weekly_plans;
INSERT INTO meals (weekly_plan_id, day_of_week, name, sort_order, is_reminder)
    SELECT id, 2, 'Pill', 9, 1 FROM weekly_plans;
DELETE FROM meals WHERE day_of_week = 3 AND weekly_plan_id % 2 = 0;
INSERT INTO meals (weekly_plan_id, day_of_week, name, is_reminder)
    SELECT id, 3, 'Only a reminder', 1 FROM weekly_plans WHERE id % 4 = 0;
INSERT INTO meal_cheat_items (meal_id, recipe_id, quantity, sort_order)
    SELECT m.id, (SELECT min(id) FROM recipes WHERE user_id = p.user_id), 1.5, 9
    FROM meals m JOIN weekly_plans p ON p.id = m.weekly_plan_id WHERE m.id % 11 = 0 AND NOT m.is_reminder;
UPDATE meal_items SET owner_skip = 1 WHERE id % 7 = 0;
UPDATE meal_items SET quantity = quantity + 0.125 WHERE id % 4 = 0;
INSERT INTO meal_item_customizations (meal_item_id, ingredient_id, quantity, sort_order)
    SELECT m.id, i.id, 12.5 * (1 + i.id % 5), -i.id FROM meal_items m
    JOIN recipe_ingredients r ON r.recipe_id = m.recipe_id JOIN ingredients i ON i.id = r.ingredient_id
    WHERE m.id % 3 = 0 GROUP BY m.id, i.id;
INSERT INTO workout_activities (id, name, kcal_per_hour, user_id)
    SELECT 9000 + id, 'Own <sport>', 333, id FROM users;
INSERT INTO workout_logs (user_id, activity_id, logged_at, duration_minutes, kcal_burned, at_time)
    SELECT p.user_id, 9000 + p.user_id, date(substr(p.week_start, 1, 10), '+1 day'), 35, 194.3,
    CASE WHEN p.id % 2 THEN '18:05' END FROM weekly_plans p;
INSERT INTO workout_logs (user_id, activity_id, logged_at, duration_minutes, kcal_burned, at_time)
    SELECT p.user_id, (SELECT min(id) FROM workout_activities WHERE code IS NOT NULL),
    date(substr(p.week_start, 1, 10), '+1 day'), 50, 301.7, '07:10' FROM weekly_plans p;
"""

SHOPPING = """
-- An account of its own, with the password of the first.
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9100, 'shop@example.com', password_hash, 'Io <&>' FROM users WHERE id = {0};
INSERT INTO household_people (id, user_id, name, target_kcal, sort_order) VALUES
    (9100, 9100, 'Ada <b>"&''', 1500, 0), (9101, 9100, 'èva', 2500, 1);
INSERT INTO ingredients (id, source, name, brand, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100,
    created_by, unit_weight_g) VALUES
    (9101, 'local', 'Riso <b>&"''', 'Risaia & co', 'g', 350, 7, 78, 1, 9100, NULL),
    (9102, 'local', 'èrbe', '', 'g', 20, 1, 2, 0, 9100, NULL),
    (9103, 'local', 'Uova fresche', NULL, 'g', 143, 12.6, 0.7, 9.5, 9100, 60),
    (9104, 'local', 'Uova fresche (6)', NULL, 'g', 143, 12.6, 0.7, 9.5, 9100, NULL),
    (9105, 'local', 'Latte', 'Latteria', 'ml', 47, 3.3, 5, 1.6, 9100, NULL),
    (9106, 'local', 'Pane', NULL, 'g', 270, 9, 49.5, 3.2, 9100, NULL);
INSERT INTO recipes (id, user_id, name, servings, is_public) VALUES (9100, 9100, 'Frittata', 2, 0);
INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES
    (9100, 9103, 2, 0, 'pz'), (9100, 9105, 100, 1, 'ml');
INSERT INTO ingredient_categories (id, user_id, name, sort_order) VALUES (9101, 9100, 'Frigo', 1), (9102, 9100, 'Dispensa <&>', 0);
INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id) VALUES
    (9100, 9101, 9102), (9100, 9103, 9101), (9100, 9105, 9101);
INSERT INTO store_plugins (id, user_id, name, base_url, token_sealed) VALUES
    (9100, 9100, 'Bottega <&>', 'http://127.0.0.1:9', ''), (9101, 9100, 'Mercato', 'http://127.0.0.1:9', '');
INSERT INTO ingredient_store_products (user_id, ingredient_id, plugin_id, product_id, product_name, size_qty, size_unit,
    price_cents, currency, available) VALUES
    (9100, 9101, 9100, 'a', 'Riso', 62.5, 'g', 199, 'EUR', 1), (9100, 9105, 9101, 'b', 'Latte', 1000, 'ml', 1234567, 'EUR', 0),
    (9100, 9103, 9100, 'c', 'Uova', 6, 'pz', 210, 'EUR', 1), (9100, 9106, 9100, 'd', 'Pane', 500, 'g', 300, 'USD', 1),
    (9100, 9104, 9100, 'e', 'Uova', 0, '', NULL, 'EUR', 1);
-- Lists of the past: what the copy sheet and the suggestions are made of.
INSERT INTO shopping_lists (id, user_id, week_start, week_count) VALUES
    (9100, 9100, '2001-01-01', 1), (9101, 9100, '2001-01-08', 2), (9102, 9100, '2001-01-29', 1);
INSERT INTO shopping_user_items (id, shopping_list_id, description, quantity_text, quantity, unit, checked, ignored) VALUES
    (9100, 9100, 'Carta <i>&"', '', NULL, NULL, 0, 0), (9101, 9100, 'Sapone', '3 pz', 3, 'pz', 1, 0),
    (9102, 9101, 'sapone', '2.5 pz', 2.5, 'pz', 0, 0), (9103, 9101, 'Basilico', 'un mazzo', NULL, NULL, 0, 0),
    (9104, 9101, 'Spugne', '1500 g', 1500, 'g', 0, 1), (9105, 9102, 'Sapone', '4 pz', 4, 'pz', 0, 0),
    (9106, 9102, 'Basilico', 'un mazzo', NULL, NULL, 1, 0), (9107, 9102, 'riso <B>&"''', '7.5 g', 7.5, 'g', 0, 0),
    (9108, 9102, 'Candele', '2 pz', NULL, NULL, 0, 0), (9109, 9102, 'Olio', '900 ml', 900, 'ml', 0, 0);
"""

# What the varied pages must contain (regular expressions), or the comparison would prove less than it says.
SEEN = {
    "a reminder": "border-dashed border-border\" data-id",
    "a cheat": "/cheat/clear",
    "a cheat with a recipe": r"<li (?:(?!<li ).)*/recipes/(?:(?!<li ).)*/meal-cheat-items/",
    "a variation": r'text-\[12px\] text-accent"',
    "a skipped row": 'class="hh-q">—<',
    "macro bars": 'rounded-full bg-prot"',
    "a goal exceeded": r"var\(--danger\)",
    "no goals": 'href="/profile"',
    "two workouts on a day": r"/allenamento/\d+/edit.*/allenamento/\d+/edit",
    "a day with only reminders": r'^(?!.*<article class="border-t ).*<article class="[^"]*border-dashed',
    "a week across two years": r"<title>[^<]*2025[^<]*2026",
    "an empty day": "px-4 py-6 text-center text-muted",
}

VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "wbr"}


def fail(message):
    raise SystemExit(f"compare: {message}")


class Page(html.parser.HTMLParser):
    """The page as a list of tags and texts; runs of white space count as one space.

    With `tokens` it counts whether a form has its CSRF token. The walking skeleton has none: nobody
    signs in there."""

    def __init__(self, text, images, tokens=True):
        super().__init__(convert_charrefs=True)
        self.images = images
        self.csrf = tokens
        self.tokens = []
        self.feed(text)
        self.close()

    def attribute(self, name, value):
        value = " ".join((value or "").split())
        # Two images are built from two trees: the fingerprint of /static may differ.
        if self.images and name in ("src", "href"):
            value = re.sub(r"\?v=[0-9a-f]{12}$", "?v=", value)
        if name == "data-csrf" or (self.images and name == "data-build"):
            value = ""
        return name, value

    def handle_starttag(self, tag, attrs):
        attrs = dict(self.attribute(*a) for a in attrs)
        if attrs.get("name") == "csrf_token":
            attrs["value"] = "token" if self.csrf and attrs.get("value") else ""
        self.tokens.append(f"<{tag} {sorted(attrs.items())}>")

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in VOID:
            self.handle_endtag(tag)

    def handle_endtag(self, tag):
        self.tokens.append(f"</{tag}>")

    def handle_data(self, data):
        text = re.sub(r"\s+", " ", data)
        if self.tokens and self.tokens[-1].startswith("'"):
            text = re.sub(r"\s+", " ", self.tokens.pop()[1:] + text)
        self.tokens.append("'" + text)


def get(opener, url):
    """Status, content type and body; an error status is an answer too."""
    try:
        with opener.open(url, timeout=30) as r:
            return r.status, r.headers.get("Content-Type"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("Content-Type"), e.read()


class Sink:
    """A mail server that keeps what it gets: (sender, recipient, mail), the first one first."""

    def __init__(self, images):
        self.mails = mails = []

        class Talk(socketserver.StreamRequestHandler):
            timeout = 60

            def handle(self):
                say = lambda line: self.wfile.write(line + b"\r\n")
                say(b"220 sink")
                sender = to = None
                for line in self.rfile:
                    word, _, rest = line.decode().strip().partition(" ")
                    word = word.upper()
                    if word == "MAIL":
                        sender = re.search("<(.*)>", rest)[1]
                    elif word == "RCPT":
                        to = re.search("<(.*)>", rest)[1]
                    elif word == "DATA":
                        say(b"354 go on")
                        lines = iter(self.rfile.readline, b".\r\n")
                        mail = b"".join(x.removeprefix(b".") for x in lines)
                        mails.append((sender, to, email.message_from_bytes(mail, policy=email.policy.default)))
                    elif word == "QUIT":
                        return say(b"221 bye")
                    say(b"250 ok")

        class Listen(socketserver.ThreadingTCPServer):
            daemon_threads = True

        # A container gets here through the address of its host.
        self.server = Listen(("0.0.0.0" if images else "127.0.0.1", 0), Talk)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.settings = {
            "NUTREEK_SMTP_TLS": "none",
            "NUTREEK_SMTP_PORT": str(self.server.server_address[1]), "NUTREEK_SMTP_FROM": "Càsa <a@example.com>"}

    def last(self, to, count=1):
        """The text of the last mail to an address that must have got `count` of them. Some come after the answer."""
        for _ in range(100):
            mine = [mail for _, address, mail in list(self.mails) if address == to]
            if len(mine) >= count:
                break
            time.sleep(0.1)
        if len(mine) != count:
            fail(f"{len(mine)} mails to {to}, not {count}")
        return mine[-1].get_body(("plain",)).get_content()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


SINKS = {}  # by the address of the app that sends


def mailed_link(v, to, count=1):
    return re.search(r"/reset/[\w-]{43}(?=\s)", SINKS[v.base].last(to, count))[0]


def mailed_code(v, to, count=1):
    return re.search(r"\b\d{6}\b", SINKS[v.base].last(to, count))[0]


def new_password(page, password):
    """What the form for a new password sends, and that which links an identity. Those of the app in Rust also
    name their link (DV-71, DV-118)."""
    link = re.search(rb'name="link" value="([0-9a-f]{64})"', page)
    return {"password": password, **({"link": link[1].decode()} if link else {})}


def compare_mails(go, rust):
    """What a person reads, and who it is from and to; then the number of differences."""
    def read(mail):
        sender, to, mail = mail
        if not (mail["Date"] and re.fullmatch(r"<[0-9a-f]{24}@example\.com>", mail["Message-ID"])):
            fail(f"a mail without its date or id: {mail.items()}")
        known = lambda text: re.sub(r"\b\d{6}\b", "code", re.sub(r"/reset/[\w-]{43}", "/reset/token", text))
        text, page = (part for part in mail.iter_parts())
        kinds = [(p.get_content_type(), p.get_content_charset(), p["Content-Transfer-Encoding"]) for p in (text, page)]
        heads = [mail[name] for name in ("From", "To", "Subject", "Auto-Submitted", "MIME-Version")]
        return [to, sender, *heads, mail.get_content_type(), kinds, known(text.get_content()),
                Page(known(page.get_content()), False).tokens]

    for _ in range(50):  # the last ones may still be on their way
        if len(go.mails) == len(rust.mails):
            break
        time.sleep(0.1)
    # In the order of each address: those of two people may cross.
    a, b = (sorted(map(read, sink.mails), key=lambda mail: mail[0]) for sink in (go, rust))
    bad = abs(len(a) - len(b))
    if bad:
        print(f"DIFFERENT number of mails: Go {[x[0] for x in a]}, Rust {[x[0] for x in b]}")
    for x, y in zip(a, b):
        if x != y:
            print(f"DIFFERENT mail:\n  Go   {x}\n  Rust {y}")
            bad += 1
    if not a:
        fail("no mails: nothing was compared")
    print(f"{len(a)} mails compared")
    return bad


class Server:
    """One of the two apps, as a process or as a container, on a loopback port. It mails to `sink`."""

    def __init__(self, name, target, image, data, env, sink=None):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        self.base = f"http://127.0.0.1:{port}"
        self.container = None
        if sink:
            SINKS[self.base] = sink
            env = {**env, **sink.settings, "NUTREEK_SMTP_HOST": "host.docker.internal" if image else "127.0.0.1"}
        self.log = open(data.parent / f"{name}-{port}.log", "w+b")
        if image:
            self.container = f"nutreek-compare-{name}-{port}"
            command = ["docker", "run", "--rm", "--name", self.container]
            if name == "go":  # the oracle is amd64, whatever this machine is
                command += ["--platform", "linux/amd64"]
            command += ["-p", f"127.0.0.1:{port}:8080", "-v", f"{data}:/data",
                        "--add-host", "host.docker.internal:host-gateway"]
            command += [x for key in env for x in ("-e", key)] + [target]
            env = {**os.environ, **env}
        else:
            command = [str(target)]
            env = {**os.environ, "TZ": "UTC", **env, "NUTREEK_ADDR": f"127.0.0.1:{port}"}
            env["NUTREEK_DB_PATH"] = str(data / "nutreek.db")
            if os.name == "nt":  # Go reads the zone of Windows, not TZ
                del env["TZ"]
        self.process = subprocess.Popen(command, env=env, cwd=data, stdout=self.log, stderr=self.log)
        for _ in range(240):
            try:
                urllib.request.urlopen(self.base + "/healthz", timeout=2).close()
                return
            except OSError:
                if self.process.poll() is not None:
                    break
                time.sleep(0.25)
        self.stop()
        self.log.seek(0)
        fail(f"{name} did not start:\n{self.log.read().decode(errors='replace')}")

    def memory(self):
        if self.container:
            command = ["docker", "stats", "--no-stream", "--format", "{{.MemUsage}}", self.container]
            return subprocess.check_output(command, text=True).strip()
        status = Path(f"/proc/{self.process.pid}/status")
        return re.search(r"VmRSS:\s*(.*)", status.read_text())[1] if status.exists() else "not measured"

    def stop(self):
        if self.container:
            subprocess.run(["docker", "stop", self.container], capture_output=True)
        else:
            self.process.terminate()
        self.process.wait(30)


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


class OneWrite(http.client.HTTPConnection):
    """Head and body in one write. Go answers some requests without reading their body and then closes,
    which resets the connection when the body is still on its way."""

    def _send_output(self, message_body=None, encode_chunked=False):
        head = b"\r\n".join([*self._buffer, b"", b""])
        del self._buffer[:]
        self.send(head + (message_body or b""))


class OneWriteHandler(urllib.request.HTTPHandler):
    def http_open(self, request):
        return self.do_open(OneWrite, request)


class Visitor:
    """A browser at an address of its own, which the limits of tries go by. Redirects are answers."""

    def __init__(self, base, ip, cookies=()):
        self.base, self.ip, self.cookies = base, ip, dict(cookies)
        self.trigger = None  # the HX-Trigger of the last answer
        self.disposition = None  # and its Content-Disposition
        self.opener = urllib.request.build_opener(NoRedirect, OneWriteHandler)

    def ask(self, path, form=None, body=None, **headers):
        """Status, then content type or the address of a redirect (which has no body, DV-45), then the body."""
        headers = {"X-Forwarded-For": self.ip, "Origin": self.base, **headers,
                   "Cookie": "; ".join(f"{k}={v}" for k, v in self.cookies.items())}
        data = body if form is None else urllib.parse.urlencode(form).encode()
        request = urllib.request.Request(self.base + path, data, headers)
        try:
            r = self.opener.open(request, timeout=30)
        except urllib.error.HTTPError as e:
            r = e
        with r:
            for line in r.headers.get_all("Set-Cookie") or []:
                for name, morsel in http.cookies.SimpleCookie(line).items():
                    self.cookies[name] = morsel.value
            self.trigger = r.headers.get("HX-Trigger")
            self.disposition = r.headers.get("Content-Disposition")
            location = r.headers.get("Location") or r.headers.get("HX-Redirect")
            return r.status, location or r.headers.get("Content-Type"), b"" if location else r.read()

    def post(self, path, form, **headers):
        """With the token of a form of this browser."""
        return self.ask(path, {"csrf_token": self.token(), **form}, **headers)

    def json(self, path, body):
        """The same as passkey.js does it. `body` is text when it is not JSON."""
        body = body if isinstance(body, str) else json.dumps(body)
        return self.ask(path, body=body.encode(), **{"Content-Type": "application/json", "X-CSRF-Token": self.token()})

    def token(self):
        page = Visitor(self.base, self.ip, {k: v for k, v in self.cookies.items() if k == "csrf_token"})
        text = page.ask("/login")[2].decode()
        self.cookies["csrf_token"] = page.cookies["csrf_token"]
        return html.unescape(re.search(r'name="csrf_token" value="([^"]*)"', text)[1])


APP_KEY = r"\b[A-Z2-7]{4}(?: [A-Z2-7]{4}){7}\b"
RECOVERY_CODE = r"<li>([a-z2-9]{5}-[a-z2-9]{5})</li>"
SECURITY = "/settings/security"


def app_code(key, step):
    """What an authenticator app shows in a time step (RFC 6238)."""
    key = base64.b32decode(key.replace(" ", ""))
    sum = hmac.new(key, step.to_bytes(8, "big"), hashlib.sha1).digest()
    at = sum[19] & 15
    return f"{(int.from_bytes(sum[at:at + 4], 'big') & 0x7fffffff) % 1_000_000:06}"


def next_code(key, last):
    """A right code after that of the step `last`, with its step: each works once."""
    step = max(last + 1, int(time.time()) // 30)
    return app_code(key, step), step


def scan(v):
    """The key that the page shows to who cannot scan."""
    return re.search(APP_KEY, v.ask(SECURITY + "/totp")[2].decode())[0]


def turn_on(v, password):
    """Sets up an authenticator app: its key, the step of the code used, and the answer."""
    key, step = scan(v), int(time.time()) // 30
    return key, step, v.post(SECURITY + "/totp/confirm", {"code": app_code(key, step), "password": password})


def recovery_codes(answer):
    return re.findall(RECOVERY_CODE, answer[2].decode())


def sign_in(base, email, password):
    """Signs in to the Go app as oracle/smoke/smoke.sh does."""
    jar = http.cookiejar.CookieJar()
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
    page = get(opener, base + "/login")[2].decode()
    token = html.unescape(re.search(r'name="csrf_token" value="([^"]*)"', page)[1])
    form = urllib.parse.urlencode({"csrf_token": token, "email": email, "password": password})
    request = urllib.request.Request(base + "/login", form.encode(), {"Origin": base})
    with opener.open(request, timeout=30) as r:
        if r.url != base + "/":
            fail(f"the sign-in of {email} ended on {r.url}")
    get(opener, base + "/")  # this one may carry a message shown once
    return opener


# The button that opens the categories, beside that of a new ingredient, and their dialog (DV-203).
CATEGORIES_BUTTON = re.compile(
    r'<div class="flex flex-wrap items-center gap-2">\s*<button type="button" class="btn-secondary" data-sheet="ing-categories">'
    r'[^<]*</button>\s*(<a href="/ingredients/new" class="btn-primary">(?:(?!</a>).)*</a>)\s*</div>', re.S)
CATEGORIES_DIALOG = re.compile(r'<dialog id="ing-categories" data-modal class="dialog-panel".*?</dialog>', re.S)
CATEGORIES_ROW = re.compile(r'\[overflow-wrap:anywhere\]">([^<]*)</span>\s*<form method="post" action="/ingredients/categories/(\d+)/delete"')


def without_categories(go, rust):
    """The text of the Rust app without what Go has not on the list of ingredients (DV-203). The list must have the
    button and the dialog, and the dialog the categories that Go offers as a filter, in its order; else the page
    differs."""
    pages = [text.split("</html>") for text in (go, rust)]
    if len(pages[0]) != len(pages[1]):
        return rust
    for i, (old, new) in enumerate(zip(*pages)):
        if 'data-search-url="/ingredients/search"' not in old:  # the search box of the list alone
            continue
        menu = re.search(r'<select name="category".*?</select>', old, re.S)
        offered = re.findall(r'<option value="(\d+)"[^>]*>([^<]*)</option>', menu[0]) if menu else []
        dialogs = CATEGORIES_DIALOG.findall(new)
        unwrapped, buttons = CATEGORIES_BUTTON.subn(r"\1", new)
        held = [(id, html.unescape(name)) for d in dialogs for name, id in CATEGORIES_ROW.findall(d)]
        right = (buttons, len(dialogs)) == (1, 1) and held == [(id, html.unescape(name)) for id, name in offered]
        pages[1][i] = CATEGORIES_DIALOG.sub("", unwrapped) if right else "not the categories of Go " + new
    return "</html>".join(pages[1])


def differences(path, go, rust, images, tokens=True):
    """Compares one page; prints the first tokens that differ."""
    if go[:2] != rust[:2]:
        print(f"DIFFERENT {path}: Go {go[:2]}, Rust {rust[:2]} {rust[2][:200]!r}")
        return 1
    if go[1] and go[1].startswith("application/json"):
        a, b = (ceremony(x[2]) for x in (go, rust))
        if a != b:
            print(f"DIFFERENT {path}:\n  Go   {a}\n  Rust {b}")
        return int(a != b)
    # What is new and random; that both pages show it is compared. The QR code has the key of the app.
    def known(text):
        # The Go of CI is the image of the oracle, which links the tour's stylesheet after the app's (DV-135).
        app, tour = (rf'<link rel="stylesheet" href="/static/css/{name}\.css[^"]*">' for name in ("tailwind", "shepherd"))
        # Within one head: a text may be of several pages, and the next one's tour is not this one's.
        text = re.sub(rf"({app})((?:(?!</head>).)*?)({tour})", r"\3\n\1\2", text, flags=re.S)
        # Roles and a name of the shopping list that say what is not so (DV-162).
        text = text.replace('role="menuitemcheckbox" aria-checked', 'role="switch" aria-checked')
        text = text.replace('class="suggest-list" role="listbox"', 'class="suggest-list"')
        text = text.replace('role="option" class="suggest-item"', 'class="suggest-item"')
        text = re.sub(r'(/user-items/\d+/delete[^>]*>\s*<input[^>]*>\s*<button [^>]*?) aria-label="[^"]*"', r"\1", text)
        # The message that refuses a copy of a recipe is said aloud (DV-189).
        text = text.replace('text-warn-fg px-3 py-2" role="alert">', 'text-warn-fg px-3 py-2">')
        # What is under a row is over the layers of its swipe (DV-169).
        text = text.replace('class="relative flex flex-wrap items-center gap-2 px-4 py-2.5 bg-warn-bg', 'class="flex flex-wrap items-center gap-2 px-4 py-2.5 bg-warn-bg')
        text = text.replace('<details data-similar class="relative ', '<details data-similar class="')
        # On a phone the menus of the week and of a template are not past the edge (DV-213).
        text = re.sub(r'<div class="relative max-sm:w-full (flex flex-wrap items-center gap-2">\s*<div id="week-nav")', r'<div class="\1', text)
        text = re.sub(r'<div class="sm:(relative">\s*<button [^>]*data-popover="(?:week-menu|template-actions)")', r'<div class="\1', text)
        text = text.replace('<div class="relative max-sm:w-full flex items-center', '<div class="flex items-center')
        text = text.replace('hidden absolute left-0 sm:left-auto sm:right-0 top-full mt-1 w-52', 'hidden absolute right-0 top-full mt-1 w-52')
        # The meals of a template have buttons to move them, and the words that say where to (DV-214).
        text = re.sub(r'\s*<button type="button" data-move="(?:up|down)" data-slot-move [^>]*>.*?</button>', "", text, flags=re.S)
        text = re.sub(r'\s*<p class="sr-only" aria-live="polite" data-move-status></p>', "", text)
        text = text.replace('<span class="grow min-w-0" data-name>', '<span class="grow">')
        text = text.replace('[data-day-chips]{display:none}[data-slot-move]{display:none}', '[data-day-chips]{display:none}')
        # The goal of a person of the household can be any number, not only tens (DV-218). Both pages may be of
        # Go here: `a_goal_is_shown_as_it_is` of the app in Rust sees that its own has no tens.
        text = text.replace('min="500" max="6000" step="10"', 'min="500" max="6000" step="any"')
        # A meal of the template that the plan does not have yet is named, Go has just made it (DV-219).
        text = re.sub(r'data-new-variation="(?:\d+|new:([^"]*))"( data-meal="([^"]*)")',
                      lambda m: m[0] if m[1] not in (None, m[3]) else 'data-new-variation="meal"' + m[2], text)
        # The field of the name of a main variation is empty, and not "<nil>" (DV-226).
        text = re.sub(r'(<input name="name" maxlength="200" value=")&lt;nil&gt;(" placeholder=)', r"\1\2", text)
        text = re.sub(r"nutreek_[0-9a-f]{64}", "nutreek_new", text)
        text = re.sub(APP_KEY, "app key", text)
        # The link, in the forms of the page and of the language. DV-71: the app in Rust shows it at /reset.
        text = re.sub(r'<input type="hidden" name="link" value="[0-9a-f]{64}">', "", text)  # DV-71, DV-118
        text = re.sub(r' (action|value)="/reset/[\w-]{43}"', r' \1="/reset"', text)
        text = re.sub(r' d="(M\d+ \d+h1v1h-1z){200,}"', ' d="modules"', text)
        return re.sub(RECOVERY_CODE, "<li>code</li>", text)
    old, new = (known(x[2].decode()) for x in (go, rust))
    a, b = (Page(text, images, tokens).tokens for text in (old, without_categories(old, new)))
    if a == b:
        return 0
    i = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
    print(f"DIFFERENT {path}, token {i}:\n  Go   {a[max(0, i - 2):i + 3]}\n  Rust {b[max(0, i - 2):i + 3]}")
    return 1


def ceremony(body):
    """The JSON of the passkeys, without what is random: only its length counts."""
    answer = json.loads(re.sub(rb'"[\w-]{43}"', b'"32 random bytes"', body))
    if "publicKey" in answer:
        answer["publicKey"].setdefault("attestation", "none")  # what a browser takes when it is not there
    return answer


# confirm.js has changed since the Go of CI, the image of the oracle, was frozen (DV-179): there Go serves that of
# 781613f, of which this is the SHA-256, and that of this tree when it is built from it.
FROZEN_CONFIRM = "7410ae858b85db5715f23512be4ed6047ef142dafe8a039c47db671932e21151"
# The same for reorder.js, which moves the meals of a template too (DV-214).
FROZEN = {"js/confirm.js": FROZEN_CONFIRM, "js/reorder.js": "afb88702f102186aee8554a3d803a5fa73d86245541ee53514a680ae4c3dd7dc"}


# Without an activity level the app counts 1.2 and not 1.4 (DV-56), in the script of the profile too. The Go of CI is the
# image of the oracle, with the script as it was: these three places of it may differ, and nothing else.
PROFILE_JS = ((b"if (!sel) return 1.4;", b"if (!sel) return 1.2;"), (b"factors[sel.value] || 1.4;", b"factors[sel.value] || 1.2;"),
              (b"(calcBMR * 1.4)", b"(calcBMR * 1.2)"))


def with_one_factor(script):
    """The script of the oracle as this tree has it; one that has it already stays."""
    for old, new in PROFILE_JS:
        if script.count(old) + script.count(new) != 1:
            fail(f"js/profile.js of Go does not have {old!r} once")
        script = script.replace(old, new)
    return script


def compare_static(go, rust, plain, images):
    bad = count = 0
    for file in sorted(f for f in STATIC.rglob("*") if f.is_file()):
        path = file.relative_to(STATIC).as_posix()
        if images and path == "css/tailwind.css":
            # Generated by each image's build, from its own tree: only check that Rust has one.
            status, kind, body = get(plain, f"{rust.base}/static/{path}")
            if status != 200 or not kind.startswith("text/css") or len(body) < 10_000:
                print(f"BAD /static/{path} from Rust: {status}, {kind}, {len(body)} bytes")
                bad += 1
            continue
        count += 1
        a, b = (get(plain, f"{s.base}/static/{path}") for s in (go, rust))
        if path == "js/profile.js":
            a = (*a[:2], with_one_factor(a[2]))
        if os.name == "nt" and not images:  # Go takes the type of .js from the registry of Windows
            a, b = (a[0], a[2]), (b[0], b[2])
        if path in FROZEN:
            tree = file.read_bytes()
            if b[-1] != tree or (a[-1] != tree and hashlib.sha256(a[-1]).hexdigest() != FROZEN[path]):
                print(f"BAD /static/{path}: Rust does not serve that of this tree, or Go neither it nor that of 781613f")
                bad += 1
            a = (*a[:-1], b[-1])
        if a != b:
            print(f"DIFFERENT /static/{path}: Go {a[:-1]}, Rust {b[:-1]}, same bytes: {a[-1] == b[-1]}")
            bad += 1
    print(f"{count} static files compared")
    return bad


def p50(opener, url):
    times = []
    for _ in range(200):
        start = time.perf_counter()
        get(opener, url)
        times.append((time.perf_counter() - start) * 1000)
    return f"{statistics.median(times):.2f} ms"


def compare_dataset(name, source, logins, today, work, args):
    """The number of differences on one database."""
    images = bool(args.go_image)
    copies = {}
    for app in ("go", "rust"):
        copies[app] = work / f"{name}-{app}"
        copies[app].mkdir()
        shutil.copy(source, copies[app] / "nutreek.db")
        if images:  # the containers do not run as this user
            copies[app].chmod(0o777)
            (copies[app] / "nutreek.db").chmod(0o666)
    rust_file = copies["rust"] / "nutreek.db"
    before = hashlib.sha256(rust_file.read_bytes()).hexdigest()

    monday = today - dt.timedelta(days=today.weekday())
    first = monday - dt.timedelta(weeks=WEEKS - 1)
    days = [first + dt.timedelta(days=i) for i in range(7 * WEEKS)]
    paths = ["/"] + [f"/?start={d - dt.timedelta(days=d.weekday())}&day={d}" for d in days]
    paths += [f"/?start={first + dt.timedelta(days=3)}", "/?start=nonsense&day=2020-01-01",
              f"/?start=%20{first}&day=%20{first + dt.timedelta(days=2)}",  # only start is trimmed
              f"/?start={first}&start={monday}&day={first}&day={monday}"]  # the first one counts
    if name == "varied":
        paths.append(f"/?start={CROSS_YEAR}")

    plain = urllib.request.build_opener()
    bad = articles = 0
    seen = set()
    go = Server("go", args.go_image or args.go_binary, images, copies["go"], {
        "NUTREEK_ENV": "dev",  # cookies without Secure: this is plain HTTP
        "NUTREEK_SESSION_KEY": secrets.token_hex(32),
        "NUTREEK_OFF_SYNC_ENABLED": "false",
        "NUTREEK_RECONCILE_ENABLED": "false",
        "NUTREEK_UPDATE_CHECK": "false",
    })
    try:
        for user_id, email, password in logins:
            browser = sign_in(go.base, email, password)
            rust = Server("rust", args.rust_image or args.rust_binary, images, copies["rust"],
                          {"NUTREEK_ENV": "dev", "NUTREEK_USER_ID": str(user_id)})
            try:
                for path in paths:
                    a, b = get(browser, go.base + path), get(plain, rust.base + path)
                    bad += differences(f"{name}, user {user_id}, {path}", a, b, images, tokens=False)
                    text = b[2].decode()
                    articles += text.count("<article")
                    seen |= {what for what, mark in SEEN.items() if re.search(mark, text, re.S)}
                a, b = (get(plain, s.base + "/healthz") for s in (go, rust))
                if a != b:
                    print(f"DIFFERENT /healthz: Go {a}, Rust {b}")
                    bad += 1
                if name == "plain" and user_id == logins[0][0]:
                    bad += compare_static(go, rust, plain, images)
                    print(f"GET / p50 of 200: Go {p50(browser, go.base + '/')}, Rust {p50(plain, rust.base + '/')}")
                    print(f"memory after that: Go {go.memory()}, Rust {rust.memory()}")
            finally:
                rust.stop()
    finally:
        go.stop()

    if hashlib.sha256(rust_file.read_bytes()).hexdigest() != before:
        print(f"DIFFERENT {name}: the Rust app's database file changed")
        bad += 1
    wal = copies["rust"] / "nutreek.db-wal"  # where a write would go first
    if wal.exists() and wal.stat().st_size:
        print(f"DIFFERENT {name}: the Rust app wrote {wal.stat().st_size} bytes to the WAL")
        bad += 1
    if name == "varied" and seen != set(SEEN):
        fail(f"the varied pages never show {sorted(set(SEEN) - seen)}")
    print(f"{name}: {len(paths) * len(logins)} pages and {articles} meals compared, {bad} differences,"
          f" sha256 of the file read {before[:16]}")
    return bad


THEMES = [{}, {"tema_modo": "scuro", "tema_colore": "mare"}, {"tema_modo": "chiaro", "tema_colore": "grafite"},
          {"theme": "sunset"}, {"theme": "mono", "tema_modo": "?", "tema_colore": "\\"}]
# What puts the provider and the passkeys on the sign-in page, and takes the tokens of the API from who has
# no premium. A mail server and the settings of the provider come with them.
EXTRAS = {
    "NUTREEK_BASE_URL": ORIGIN, "NUTREEK_OIDC_NAME": "Casa <b>&\"", "NUTREEK_PREMIUM_ENABLED": "true",
}
NEW_ACCOUNTS = {**EXTRAS, "NUTREEK_OIDC_AUTO_CREATE": "true"}
# What is compared, in parts that each start apps of their own, so they can run in any order or
# apart. A shard is what one job of CI runs; without --shard all of them run, one after another.
DATASETS = {"plain": (), "varied": ("--users", "2")}  # by name: the options of perf/gen
SIGN_INS = {  # the parts whose apps have more ways to sign in: their name in what is printed, settings
    "sign-ins": (", all sign-ins", EXTRAS),
    "new-accounts": (", accounts from the provider", NEW_ACCOUNTS),
}
PHASES = (*DATASETS, *SIGN_INS, "pages", "account", "owner", "signed-out", "household", "food", "workout",
          "shopping", "ingredients", "recipes", "profile", "templates", "stats", "plan")
# Balanced on the time each part takes; the first job does the other checks of CI too.
SHARDS = {
    "1": ("plain", "varied", "pages", "owner", "signed-out", "household", "new-accounts", "workout"),
    "2": ("account",),
    "3": ("food",),
    "4": ("sign-ins", "shopping"),
    "5": ("ingredients", "recipes", "profile"),
    "6": ("templates", "stats", "plan"),
}
# Tokens for the first account, a coach whose page never sleeps. It is the owner too.
TOKENS = """
UPDATE users SET keep_awake = 1, role = 'coach' WHERE id = {0};
INSERT INTO api_tokens (user_id, name, token_hash, created_at, last_used_at) VALUES
    ({0}, 'Home <b>"&''Assistant', 'a', '2026-01-31 23:59:59', '2026-02-01 00:00:00'),
    ({0}, 'Never', 'b', '2025-12-09 10:00:00', NULL);
"""


# The people who share the week of an account, what some of them skip and what they eat by hand. The account
# has no subscription, so that the week to fill says which of its ways is premium.
HOUSEHOLD = """
INSERT INTO household_people (user_id, name, target_kcal, sort_order) VALUES
    ({0}, 'Ada <b>"&''', 1350, 0), ({0}, 'èva', 2650, 1);
INSERT OR IGNORE INTO household_meal_skips (person_id, meal_id)
    SELECT p.id, m.id FROM household_people p, meals m JOIN weekly_plans w ON w.id = m.weekly_plan_id
    WHERE p.user_id = {0} AND w.user_id = {0} AND (m.id + p.id) % 7 = 0;
INSERT OR IGNORE INTO household_item_quantities (person_id, meal_item_id, quantity)
    SELECT p.id, i.id, (i.id % 3) * 1.25 FROM household_people p, meal_items i
    JOIN meals m ON m.id = i.meal_id JOIN weekly_plans w ON w.id = m.weekly_plan_id
    WHERE p.user_id = {0} AND w.user_id = {0} AND (i.id + p.id) % 5 = 0;
UPDATE meal_items SET quantity_unit = 'pz' WHERE recipe_id IS NULL AND id % 6 = 0
    AND ingredient_id IN (SELECT id FROM ingredients WHERE unit_weight_g > 0);
UPDATE meal_items SET quantity_unit = 'ml' WHERE recipe_id IS NULL AND id % 13 = 0;
DELETE FROM subscriptions WHERE user_id = {0};
"""


# What `food_steps` adds to the data set, by ids of its own: ingredients and a recipe of the account ({0}),
# a recipe and a person of another ({1}), a few products of OpenFoodFacts, allergens, a category and a
# nutrition plan.
FOOD = """
INSERT INTO ingredients (id, source, off_barcode, name, brand, unit, kcal_per_100, protein_per_100,
    carbs_per_100, fat_per_100, created_by, unit_weight_g, default_quantity) VALUES
    (9001, 'local', NULL, 'Sugg riso', NULL, 'g', 350, 7, 78, 1, {0}, NULL, NULL),
    (9002, 'local', NULL, 'Sugg pane <b>&"''', 'Fornaio', 'g', 270, 9, 49.5, 3.2, {0}, NULL, NULL),
    (9003, 'local', NULL, 'Prova uovo', NULL, 'g', 143, 12.6, 0.7, 9.5, {0}, 60, NULL),
    (9004, 'local', NULL, 'Prova latte', 'Latteria', 'ml', 47, 3.3, 5, 1.6, {0}, NULL, 125),
    (9005, 'openfoodfacts', '8000000000057', 'Prova biscotto', 'Forno', 'g', 450, 7, 65, 18, {0}, 200, 30),
    (9006, 'local', '8000000000040', 'Rinominato', NULL, 'g', 100, 1, 2, 3, {0}, NULL, NULL),
    (9007, 'local', NULL, 'Di un altro', NULL, 'g', 200, 10, 20, 8, {1}, NULL, NULL);
INSERT INTO recipes (id, user_id, name, servings, is_public) VALUES
    (9001, {0}, 'Ricetta prova <&>', 2, 0), (9002, {1}, 'Ricetta di altri', 1, 0);
INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES
    (9001, 9003, 2, 0, 'pz'), (9001, 9004, 100, 1, 'ml'), (9001, 9001, 80, 2, 'g'), (9002, 9001, 50, 0, 'g');
INSERT INTO household_people (id, user_id, name, target_kcal) VALUES (9001, {1}, 'Altro', 2000);
INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100, protein_per_100,
    carbs_per_100, fat_per_100, has_full_nutrients, updated_at, image_url, serving_g) VALUES
    ('8000000000019', 'Zuppa stub <i>', 'Stub & co', '400 g', 60, 3, 9, 1, 1, 0,
        'https://images.openfoodfacts.org/images/products/800/000/000/0019/front.400.jpg', 200),
    ('8000000000026', 'Yogurt stub', '', '6 x 25 g', 80, 4.5, 8, 3, 1, 0, '', NULL),
    ('8000000000033', 'Stub incompleto', '', '', 10, 0, 0, 0, 0, 0, '', NULL),
    ('8000000000040', 'Rinominato stub', 'Stub', '1 kg', 100, 1, 2, 3, 1, 0, '', NULL);
INSERT INTO ingredient_allergens (ingredient_id, allergen_id) VALUES (9003, 1), (9004, 2), (9004, 1);
INSERT INTO ingredient_categories (id, user_id, name) VALUES (9001, {0}, 'Prova');
INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id) VALUES
    ({0}, 9001, 9001), ({0}, 9003, 9001), ({0}, 9004, 9001);
UPDATE nutritionist_plans SET is_active = 0 WHERE user_id = {0};
INSERT INTO nutritionist_plans (id, user_id, name) VALUES (9001, {0}, 'Piano di prova');
INSERT INTO nutritionist_meal_types (id, plan_id, name) VALUES (9001, 9001, 'Pranzo di prova');
INSERT INTO nutritionist_meal_variations (id, meal_type_id, name) VALUES (9001, 9001, 'A');
INSERT INTO nutritionist_meal_items (variation_id, ingredient_id, quantity) VALUES (9001, 9001, 80), (9001, 9002, 50);
-- A row of the account with a recipe of another that is private.
INSERT INTO weekly_plans (id, user_id, week_start) VALUES (9001, {0}, '2001-01-01');
INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES (9001, 9001, 0, 'Vecchio pasto');
INSERT INTO meal_items (id, meal_id, recipe_id, quantity) VALUES (9001, 9001, 9002, 1);
-- An account with the password of the first, and a recipe whose total is past every number.
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9001, 'huge@example.com', password_hash, 'Huge' FROM users WHERE id = {0};
INSERT INTO recipes (id, user_id, name, servings, is_public) VALUES (9010, 9001, 'Ricetta enorme', 1, 0);
INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES (9010, 9001, 1e308, 0, 'g');
"""


# What `workout_steps` adds: an activity of the account ({0}) and one of another ({1}), and a day with more
# workouts than "as yesterday" repeats. The account gets a kcal goal, for the workouts to raise.
WORKOUT = """
INSERT INTO workout_activities (id, name, kcal_per_hour, user_id) VALUES
    (9500, 'Di un altro <b>', 500, {1}), (9501, 'Mia <&"''', 420.5, {0});
INSERT INTO workout_logs (id, user_id, activity_id, logged_at, duration_minutes, kcal_burned)
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 101)
    SELECT 9600 + i, {0}, 1, '2001-02-05', 1 + i, 10 FROM n;
UPDATE users SET target_kcal = COALESCE(target_kcal, 1800) WHERE id = {0};
"""


# What `ingredient_steps` adds: an account that made some ingredients (9200) and one that made others (9201), with the
# password of the first, their categories, and meals, a recipe and a plan of the first whose uses can move.
INGREDIENTS = """
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9200, 'library@example.com', password_hash, 'Lia <b>"&''' FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9201, 'others@example.com', password_hash, 'Ugo <&>' FROM users WHERE id = {0};
INSERT INTO ingredients (id, source, off_barcode, name, brand, unit, kcal_per_100, protein_per_100, carbs_per_100,
    fat_per_100, created_by, unit_weight_g, default_quantity, fiber_per_100, sodium_per_100, off_aligned) VALUES
    (9201, 'local', NULL, 'Libreria farro <b>&"''', 'Molino & co', 'g', 335.25, 15.1, 67, 2.5, 9200, NULL, 80, 6.8, NULL, 0),
    (9202, 'local', NULL, 'Libreria avena', NULL, 'ml', 47, 1.3, 6.65, 1.5, 9200, NULL, NULL, NULL, NULL, 0),
    (9203, 'openfoodfacts', '8000000000088', 'Libreria biscotto', 'Forno', 'g', 450, 7, 65, 18, 9201, 200, 30, NULL, 0.4, 1),
    (9204, 'openfoodfacts', '8000000000095', 'Libreria cracker', '', 'g', 430, 10, 70, 11, 9200, NULL, NULL, 3, NULL, 0),
    (9205, 'local', NULL, 'Libreria senza autore', NULL, 'g', 100, 1, 2, 3, NULL, NULL, NULL, NULL, NULL, 0),
    (9206, 'local', NULL, 'Libreria di altri', 'Orto', 'g', 25, 1, 4, 0.5, 9201, NULL, NULL, NULL, NULL, 0),
    (9207, 'local', NULL, 'Libreria uovo', NULL, 'g', 143, 12.6, 0.7, 9.5, 9200, 60, NULL, NULL, NULL, 0),
    (9208, 'local', NULL, 'Libreria uovo grande', NULL, 'g', 143, 12.6, 0.7, 9.5, 9200, 70, NULL, NULL, NULL, 0),
    (9209, 'local', NULL, 'Libreria limiti', NULL, 'g', 1, 1, 1, 1, 9200, NULL, NULL, NULL, NULL, 0);
INSERT INTO ingredient_allergens (ingredient_id, allergen_id) VALUES (9202, 1), (9203, 1), (9203, 2), (9207, 3);
INSERT INTO ingredient_categories (id, user_id, name, sort_order) VALUES
    (9201, 9200, 'Colazione <&>', 1), (9202, 9200, 'Dispensa', 0), (9203, 9201, 'Di altri', 0);
INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id) VALUES
    (9200, 9201, 9202), (9200, 9202, 9201), (9200, 9203, 9201), (9201, 9203, 9203);
INSERT INTO recipes (id, user_id, name, servings) VALUES (9200, 9200, 'Libreria frittata', 2), (9201, 9201, 'Libreria frittata', 2);
INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES
    (9200, 9207, 2, 0, 'pz'), (9200, 9201, 50, 1, 'g'), (9201, 9207, 2, 0, 'pz');
INSERT INTO weekly_plans (id, user_id, week_start) VALUES (9200, 9200, '2001-03-05'), (9201, 9201, '2001-03-05');
INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES
    (9200, 9200, 0, 'Pranzo'), (9201, 9200, 1, 'Cena'), (9202, 9201, 0, 'Pranzo di Ugo');
INSERT INTO meal_items (id, meal_id, ingredient_id, quantity, quantity_unit) VALUES
    (9200, 9200, 9207, 2, 'pz'), (9201, 9200, 9207, 120, 'g'), (9202, 9201, 9201, 80, 'g'), (9203, 9202, 9207, 130, 'g');
INSERT INTO meal_cheat_items (meal_id, ingredient_id, quantity) VALUES (9201, 9207, 60);
INSERT INTO nutritionist_plans (id, user_id, name) VALUES (9200, 9200, 'Piano di Lia');
INSERT INTO nutritionist_meal_types (id, plan_id, name) VALUES (9200, 9200, 'Pranzo');
INSERT INTO nutritionist_meal_variations (id, meal_type_id, name) VALUES (9200, 9200, 'A');
INSERT INTO nutritionist_meal_items (variation_id, ingredient_id, quantity) VALUES (9200, 9207, 90);
"""


# What `recipe_steps` adds: who made the recipes (9300), who made others (9301, no photos in the list) and who made
# none (9302), with the password of the first, and what uses the recipes: weeks, what was eaten instead, plans.
RECIPES = """
INSERT INTO users (id, email, password_hash, display_name, show_recipe_photos)
    SELECT 9300, 'cook@example.com', password_hash, 'Rina <b>"&''', 1 FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name, show_recipe_photos)
    SELECT 9301, 'guest@example.com', password_hash, 'Teo <&>', 0 FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9302, 'no-cook@example.com', password_hash, 'Zoe' FROM users WHERE id = {0};
INSERT INTO recipes (id, user_id, name, description, servings, is_public, is_draft) VALUES
    (9300, 9300, 'Zuppa <b>&"''', 'Prima riga' || char(10) || 'poi <i>', 3, 0, 0), (9301, 9300, 'Pane', NULL, 1, 1, 0),
    (9302, 9300, 'Vuota', NULL, 1, 0, 0), (9303, 9300, 'Copia di Pane', NULL, 1, 1, 1),
    (9304, 9300, 'Tenuta <&>', NULL, 1, 1, 0), (9305, 9300, 'Tenuta spesso', NULL, 1, 0, 0),
    (9306, 9300, 'Insalata', NULL, 2, 0, 0), (9307, 9300, 'Da mangiare', NULL, 1, 1, 0),
    (9310, 9301, 'Torta di Teo', 'Come si fa: <b>' || char(10) || '&', 4, 1, 0), (9311, 9301, 'Segreta di Teo', NULL, 1, 0, 0),
    (9312, 9301, 'Bozza di Teo', NULL, 1, 1, 1);
INSERT INTO recipe_ingredients (id, recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES
    (9300, 9300, 9201, 1500.55, 0, 'g'), (9301, 9300, 9207, 2.5, 1, 'pz'), (9302, 9300, 9202, 100, 2, 'ml'),
    (9303, 9300, 9203, 1, 3, 'pz'), (9304, 9300, 9207, 30, 4, 'g'), (9305, 9301, 9201, 100, 0, 'g'),
    (9306, 9303, 9201, 100, 0, 'g'), (9307, 9306, 9201, 100, 0, 'g'), (9308, 9306, 9206, 50, 1, 'g'),
    (9309, 9307, 9202, 10, 0, 'ml'), (9310, 9310, 9201, 200, 0, 'g'), (9311, 9310, 9207, 3, 1, 'pz'),
    (9312, 9311, 9201, 10, 0, 'g'), (9313, 9312, 9201, 11, 0, 'g');
INSERT INTO recipe_photos (recipe_id, photo, thumb, etag) VALUES (9300, 'a', 'a', 'a1'), (9310, 'b', 'b', 'b2');
INSERT INTO weekly_plans (id, user_id, week_start) VALUES (9300, 9300, '2001-04-02'), (9301, 9301, '2001-04-02');
INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES
    (9300, 9300, 0, 'Pranzo'), (9301, 9300, 2, 'Cena'), (9302, 9301, 0, 'Pranzo'), (9303, 9300, 6, 'Cena');
INSERT INTO meal_items (id, meal_id, recipe_id, quantity) VALUES
    (9300, 9300, 9300, 1), (9301, 9300, 9307, 1), (9302, 9301, 9307, 2), (9303, 9302, 9307, 1), (9304, 9302, 9310, 1),
    (9305, 9300, 9310, 1);
INSERT INTO meal_cheat_items (meal_id, recipe_id, quantity) VALUES
    (9301, 9304, 1), (9302, 9304, 1), (9300, 9305, 1), (9301, 9305, 1), (9303, 9305, 1);
INSERT INTO nutritionist_plans (id, user_id, name, is_active) VALUES (9300, 9300, 'Piano <&>', 1), (9301, 9300, 'Piano Nutrizionista', 0);
INSERT INTO nutritionist_meal_types (id, plan_id, name) VALUES
    (9300, 9300, 'Merenda <i>'), (9301, 9301, 'Spuntino'), (9302, 9300, 'Pranzo'), (9303, 9300, 'Cena');
INSERT INTO nutritionist_meal_variations (id, meal_type_id, name) VALUES (9300, 9300, 'A'), (9301, 9301, 'A'), (9302, 9302, 'A'), (9303, 9303, 'A');
INSERT INTO nutritionist_meal_items (variation_id, recipe_id, quantity) VALUES
    (9300, 9304, 1), (9301, 9304, 1), (9300, 9305, 1), (9301, 9305, 1), (9302, 9305, 1), (9303, 9305, 1);
"""


# What `profile_steps` adds, with the password of the first: who has a year of weigh-ins ({1} is today) and a template
# (9400), another with a weigh-in, a template and a profile of its own (9401), one with nothing (9402), and for each
# language one that has not finished the setup.
PROFILE = """
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at)
    SELECT 9400, 'scales@example.com', password_hash, 'Pia <b>"&''', '2026-01-01 10:00:00' FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at, weight_kg, target_kcal)
    SELECT 9401, 'other-scales@example.com', password_hash, 'Leo <&>', '2026-01-01 10:00:00', 91, 2100 FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at)
    SELECT 9402, 'no-scales@example.com', password_hash, 'Ivo', '2026-01-01 10:00:00' FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9403, 'setup-it@example.com', password_hash, 'Nina' FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name)
    SELECT 9404, 'setup-en@example.com', password_hash, 'Nina' FROM users WHERE id = {0};
INSERT INTO weight_logs (id, user_id, measured_at, weight_kg, note)
    WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 70)
    SELECT 9400 + i, 9400, date('{1}', '-' || (i * 6 + 2) || ' days'), 80 + (i % 7) * 0.25,
        CASE i % 3 WHEN 0 THEN 'Dopo <i>"&'' ' || i END FROM n;
INSERT INTO weight_logs (id, user_id, measured_at, weight_kg) VALUES (9500, 9401, '{1}', 91);
INSERT INTO meal_templates (id, user_id, name, is_active) VALUES
    (9400, 9400, 'Giorni <&>', 1), (9401, 9401, 'Di Leo', 1), (9402, 9400, 'Altro', 0);
INSERT INTO meal_template_slots (template_id, day_of_week, name) VALUES (9400, -1, 'Pranzo <b>'), (9401, -1, 'Pasto di Leo');
"""


# What `template_steps` adds, with the password of the first: who has a target, a nutrition plan, two templates (one in
# use), meal times, a draft and foods whose names are formulas (9600), another with a target, a template and a week of
# its own (9601), and one with nothing (9602).
TEMPLATES = """
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at, target_kcal, target_protein,
    target_carbs, target_fat) SELECT 9600, 'planner@example.com', password_hash, 'Mara <&>', '2026-01-01 10:00:00',
    2000, 120, 220, 65 FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at, target_kcal)
    SELECT 9601, 'other-planner@example.com', password_hash, 'Theo', '2026-01-01 10:00:00', 1900 FROM users WHERE id = {0};
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at)
    SELECT 9602, 'no-planner@example.com', password_hash, 'Ugo', '2026-01-01 10:00:00' FROM users WHERE id = {0};
INSERT INTO meal_time_defaults (user_id, name, start_time, end_time) VALUES
    (9600, 'Pranzo', '12:30', '13:15'), (9600, 'Colazione <b>', '07:30', NULL);
INSERT INTO meal_templates (id, user_id, name, is_active, created_at) VALUES
    (9600, 9600, 'Settimana <b>"&''', 1, '2026-01-01 10:00:00'), (9602, 9600, 'Vuoto', 0, '2026-01-02 10:00:00'),
    (9601, 9601, 'Di Theo', 1, '2026-01-01 10:00:00');
INSERT INTO meal_template_slots (id, template_id, day_of_week, name, sort_order) VALUES
    (9600, 9600, -1, 'Pranzo', 1), (9601, 9600, -1, 'colazione <B>', 0), (9602, 9600, 5, 'Brunch "x"', 0),
    (9610, 9601, -1, 'Pasto di Theo', 0), (9611, 9601, -1, 'Cena di Theo', 1);
INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by,
    unit_weight_g) VALUES (9600, 'local', 'Qzavena', 'g', 380, 13, 60, 7, 9600, NULL), (9601, 'local', '=2+3', 'g', 10, 1, 1, 0, 9600, NULL),
    (9602, 'local', 'Qzuovo', 'g', 143, 12.6, 0.7, 9.5, 9600, 60), (9603, 'local', 'Qzlatte, "intero"', 'ml', 64, 3.3, 4.8, 3.6, 9600, NULL);
INSERT INTO recipes (id, user_id, name, servings, is_public, is_draft) VALUES
    (9600, 9600, 'Qz ricetta', 2, 0, 0), (9601, 9600, 'Qz bozza', 1, 0, 1);
INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity) VALUES (9600, 9600, 120), (9600, 9603, 200);
INSERT INTO nutritionist_plans (id, user_id, name, is_active) VALUES (9600, 9600, 'Piano di Mara', 1);
INSERT INTO nutritionist_meal_types (id, plan_id, name, sort_order) VALUES (9600, 9600, 'Colazione <b>', 0), (9601, 9600, 'Pranzo', 1);
INSERT INTO nutritionist_meal_variations (id, meal_type_id, name, sort_order) VALUES (9600, 9600, 'A', 0), (9601, 9600, 'B', 1),
    (9602, 9601, 'A', 0), (9603, 9601, 'B', 1), (9604, 9601, 'C', 2);
INSERT INTO nutritionist_meal_items (variation_id, ingredient_id, recipe_id, quantity, quantity_unit) VALUES (9600, 9600, NULL, 90, 'g'),
    (9601, 9602, NULL, 3, 'pz'), (9602, NULL, 9600, 2, 'g'), (9603, 9600, NULL, 200, 'g'), (9604, 9603, NULL, 500, 'ml');
INSERT INTO weekly_plans (id, user_id, week_start) VALUES (9600, 9601, '2003-06-02');
INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES (9600, 9600, 0, 'Pranzo di Theo');
INSERT INTO meal_items (meal_id, ingredient_id, quantity) VALUES (9600, 9600, 70);
"""


# What `stats_steps` adds: twelve weeks up to today for an account of each language and for one without a
# subscription, then who has an empty meal alone, who has one week, and who has nothing. Where the two apps count
# the weeks in another way on purpose, the data say the same to both: the current week has only an empty meal,
# today (DV-55, DV-57), the water is of whole weeks (DV-58), no week is without meals after the first (DV-59),
# and while there are meals the weight of every Monday is the same (DV-53, DV-54).
STATS = """
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at, target_kcal, water_target_ml, weight_kg,
    height_cm, birth_year, sex, activity_level, bmi, bmr)
    SELECT 9700 + n.i, n.email, password_hash, n.name, '2026-01-01 10:00:00', n.goal, 2000, 70, 170,
        1990, 'F', 'light', 24.2, 700 + 1062.5 - 5 * (strftime('%Y', '{1}') - 1990) - 161
    FROM users, (SELECT 0 AS i, 'stats-it@example.com' AS email, 'Sara <b>"&''' AS name, 2000 AS goal
        UNION SELECT 1, 'stats-en@example.com', 'Sara <b>"&''', 2000 UNION SELECT 2, 'free-stats@example.com', 'Luca', 1000) n
    WHERE users.id = {0};
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at, water_target_ml)
    SELECT 9700 + n.i, n.email, password_hash, 'èlia', '2026-01-01 10:00:00', 0
    FROM users, (SELECT 3 AS i, 'empty-meal@example.com' AS email UNION SELECT 4, 'one-week@example.com'
        UNION SELECT 5, 'no-stats@example.com') n WHERE users.id = {0};
INSERT INTO subscriptions (user_id, status) VALUES (9700, 'active'), (9701, 'active');
INSERT INTO household_people (id, user_id, name, target_kcal, sort_order) VALUES
    (9700, 9700, 'Luca <b>"&''', 2450, 0), (9701, 9701, 'Luca <b>"&''', 2450, 0), (9703, 9703, 'Ada', 1800, 0);
INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by)
    VALUES (9700, 'local', 'Farro', 'g', 340, 14.6, 67.1, 2.5, 9700), (9701, 'local', 'Torta', 'g', 410, 5.5, 52, 20.3, 9700);
CREATE TEMP TABLE mondays AS WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 11)
    SELECT i AS ago, date('{1}', '-6 days', 'weekday 1', '-' || (7 * i) || ' days') AS day FROM n;
INSERT INTO weekly_plans (id, user_id, week_start)
    SELECT u.id * 100 + ago, u.id, day FROM mondays, users u WHERE u.id IN (9700, 9701, 9702) AND ago < 9
    OR u.id = 9703 AND ago = 0 OR u.id = 9704 AND ago = 2;
INSERT INTO meals (weekly_plan_id, day_of_week, name, sort_order)
    SELECT w.id, d.i, m.name, m.i FROM weekly_plans w, (SELECT 0 AS i UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4) d,
        (SELECT 0 AS i, 'Colazione' AS name UNION SELECT 1, 'Pranzo <i>' UNION SELECT 2, 'Cena') m
    WHERE w.id BETWEEN 970000 AND 970499 AND w.id % 100 > 0;
INSERT INTO meal_items (meal_id, ingredient_id, quantity)
    SELECT m.id, 9700, 120 + 7 * (w.id % 100) + 5 * m.day_of_week + 10 * m.sort_order
    FROM meals m JOIN weekly_plans w ON w.id = m.weekly_plan_id WHERE w.id BETWEEN 970000 AND 970499;
INSERT INTO meal_cheat_items (meal_id, ingredient_id, quantity)
    SELECT m.id, 9701, 260 FROM meals m JOIN weekly_plans w ON w.id = m.weekly_plan_id WHERE w.id BETWEEN 970000 AND 970299
    AND (m.sort_order = 1 AND m.day_of_week = w.id % 5 OR m.sort_order = 0 AND m.day_of_week = 0 AND w.id % 100 = 2);
-- A Saturday with an empty meal, in some weeks with a cheat in it, and a Sunday with a reminder alone.
INSERT INTO meals (weekly_plan_id, day_of_week, name) SELECT id, 5, 'Pranzo <i>' FROM weekly_plans
    WHERE id BETWEEN 970000 AND 970299 AND id % 100 IN (2, 3, 4, 6);
INSERT INTO meal_cheat_items (meal_id, ingredient_id, quantity) SELECT m.id, 9701, 300 FROM meals m
    WHERE m.weekly_plan_id BETWEEN 970000 AND 970299 AND m.day_of_week = 5 AND m.weekly_plan_id % 100 IN (3, 6);
INSERT INTO meals (weekly_plan_id, day_of_week, name, is_reminder) SELECT id, 6, 'Vitamina', 1 FROM weekly_plans
    WHERE id BETWEEN 970000 AND 970299 AND id % 100 > 0;
INSERT INTO meals (weekly_plan_id, day_of_week, name)
    SELECT id, (strftime('%w', '{1}') + 6) % 7, 'Pranzo <i>' FROM weekly_plans WHERE id IN (970000, 970100, 970200, 970300);
INSERT INTO weight_logs (user_id, measured_at, weight_kg)
    SELECT u.id, day, CASE WHEN ago > 8 THEN 72.25 ELSE 70 END FROM mondays, users u WHERE u.id IN (9700, 9701, 9702);
INSERT INTO weight_logs (user_id, measured_at, weight_kg) VALUES (9703, '{1}', 64.35);
INSERT INTO water_logs (user_id, logged_at, amount_ml) SELECT u.id, date(day, '+2 days'), 3000 + 450 * ago
    FROM mondays, users u WHERE u.id IN (9700, 9701) AND ago BETWEEN 1 AND 7;
INSERT INTO workout_logs (user_id, activity_id, logged_at, duration_minutes, kcal_burned)
    SELECT u.id, (SELECT min(id) FROM workout_activities WHERE code IS NOT NULL), date(day, '+1 day'), 40, 210.5 + ago
    FROM mondays, users u WHERE u.id IN (9700, 9701) AND ago BETWEEN 1 AND 6;
DROP TABLE mondays;
"""


# What `plan_steps` adds, with the password of the first: Sara (9800), whose template has a meal of the plan in other
# letters, one as it is and one that the plan does not have; Luca (9801), with a plan and a private recipe; who has no
# template in use (9802), one without meals (9803) and, for each language, a template and no plan yet (9804, 9805); a coach
# (9806) and who they gave a plan (9807), none (9808), one of Luca (9809, which no page can do) and an empty one (9810).
PLAN = """
INSERT INTO users (id, email, password_hash, display_name, onboarding_completed_at, target_kcal, role)
    SELECT 9800 + n.i, n.name || '@example.com', password_hash, n.name || ' <b>"&''', '2026-01-01 10:00:00', 2000, n.role FROM users,
        (SELECT 0 AS i, 'sara-plan' AS name, 'user' AS role UNION SELECT 1, 'luca-plan', 'user' UNION SELECT 2, 'no-template', 'user'
        UNION SELECT 3, 'no-meals', 'user' UNION SELECT 4, 'new-plan-it', 'user' UNION SELECT 5, 'new-plan-en', 'user'
        UNION SELECT 6, 'plan-coach', 'coach' UNION SELECT 7, 'client', 'user' UNION SELECT 8, 'client-alone', 'user'
        UNION SELECT 9, 'client-misled', 'user' UNION SELECT 10, 'client-empty', 'user') n WHERE users.id = {0};
INSERT INTO meal_templates (id, user_id, name, is_active, created_at) VALUES
    (9800, 9800, 'In uso <b>"&''', 1, '2026-01-01 10:00:00'), (9801, 9800, 'Altro', 0, '2026-01-02 10:00:00'),
    (9802, 9801, 'Di Luca', 1, '2026-01-01 10:00:00'), (9803, 9802, 'Da parte', 0, '2026-01-01 10:00:00'),
    (9804, 9803, 'Vuoto', 1, '2026-01-01 10:00:00'), (9805, 9804, 'Nuovo', 1, '2026-01-01 10:00:00'),
    (9806, 9805, 'Nuovo', 1, '2026-01-01 10:00:00'), (9807, 9807, 'Del cliente', 1, '2026-01-01 10:00:00');
INSERT INTO meal_template_slots (template_id, day_of_week, name, sort_order) VALUES
    (9800, -1, 'COLAZIONE', 0), (9800, -1, 'Pranzo <b>"&''', 1), (9800, 2, 'pranzo <B>"&''', 0), (9800, 2, 'Cena', 1), (9801, -1, 'Brunch', 0),
    (9802, -1, 'Pranzo', 0), (9805, -1, '12', 0), (9805, -1, 'Cena', 1), (9806, -1, '12', 0), (9806, -1, 'Cena', 1), (9807, -1, 'Pranzo', 0);
INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by, unit_weight_g, brand)
    VALUES (9800, 'local', 'Qp farro <b>"&''', 'g', 340, 14.6, 67.1, 2.5, 9800, NULL, NULL), (9801, 'local', 'Qp mela', 'g', 52, 0.3, 14, 0.2, 9801, 150, 'Orto'),
    (9802, 'local', 'Qp latte', 'ml', 64, 3.3, 4.8, 3.6, 9800, NULL, NULL);
INSERT INTO recipes (id, user_id, name, servings, is_public, is_draft) VALUES
    (9800, 9800, 'Qp zuppa <b>"&''', 2, 0, 0), (9801, 9801, 'Qp torta', 4, 1, 0), (9802, 9801, 'Qp segreta di Luca', 1, 0, 0),
    (9803, 9800, 'Qp bozza', 1, 0, 1), (9804, 9801, 'Qp bozza di Luca', 1, 1, 1), (9805, 9806, 'Qp del coach', 3, 0, 0),
    (9806, 9807, 'Qp del cliente', 1, 0, 0);
INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, quantity_unit) VALUES (9800, 9800, 120, 'g'), (9800, 9802, 200, 'ml'),
    (9801, 9801, 3, 'pz'), (9802, 9801, 500, 'g'), (9803, 9800, 100, 'g'), (9804, 9800, 100, 'g'), (9805, 9800, 300, 'g'), (9806, 9801, 400, 'g');
INSERT INTO nutritionist_plans (id, user_id, name, is_active) VALUES (9800, 9800, 'Di Sara', 1), (9801, 9801, 'Di Luca', 1),
    (9802, 9806, 'Piano Nutrizionista', 1), (9803, 9806, 'Per il cliente <b>"&''', 0), (9804, 9806, 'Piano Nutrizionista', 0), (9805, 9807, 'Del cliente', 1);
INSERT INTO nutritionist_meal_types (id, plan_id, name, sort_order) VALUES (9800, 9800, 'Merenda', 0), (9801, 9800, 'Colazione', 1),
    (9802, 9800, 'Pranzo <b>"&''', 2), (9803, 9801, 'Pranzo', 0), (9804, 9803, 'Pranzo <i>', 0), (9805, 9803, 'Cena', 1), (9806, 9805, 'Pranzo', 0);
INSERT INTO nutritionist_meal_variations (id, meal_type_id, name, sort_order) VALUES (9800, 9801, NULL, 0), (9801, 9801, 'Dolce <b>"&''', 1),
    (9802, 9800, 'Fuori', 0), (9803, 9802, 'Vuota', 0), (9804, 9803, 'Di Luca', 0), (9805, 9804, NULL, 0), (9806, 9804, 'Due', 1), (9807, 9806, 'Del cliente', 0);
INSERT INTO nutritionist_meal_items (id, variation_id, ingredient_id, recipe_id, quantity, quantity_unit, sort_order) VALUES
    (9800, 9800, 9800, NULL, 80.55, 'g', 1), (9801, 9800, 9801, NULL, 2, 'pz', 0), (9802, 9800, 9802, NULL, 200, 'ml', 2), (9803, 9800, NULL, 9800, 1.5, 'g', 3),
    (9804, 9801, NULL, 9801, 1, 'g', 0), (9805, 9801, NULL, 9802, 1, 'g', 1), (9806, 9801, NULL, 9803, 1, 'g', 2), (9807, 9802, 9800, NULL, 70, 'g', 0),
    (9808, 9804, 9801, NULL, 90, 'g', 0), (9809, 9805, NULL, 9805, 2, 'g', 0), (9810, 9805, 9801, NULL, 1, 'pz', 1), (9811, 9807, 9800, NULL, 60, 'g', 0),
    (9812, 9806, NULL, 9806, 1, 'g', 0);
INSERT INTO coach_clients (coach_id, client_id, assigned_plan_id) VALUES (9806, 9807, 9803), (9806, 9808, NULL), (9806, 9809, 9801), (9806, 9810, 9804);
"""


class OpenFoodFacts:
    """The API that Go asks for a barcode: the app in Rust only reads its copy (DV-138), so this one answers as
    if the copy were all it knows. A product of the copy is one the API cannot serve just now (Go takes its
    own copy then), 8000000000033 one without its numbers, any other code one it does not have."""

    def __init__(self, images):
        class Answer(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                code = self.path.partition("?")[0].rsplit("/", 1)[-1].split(".")[0]
                status, body = 404, {"status": 0}
                if code == "8000000000033":
                    status, body = 200, {"status": 1, "product": {"code": code, "product_name": "Stub incompleto"}}
                elif code in ("8000000000019", "8000000000026", "8000000000040"):
                    status = 503
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps(body).encode())

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(("0.0.0.0" if images else "127.0.0.1", 0), Answer)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        host = "host.docker.internal" if images else "127.0.0.1"
        self.settings = {"NUTREEK_OFF_BASE_URL": f"http://{host}:{self.server.server_address[1]}"}

    def close(self):
        self.server.shutdown()
        self.server.server_close()


class Week:
    """A week of its own for a step, far from those of the data set, and what the browser does in it."""

    def __init__(self, v, start):
        self.v, self.start = v, start
        self.at = f"?start={start}"
        self.path = f"/{self.at}&day={start + dt.timedelta(days=2)}"

    def page(self):
        return self.v.ask(self.path)

    def find(self, pattern):
        return re.findall(pattern, self.page()[2].decode(), re.S)

    def meals(self):
        return self.find(r'<article [^>]*data-id="(\d+)"')

    def people(self):
        return list(dict.fromkeys(self.find(r"/people/(\d+)/skip")))[:2]

    def rows(self, meal):
        """The planned rows of a meal, in their order."""
        [rows] = self.find(rf'data-sort-url="/meals/{meal}/items/reorder[^"]*">(.*?)</ul>')
        return re.findall(r'<li [^>]*data-id="(\d+)"', rows)

    def meal(self, name="Pranzo di prova", time="12:30"):
        """A new meal of the day: its id."""
        before = set(self.meals())
        self.v.post(f"/meals{self.at}",
                    {"start": str(self.start), "day_of_week": "2", "name": name, "start_time": time})
        [new] = [m for m in self.meals() if m not in before]
        return new

    def add(self, meal, ref=9001, quantity=80, kind="ingredient", **more):
        form = {"kind": kind, "ref_id": str(ref), "quantity": str(quantity), **more}
        self.v.post(f"/meals/{meal}/items{self.at}", form)

    def row(self, ref=9001, quantity=80, kind="ingredient", **more):
        """A meal with one row: (meal, row)."""
        meal = self.meal()
        self.add(meal, ref, quantity, kind, **more)
        [row] = self.rows(meal)
        return meal, row

    def cheat(self, meal, ref=9001, quantity=100, kind="ingredient", **more):
        form = {"kind": kind, "ref_id": str(ref), "quantity": str(quantity), **more}
        self.v.post(f"/meals/{meal}/cheat/items{self.at}", form)


def ean13(start):
    """`start` of 12 digits, with its check digit."""
    return start + str(-sum(int(d) * (1 if i % 2 else 3) for i, d in enumerate(reversed(start))) % 10)


def food_steps(login, today, lang):
    """The food of the meals of the account of the data set, with the people of its household. Not here: two
    variations saved at once, whose order in Go is random (DV-141), and shops (DV-138)."""
    _, email, password = login
    monday = today - dt.timedelta(days=today.weekday())
    htmx = {"HX-Request": "true"}
    queued = {**htmx, "X-Week-Queue": "1"}
    kinds = {"htmx": (htmx, 200), "a plain form": ({}, 303), "the queue": (queued, 204)}
    refused = {"htmx": (htmx, 204), "a plain form": ({}, 303), "the queue": (queued, 422)}
    numbers = itertools.count(20 if lang == "it" else 700)

    def step(name, want, ask):
        """`ask` gets a week of its own of the account, signed in."""
        start = monday + dt.timedelta(weeks=next(numbers))

        def run(v):
            if v.post("/login", {"email": email, "password": password})[0] != 303:
                fail(f"{name}: no sign-in")
            v.post("/language", {"lang": v.cookies["lang"], "next": "/"})
            v.ask("/")  # the message of the sign-in
            return ask(Week(v, start))
        return f"food: {name}", want, run

    def status_only(ask):
        """Go draws its page of the 404 in the layout; not built yet (DV-98)."""
        return lambda w: (ask(w)[0], None, b"")

    def fixed(one, old_status, new):
        """An intended difference: Go must answer `old_status`; `new(go, language)` is what replaces it."""
        def check(go, language):
            if go[0] != old_status:
                fail(f"{one[0]}: Go answers {go[0]}, not {old_status}: {go[2][:200]!r}")
            return new(go, language)
        one[2].go_fix = check
        return one

    plain_text = lambda status, key: lambda go, language: (
        status, "text/plain; charset=utf-8", message(language, key) + b"\n")

    def then_page(answer, *weeks):
        """The answer, and after it what the weeks show."""
        return (*answer[:2], answer[2] + b"".join(w.page()[2] for w in weeks))

    def another(w):
        """Another account, in the same language."""
        other = Visitor(w.v.base, w.v.ip, {"lang": w.v.cookies["lang"]})
        other.post("/register", {"email": f"food-{w.start}@example.com", "display_name": "Other",
                                 "password": "a made-up password"})
        other.ask("/")
        return other

    def intruder(setup, ask):
        """`setup` makes what is the owner's, `ask` sends it from another account; then what the owner sees."""
        def run(w):
            found = setup(w)
            return then_page(ask(another(w), found, w.at), w)
        return run

    def sends(setup, path, form=None, headers=htmx, page=True):
        """Posts to `path`, filled with what `setup` made."""
        def ask(w):
            found = setup(w)
            url = path(found) if callable(path) else path
            answer = w.v.post(url + w.at, form(w, found) if callable(form) else form or {}, **headers)
            return then_page(answer, w) if page else answer
        return ask

    def gets(setup, path, query="", headers=htmx):
        return lambda w: w.v.ask(path(setup(w)) + w.at + query, **headers)

    nothing = lambda w: ()
    lunch = lambda w: (w.meal(),)
    row = lambda w: w.row()
    pieces = lambda w: w.row(9003, 2, qty_unit="pz")
    recipe_row = lambda w: w.row(9001, 2, "recipe")

    # --- the picker: the page and the dialog, then what it finds.
    for name in ("Pranzo di prova", 'Cena <b>"&\' + % ~*'):
        for label, query, headers in (("page", "", {}), ("dialog", "", htmx), ("page of a cheat", "?cheat=1", {}),
                                      ("dialog of a cheat", "?cheat=1", htmx)):
            yield step(f"new food of {name}, {label}", 200,
                       lambda w, n=name, q=query, h=headers: w.v.ask(f"/meals/{w.meal(n)}/items/new{q}", **h))
    yield step("new food of no meal", 404, status_only(lambda w: w.v.ask("/meals/999999/items/new")))
    yield step("new food of a meal of another", 404, status_only(intruder(
        lunch, lambda other, m, at: other.ask(f"/meals/{m[0]}/items/new", **htmx))))

    picker = lambda m: f"/meals/{m[0]}/picker"
    suggested = "meal_name=" + urllib.parse.quote_plus("Pranzo di prova")
    for query in (
        "", "kind=ingredient&q=", suggested, f"{suggested}&dialog=1&q=sugg", f"{suggested}&q=PANE", f"{suggested}&as=cheat",
        "meal_name=nothing&q=prova", "q=prova", "q=PROVA&off=1", "q=stub", "q=stub&off=1", "q=stub&off=1&dialog=1",
        "q=stub&off=true&as=cheat", "q=rinominato&off=1", "q=zzzz", "q=zzzz&off=1", "q=%20prova%20", "q=8000000000057",
        "q=8000000000040&dialog=1", "q=8000000000019", "q=8000000000019&off=1&dialog=1", "q=8000000000026&off=1&as=cheat",
        "q=8000000000033", "q=8000000000033&off=1", "q=8999999999995", "q=8999999999995&off=1", "kind=recipe",
        "kind=recipe&q=ricetta&dialog=1", "kind=recipe&q=ricetta&as=cheat", "kind=recipe&q=%3Cb%3E",
    ):
        yield step(f"picker {query}", 200, gets(lunch, picker, f"&{query}"))

    def eaten(w):
        meal = w.meal()
        w.cheat(meal)
        return (meal,)

    yield step("picker of a meal with a cheat", 200, gets(eaten, picker, "&q=prova"))
    yield step("picker of another kind", 400, gets(lunch, picker, "&kind=x"))
    # Go answers for the meal of anybody.
    no_meal = plain_text(404, "week.error.meal_not_found")
    yield fixed(step("picker of no meal", 404, gets(lambda w: (999999,), picker, "&q=prova")), 200, no_meal)
    def picker_of_theirs(w):
        found = lunch(w)
        return another(w).ask(picker(found) + w.at + "&q=prova", **htmx)

    yield fixed(step("picker of a meal of another", 404, picker_of_theirs), 200, no_meal)

    # --- a row added, eaten as planned or instead.
    for path, what, too_bad in (("items", "a row", "week.flash.item_add_failed"),
                                ("cheat/items", "a cheat", "week.flash.cheat_add_failed")):
        to = lambda m, p=path: f"/meals/{m[0]}/{p}"
        good = {"kind": "ingredient", "ref_id": "9001", "quantity": "80"}
        for kind, (headers, want) in kinds.items():
            for label, form in (
                ("an ingredient", {"kind": "ingredient", "ref_id": "9001", "quantity": "80,5"}),
                ("pieces", {"kind": "ingredient", "ref_id": "9003", "quantity": "2", "qty_unit": "pz"}),
                ("millilitres", {"kind": "ingredient", "ingredient_id": "9004", "quantity": "120", "qty_unit": "ml"}),
                ("a recipe", {"kind": "recipe", "ref_id": "9001", "quantity": "1.5"}),
            ):
                yield step(f"{what} of {label} from {kind}", want, sends(lunch, to, form, headers))
        for code in ("8000000000019", "8000000000057", " 8000000000040 ", "8000000000026"):
            yield step(f"{what} by the barcode {code!r}", 200, sends(
                lunch, to, {"kind": "ingredient", "barcode": code, "quantity": "90"}))
        for label, change in {
            "no quantity": {"quantity": ""}, "a quantity of 0": {"quantity": "0"}, "a quantity that is none": {"quantity": "x"},
            "no kind": {"kind": ""}, "a recipe that is not chosen": {"kind": "recipe", "ref_id": ""},
            "an ingredient that is not chosen": {"ref_id": "0"}, "an unknown barcode": {"barcode": "8999999999995"},
            "a product without numbers": {"barcode": "8000000000033"}, "a recipe of another": {"kind": "recipe", "ref_id": "9002"},
            "a recipe that is not there": {"kind": "recipe", "ref_id": "999999"},
        }.items():
            for kind, (headers, want) in refused.items():
                # The message is on the page that a plain form goes back to.
                yield step(f"{what} with {label} from {kind}", want,
                           sends(lunch, to, {**good, **change}, headers, page=kind != "htmx"))
        for kind, (headers, want) in refused.items():
            yield step(f"{what} to no meal from {kind}", want, sends(nothing, f"/meals/999999/{path}", good, headers))
        # Go says that the week is not there, which tells that the meal is (DV-147).
        def unknown(go, language, key=too_bad):
            said = message(language, key)
            old, new = (said.replace(b"{{.Error}}", message(language, f"week.reason.{k}"))
                        for k in ("plan_not_found", "meal_not_found"))
            if old not in go[2]:
                fail(f"Go does not say that the week is not there: {go[2][:200]!r}")
            return (*go[:2], go[2].replace(old, new))

        yield fixed(step(f"{what} to a meal of another", 422, intruder(
            lunch, lambda other, m, at, to=to, good=good: other.post(to(m) + at, good, **queued))), 422, unknown)

        # Go shows the text of its database.
        def why(go, language, key=too_bad):
            if b"FOREIGN KEY" not in go[2]:
                fail(f"Go does not say why as its database does: {go[2][:200]!r}")
            said, reason = (message(language, k) for k in (key, "week.reason.ingredient_not_found"))
            return (*go[:2], said.replace(b"{{.Error}}", reason) + b"\n")

        yield fixed(step(f"{what} of an ingredient that is not there", 422,
                         sends(lunch, to, {**good, "ref_id": "999999"}, queued, page=False)), 422, why)

    for label, change, want in (
        ("who eats what", lambda p: {f"q_{p[0]}": "55,5", f"skip_{p[1]}": "1", "skip_owner": "1"}, 200),
        ("a quantity of nothing", lambda p: {f"q_{p[0]}": "0", f"q_{p[1]}": ""}, 200),
        ("a wrong quantity of a person", lambda p: {f"q_{p[0]}": "x"}, 204),
        ("too much for a person", lambda p: {f"q_{p[1]}": "100001"}, 204),
        ("a person of another", lambda p: {"q_9001": "10", "skip_9001": "1"}, 200),
    ):
        yield step(f"a row with {label}", want, sends(
            lunch, lambda m: f"/meals/{m[0]}/items",
            lambda w, m, change=change: {"kind": "ingredient", "ref_id": "9003", "quantity": "2", "qty_unit": "pz",
                                         **change(w.people())}))

    # --- a cheat removed, and all of them.
    def cheats(w):
        meal = w.meal()
        w.add(meal)
        w.cheat(meal, 9003, 2, qty_unit="pz")
        w.cheat(meal, 9001, 1, "recipe")
        return (meal, *w.find(r"/meal-cheat-items/(\d+)/delete"))

    a_cheat = lambda c: f"/meal-cheat-items/{c[1]}/delete"
    clear = lambda c: f"/meals/{c[0]}/cheat/clear"
    for kind, (headers, want) in kinds.items():
        yield step(f"a cheat removed from {kind}", want, sends(cheats, a_cheat, headers=headers))
        yield step(f"the cheats cleared from {kind}", want, sends(cheats, clear, headers=headers))
        yield step(f"cheats cleared of no meal from {kind}", 303, sends(nothing, "/meals/999999/cheat/clear", headers=headers))
    yield step("a cheat that is not there, removed", 404, sends(nothing, "/meal-cheat-items/999999/delete", page=False))
    yield step("a cheat of another, removed", 404, intruder(
        cheats, lambda other, c, at: other.post(a_cheat(c) + at, {}, **htmx)))
    # Go answers as if it had done it; the app in Rust as for a meal that is not there.
    yield fixed(step("cheats of a meal of another, cleared", 303, intruder(
        cheats, lambda other, c, at: other.post(clear(c) + at, {}))), 303,
        lambda go, language: (go[0], go[1].split("&day=")[0], go[2]))

    # --- a row with another quantity, removed, or in another order.
    change_of = lambda r: f"/meal-items/{r[1]}"
    removal = lambda r: f"/meal-items/{r[1]}/delete"
    for kind, (headers, want) in kinds.items():
        for label, setup, form in (("a new quantity", row, {"quantity": "175,5"}),
                                   ("a new quantity in pieces", pieces, {"quantity": "3"}),
                                   ("pieces", pieces, {"quantity": "3", "qty_unit": "pz"}),
                                   ("grams", pieces, {"quantity": "75", "qty_unit": "g"})):
            yield step(f"{label} from {kind}", want, sends(setup, change_of, form, headers))
        yield step(f"a row removed from {kind}", want, sends(row, removal, headers=headers))

    def two_rows(w):
        meal = w.meal()
        w.add(meal, 9001, 80)
        w.add(meal, 9003, 100)
        return (meal, *w.rows(meal))

    order = lambda r: f"/meals/{r[0]}/items/reorder"
    for kind, (headers, want) in kinds.items():
        yield step(f"rows in a new order from {kind}", want, sends(
            two_rows, order, lambda w, r: {"ids": f" {r[2]}, {r[1]} "}, headers))
    for kind, (headers, want) in refused.items():
        yield step(f"a wrong quantity from {kind}", want, sends(row, change_of, {"quantity": "x"}, headers))
        yield step(f"a wrong quantity of a row that is not there, from {kind}", want, sends(
            nothing, "/meal-items/999999", {"quantity": "100001"}, headers, page=False))
    yield step("a wrong unit", 422, sends(row, change_of, {"quantity": "1", "qty_unit": "kg"}))
    yield step("a row that is not there, changed", 404, sends(nothing, "/meal-items/999999", {"quantity": "1"}))
    yield step("a row that is not there, removed", 404, sends(nothing, "/meal-items/999999/delete"))
    for label, form, want in (("no ids", {}, 400), ("ids that are none", {"ids": "1,x"}, 400),
                              ("an empty list", {"ids": " , "}, 400), ("another row", {"ids": "999999"}, 409)):
        yield step(f"rows in an order with {label}", want, sends(two_rows, order, form))
    yield step("rows of no meal, ordered", 404, status_only(
        sends(nothing, "/meals/999999/items/reorder", {"ids": "1"}, page=False)))
    yield step("rows of a meal of another, ordered", 404, intruder(
        two_rows, lambda other, r, at: (other.post(order(r) + at, {"ids": f"{r[2]},{r[1]}"}, **htmx)[0], None, b"")))
    for label, path, form in (("changed", change_of, {"quantity": "1"}), ("removed", removal, {})):
        yield step(f"a row of another, {label}", 404, intruder(
            row, lambda other, r, at, p=path, f=form: other.post(p(r) + at, f, **htmx)))

    # The ids of a form that are of another account: rows and recipes are refused; an ingredient is
    # accepted by both, as the catalog is shared by all the accounts of an install.
    def theirs(w):
        other = Week(another(w), w.start)
        return other.row()[1]

    def with_a_row_of_another(path, form):
        def ask(w):
            meal = w.meal()
            w.add(meal, 9001, 80)
            found = (meal, *w.rows(meal), theirs(w))
            answer = w.v.post(path(found) + w.at, form(found), **htmx)
            return then_page(answer, w)
        return ask

    yield step("rows ordered with a row of another", 409, with_a_row_of_another(
        order, lambda r: {"ids": f"{r[1]},{r[2]}"}))

    def moved_with_theirs(w):
        meal, item = w.row()
        dinner = w.meal("Cena", "20:00")
        found = (meal, item, dinner, theirs(w))
        return then_page(w.v.post(f"/meal-items/{item}/move{w.at}",
                                  {"meal_id": dinner, "ids": f"{item},{found[3]}"}, **htmx), w)

    yield step("a row moved in an order with a row of another", 409, moved_with_theirs)
    for path, what in (("items", "a row"), ("cheat/items", "a cheat")):
        yield step(f"{what} of an ingredient that another made", 200, sends(
            lunch, lambda m, p=path: f"/meals/{m[0]}/{p}", {"kind": "ingredient", "ref_id": "9007", "quantity": "50"}))
    yield step("replaced by an ingredient that another made", 200, sends(row, lambda r: f"/meal-items/{r[1]}/replace",
                                                                         {"choice": "ing:9007"}))
    yield step("variations with an ingredient that another made", 204, sends(
        recipe_row, lambda r: f"/meal-items/{r[1]}/customize", {"qty_9007": "30"}))

    # --- a person who does not eat a meal.
    def skips(w):
        meal = w.meal()
        w.add(meal)
        return (meal, w.people()[0])

    skip = lambda r: f"/meals/{r[0]}/people/{r[1]}/skip"
    for kind, (headers, want) in kinds.items():
        yield step(f"a meal skipped from {kind}", want, sends(skips, skip, {"skip": "1"}, headers))

        def skipped(w):
            found = skips(w)
            w.v.post(skip(found) + w.at, {"skip": "1"})
            return found
        yield step(f"a meal eaten again from {kind}", want, sends(skipped, skip, {"skip": "0"}, headers))
    for label, path in (("a person who is not there", "/meals/{0}/people/999999/skip"),
                        ("a person of another", "/meals/{0}/people/9001/skip"),
                        ("a meal that is not there", "/meals/999999/people/{1}/skip")):
        yield step(f"a skip of {label}", 404, status_only(
            sends(skips, lambda r, p=path: p.format(*r), {"skip": "1"}, page=False)))
    yield step("a skip of a meal of another", 404, intruder(
        skips, lambda other, r, at: (other.post(skip(r) + at, {"skip": "1"}, **htmx)[0], None, b"")))

    # --- a row moved.
    def two_meals(w):
        meal, item = w.row()
        dinner = w.meal("Cena", "20:00")
        w.add(dinner, 9003, 60)
        return (meal, item, dinner, *w.rows(dinner))

    menu = lambda r: f"/meal-items/{r[1]}/move"
    yield step("menu", 200, gets(two_meals, menu))
    yield step("menu of a plain visit", 200, gets(two_meals, menu, headers={}))
    yield step("menu with no other meal", 200, gets(row, menu))
    yield step("menu of a row that is not there", 404, gets(lambda w: (0, 999999), menu))
    yield step("menu of a row of another", 404, intruder(row, lambda other, r, at: other.ask(menu(r) + at, **htmx)))
    targets = {
        "to another day": lambda w, r: {"to_day": "4"}, "to its own day": lambda w, r: {"to_day": " 2 "},
        "to another meal": lambda w, r: {"meal_id": r[2]},
        "to a place in another meal": lambda w, r: {"meal_id": r[2], "ids": f"{r[1]},{r[3]}"},
    }
    for kind, (headers, want) in kinds.items():
        for label, form in targets.items():
            yield step(f"a row {label} from {kind}", want, sends(two_meals, menu, form, headers))
    for label, form, want in (
        ("a day past the week", lambda w, r: {"to_day": "7"}, 400), ("no day", lambda w, r: {"to_day": "x"}, 400),
        ("no meal", None, 400), ("ids that are none", lambda w, r: {"meal_id": r[2], "ids": "x"}, 400),
        ("a meal that is not there", {"meal_id": "999999"}, 404),
        ("an order that is not the rows", lambda w, r: {"meal_id": r[2], "ids": r[1]}, 409),
    ):
        yield step(f"a row moved with {label}", want, sends(two_meals, menu, form))
    yield step("a row that is not there, moved", 404, sends(nothing, "/meal-items/999999/move", {"to_day": "1"}))
    yield step("a row of another, moved", 404, intruder(
        row, lambda other, r, at: other.post(menu(r) + at, {"to_day": "4"}, **htmx)))

    def into_another(w):
        found = w.row()
        theirs = Week(another(w), w.start)
        answer = w.v.post(menu(found) + w.at, {"meal_id": theirs.meal()}, **htmx)
        return then_page(answer, w, theirs)

    yield step("a row moved to a meal of another", 404, into_another)

    # --- the variations of a recipe.
    customize = lambda r: f"/meal-items/{r[1]}/customize"
    reset = lambda r: f"/meal-items/{r[1]}/customize/reset"

    def customized(w):
        found = recipe_row(w)
        w.v.post(customize(found) + w.at, {"qty_9001": "123,45"})
        return found

    gone = lambda w: (0, 999999)
    def named(go, language):
        """Go's fields of the variations have no name of their own (DV-148): each takes its ingredient's."""
        body, count = re.subn(rb'(<span class="flex-1">([^<]*)</span>\s*<div[^>]*>\s*<input type="number" name="qty_\d+")',
                              rb'\1 aria-label="\2"', go[2])
        if not count or count != go[2].count(b'name="qty_'):
            fail(f"the fields of Go's variations are not those of DV-148: {go[2][:400]!r}")
        return (*go[:2], body)

    yield fixed(step("variations of a recipe", 200, gets(recipe_row, customize)), 200, named)
    yield fixed(step("variations of a recipe with variations", 200, gets(customized, customize)), 200, named)
    yield step("variations of a recipe of another that is private", 404, status_only(
        lambda w: w.v.ask("/meal-items/9001/customize", **htmx)))
    yield step("variations of an ingredient", 404, status_only(gets(row, customize)))
    yield step("variations of a row that is not there", 404, status_only(gets(gone, customize)))
    yield step("variations of a row of another", 404, intruder(
        recipe_row, lambda other, r, at: (other.ask(customize(r) + at, **htmx)[0], None, b"")))
    saved = {"qty_9001": "99,5", "qty_9003": "0", "qty_9004": "x", "qty_0": "5"}
    yield step("variations saved", 204, sends(recipe_row, customize, saved))
    yield step("variations taken back", 204, sends(customized, reset))
    for label, path in (("saved", customize), ("taken back", reset)):
        yield step(f"variations of a row that is not there, {label}", 404,
                   status_only(sends(gone, path, saved, page=False)))
        yield step(f"variations of a row of another, {label}", 404, intruder(
            customized, lambda other, r, at, p=path: (other.post(p(r) + at, saved, **htmx)[0], None, b"")))
    # Go takes them for a row that is no recipe, and fails on an ingredient that is not there.
    yield fixed(step("variations saved of an ingredient", 404, status_only(sends(row, customize, saved, page=False))),
                204, lambda go, language: (404, None, b""))
    yield fixed(step("variations with an ingredient that is not there", 400,
                     sends(recipe_row, customize, {"qty_999999": "5"}, page=False)),
                500, plain_text(400, "week.error.invalid_form"))

    # --- who eats how much.
    who = lambda r: f"/meal-items/{r[1]}/people"

    def set_by_hand(w):
        found = pieces(w)
        first, second = w.people()
        w.v.post(who(found) + w.at, {f"q_{first}": "1,5", f"skip_{second}": "1", "skip_owner": "1"}, **htmx)
        return found

    def with_cheat(w):
        found = w.row()
        w.cheat(found[0])
        return found

    millilitres = lambda w: w.row(9004, 90, qty_unit="ml")
    for label, setup in (("an ingredient", row), ("pieces", pieces), ("what was set by hand", set_by_hand),
                         ("millilitres", millilitres), ("a recipe", recipe_row), ("variations", customized),
                         ("a meal with a cheat", with_cheat)):
        yield step(f"who eats {label}", 200, gets(setup, who))
    yield step("who eats, a plain visit", 303, gets(row, who, headers={}))
    yield step("who eats a row that is not there", 404, gets(gone, who))
    yield step("who eats a row of another", 404, intruder(row, lambda other, r, at: other.ask(who(r) + at, **htmx)))

    def full(w, r):
        first, second = w.people()
        return {"q_owner": "3", "qty_unit": "g", f"q_{first}": "45,5", f"skip_{second}": "1"}

    for kind, (headers, want) in kinds.items():
        yield step(f"who eats, saved from {kind}", want, sends(pieces, who, full, headers))
    person = lambda at, value: lambda w, r: {f"q_{w.people()[at]}": value}
    for label, form, setup, want in (
        ("the owner skips", {"q_owner": "", "skip_owner": "1"}, row, 200), ("the owner eats 0", {"q_owner": "0"}, row, 200),
        ("the owner's quantity alone", {"q_owner": " 2,5 "}, pieces, 200),
        ("nothing", lambda w, r: {"q_owner": "", **{f"q_{p}": "" for p in w.people()}}, set_by_hand, 200),
        ("variations", full, customized, 200),
        ("a recipe", lambda w, r: {"q_owner": "1,5", f"q_{w.people()[0]}": "0"}, recipe_row, 200),
        ("a person of another", {"q_9001": "10"}, row, 200), ("a wrong quantity of the owner", {"q_owner": "x"}, row, 204),
        ("a wrong quantity of a person", person(0, "-1"), row, 204),
        ("a wrong unit", {"q_owner": "1", "qty_unit": "kg"}, row, 422),
    ):
        yield step(f"who eats, saved with {label}", want, sends(setup, who, form))
    yield step("who eats a row that is not there, saved", 404, sends(nothing, "/meal-items/999999/people", {"q_owner": "1"}))
    yield step("who eats a row of another, saved", 404, intruder(
        row, lambda other, r, at: other.post(who(r) + at, {"q_owner": "1", "skip_owner": "1"}, **htmx)))

    # --- a row whose ingredient is replaced.
    replace = lambda r: f"/meal-items/{r[1]}/replace"
    results = lambda r: f"/meal-items/{r[1]}/replace/results"
    for label, setup in (("grams", row), ("pieces", pieces), ("millilitres", millilitres)):
        yield step(f"replacing {label}", 200, gets(setup, replace))
        for query in ("q=", "q=prova", "q=stub&off=1", "q=rinominato&off=1", "q=zzzz", "q=8000000000019&off=1",
                      "q=8000000000057", "q=8999999999995&off=1"):
            yield step(f"replacing {label}, {query}", 200, gets(setup, results, f"&{query}"))
    yield step("replacing, a plain visit", 303, gets(row, replace, headers={}))
    for name, path in (("replacing", replace), ("the choices for", results)):
        yield step(f"{name} a row that is not there", 404, gets(gone, path))
        yield step(f"{name} a recipe", 404, gets(recipe_row, path))
        yield step(f"{name} a row of another", 404, intruder(
            row, lambda other, r, at, p=path: other.ask(p(r) + at, **htmx)))
    for kind, (headers, want) in kinds.items():
        for label, choice in (("an ingredient", "ing:9004"), ("a product", "off:8000000000026"), ("itself", "ing:9003")):
            yield step(f"replaced by {label} from {kind}", want, sends(pieces, replace, {"choice": choice}, headers))
    for label, choice in {
        "nothing": "", "a wrong choice": "x", "an id that is none": "ing:x", "no barcode": "off:",
        "an ingredient that is not there": "ing:999999", "an unknown barcode": "off:8999999999995",
        "a product without numbers": "off:8000000000033",
    }.items():
        for kind, (headers, want) in refused.items():
            yield step(f"replaced by {label} from {kind}", want,
                       sends(row, replace, {"choice": choice}, headers, page=kind != "htmx"))
    yield step("a row that is not there, replaced", 404, sends(nothing, "/meal-items/999999/replace", {"choice": "ing:9001"}))
    yield step("a row of another, replaced", 404, intruder(
        row, lambda other, r, at: other.post(replace(r) + at, {"choice": "ing:9001"}, **htmx)))

    # --- what is made on the fly.
    for query in ("", "?barcode=8999999999995", "?barcode=%20800000%200000019", "?barcode=abc"):
        yield step(f"/quick/ingredient{query}", 200, lambda w, q=query: w.v.ask(f"/quick/ingredient{q}", **htmx))
    yield step("/quick/recipe", 200, lambda w: w.v.ask("/quick/recipe", **htmx))

    def made(path, form):
        """With the header that says what was made."""
        def ask(w):
            answer = w.v.post(path, form(w) if callable(form) else form, **htmx)
            return (*answer[:2], answer[2] + (w.v.trigger or "").encode("latin-1"))
        return ask

    good = {"name": "Nuovo", "brand": " Marca ", "unit": "g", "kcal": "100,5", "protein": "1", "carbs": "2", "fat": "3",
            "unit_weight_g": ""}
    named = lambda what, w: f' {what} "è" \\ <b> {w.start} '
    yield step("an ingredient made", 204, made("/quick/ingredient", lambda w: {**good, "name": named("Pane", w)}))
    yield step("an ingredient made, with a code and a piece", 204, made("/quick/ingredient", lambda w: {
        **good, "name": named("Latte", w), "unit": "ml", "unit_weight_g": "40", "barcode": ean13(f"9{w.start:%Y%m%d}000")}))
    for label, change in {
        "a code that is taken": {"barcode": "8000000000057"}, "no name": {"name": " "}, "a long name": {"name": "x" * 201},
        "a wrong unit": {"unit": "kg"}, "no kcal": {"kcal": ""}, "wrong protein": {"protein": "x"},
        "negative carbs": {"carbs": "-1"}, "no fat": {"fat": " "}, "a piece of nothing": {"unit_weight_g": "0"},
        "a piece that is none": {"unit_weight_g": "x"},
    }.items():
        yield step(f"an ingredient with {label}", 200, made("/quick/ingredient", {**good, **change}))
    yield step("a recipe made", 204, made("/quick/recipe", lambda w: {"name": named("Zuppa", w), "servings": " 3 "}))
    yield step("a recipe with a name taken", 200, made("/quick/recipe", {"name": "Ricetta prova <&>", "servings": "1"}))
    for label, form in {
        "no name": {"name": "", "servings": "1"}, "a long name": {"name": "x" * 201, "servings": "1"},
        "no servings": {"name": "x", "servings": "0"}, "servings that are none": {"name": "x", "servings": "1.5"},
    }.items():
        yield step(f"a recipe with {label}", 200, made("/quick/recipe", form))

    at_limits = {**good, "brand": "b" * 200, "kcal": "10000", "protein": "1000", "carbs": "1000", "fat": "1000",
                 "unit_weight_g": "100000"}
    yield step("an ingredient at the limits", 204, made(
        "/quick/ingredient", lambda w: {**at_limits, "name": named("Limite", w)}))

    def huge(w):
        theirs = Week(Visitor(w.v.base, w.v.ip, {"lang": w.v.cookies["lang"]}), w.start)
        if theirs.v.post("/login", {"email": "huge@example.com", "password": password})[0] != 303:
            fail("no sign-in of the account with the huge recipe")
        return theirs.v.ask(f"/meals/{theirs.meal()}/picker{theirs.at}&kind=recipe", **htmx)

    def no_total(go, language):
        """Go writes the infinite total as the smallest whole number, and as +Inf for its script; the app in Rust
        writes 0 (DV-151)."""
        body, shown = re.subn(rb"--9[.,]223[.,]372[.,]036[.,]854[.,]775[.,]808", b"0", go[2])
        body, sent = re.subn(rb'data-kcal-each="(?:\+|&#43;)Inf"', b'data-kcal-each="0"', body)
        if not shown or not sent:
            fail(f"Go shows no infinite total: {go[2][-1500:]!r}")
        return (*go[:2], body)

    yield fixed(step("a recipe with a total past every number", 200, huge), 200, no_total)

    for path in ("/meal-cheat-items/1/delete", "/meal-items/1", "/meal-items/1/customize", "/meal-items/1/customize/reset",
                 "/meal-items/1/delete", "/meal-items/1/move", "/meal-items/1/people", "/meal-items/1/replace",
                 "/meals/1/cheat/clear", "/meals/1/cheat/items", "/meals/1/items", "/meals/1/items/reorder",
                 "/meals/1/people/1/skip", "/quick/ingredient", "/quick/recipe"):
        yield step(f"{path} without a token", 403, lambda w, p=path: w.v.ask(p, {"name": "x"}))

        def signed_out(w, p=path):
            w.v.post("/logout", {})
            return w.v.post(p, {"name": "x"})
        yield step(f"{path} of nobody", 303, signed_out)

    # --- what only Go takes (DV-149, DV-150). Last of the last language: from here on the data of the two
    # apps are not the same.
    if lang != "en":
        return
    for label, change in (("a long brand", {"brand": "b" * 201}), ("too many kcal", {"kcal": "10001"}),
                          ("too much protein", {"protein": "1001"}), ("too heavy a piece", {"unit_weight_g": "100001"})):
        yield fixed(step(f"an ingredient with {label}", 200, status_only(
            made("/quick/ingredient", lambda w, change=change: {**good, "name": named("Oltre", w), **change}))),
            204, lambda go, language: (200, None, b""))
    yield fixed(step("a cheat of too much", 422, status_only(
        sends(lunch, lambda m: f"/meals/{m[0]}/cheat/items",
              {"kind": "ingredient", "ref_id": "9001", "quantity": "100001"}, queued, page=False))),
        204, lambda go, language: (422, None, b""))

    def kept(w):
        """The quantities that are left of variations with one of too much."""
        found = recipe_row(w)
        w.v.post(customize(found) + w.at, {"qty_9001": "100001", "qty_9004": "10"})
        answer = w.v.ask(customize(found) + w.at, **htmx)
        rows = re.findall(rb'name="qty_(\d+)"[^>]*? value="([^"]*)"', answer[2])
        return (answer[0], None, b" ".join(k + b"=" + v for k, v in rows))

    def without_it(go, language):
        if sorted(go[2].split()) != [b"9001=100001.0", b"9004=10.0"]:  # in any order (DV-141)
            fail(f"Go keeps {go[2]!r}")
        return (200, None, b"9004=10.0")

    yield fixed(step("variations with a quantity of too much", 200, kept), 200, without_it)


def workout_steps(login, today, lang):
    """The water and the workouts of the account of the data set. Not here: errors of the database (DV-156) and
    numbers past an i64 in the dialog (DV-158)."""
    _, email, password = login
    monday = today - dt.timedelta(days=today.weekday())
    htmx = {"HX-Request": "true"}
    queued = {**htmx, "X-Week-Queue": "1"}
    kinds = {"htmx": (htmx, 200), "a plain form": ({}, 303), "the queue": (queued, 204)}
    numbers = itertools.count(2000 if lang == "it" else 3000)

    def step(name, want, ask):
        """`ask` gets a week of its own of the account, signed in."""
        start = monday + dt.timedelta(weeks=next(numbers))

        def run(v):
            if v.post("/login", {"email": email, "password": password})[0] != 303:
                fail(f"{name}: no sign-in")
            v.post("/language", {"lang": v.cookies["lang"], "next": "/"})
            v.ask("/")  # the message of the sign-in
            return ask(Week(v, start))
        return f"workout: {name}", want, run

    def fixed(one, old_status, new):
        """An intended difference: Go must answer `old_status`; `new(go, language)` is what replaces it."""
        def check(go, language):
            if go[0] != old_status:
                fail(f"{one[0]}: Go answers {go[0]}, not {old_status}: {go[2][:200]!r}")
            return new(go, language)
        one[2].go_fix = check
        return one

    def counted(one, go_count, new_count):
        """An intended difference in what is stored, told by a number."""
        def new(go, language):
            if go[2] != go_count:
                fail(f"{one[0]}: Go has {go[2]!r}, not {go_count!r}")
            return 200, None, new_count
        return fixed(one, 200, new)

    day = lambda w, n=2: str(w.start + dt.timedelta(days=n))

    def fields(w, on=2, **more):
        return {"activity_id": "1", "logged_at": day(w, on), "duration_minutes": "45", "at_time": "18:30", **more}

    def log(w, headers=htmx, on=2, **more):
        return w.v.post(f"/allenamento{w.at}", fields(w, on, **more), **headers)

    def ids(w):
        return re.findall(r"/allenamento/(\d+)/edit", w.page()[2].decode())

    def logged(w, **more):
        """One workout on the day: its id."""
        log(w, **more)
        [found] = ids(w)
        return found

    def then_page(answer, *weeks):
        """The answer, and after it what the weeks show."""
        return (*answer[:2], answer[2] + b"".join(w.page()[2] for w in weeks))

    def another(w):
        """Another account, in the same language."""
        other = Visitor(w.v.base, w.v.ip, {"lang": w.v.cookies["lang"]})
        other.post("/register", {"email": f"workout-{w.start}@example.com", "display_name": "Other",
                                 "password": "a made-up password"})
        other.ask("/")
        return other

    def intruder(path, form=None):
        """A workout of the account, what another sends about it, then what the owner sees."""
        def ask(w):
            found = logged(w)
            url = path.format(found) + w.at
            other = another(w)
            answer = other.ask(url, **htmx) if form is None else other.post(url, form, **htmx)
            return then_page(answer, w)
        return ask

    def refusal(one, status, with_day=True):
        """Go sends a refusal of these forms to the week with a redirect, which HTMX follows into the card or
        the dialog; the app in Rust loads the page instead, on the day asked for (DV-152)."""
        def new(go, language):
            if not go[1].startswith("/?start="):
                fail(f"{one[0]}: Go goes to {go[1]!r}")
            start = dt.date.fromisoformat(go[1].removeprefix("/?start="))
            return status, go[1] + (f"&day={start + dt.timedelta(days=2)}" if with_day else ""), b""
        return fixed(one, 303, new)

    def refused(label, ask, with_day=True):
        """`ask(w, headers)`, refused: what it answers, and the page after it."""
        for kind, headers, status in (("htmx", htmx, 204), ("a plain form", {}, 303)):
            yield refusal(step(f"{label} from {kind}", status, lambda w, h=headers: ask(w, h)), status, with_day)
            yield step(f"{label} from {kind}, page", 200, lambda w, h=headers: ask(w, h) and w.page())

    # The dialog of a new workout.
    dialog = lambda query, **headers: lambda w: w.v.ask(f"/week/workout{w.at}&{query(w)}", **headers)
    for label, query in {
        "": lambda w: "day=2", " by date": lambda w: f"date={day(w)}", " on Sunday": lambda w: "day=6",
        " with a recent one": lambda w: "day=2&activity=9501&minutes=30",
        " with an activity of another": lambda w: "day=2&activity=9500&minutes=30",
        " with words for numbers": lambda w: "day=2&activity=x&minutes=y",
    }.items():
        yield step(f"the dialog{label}", 200, dialog(query, **htmx))
    yield step("the dialog of a plain visit", 303, dialog(lambda w: "day=2"))
    yield step("the dialog of nobody", 303,
               lambda w: w.v.post("/logout", {}) and w.v.ask(f"/week/workout{w.at}&day=2", **htmx))
    for label, query in {"without a day": lambda w: "x=1", "past the week": lambda w: "day=7",
                         "of a date outside": lambda w: f"date={day(w, 7)}"}.items():
        yield step(f"the dialog {label}", 400, dialog(query, **htmx))

    def after_yesterday(w):
        log(w, on=1)
        log(w, on=1, activity_id="9501", duration_minutes="20", at_time="")
        return w.v.ask(f"/week/workout{w.at}&day=2", **htmx)

    yield step("the dialog after a day with workouts", 200, after_yesterday)

    # A new one.
    for label, more in {
        "": {}, " without a time": {"at_time": ""}, " at an early time": {"at_time": " 9:05 "},
        " of one's own": {"activity_id": " 9501 "}, " with a note": {"note": " a <b> "},
        " with a note at the limit": {"note": "è" * 200}, " of half a day": {"duration_minutes": "720"},
    }.items():
        for kind, (headers, want) in kinds.items():
            yield step(f"a workout{label} from {kind}", want, lambda w, m=more, h=headers: log(w, h, **m))
            yield step(f"a workout{label} from {kind}, page", 200,
                       lambda w, m=more, h=headers: log(w, h, **m) and w.page())
    yield step("a workout of another week", 200, lambda w: log(w, logged_at=day(w, -698)))
    for label, more, with_day in (
        ("without an activity", {"activity_id": ""}, True), ("with a word for an activity", {"activity_id": "x"}, True),
        ("of activity zero", {"activity_id": "0"}, True), ("of no activity", {"activity_id": "999999"}, True),
        ("of an activity of another", {"activity_id": "9500"}, True),
        ("without a date", {"logged_at": ""}, False), ("on a date that is none", {"logged_at": "2026-02-30"}, False),
        ("without minutes", {"duration_minutes": ""}, True), ("of no minutes", {"duration_minutes": "0"}, True),
        ("longer than the limit", {"duration_minutes": "721"}, True),
        ("of a minute and a half", {"duration_minutes": "1.5"}, True),
        ("at a time that is none", {"at_time": "25:00"}, True),
    ):
        yield from refused(f"a workout {label}", lambda w, h, m=more: log(w, h, **m), with_day)
    yield fixed(step("a refused workout from the queue", 422, lambda w: log(w, queued, duration_minutes="0")), 303,
                lambda go, language: (422, "text/plain; charset=utf-8", b"week.flash.invalid_duration\n"))
    def long_note(w):
        log(w, {}, note="x" * 201)
        stored = ids(w)
        for one in stored:  # what only Go has must not move the ids of the steps that follow
            w.v.post(f"/allenamento/{one}/delete{w.at}", {})
        return 200, None, str(len(stored)).encode()

    yield counted(step("a note past the limit", 200, long_note), b"1", b"0")

    # The dialog of a workout.
    def editing(headers, **more):
        return lambda w: w.v.ask(f"/allenamento/{logged(w, **more)}/edit{w.at}", **headers)

    def editing_of_nobody(w):
        found = logged(w)
        w.v.post("/logout", {})
        return w.v.ask(f"/allenamento/{found}/edit", **htmx)

    yield step("editing", 200, editing(htmx))
    yield step("editing one without a time", 200, editing(htmx, at_time="", activity_id="9501"))
    yield step("editing of a plain visit", 303, editing({}))
    yield step("editing of nobody", 303, editing_of_nobody)
    yield step("editing a workout of another", 404, intruder("/allenamento/{}/edit"))
    for id in ("999999", "x"):
        yield step(f"editing workout {id}", 404, lambda w, i=id: w.v.ask(f"/allenamento/{i}/edit{w.at}", **htmx))

    # A change.
    new = {"activity_id": "7", "duration_minutes": "90", "at_time": "6:15"}

    def change(w, headers, **more):
        return w.v.post(f"/allenamento/{logged(w)}{w.at}", {**new, **more}, **headers)

    for kind, (headers, want) in kinds.items():
        yield step(f"a change from {kind}", want, lambda w, h=headers: change(w, h))
        yield step(f"a change from {kind}, page", 200, lambda w, h=headers: change(w, h) and w.page())
    for label, more in (
        ("without an activity", {"activity_id": ""}), ("to an activity of another", {"activity_id": "9500"}),
        ("to no activity", {"activity_id": "999999"}), ("of no minutes", {"duration_minutes": "0"}),
        ("past the limit", {"duration_minutes": "721"}), ("to a time that is none", {"at_time": "x"}),
    ):
        yield from refused(f"a change {label}", lambda w, h, m=more: change(w, h, **m))
    yield step("a change of a workout of another", 404, intruder("/allenamento/{}", new))
    yield step("a change of a workout of another, not filled in", 404, intruder("/allenamento/{}", {}))
    for id in ("999999", "x"):
        yield step(f"a change of workout {id}", 404,
                   lambda w, i=id: w.v.post(f"/allenamento/{i}{w.at}", new, **htmx))

    # A removal.
    def remove(w, headers):
        return w.v.post(f"/allenamento/{logged(w)}/delete{w.at}", {}, **headers)

    for kind, (headers, want) in kinds.items():
        yield step(f"a removal from {kind}", want, lambda w, h=headers: remove(w, h))
        yield step(f"a removal from {kind}, page", 200, lambda w, h=headers: remove(w, h) and w.page())
    yield step("a removal of a workout of another", 404, intruder("/allenamento/{}/delete", {}))
    for id in ("999999", "x"):
        yield step(f"a removal of workout {id}", 404,
                   lambda w, i=id: w.v.post(f"/allenamento/{i}/delete{w.at}", {}, **htmx))

    # "As yesterday".
    def copy(w, headers, date=None, times=1):
        log(w, on=1)
        log(w, on=1, activity_id="9501", at_time="", note="n")
        for _ in range(times):
            answer = w.v.post(f"/allenamento/copy{w.at}", {"logged_at": day(w) if date is None else date}, **headers)
        return answer

    for kind, (headers, want) in kinds.items():
        yield step(f"as yesterday from {kind}", want, lambda w, h=headers: copy(w, h))
        yield step(f"as yesterday from {kind}, page", 200, lambda w, h=headers: copy(w, h) and w.page())
    yield step("as yesterday, twice", 200, lambda w: copy(w, htmx, times=2) and w.page())
    yield step("as an empty yesterday", 200,
               lambda w: w.v.post(f"/allenamento/copy{w.at}", {"logged_at": day(w)}, **htmx))
    for date in ("", "x"):
        yield from refused(f"as yesterday of the date {date!r}", lambda w, h, d=date: copy(w, h, d), False)

    def copy_of_another(w):
        log(w, on=1)
        answer = another(w).post(f"/allenamento/copy{w.at}", {"logged_at": day(w)}, **htmx)
        return then_page(answer, w)

    yield step("as yesterday of another account", 200, copy_of_another)

    # An activity of one's own.
    def activity(headers, **more):
        def ask(w):
            form = {"new_name": f"Arrampicata {w.start}", "new_kcal": "350,5", "logged_at": day(w),
                    "duration_minutes": "30", "at_time": "7:00", **more}
            return w.v.post(f"/allenamento/attivita{w.at}", form, **headers)
        return ask

    for label, more in {
        "": {}, " without minutes and time": {"duration_minutes": "", "at_time": ""},
        " with the smallest number": {"new_kcal": " 1 "}, " with the largest number": {"new_kcal": "2000"},
    }.items():
        yield step(f"an activity{label}", 200, activity(htmx, **more))
    if lang == "it":  # a name is made once
        yield step("an activity named as one of another", 200, activity(htmx, new_name=" Di un altro <b> "))
    yield step("an activity with a long name at the limit", 200,
               lambda w: activity(htmx, new_name=(f"{w.start} " + "è" * 60)[:60])(w))
    yield step("an activity from a plain form", 303, activity({}))
    yield step("an activity from a plain form, page", 200, lambda w: activity({})(w) and w.page())
    yield step("an activity without a date", 303, activity(htmx, logged_at=""))
    for label, more in {
        "without a name": {"new_name": " "}, "with a long name": {"new_name": "x" * 61},
        "without kcal": {"new_kcal": ""}, "with no kcal": {"new_kcal": "0"}, "past the limit": {"new_kcal": "2001"},
        "with kcal that are no number": {"new_kcal": "NaN"}, "with endless kcal": {"new_kcal": "inf"},
        "that is there already": {"new_name": "Mia <&\"'"},
    }.items():
        yield from refused(f"an activity {label}", lambda w, h, m=more: activity(h, **m)(w))

    # Water.
    water = lambda w, headers=htmx, **more: w.v.post("/water", {"date": day(w), "amount_ml": "250", **more}, **headers)
    undo = lambda w, **more: w.v.post("/water/delete-last", {"date": day(w), **more}, **htmx)
    for ml in ("200", "250", "500", "3000", "+5", "1"):
        yield step(f"{ml} ml of water", 200, lambda w, m=ml: water(w, amount_ml=m))
        yield step(f"{ml} ml of water, page", 200, lambda w, m=ml: water(w, amount_ml=m) and w.page())
    yield step("water from a plain form", 200, lambda w: water(w, {}))
    yield step("water of today", 200, lambda w: water(w, date=""))
    for ml in ("", "0", "3001", "-1", "1.5", " 250", "x"):
        yield step(f"water of {ml!r} ml", 400, lambda w, m=ml: water(w, amount_ml=m))
    for date in ("x", "2026-02-30", " 2026-02-03"):
        yield step(f"water on {date!r}", 400, lambda w, d=date: water(w, date=d))
        yield step(f"an undo on {date!r}", 400, lambda w, d=date: undo(w, date=d))
    yield step("the last water taken back", 200, lambda w: water(w) and water(w, amount_ml="500") and undo(w))
    yield step("the last water taken back, page", 200,
               lambda w: water(w) and water(w, amount_ml="500") and undo(w) and w.page())
    yield step("nothing to take back", 200, undo)

    def water_of_another(w):
        water(w)
        answer = another(w).post("/water/delete-last", {"date": day(w)}, **htmx)
        return then_page(answer, w)

    yield step("an undo of another account", 200, water_of_another)

    def multipart(w):
        water(w)
        body = f'--x\r\nContent-Disposition: form-data; name="date"\r\n\r\n{day(w)}\r\n--x--\r\n'.encode()
        return w.v.ask("/water/delete-last", body=body, **htmx, **{
            "Content-Type": "multipart/form-data; boundary=x", "X-CSRF-Token": w.v.token()})

    yield fixed(step("an undo in a multipart body", 400, multipart), 200, lambda go, language: (
        400, "text/plain; charset=utf-8", message(language, "week.error.invalid_date") + b"\n"))

    def broken(w):
        water(w)
        return w.v.ask("/water/delete-last", body=f"date={day(w)}&x=%G1".encode(), **htmx, **{
            "Content-Type": "application/x-www-form-urlencoded", "X-CSRF-Token": w.v.token()})

    yield fixed(step("an undo with a broken pair", 400, broken), 200, lambda go, language: (
        400, "text/plain; charset=utf-8", message(language, "week.error.invalid_date") + b"\n"))

    # The workouts in the goal of the day, off and on.
    def goal(w):
        log(w, duration_minutes="60")
        cards = []
        for on in ([], [("workouts_in_goal", "1")]):
            w.v.ask("/settings/workouts-in-goal", [("csrf_token", w.v.token()), ("workouts_in_goal", "0"), *on])
            answer = w.v.ask(f"/days/{day(w)}", **htmx)
            cards.append(re.sub(rb'name="csrf_token" value="[^"]*"', b'name="csrf_token" value=""', answer[2]))
        if cards[0] == cards[1]:
            fail("the workouts change nothing in the goal")
        return (*answer[:2], b"".join(cards))

    yield step("the workouts in the goal", 200, goal)

    # The API.
    def bearer(w):
        page = w.v.post("/settings/api-tokens", {"name": f"act {w.start}"})[2].decode()
        [token] = re.findall(r"nutreek_[0-9a-f]{64}", page)
        return f"Bearer {token}"

    yield step("the activities of the API", 200, lambda w: w.v.ask("/api/v1/activities", Authorization=bearer(w)))
    yield step("the activities without a token", 401, lambda w: w.v.ask("/api/v1/activities"))
    yield step("the activities with a wrong token", 401,
               lambda w: w.v.ask("/api/v1/activities", Authorization="Bearer x"))

    def api_water(ml):
        return lambda w: w.v.ask(
            "/api/v1/water", body=json.dumps({"date": day(w), "amount_ml": ml}).encode(), Authorization=bearer(w),
            **{"Content-Type": "application/json", "X-CSRF-Token": w.v.token()})

    yield step("water of the API at the limit", 201, api_water(100_000))
    yield fixed(step("water of the API past the limit", 400, api_water(100_001)), 201, lambda go, language: (
        400, "application/json", b'{"error":"amount_ml must be at most 100000"}\n'))

    for path in ("/allenamento", "/allenamento/attivita", "/allenamento/copy", "/allenamento/1",
                 "/allenamento/1/delete", "/water", "/water/delete-last"):
        yield step(f"{path} without a token", 403, lambda w, p=path: w.v.ask(p, {"date": day(w)}))
        yield step(f"{path} of nobody", 303,
                   lambda w, p=path: w.v.post("/logout", {}) and w.v.post(p, {"date": day(w)}))

    def many(w):
        """Copies of a day with 101 workouts, twice, onto an empty day."""
        for _ in range(2):
            w.v.post("/allenamento/copy?start=2001-02-05", {"logged_at": "2001-02-06"}, **htmx)
        card = w.v.ask("/days/2001-02-06", **htmx)[2].decode()
        return 200, None, str(len(re.findall(r"/allenamento/\d+/edit", card))).encode()

    # The last of all: what only Go stores moves the ids, and the day is empty only once.
    if lang == "en":
        yield counted(step("as yesterday of a long day", 200, many), b"202", b"100")


def shopping_steps(login, lang):
    """The shopping list of an account of its own: its page, its rows and what changes more of them at once.
    Not here: a cheat and a variation in the meals (DV-12, DV-52), and the answers of a shop (DV-168)."""
    email, password = "shop@example.com", login[2]
    monday = dt.date(2040, 1, 2)
    htmx = {"HX-Request": "true"}
    queued = {**htmx, "X-Shop-Queue": "1"}
    kinds = {"htmx": (htmx, 303), "a plain form": ({}, 303), "the queue": (queued, 204)}
    refused = {"htmx": (htmx, 204), "a plain form": ({}, 303), "the queue": (queued, 400)}
    numbers = itertools.count(0 if lang == "it" else 1000, 5)

    class List(Week):
        """A list of its own for a step, with four weeks for it, and what the browser does in it."""

        def show(self, query="", v=None, **headers):
            """Go makes the rows of the meals in the order of a map: here their ids are those of the ingredients."""
            answer = (v or self.v).ask(f"/shopping-list?week={self.start}{query}", **headers)
            rows = {}
            for ingredient, row in re.findall(rb'data-id="i(\d+)"[^>]*data-swipe-ignore="/shopping-list/items/(\d+)/', answer[2]):
                rows[row] = b"of-" + ingredient
            ids = rb'(/shopping-list/items/|shop-item-|shop-sheet-a|shop-menu-a|data-shop-check="items" data-id=")(\d+)'
            return (*answer[:2], re.sub(ids, lambda m: m[1] + rows[m[2]], answer[2]))

        def text(self):
            return self.v.ask(f"/shopping-list?week={self.start}")[2].decode()

        def id(self):
            return re.search(r"/shopping-list/(\d+)/user-items", self.text())[1]

        def item(self, ingredient=9101):
            """The id of the row of an ingredient."""
            return re.search(rf'data-id="i{ingredient}"[^>]*data-swipe-ignore="/shopping-list/items/(\d+)/', self.text())[1]

        def typed(self):
            """The ids of the items added by hand, in the order they were added."""
            return sorted(set(re.findall(r'data-id="u(\d+)"', self.text())), key=int)

        def post(self, path, headers=htmx, v=None, weeks=1, **form):
            return (v or self.v).post(f"/shopping-list/{path}?week={self.start}&weeks={weeks}", form, **headers)

        def type(self, description, quantity="", unit="g", headers=htmx, **more):
            return self.post(f"{self.id()}/user-items", headers, description=description, quantity=quantity, unit=unit, **more)

    def step(name, want, ask):
        """`ask` gets a list of its own of the account, signed in."""
        start = monday + dt.timedelta(weeks=next(numbers))

        def run(v):
            if v.post("/login", {"email": email, "password": password})[0] != 303:
                fail(f"{name}: no sign-in")
            v.post("/language", {"lang": v.cookies["lang"], "next": "/"})
            v.ask("/")  # the message of the sign-in
            return ask(List(v, start))
        return f"shopping: {name}", want, run

    def fixed(one, old_status, new):
        """An intended difference: Go must answer `old_status`; `new(go, language)` is what replaces it."""
        def check(go, language):
            if go[0] != old_status:
                fail(f"{one[0]}: Go answers {go[0]}, not {old_status}: {go[2][:200]!r}")
            return new(go, language)
        one[2].go_fix = check
        return one

    def all_of(answers):
        """More answers in one step: where each goes and what it says, then the last."""
        answers = list(answers)
        texts = [f"\n[{status} {to}] ".encode() + body for status, to, body in answers]
        return (*answers[-1][:2], b"".join(texts))

    def not_found(answer):
        """Go draws its page of the 404 in the layout; not built yet (DV-98)."""
        return (answer[0], None, b"") if answer[0] == 404 else answer

    def food(w):
        """The meals of the week, one row of every kind, and of the second and fourth week."""
        meal = w.meal()
        for ref, quantity, more in ((9101, 125, {}), (9103, 3, {"qty_unit": "pz"}), (9104, 90.5, {}), (9105, "200", {}),
                                    (9106, 1400, {})):
            w.add(meal, ref, quantity, **more)
        w.add(meal, 9100, 2, "recipe")
        for after, ref, quantity in ((1, 9102, 5.25), (3, 9101, 1000)):
            Week(w.v, w.start + dt.timedelta(weeks=after)).row(ref, quantity)

    def a_list(w):
        """With items added by hand, and rows of each kind in the cart and set aside."""
        food(w)
        for what in (("Pellicola", "1,5", "pz"), ("Aceto <b>&\"'", "750", "ml"), ("Candele",), ("LATTE", "2", "pz"),
                     ("Tovaglioli", "12.345")):
            w.type(*what)
        typed = w.typed()
        for path, field in ((f"items/{w.item(9105)}/toggle", "checked"), (f"items/{w.item(9106)}/ignore", "ignored"),
                            (f"user-items/{typed[0]}/toggle", "checked"), (f"user-items/{typed[1]}/ignore", "ignored")):
            w.post(path, **{field: "1"})
        return typed

    # --- the page.
    def past(w):
        old = List(w.v, dt.date(2001, 2, 5))
        latest = List(w.v, dt.date(2001, 1, 29))
        first = List(w.v, dt.date(2001, 1, 1))
        return all_of((old.show(), latest.show(), first.show()))

    yield step("lists of the past", 200, past)

    def empty(w):
        return all_of((w.show(), w.show("&check=1"), w.v.ask("/shopping-list?week="), w.v.ask("/shopping-list"), w.show("&weeks=5"),
                       w.show("&weeks=x"), w.v.ask("/shopping-list?week=2040-13-01"),
                       w.v.ask(f"/shopping-list?week=+{w.start + dt.timedelta(days=3)}+&weeks=+2+")))

    yield step("nothing to buy", 200, empty)

    def weeks(w):
        food(w)
        answers = [w.show(f"&weeks={n}") for n in (1, 2, 3, 4)]
        return all_of((*answers, w.show(), w.show("&weeks=1", **{"X-Shop-Refresh": "1"}), w.show("&weeks=2")))

    yield step("one to four weeks", 200, weeks)

    def groupings(w):
        typed = a_list(w)
        if len(typed) != 5:
            fail(f"the list has {len(typed)} items added by hand")
        answers = []
        for kind, (headers, _) in kinds.items():
            for group in ("category", "custom", "none"):
                answers += [w.post("grouping", headers, group=group), w.show(), w.show("&check=1")]
        answers += [w.post("grouping", group="custom"),
                    w.post(f"{w.id()}/order", ids=f"u{typed[4]},i9104,,x,i0,u9100,i9104,i9101,u{typed[1]}"), w.show(),
                    w.post(f"{w.id()}/order", ids="i9103"), w.show(), w.post(f"{w.id()}/order", ids=""), w.show(),
                    w.show("&weeks=1", **{"X-Shop-Refresh": "1"}), w.post("grouping", group="none")]
        page = b"".join(a[2] for a in answers)
        for what in ("data-shop-acc=\"skipped\"", "data-shop-acc=\"cart\"", "shop-price", "shop-out", "data-similar",
                     "hh-dot", "data-shop-group", "data-shop-grip", "chip-warn", "data-prices-notice", "Dispensa"):
            if what.encode() not in page:
                fail(f"no {what} in the lists")
        return all_of(answers)

    yield step("the groupings and an order", 303, groupings)
    yield step("a wrong grouping", 400, lambda w: w.post("grouping", group="name"))

    def all_in_cart(w):
        w.row(9101, 60)
        w.type("Pellicola")
        w.post(f"items/{w.item()}/toggle", checked="1")
        half = w.show()
        w.post(f"user-items/{w.typed()[0]}/toggle", checked="1")
        done = w.show()
        w.post(f"items/{w.item()}/ignore", ignored="1")
        w.post(f"user-items/{w.typed()[0]}/ignore", ignored="1")
        return all_of((half, done, w.show()))

    yield step("everything in the cart, then set aside", 200, all_in_cart)

    # --- the state of a row.
    for action, field in (("toggle", "checked"), ("ignore", "ignored")):
        for kind, (headers, want) in kinds.items():
            def states(w, action=action, field=field, headers=headers):
                w.row(9101, 60)
                w.type("Pellicola")
                rows = (f"items/{w.item()}", f"user-items/{w.typed()[0]}")
                answers = []
                for form in ({field: "1"}, {field: "1"}, {field: "0"}, {}, {}, {field: "0"}, {field: "1"}):
                    answers += [w.post(f"{row}/{action}", headers, **form) for row in rows] + [w.show()]
                wrong = [w.post(f"{row}/{action}", headers, **{field: "x"}) for row in rows]
                return all_of((*answers, *wrong, w.show(), w.post(f"{rows[0]}/{action}", headers, **{field: "0"})))
            yield step(f"{action} from {kind}", want, states)

    def body(w, path, data, kind="application/x-www-form-urlencoded"):
        return w.v.ask(f"/shopping-list/{path}?week={w.start}&weeks=1", body=data.encode(), **htmx,
                       **{"Content-Type": kind, "X-CSRF-Token": w.v.token()})

    # What is not read does not stand for "flip it" (DV-160).
    for action, says in (("toggle", b"shopping: checked must be 0 or 1\n"), ("ignore", b"ignored must be 0 or 1\n")):
        def multipart(w, action=action):
            w.row(9101, 60)
            field = "checked" if action == "toggle" else "ignored"
            data = f'--x\r\nContent-Disposition: form-data; name="{field}"\r\n\r\n1\r\n--x--\r\n'
            return body(w, f"items/{w.item()}/{action}", data, "multipart/form-data; boundary=x")
        yield fixed(step(f"{action} in a multipart body", 400, multipart), 303,
                    lambda go, language, says=says: (400, "text/plain; charset=utf-8", says))

    # --- what the user writes.
    typed_wrong = {"nothing": "", "a word": "x", "zero": "0", "less than zero": "-1", "too much": "100000.01", "nan": "NaN",
                   "infinity": "Infinity", "past every number": "1e999"}

    def quantities(headers):
        def ask(w):
            w.row(9103, 2, qty_unit="pz")
            answers = []
            for q, unit in (("200", "g"), ("2,5", "pz"), ("4", "pz"), (" 7.25 ", "ml"), ("100000", "g"), ("0.001", "x")):
                answers += [w.post(f"items/{w.item(9103)}/quantity", headers, quantity=q, qty_unit=unit), w.show()]
            return all_of((*answers, w.post(f"items/{w.item(9103)}/quantity", headers, quantity="120", qty_unit="g")))
        return ask

    def wrong_quantities(headers):
        def ask(w):
            w.row(9103, 2, qty_unit="pz")
            answers = []
            for q in typed_wrong.values():
                answers += [w.post(f"items/{w.item(9103)}/quantity", headers, quantity=q, qty_unit="g"), w.show()]
            return all_of((*answers, w.post(f"items/{w.item(9103)}/quantity", headers, quantity="100000", qty_unit="pz"),
                           w.show(), w.post(f"items/{w.item(9103)}/quantity", headers)))
        return ask

    for kind in kinds:
        yield step(f"a quantity corrected from {kind}", kinds[kind][1], quantities(kinds[kind][0]))
        yield step(f"a wrong quantity from {kind}", refused[kind][1], wrong_quantities(refused[kind][0]))

    def additions(headers):
        def ask(w):
            food(w)
            answers = []
            for form in (("Pellicola",), (" Aceto ", "1,5", "ml"), ("latte", "300", "ml"), ("UOVA FRESCHE", "2", "pz"),
                         ("Pane", "3", "pz"), ("riso <b>&\"'", "20"), ("è" * 200, "100000", "x"), ("Pellicola", "1")):
                answers += [w.type(*form, headers=headers), w.show()]
            again = [w.type("Pane", "50", "g", headers, cid=cid) for cid in ("a", "a", "b", "è" * 32)]
            return all_of((*answers, *again, w.show(), w.type("Pane", "50", "g", headers, cid="b")))
        return ask

    def wrong_additions(headers):
        def ask(w):
            answers = [w.type(*form, headers=headers) for form in (("",), ("  ", "2"), ("è" * 201,), ("", "x"))]
            answers += [w.type("Pane", q, headers=headers) for q in list(typed_wrong.values())[1:]]
            return all_of((*answers, w.show(), w.type("", headers=headers)))
        return ask

    def edits(headers):
        def ask(w):
            w.type("Pellicola", "3", "pz")
            row = f"user-items/{w.typed()[0]}/edit"
            answers = []
            for form in ({"description": " Aceto ", "quantity": "1,5", "qty_unit": "ml"}, {"description": "Pane"},
                         {"description": "Pane", "quantity": "2", "qty_unit": "x"},
                         {"description": "Pane", "quantity_text": " un mazzo "}, {"description": "Pane", "quantity_text": "3 pz"},
                         {"description": "è" * 200, "quantity_text": "è" * 200}, {"description": "Pane", "quantity_text": ""}):
                answers += [w.post(row, headers, **form), w.show()]
            return all_of((*answers, w.post(row, headers, description="Riso", quantity="100000", qty_unit="pz")))
        return ask

    def wrong_edits(headers):
        def ask(w):
            w.type("Pellicola", "3", "pz")
            row = f"user-items/{w.typed()[0]}/edit"
            forms = [{}, {"description": " "}, {"description": "è" * 201},
                     {"description": "Pane", "quantity_text": "è" * 201}]
            forms += [{"description": "Pane", "quantity": q} for q in list(typed_wrong.values())[1:]]
            answers = [w.post(row, headers, **form) for form in forms]
            return all_of((*answers, w.show(), w.post(row, headers, description="", quantity="x")))
        return ask

    def deletions(headers):
        def ask(w):
            for name in ("Pellicola", "Aceto"):
                w.type(name)
            first, second = w.typed()
            return all_of((w.post(f"user-items/{first}/delete", headers), w.show(),
                           w.post(f"user-items/{first}/delete", headers), w.post(f"user-items/{second}/delete", headers),
                           w.show(), w.post(f"items/{second}/toggle", headers, checked="1"), w.type("Pane", headers=headers)))
        return ask

    for name, right, wrong in (("added", additions, wrong_additions), ("changed", edits, wrong_edits)):
        for kind in kinds:
            yield step(f"items {name} from {kind}", kinds[kind][1], right(kinds[kind][0]))
            yield step(f"wrong items {name} from {kind}", refused[kind][1], wrong(refused[kind][0]))
    for kind, (headers, want) in kinds.items():
        yield step(f"items deleted from {kind}", want, deletions(headers))
    yield step("an item with an id of the queue that is too long", 400,
               lambda w: w.type("Pane", headers=queued, cid="x" * 65))

    def grown(w):
        """Go adds without a bound (DV-159)."""
        w.row(9101, 99_999)
        for _ in range(8):  # with what the three people need, the last goes past 1,000,000
            w.type("Riso <b>&\"'", "100000")
        rows = re.findall(r'data-id="([iu])\d+"', w.text())
        for item in w.typed():  # or the ids of the next items differ
            w.post(f"user-items/{item}/delete")
        return 200, None, " ".join(sorted(rows)).encode()

    yield fixed(step("a row grown past the limit", 200, grown), 200, lambda go, language: (
        (200, None, b"i u") if go[2] == b"i" else fail(f"Go has {go[2]!r}")))

    # --- the suggestions.
    def suggestions(w):
        queries = ("", "?description=", "?description=s", "?description=sa", "?description=+SAPO+", "?description=as",
                   "?description=%C3%A8", "?description=%25%25", "?description=riso+%3Cb", "?description=zzzz",
                   "?description=" + "a" * 201, "?description=ba", "?description=ol", "?description=ca")
        return all_of(w.v.ask(f"/shopping-list/suggest{q}", **htmx) for q in queries)

    yield step("suggestions", 200, suggestions)

    # --- the list worked out again, and the notice about the prices.
    def again(w):
        food(w)
        w.type("Pellicola")
        w.post(f"items/{w.item()}/toggle", checked="1")
        w.post(f"items/{w.item(9106)}/ignore", ignored="1")
        w.row(9106, 40)
        w.row(9102, 40)
        answers = []
        for headers in (htmx, {}):
            answers += [w.post("generate", headers), w.show(), w.show()]
        return all_of((*answers, w.post("generate", {}, weeks=2), w.show(), w.post("generate", {}, weeks=9)))

    yield step("worked out again", 303, again)

    def notice(w):
        w.row(9101, 60)
        w.show()
        return all_of((w.post("prices-notice", {}, forever="0"), w.show(), w.post("prices-notice", {}), w.show()))

    yield step("the notice closed for the visit", 200, notice)

    # --- two rows merged, or kept apart.
    def merges(w):
        """Each kind, shown, undone, and undone again."""
        food(w)
        for what in (("Pellicola", "1,5", "pz"), ("Pellicola fine", "2.25", "pz"), ("Uova", "2", "pz"), ("Latte fresco", "0,3", "ml")):
            w.type(*what)
        one, two, eggs, milk = (f"u{i}" for i in w.typed())
        mine, answers = w.id(), []
        for keep, drop, headers in (("i9103", "i9104", htmx), ("i9104", "i9103", {}), ("i9103", eggs, queued), ("i9105", milk, htmx),
                                    (one, two, {})):
            answers += [w.post(f"{mine}/merge", headers, keep=keep, drop=drop), w.show("&weeks=1", **{"X-Shop-Refresh": "1"}),
                        w.show(), w.show()]
            if answers[-4][0] != 303 or b"toast-undo" not in answers[-2][2]:
                fail(f"{drop} was not merged into {keep}: {answers[-4][:2]}")
            answers += [w.post(f"{mine}/merge/undo", headers), w.show(), w.post(f"{mine}/merge/undo", headers), w.show()]
        w.post(f"{mine}/merge", keep="i9103", drop="i9104")
        return all_of((*answers, w.v.ask(f"/shopping-list?week={w.start + dt.timedelta(weeks=2)}"), w.show("&check=1")))

    yield step("rows merged, and the merge undone", 200, merges)

    def wrong_merges(w):
        food(w)
        w.type("Pellicola", "2", "pz")
        w.type("Candele")
        (film, candles), mine, answers = w.typed(), w.id(), []
        for headers, _ in refused.values():
            for keep, drop in (("i9101", "i9105"), (f"u{film}", "i9101"), ("i9101", f"u{film}"), ("i9101", f"u{candles}"),
                               (f"u{film}", f"u{candles}"), ("i9101", "i9101"), ("i09101", "i9103"), ("i9101", "i9999999"), ("", "")):
                answers.append(w.post(f"{mine}/merge", headers, keep=keep, drop=drop))
            answers += [w.show(), w.post(f"{mine}/merge/undo", headers), w.show()]
        return all_of((*answers, w.post(f"{mine}/merge/undo", queued)))

    yield step("rows that do not merge", 400, wrong_merges)

    def apart(w):
        food(w)
        mine, before = w.id(), w.show()
        answers = [w.post(f"{mine}/similar/dismiss", headers, a="i9104", b="i9103") for headers, _ in kinds.values()]
        after = w.show()
        if before[2].count(b"similar/dismiss") <= after[2].count(b"similar/dismiss"):
            fail("the similar rows are not kept apart")
        wrong = [w.post(f"{mine}/similar/dismiss", headers, a="i9104", b=b) for headers, _ in kinds.values() for b in ("", "x", "i05")]
        return all_of((before, *answers, after, *wrong))

    yield step("similar rows kept apart", 400, apart)

    # --- the copy of past items, and the check before shopping.
    def many(w, path, pairs, headers=htmx):
        """A form with more fields of one name."""
        form = [("csrf_token", w.v.token()), *pairs]
        return w.v.ask(f"/shopping-list/{path}?week={w.start}&weeks=1", body=urllib.parse.urlencode(form).encode(), **headers)

    def copies(w):
        w.row(9101, 60)
        w.type("Pellicola")
        mine, [film], answers = w.id(), w.typed(), []
        for headers, ids in ((htmx, (9107, 9103, 9101, "x", 9101)), ({}, (9105, 9100, 9104, film, 999999, 0, -1)), (queued, (9108, 9109)),
                             (htmx, (9101, 9103)), (htmx, (*[999999] * 100, 9102))):
            answers += [many(w, f"{mine}/copy", [("item", i) for i in ids], headers), w.show()]
        for headers, _ in refused.values():
            answers += [many(w, f"{mine}/copy", pairs, headers) for pairs in ((), [("item", "x"), ("item", "-1")])] + [w.show()]
        return all_of((*answers, body(w, f"{mine}/copy", "item=9102&x=%G1"), w.show()))

    yield step("items of past lists copied", 200, copies)

    def answered(*rows):
        """The fields of the check: a key, its answer, and what there is at home."""
        fields = []
        for key, state, *have in rows:
            fields += [("row", key), (f"st-{key}", state), *zip((f"have-{key}", f"unit-{key}"), have)]
        return fields

    def checks(w):
        typed, mine, answers = [f"u{i}" for i in a_list(w)], w.id(), []
        for headers, rows in (
            (htmx, (("i9101", "have"), ("i9103", "some", "2", "pz"), ("i9104", "some", "100000", "g"), ("i9105", "need"), ("i9106", "need"),
                    (typed[0], "some", "0,25", "pz"), (typed[1], "need"), (typed[2], "have"), (typed[4], "some", "12.345", "g"))),
            ({}, (("i9103", "some", " 60.5 ", " g "), ("i9103", "have"), ("i9101", "need"), ("i999999", "some", "x", "g"), ("u9100", "have"))),
            (queued, ((typed[1], "some", "250.5", "ml"),)), (htmx, ())):
            answers += [many(w, f"{mine}/precheck", answered(*rows), headers), w.show(), w.show("&check=1")]
        long = answered(*[("i999999", "need")] * 500, ("x", "x"))
        return all_of((*answers, many(w, f"{mine}/precheck", long)))

    yield step("the check before shopping", 303, checks)

    def wrong_checks(w):
        typed, mine, answers = [f"u{i}" for i in a_list(w)], w.id(), []
        wrong = [("i9103", ""), ("i9103", "all"), ("i05", "have"), ("x", "need"), ("i9103", "some"), ("i9103", "some", "1", "ml"),
                 ("i9103", "some", "1", ""), ("i9101", "some", "1", "pz"), (typed[2], "some", "1", "g"), (typed[0], "some", "1", "g")]
        wrong += [("i9103", "some", q, "g") for q in typed_wrong.values()]
        for headers, _ in refused.values():  # a right answer before the wrong one is not saved either
            for row in wrong if headers is queued else wrong[::4]:
                answers.append(many(w, f"{mine}/precheck", answered(("i9104", "some", "10", "g"), row), headers))
            answers.append(w.show("&check=1"))
        return all_of((*answers, w.show()))

    yield step("the check before shopping refused", 200, wrong_checks)

    def broken_check(w):
        w.row(9101, 60)
        data = f"csrf_token={urllib.parse.quote(w.v.token())}&row=i9101&st-i9101=have&row=%G1"
        return w.v.ask(f"/shopping-list/{w.id()}/precheck?week={w.start}&weeks=1", body=data.encode(), **htmx)

    # An answer that is not read must not leave the others to be saved alone (DV-160).
    yield fixed(step("a check before shopping with a broken pair", 204, broken_check), 303, lambda go, language: (
        204, go[1] + "&check=1", b""))

    # A form that is not read changes nothing (DV-160).
    for path, fields, status in (("merge", {"keep": "i9103", "drop": "i9104"}, 204), ("similar/dismiss", {"a": "i9103", "b": "i9104"}, 400),
                                 ("copy", {"item": "9101"}, 204), ("precheck", {"row": "i9103", "st-i9103": "have"}, 204)):
        def unread(w, path=path, fields=fields):
            food(w)
            mine, rows = w.id(), lambda: re.findall(r'data-id="[iu]\d+"|is-ignored|similar/dismiss', w.text())
            before = rows()
            data = "".join(f'--x\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n' for k, v in fields.items()) + "--x--\r\n"
            answer = body(w, f"{mine}/{path}", data, "multipart/form-data; boundary=x")
            if answer[0] != 303 and rows() != before:
                fail(f"{path} was refused, and changed the list")
            for item in w.typed():  # what Go copied would be a past list for the steps after this
                w.post(f"user-items/{item}/delete")
            return answer

        def refusal(go, language, path=path):
            if path == "similar/dismiss":
                return 400, "text/plain; charset=utf-8", b"ids non valido\n" if language == "it" else b"invalid ids\n"
            return 204, go[1] + "&check=1" * (path == "precheck"), b""
        yield fixed(step(f"{path} in a multipart body", status, unread), 303, refusal)

    def prices(w):
        """The token of the shop is one that does not open: Go cannot ask it either."""
        mine = w.id()
        answers = [w.post(f"{mine}/prices", {}), w.show()]
        w.row(9101, 60)
        w.show()
        for headers, _ in kinds.values():
            answers += [w.post(f"{mine}/prices", headers), w.show()]
        return all_of(answers)

    yield step("prices asked again", 200, prices)

    # --- the lists and the rows of another, and those that are not there.
    def another(w):
        other = Visitor(w.v.base, w.v.ip, {"lang": w.v.cookies["lang"]})
        other.post("/register", {"email": f"list-{w.start}@example.com", "display_name": "Other",
                                 "password": "a made-up password"})
        other.ask("/")
        return other

    def theirs(w):
        """Each form from another account, then for a row that is not there, then what the owner sees."""
        w.row(9101, 60)
        w.type("Pellicola", "3", "pz")
        other, mine, item, typed = another(w), w.id(), w.item(), w.typed()[0]
        answers = []
        for headers in (htmx, {}, queued):
            for a, i, u in ((mine, item, typed), ("999999", "999999", "999999"), ("0", "0", "-1")):
                for path, form in (
                    (f"items/{i}/toggle", {"checked": "1"}), (f"items/{i}/ignore", {}), (f"items/{i}/quantity", {"quantity": "5"}),
                    (f"user-items/{u}/toggle", {}), (f"user-items/{u}/ignore", {"ignored": "1"}),
                    (f"user-items/{u}/edit", {"description": "Preso"}), (f"user-items/{u}/delete", {}),
                    (f"{a}/user-items", {"description": "Preso", "cid": "mine"}), (f"{a}/order", {"ids": "i9101"}),
                    (f"{a}/copy", {"item": "9101"}), (f"{a}/merge", {"keep": "i9101", "drop": "i9103"}), (f"{a}/prices", {}),
                    (f"{a}/similar/dismiss", {"a": "i9101", "b": "i9103"}), (f"{a}/precheck", {"row": "i9101", "st-i9101": "have"})):
                    answers.append(not_found(w.post(path, headers, other, **form)))
        kinds_of = {a[0] for a in answers}
        if kinds_of != {404}:
            fail(f"the rows of another: {kinds_of}")
        # A form of their own list may name rows of another: they are left out, or refused.
        their_list = w.show(v=other)
        a = re.search(rb"/shopping-list/(\d+)/user-items", their_list[2])[1].decode()
        answers += [w.post(f"{a}/order", v=other, ids=f"u{typed},i9101"), w.post(f"{a}/copy", v=other, item=typed),
                    w.post(f"{a}/merge", v=other, keep="i9101", drop=f"u{typed}"), w.post(f"{mine}/merge/undo", v=other),
                    w.post(f"{a}/similar/dismiss", v=other, a=f"u{typed}", b="i9101"),
                    w.post(f"{a}/precheck", v=other, row=f"u{typed}", **{f"st-u{typed}": "have"}),
                    their_list, w.show(v=other), w.show()]
        return all_of(answers)

    yield step("the lists and the rows of another", 200, theirs)
    yield step("ids that are no numbers", 404, lambda w: all_of(not_found(w.post(path, checked="1")) for path in (
        "items/x/toggle", "items/x/ignore", "items/x/quantity", "user-items/x/toggle", "user-items/x/ignore",
        "user-items/x/edit", "user-items/x/delete", "x/user-items", "99999999999999999999/order", "x/copy", "x/merge",
        "x/merge/undo", "x/precheck", "x/prices", "x/similar/dismiss")))

    def long_order(w):
        w.type("Pellicola")
        return all_of((w.post(f"{w.id()}/order", ids=",".join(["u1"] * 2000)), w.post(f"{w.id()}/order", ids=",".join(["u1"] * 2001))))

    yield step("an order at the limit and past it", 400, long_order)

    def for_good(w):
        w.row(9101, 60)
        return all_of((w.post("prices-notice", {}, forever="1"), w.show()))

    if lang == "en":  # the last: after it no list of the account has the notice
        yield step("the notice closed for good", 200, for_good)


def enter(v, email, password):
    """Signs in, and keeps the language."""
    if v.post("/login", {"email": email, "password": password})[0] != 303:
        fail(f"no sign-in of {email}")
    v.post("/language", {"lang": v.cookies["lang"], "next": "/"})
    v.ask("/")  # the message of the sign-in
    return v


def beside(v, email, password):
    """Another account, beside the one of `v`."""
    return enter(Visitor(v.base, v.ip, {"lang": v.cookies["lang"]}), email, password)


def all_of(answers):
    """More answers in one step: where each goes and what it says, then the last."""
    answers = list(answers)
    return (*answers[-1][:2], b"".join(f"\n[{status} {to}] ".encode() + body for status, to, body in answers))


def not_found(answer):
    """Go draws its page of the 404 in the layout; not built yet (DV-98)."""
    return (answer[0], None, b"") if answer[0] == 404 else answer


def unchanged(email, password, read, ask):
    """Refused or not, `ask` leaves the pages `read` of another account as they were."""
    def run(v):
        other = beside(v, email, password)
        before = [other.ask(page) for page in read]
        answer = ask(v)
        after = [other.ask(page) for page in read]
        if [page[0] for page in before] != [200] * len(read) or any(
                differences(f"{page} of another", a, b, False) for page, a, b in zip(read, before, after)):
            fail(f"the data of {email} changed")
        return all_of((*after, answer))
    return run


def send(v, path, form, **headers):
    body = urllib.parse.urlencode({"csrf_token": v.token(), **form}, doseq=True)
    return v.ask(path, body=body.encode(), **{"Content-Type": FORM, **headers})


def ingredient_steps(login, lang):
    """The library of ingredients, for an account that made some, for one that made others, for the owner and for
    one without categories. Not here: the import of a product, which is P13 (DV-170)."""
    password = login[2]
    lia, ugo, owner, bare = "library@example.com", "others@example.com", login[1], "huge@example.com"
    everybody = {"who made some": lia, "who made others": ugo, "the owner": owner, "one without categories": bare}

    also = lambda v, email: beside(v, email, password)

    def step(name, want, ask, email=lia):
        return f"ingredients: {name}", want, lambda v: ask(enter(v, email, password))

    def pages(*paths):
        def ask(v):
            answers = [not_found(v.ask(path)) for path in paths]
            if any(status == 429 for status, *_ in answers):
                fail("the limit of the searches answered in place of a page")
            return all_of(answers)
        return ask

    # --- the list and the search.
    for name, email in everybody.items():
        yield step(f"the list of {name}", 200, pages(
            "/ingredients", "/ingredients?page=2", "/ingredients?q=libreria", "/ingredients?src=mine&page=3",
            "/ingredients?category=9201", "/ingredients?q=stub"), email)
    yield step("pages and filters", 200, pages(*(f"/ingredients?{query}" for query in (
        "page=99", "page=99999999999999999999", "page=0", "page=-1", "page=x", "src=off", "src=x", "src=mine&page=2", "category=9201", "category=9203",
        "category=999999", "category=x", "category=-1", "category=9201&allergen=1", "allergen=1", "allergen=999999&page=2",
        "allergen=1&src=mine", "src=off&allergen=1", "category=9202&page=2"))))
    texts = ("q=libreria", "q=LIBRERIA&src=mine", "q=libreria&src=off", "q=stub", "q=stub&src=off", "q=stub&src=mine",
             "q=stub&category=9201", "q=zzzz", "q=zzzz&src=off", "q=+avena+", "q=libreria&category=9202", "q=dispensa",
             "q=libreria&allergen=1&src=mine", "q=farro&page=2", "q=8000000000088", "q=8000000000088&category=9201",
             "q=8000000000088&category=9202", "q=8000000000088&src=off", "q=8000000000019", "q=8000000000019&src=mine",
             "q=8999999999995", "q=8000000000033", "q=%3Cb%3E%22%27%26%2B%25+~*%23", "q=rinominato")
    yield step("searches", 200, pages(*(f"/ingredients?{q}" for q in texts)))
    for off in ("", "&off=1"):
        yield step(f"live searches{off}", 200, pages(*(f"/ingredients/search?{q}{off}" for q in texts)))
    yield step("live search of nothing", 200, pages(
        "/ingredients/search", "/ingredients/search?q=&off=1&page=2", "/ingredients/search?src=off",
        "/ingredients/search?q=stub&off=true", "/ingredients/search?q=stub&off=yes", "/ingredients/search?category=9201"))

    # --- the form.
    for name, email in everybody.items():
        yield step(f"the forms of {name}", 200, pages(
            "/ingredients/new", *(f"/ingredients/{i}/edit" for i in range(9201, 9208))), email)
    yield step("the form of no ingredient", 404, pages(
        "/ingredients/x/edit", "/ingredients/0/edit", "/ingredients/999999/edit"))

    good = {"name": " Libreria nuovo <b>&\"' ", "brand": " Marca ", "unit": "g", "kcal": "100,5", "protein": "1.25",
            "carbs": "2", "fat": "0", "unit_weight_g": "", "default_quantity": "", "category_id": "", "fiber": "",
            "sugars": "", "saturated_fat": "", "sodium": ""}
    full = {**good, "name": f"Libreria intero {lang}", "unit": "ml", "unit_weight_g": "12,5", "default_quantity": "30",
            "category_id": "9201", "fiber": "1", "sugars": "0,5", "saturated_fat": "0", "sodium": "0.02",
            "allergen_ids": ["1", "x", "3", "1"]}

    def made(form):
        """The ingredient made: the list says so, then its form."""
        def ask(v):
            answers = [send(v, "/ingredients", form)]
            answers.append(v.ask("/ingredients?" + urllib.parse.urlencode({"q": form["name"].strip()})))
            new = max(map(int, re.findall(rb"/ingredients/(\d+)/edit", answers[-1][2])))
            return all_of((*answers, v.ask(f"/ingredients/{new}/edit"), answers[0]))
        return ask

    yield step("a new one", 303, made(good))
    yield step("a new one with everything", 303, made(full))
    yield step("a new one with the longest name", 303, made({**good, "name": lang + "è" * 198, "default_quantity": "0"}))
    wrong = {
        "no name": {"name": " "}, "a long name": {"name": "è" * 201}, "a wrong unit": {"unit": "kg"}, "no unit": {"unit": ""},
        "no kcal": {"kcal": ""}, "wrong kcal": {"kcal": "x"}, "endless kcal": {"kcal": "inf"}, "kcal of NaN": {"kcal": "NaN"},
        "wrong protein": {"protein": "1,2,3"}, "negative carbs": {"carbs": "-1"}, "no fat": {"fat": " "},
        "a piece of nothing": {"unit_weight_g": "0"}, "a piece that is none": {"unit_weight_g": "x"},
        "a category of another": {"category_id": "9203"}, "a category that is not there": {"category_id": "999999"},
        "a category that is none": {"category_id": "x"}, "a category below 0": {"category_id": "-1"},
        "a wrong name and category": {"name": "", "category_id": "9203"}}
    for path, what in (("/ingredients", "a new one"), ("/ingredients/9201", "a change"),
                       ("/ingredients/9204", "a change of an import")):
        yield step(f"{what}, refused", 422, lambda v, p=path: all_of((
            *(send(v, p, {**full, **change}) for change in wrong.values()), v.ask("/ingredients/9201/edit"), send(v, p, {}))))

    def changed(ingredient, *forms, beside=lia):
        """Each change by who asks, then what they and another account see."""
        def ask(v):
            other = also(v, beside)
            answers = []
            for form in forms:
                answers += [send(v, f"/ingredients/{ingredient}", form), v.ask("/ingredients?q=libreria"),
                            v.ask(f"/ingredients/{ingredient}/edit"), other.ask(f"/ingredients/{ingredient}/edit")]
            return all_of((*answers, answers[0]))
        return ask

    farro = {**good, "name": "Libreria farro <b>&\"'", "brand": "Molino & co", "kcal": "335.25", "protein": "15.1",
             "carbs": "67", "fat": "2.5", "default_quantity": "80", "category_id": "9202", "fiber": "6.8"}
    yield step("a change and back", 303, changed(9201, {**full, "name": "Libreria cambiato"}, farro, beside=ugo))
    egg = {**good, "name": "Libreria uovo", "brand": "", "kcal": "143", "protein": "12.6", "carbs": "0.7", "fat": "9.5",
           "unit_weight_g": "60", "allergen_ids": "3"}

    # An ingredient of another, with a right form and a wrong one: only the category of who asks is saved.
    mine = {**full, "name": "Preso", "category_id": "9201"}
    for name, ingredient, email in (("of another", 9206, ugo), ("imported by another", 9203, ugo), ("of nobody", 9205, owner)):
        yield step(f"a change of one {name}", 303, changed(
            ingredient, mine, {"category_id": "9202", "name": "", "kcal": "x"}, {}, beside=email))
        yield step(f"a change of one {name}, with a wrong category", 422, changed(
            ingredient, {**mine, "category_id": "9203"}, {"category_id": "x"}, beside=email))
    theirs = {**good, "name": "Libreria di altri", "brand": "Orto", "kcal": "25", "protein": "1", "carbs": "4", "fat": "0.5"}
    yield step("a change by the owner", 303, changed(
        9206, {**theirs, "name": "Libreria dal capo", "category_id": "9001"}, theirs, beside=ugo), owner)
    yield step("a change of no ingredient", 404, lambda v: all_of(
        not_found(send(v, f"/ingredients/{i}", good)) for i in ("x", "0", "999999")))

    # --- the uses moved to another.
    def moved(*moves, email=lia):
        """What each move says, then the weeks and the recipes of who asks and of another account."""
        def ask(v):
            other = also(v, ugo if email == lia else lia)
            answers = []
            for source, into in moves:
                answers.append(not_found(send(v, f"/ingredients/{source}/move", {} if into is None else {"into": into})))
                if answers[-1][0] == 303:
                    answers.append(v.ask(answers[-1][1]))
                for who, meal in ((v, 9200 if email == lia else 9202), (other, 9202 if email == lia else 9200)):
                    answers += [who.ask(f"/?start=2001-03-05&day=2001-03-0{day}") for day in (5, 6)]
                    answers.append(who.ask(f"/meals/{meal}/picker?start=2001-03-05&kind=recipe", **{"HX-Request": "true"}))
            return all_of((*answers, answers[0]))
        return ask

    yield step("moved to one with another piece, and back", 303, moved((9207, 9208), (9208, 9207)))
    yield step("moved to one of another, and back", 303, moved((9201, 9206), (9206, 9201)))
    yield step("moved by another account, and back", 303, moved((9207, 9206), (9206, 9207), email=ugo), ugo)
    yield step("moved to nothing", 303, moved((9207, None), (9207, "x"), (9207, 999999), (9207, 9207), (9207, 9202)))
    yield step("no ingredient moved", 404, moved((999999, 9207), ("x", 9207)))

    def no_piece(v):
        """Without the weight of a piece its rows in pieces become grams."""
        answers = []
        for form in ({**egg, "unit_weight_g": ""}, egg):
            answers += [send(v, "/ingredients/9207", form), v.ask("/?start=2001-03-05&day=2001-03-05")]
        return all_of(answers)

    yield step("the weight of a piece taken away and set again", 200, no_piece)

    # --- the categories.
    def categories(*names):
        def ask(v):
            answers = []
            for name in names:
                answers += [send(v, "/ingredients/categories", {"name": name}), v.ask("/ingredients")]
            return all_of((*answers, answers[0]))
        return ask

    def category_ids(v):
        menu = re.search(r'<select name="category".*?</select>', v.ask("/ingredients")[2].decode(), re.S)[0]
        return re.findall(r'<option value="(\d+)"', menu)

    def made_and_deleted(v):
        before = category_ids(v)
        answers = [send(v, "/ingredients/categories", {"name": f" Nuova <b>&\"' {lang} "}), v.ask("/ingredients")]
        [new] = [i for i in category_ids(v) if i not in before]
        answers += [send(v, "/ingredients/9201", {**farro, "category_id": new}), v.ask(f"/ingredients?category={new}")]
        for who in (also(v, ugo), v):  # another account deletes nothing
            answers += [send(who, f"/ingredients/categories/{new}/delete", {}), v.ask(f"/ingredients?category={new}")]
        return all_of((*answers, v.ask("/ingredients?q=farro"), send(v, "/ingredients/9201", farro)))

    yield step("a category made and deleted", 303, made_and_deleted)
    yield step("categories refused", 303, categories("", "  ", "Dispensa", " Dispensa ", "x" * 101))
    # Of one byte each: Go counts bytes (DV-175).
    yield step("the longest name of a category", 303, categories(lang + "x" * 98))
    for category in ("9203", "999999", "x"):
        yield step(f"the category {category} deleted", 404,
                   lambda v, c=category: send(v, f"/ingredients/categories/{c}/delete", {}))

    # --- what only Go takes (DV-171, DV-172). Last of the last language: from here on the data of the two apps are
    # not the same.
    if lang != "en":
        return
    over = {"brand": "b" * 200, "kcal": "10000", "protein": "1000", "carbs": "1000", "fat": "1000", "unit_weight_g": "100000",
            "default_quantity": "100000", "fiber": "1000", "sugars": "1000", "saturated_fat": "1000", "sodium": "1000"}
    limits = {**good, "name": "Libreria limiti", **over}
    yield step("a change at the limits", 303, changed(9209, limits))

    def refused(name, change, key, **args):
        """What the form says, then what is saved: what `limits` has, however often it is refused."""
        def ask(v):
            status, _, body = send(v, "/ingredients/9209", {**limits, **change})
            saved = v.ask("/ingredients/9209/edit")[2].decode()
            shown = [re.search(rf'<input name="{field}"[^>]* value="([^"]*)"', saved)[1] for field in ("name", *over)]
            said = re.findall(r'role="alert"[^>]*>([^<]*)<', body.decode())[:1]  # the next is the scanner's
            return status, None, "\n".join([*said, *shown]).encode()

        one = step(f"a change with {name}", 422, ask)

        def check(go, language):
            if go[0] != 303:
                fail(f"{one[0]}: Go answers {go[0]}, not 303")
            said = message(language, key).decode()
            for arg, text in args.items():
                said = said.replace("{{." + arg + "}}", text if text.isdigit() else message(language, text).decode())
            return 422, None, "\n".join([said, limits["name"], *over.values()]).encode()
        one[2].go_fix = check
        return one

    def why(field, reason):
        """The message that refuses a number of the form."""
        if field == "brand":
            return {"key": "ingredients.error.brand_too_long", "Max": "200"}
        if field == "unit_weight_g":
            return {"key": "ingredients.error.piece_weight"}
        reason = f"ingredients.error.{reason}"
        if field in ("kcal", "protein", "carbs", "fat"):
            return {"key": f"ingredients.error.{field}", "Reason": reason}
        return {"key": "ingredients.error.optional", "Field": f"ingredients.form.{field}", "Reason": reason}

    def with_unknown(v):
        """The allergens kept of a form that also names one that is not there."""
        saved = send(v, "/ingredients/9209", {**limits, "allergen_ids": ["1", "999999"]})
        page = v.ask("/ingredients/9209/edit")[2]
        return saved[0], None, b",".join(re.findall(rb'name="allergen_ids" value="(\d+)"[^>]* checked', page))

    def kept(go, _):
        if go[2]:
            fail(f"Go keeps the allergens {go[2]!r}")
        return *go[:2], b"1"

    one = step("an allergen that is not there", 303, with_unknown)
    one[2].go_fix = kept
    yield one

    for field, most in over.items():
        yield refused(f"too much {field}", {field: most + "b" if field == "brand" else str(int(most) + 1)}, **why(field, "too_large"))
    for field, bad in (("default_quantity", "x"), ("fiber", "-1"), ("sugars", "x"), ("saturated_fat", "NaN"), ("sodium", "1,2,3")):
        yield refused(f"a wrong {field}", {field: bad}, **why(field, "negative" if bad == "-1" else "not_a_number"))


def recipe_steps(login, lang):
    """The recipes, for who made some, who made others and who made none. Not here: the import from an address and the
    photos, which are P13 (DV-191)."""
    password = login[2]
    rina, teo, zoe, huge = "cook@example.com", "guest@example.com", "no-cook@example.com", "huge@example.com"
    htmx = {"HX-Request": "true"}
    live = {**htmx, "HX-Target": "recipe-results"}
    also = lambda v, email: beside(v, email, password)

    def step(name, want, ask, email=rina):
        return f"recipes: {name}", want, lambda v: ask(enter(v, email, password))

    def differs(one, fix):
        """An intended difference: `fix` turns the body Go answers into the one it must be, and fails when it cannot."""
        one[2].go_fix = lambda go, language: (*go[:2], fix(go[2], language))
        return one

    def pages(*paths, **headers):
        return lambda v: all_of(not_found(v.ask(path, **headers)) for path in paths)

    def then(v, answer):
        """The answer, and the page it goes to."""
        return (answer, v.ask(answer[1])) if answer[0] == 303 or answer[0] == 204 else (answer,)

    def made(v, name, *rows, **details):
        """The address of a new recipe."""
        _, to, _ = send(v, "/recipes", {"name": f"{name} {lang}", "servings": "2", **details})
        for ingredient, quantity, unit in rows:
            if send(v, to + "/items", {"ingredient_id": ingredient, "quantity": quantity, "qty_unit": unit})[1] != to:
                fail(f"no {ingredient} in {name}")
        return to

    def rows(v, at):
        return re.findall(r'data-qty-row="(\d+)"', v.ask(at)[2].decode())

    # --- the list.
    for name, email in (("who made some", rina), ("who made others", teo), ("who made none", zoe)):
        yield step(f"the list of {name}", 200, pages("/recipes", *(f"/recipes?{q}" for q in (
            "f=mine", "f=others", "f=used", "f=public", "f=x", "q=PAN", "q=+zuppa+&f=mine", "f=others&q=torta", "q=zzz",
            "f=used&q=zzz", "f=public&q=%3Cb%3E%22%27%26%2B%25+~*%23", "q=%C3%A8"))), email)
        yield step(f"the live search of {name}", 200, pages(
            "/recipes?f=mine&q=", "/recipes?f=mine&q=pan", "/recipes?f=others&q=t", "/recipes?f=used&q=zzz", **live), email)
    yield step("the list for another part of a page", 200, pages("/recipes?q=pan", **htmx))

    # --- a new one, and the details.
    yield step("the form of a new one", 200, pages("/recipes/new"))
    apart = 500 if lang == "en" else 0  # what the first language made is still there: no recipe may equal another
    good = {"name": f" Nuova <b>&\"' {lang} ", "description": " Uno\r\ndue <i> ", "servings": "4", "is_public": "on"}
    fits = {"the most": {"name": "è" * 198 + lang, "description": "è" * 2000, "servings": "1000"},
            "the least": {"name": lang, "description": " ", "servings": "+1", "is_public": "1"}}
    wrong = {"no name": {"name": " "}, "a long name": {"name": "è" * 201}, "a long description": {"description": "è" * 2001},
             "no servings": {"servings": ""}, "0 servings": {"servings": "0"}, "servings below 0": {"servings": "-1"},
             "half a serving": {"servings": "1.5"}, "servings in words": {"servings": "x"}, "endless servings": {"servings": "1" * 30},
             "a name that is taken": {"name": " PANE "}}
    for name, change in (("a new one", {}), *((f"a new one with {name}", change) for name, change in fits.items())):
        yield step(name, 200, lambda v, c=change: all_of(then(v, send(v, "/recipes", {**good, **c}))))
    yield step("a new one, refused", 422, lambda v: all_of(send(v, "/recipes", {**good, **c}) for c in (*wrong.values(), {"name": ""})))

    def details(v):
        at = made(v, "Dettagli", (9201, 77 + apart, "g"))
        answers = []
        for form in ({**good, "name": f" Dettagli <b>&\"' {lang} "}, {**fits["the most"], "name": "d" * 198 + lang},
                     {**fits["the least"], "name": "d" + lang}, {"name": f"Dettagli {lang}", "servings": "2"}):
            answers += then(v, send(v, at, form))
        return all_of(answers)

    yield step("the details changed", 200, details)

    def untyped(answer):
        """Without what the form of the details holds: Go puts there what is saved, the app in Rust what was typed
        (DV-185)."""
        status, to, body = answer
        if status == 422:
            head, form, tail = re.split(rb'(<form method="post" action="/recipes/\d+" class="card.*?</form>)', body, maxsplit=1, flags=re.S)
            form = re.sub(rb'value="[^"]*"( class="field)|(<textarea[^>]*>)[^<]*| checked|(?<="toggle" )checked', rb"\1\2", form)
            body = head + form + tail
        return status, to, body

    yield step("the details refused", 200, lambda v: all_of((
        *(untyped(send(v, "/recipes/9300", {**good, **c})) for c in wrong.values()), untyped(send(v, "/recipes/9300", {})),
        # A draft has to change first.
        untyped(send(v, "/recipes/9303", good)), v.ask("/recipes/9300"), v.ask("/recipes/9303"))))

    # --- the page.
    yield step("the pages of one's own", 200, pages(*(f"/recipes/{i}" for i in range(9300, 9308))))
    yield step("the pages of who made others", 200, pages("/recipes/9301", "/recipes/9310", "/recipes/9311", "/recipes/9312"), teo)
    yield step("the page of one of another", 200, pages("/recipes/9310", "/recipes/9310?edit=9310", "/recipes/9310?saved=9310"))
    yield step("the page with a quantity open", 200, pages(*(f"/recipes/9300?{q}" for q in (
        "edit=9300", "edit=9301", "edit=9303", "edit=9305", "edit=x", "saved=9301", "saved=9305", "edit=9300&saved=9301", "edit=0"))))
    yield step("the page of none", 404, pages("/recipes/x", "/recipes/0", "/recipes/-1", "/recipes/999999"))

    def past_every_number(body, _):
        """DV-188. Go writes infinity as the smallest whole number, and also what is too large for a page: the
        quantity is that (DV-25)."""
        n = rb"--9([.,])223[.,]372[.,]036[.,]854[.,]775[.,]808"
        body = re.sub(n + rb"(?= g\s*<svg)", rb"9\g<1>223\g<1>372\g<1>036\g<1>854\g<1>775\g<1>807", body)
        body, shown = re.subn(n, b"0", body)
        body, widths = re.subn(rb"width:(?:NaN|\d+\.\d)%", b"width:0.0%", body)
        body = re.sub(rb'(<span class="text-muted">)-?\d+(%</span></span></div>)', rb"\g<1>0\2", body)
        if not shown or not widths:
            fail(f"Go shows no total past every number: {body[-3000:]!r}")
        return body

    yield differs(step("a total past every number", 200, pages("/recipes", "/recipes/9010"), huge), past_every_number)

    # --- the ingredients.
    def add(v, at, **form):
        return send(v, at + "/items", form)

    def added(v):
        at = made(v, "Aggiunte", (9202, 33 + apart, ""))
        answers = []
        for form in ({"ingredient_id": 9201, "quantity": " 80,5 ", "qty_unit": "g"}, {"ingredient_id": 9207, "quantity": "1.5", "qty_unit": "pz"},
                     {"ingredient_id": 9201, "quantity": "2", "qty_unit": "pz"}, {"ingredient_id": 9201, "quantity": "100000", "qty_unit": "ml"},
                     {"ingredient_id": 9201, "quantity": "80,5"}, {"barcode": " 8000000000088 ", "quantity": "10", "qty_unit": "g", "ingredient_id": 9201},
                     {"barcode": "8000000000019", "quantity": "10", "qty_unit": "g"}, {"barcode": "8000000000019", "quantity": "1", "qty_unit": "pz"}):
            answers += then(v, add(v, at, **form))
        return all_of(answers)

    yield step("ingredients added", 200, added)
    one = {"ingredient_id": 9201, "quantity": "80", "qty_unit": "g"}
    yield step("ingredients refused", 422, lambda v: all_of(add(v, "/recipes/9300", **{**one, **c}) for c in (
        *({"quantity": q} for q in ("", "0", "-1", "x", "NaN", "inf", "1e999", "100001", "1,2,3")), {"qty_unit": "kg"},
        *({"ingredient_id": i} for i in ("", "x", "0", "-1", "1.5")), {"barcode": "8000000000033"}, {"barcode": "8999999999995"},
        {"barcode": "x"}, {"barcode": "store:1:2"}, {"barcode": "8000000000026", "quantity": "x"},
        # More than one is wrong: which of them is said.
        {"ingredient_id": "", "qty_unit": "kg"}, {"ingredient_id": "", "quantity": ""}, {"barcode": "8000000000033", "qty_unit": "kg"},
        {"barcode": "8000000000088", "qty_unit": "kg"})))
    yield step("an ingredient that makes it another", 422, lambda v: all_of((
        add(v, "/recipes/9302", ingredient_id=9201, quantity="100", qty_unit="pz"), v.ask("/recipes/9302"),
        add(v, "/recipes/9302", ingredient_id=9201, quantity="100.0001", qty_unit="g"))))

    def change(v, item, quantity, unit="g", at="/recipes/9306"):
        return send(v, f"{at}/items/{item}", {"quantity": quantity, **({} if unit is None else {"qty_unit": unit})})

    def quantities(v):
        at = made(v, "Quantità", (9201, 41 + apart, "g"), (9207, 2, "pz"))
        flour, egg = rows(v, at)
        return all_of(a for item, quantity, unit in (
            (flour, str(41 + apart), "g"), (flour, " 42,25 ", "g"), (flour, str(3 + apart), "pz"), (flour, str(3 + apart), None), (egg, "2", "g"), (egg, "2.125", "pz"),
            (egg, "100000", "ml")) for a in then(v, change(v, item, quantity, unit, at)))

    yield step("quantities changed", 200, quantities)
    yield step("quantities refused", 422, lambda v: all_of((
        *(change(v, 9308, q) for q in ("", "0", "-1", "x", "NaN", "inf", "100001", '"<b>')), change(v, 9308, "5", "kg"),
        change(v, 9301, "0", "pz", "/recipes/9300"), change(v, 9301, "x", "g", "/recipes/9300"), change(v, 9308, "", "pz"))))

    def twins(v, second, act):
        """Two recipes that `act` on the row of the `second` would make equal: what it says, then the second."""
        made(v, "Gemella", (9202, 7, "ml"))
        at = made(v, "Diversa", second)
        [row] = rows(v, at)
        answers = [act(at, row)]
        answers.append(v.ask(at))
        for one in v.ask("/recipes?q=gemella")[2], v.ask("/recipes?q=diversa")[2]:
            for recipe in re.findall(rb'id="recipe-delete-(\d+)"', one):
                send(v, f"/recipes/{recipe.decode()}/delete", {})
        v.ask("/recipes")
        return all_of((*answers, answers[0]))

    yield step("a quantity that makes it another", 422, lambda v: twins(
        v, (9202, 8, "ml"), lambda at, row: change(v, row, "7", "ml", at)))
    yield step("rows removed", 200, lambda v: all_of(
        a for at in [made(v, "Tolte", (9201, 51, "g"), (9202, 52, "ml"))] for row in rows(v, at)
        for a in then(v, send(v, f"{at}/items/{row}/delete", {}))))
    yield step("a row removed that makes it another", 422, lambda v: all_of((
        v.ask("/recipes/9306"), send(v, "/recipes/9306/items/9308/delete", {}))))

    def drafts(act):
        """A copy, which changes: then it is a recipe as the others, and its details can be saved."""
        def ask(v):
            at = send(v, "/recipes/9300/duplicate", {"new_name": f"Bozza {lang}"})[1]
            answers = [v.ask(at), *then(v, act(v, at, rows(v, at))), v.ask("/recipes?q=bozza"), *then(v, send(v, at, {**good, "name": f"Bozza {lang}"}))]
            return all_of(map(untyped, (*answers, *then(v, send(v, at + "/delete", {})))))
        return ask

    for name, act in (("an ingredient more", lambda v, at, _: add(v, at, **one)),
                      ("a row less", lambda v, at, all: send(v, f"{at}/items/{all[1]}/delete", {})),
                      ("another quantity", lambda v, at, all: change(v, all[0], "3", "g", at)),
                      ("another ingredient", lambda v, at, all: send(v, f"{at}/items/{all[0]}/replace", {"choice": "ing:9206"})),
                      ("the same ingredient", lambda v, at, all: send(v, f"{at}/items/{all[0]}/replace", {"choice": "ing:9201"})),
                      ("the same quantity", lambda v, at, all: change(v, all[1], "2,5", "pz", at))):
        yield step(f"a draft with {name}", 200, drafts(act))

    # --- what is searched for.
    texts = ("", "?q=libreria", "?q=libreria&off=1", "?q=stub", "?q=stub&off=1", "?q=stub&off=true", "?q=zzzz&off=1", "?q=8000000000088",
             "?q=8000000000019", "?q=8000000000019&off=1", "?q=8999999999995", "?q=8999999999995&off=1", "?q=%3Cb%3E%22%27%26")
    yield step("the picker", 200, pages(*(f"/recipes/9300/picker{q}" for q in texts), **htmx))
    yield step("the dialog that replaces a row", 200, pages(*(f"/recipes/9300/items/{i}/replace" for i in range(9300, 9305)), **htmx))
    yield step("the dialog that replaces a row, without scripts", 303, pages("/recipes/9300/items/9300/replace"))
    yield step("what replaces a row", 200, pages(*(
        f"/recipes/9300/items/{i}/replace/results{q}" for i in (9300, 9301, 9302) for q in texts[:9]), **htmx))

    def replaced(v):
        at = made(v, "Sostituite", (9207, 3 + apart, "pz"))
        [row] = rows(v, at)
        return all_of(a for choice in ("ing:9201", "ing:9201", "ing:999999", "", "x", "ing:x", "ing:0", "off:", "off:8000000000088",
                                       "off:8000000000026", "ing:9202", "ing:9207")
                      for a in then(v, send(v, f"{at}/items/{row}/replace", {"choice": choice})))

    yield step("rows replaced", 200, replaced)
    yield step("a product that cannot replace", 422, lambda v: all_of(
        send(v, "/recipes/9300/items/9300/replace", {"choice": f"off:{code}"}) for code in ("8000000000033", "8999999999995", "store:1:2")))
    yield step("a row replaced that makes it another", 422, lambda v: twins(
        v, (9201, 7, "g"), lambda at, row: send(v, f"{at}/items/{row}/replace", {"choice": "ing:9202"})))

    # --- a copy.
    yield step("the dialog of a copy", 200, pages("/recipes/9300/duplicate", "/recipes/9303/duplicate", "/recipes/9310/duplicate", **htmx))
    yield step("a copy refused", 200, lambda v: all_of(send(v, f"/recipes/{i}/duplicate", {"new_name": name}, **htmx) for i, name in (
        (9300, ""), (9300, "  "), (9300, "è" * 201), (9300, ' ZUPPA <B>&"\' '), (9310, "torta di teo"), (9310, "PANE"), (9301, "copia di pane"))))
    yield step("a copy without scripts", 200, lambda v: all_of((
        v.ask("/recipes/9300/duplicate"), send(v, "/recipes/9300/duplicate", {"new_name": f"Senza script {lang}"}),
        send(v, "/recipes/9300/duplicate", {"new_name": ""}))))
    def made_private(body, language):
        """DV-204: Go gives the copy of a public recipe the visibility of its source."""
        chip = b'<span class="chip chip-soft">' + message(language, "recipes.public") + b"</span>"
        shown, ticked = body.count(chip), re.subn(rb'(name="is_public" class="toggle" )checked', rb"\1", body)
        if (shown, ticked[1]) != (1, 1):
            fail(f"Go does not show the copy as public: {shown} chips, {ticked[1]} ticks")
        return ticked[0].replace(chip, b"")

    for name, source, public in (("one's own", 9300, False), ("one of another", 9310, True), ("a draft", 9303, True),
                                 ("an empty one", 9302, False)):
        copy = step(f"a copy of {name}", 200, lambda v, s=source: all_of(then(v, send(
            v, f"/recipes/{s}/duplicate", {"new_name": f" Copia {s} {lang} "}, **htmx))))
        yield differs(copy, made_private) if public else copy

    # --- deleting.
    planned = lambda v: v.ask("/?start=2001-04-02&day=2001-04-02")

    def deleted(v):
        """One nobody uses, and one that the weeks of two accounts lose."""
        at, used = made(v, "Eliminata"), made(v, "In settimana", (9201, 61, "g"), is_public="on")
        guest = also(v, teo)
        for who, meal in ((v, 9300), (v, 9301), (guest, 9302)):
            send(who, f"/meals/{meal}/items?start=2001-04-02", {"kind": "recipe", "ref_id": used.rsplit("/", 1)[1], "quantity": "1"})
        answers = [v.ask(used), v.ask("/recipes?f=used"), planned(guest)]
        for address in (at, used):
            answers += then(v, send(v, address + "/delete", {}))
        return all_of((*answers, not_found(v.ask(used)), planned(guest), planned(v)))

    yield step("deleted", 200, deleted)
    yield step("held", 200, lambda v: all_of(a for i in (9304, 9305) for a in then(v, send(v, f"/recipes/{i}/delete", {}))))
    many = lambda v, *ids: then(v, send(v, "/recipes/bulk-delete", {"recipe_id": ids}))

    def many_deleted(v):
        ids = [made(v, f"Tante {i}", (9201, 70 + i, "g")).rsplit("/", 1)[1] for i in range(4)]
        for id in ids[2:]:
            send(v, "/meals/9300/items?start=2001-04-02", {"kind": "recipe", "ref_id": id, "quantity": "1"})
        return all_of((*many(v, ids[0]), *many(v, ids[1], ids[1], "x", "-1", "999999"), *many(v, *ids), planned(v)))

    yield step("many deleted", 200, many_deleted)
    yield step("many not deleted", 200, lambda v: all_of((
        *many(v), *many(v, "x", "0"), *many(v, 999999), *many(v, 9300, 9304), *many(v, 9304, 9305), v.ask("/recipes/9300"))))
    yield step("a form with a wrong pair", 400, lambda v: v.ask(
        "/recipes/bulk-delete", body=b"recipe_id=%G1", **{"Content-Type": FORM, "X-CSRF-Token": v.token()}))

    # --- the recipes of others. Each line is what one request answers; after them, what the owner sees.
    writes = (("details", "", good), ("no details", "", {}), ("delete", "/delete", {}), ("add", "/items", one), ("add nothing", "/items", {}),
              ("quantity", "/items/{}", one), ("no quantity", "/items/{}", {}), ("remove", "/items/{}/delete", {}),
              ("replace", "/items/{}/replace", {"choice": "ing:9202"}), ("replace with nothing", "/items/{}/replace", {}))
    reads = (("page", ""), ("picker", "/picker?q=libreria"), ("copy", "/duplicate"), ("dialog", "/items/{}/replace"),
             ("choices", "/items/{}/replace/results"))

    def refusals(recipe, item):
        def ask(v):
            def line(what, answer):
                status, _, body = answer
                missing = status == 404 and (b"<" in body or body.startswith(b"404 page"))  # DV-98
                text = "" if missing else "page" if b"<" in body else body.decode().strip()
                return f"{what}: {status} {text};".encode()

            said = [line(what, send(v, f"/recipes/{recipe}{path.format(item)}", form)) for what, path, form in writes]
            said += [line(what, v.ask(f"/recipes/{recipe}{path.format(item)}", **htmx)) for what, path in reads]
            said.append(line("copied", send(v, f"/recipes/{recipe}/duplicate", {"new_name": ""}, **htmx)))
            owner = also(v, teo)
            return all_of((*((0, None, text) for text in said), owner.ask("/recipes"), *(owner.ask(f"/recipes/{i}") for i in (9310, 9311, 9312))))
        return ask

    everything = [what for what, *_ in (*writes, *reads, ("copied",))]

    def now(**answers):
        """Go's line of each request, by its name with _ for the spaces, and the one of now."""
        def fix(body, language):
            told = lambda text: re.sub(r"recipes\S+", lambda key: html.unescape(message(language, key[0]).decode()), text)
            for what, (old, new) in answers.items():
                what = what.replace("_", " ")
                old, new = (f"] {what}: {told(text)};".encode() for text in (old, new))
                if old not in body:
                    fail(f"Go does not answer {old!r}: {re.findall(rb'[a-z ]+: [0-9]+ [^;]*;', body)}")
                body = body.replace(old, new)
            return body
        return fix

    forbidden, not_author, gone = "403 recipes.error.forbidden", "403 recipes.error.not_author", "404 "
    by_name = lambda names, pair: {name.replace(" ", "_"): pair for name in names}
    yield step("what is not there", 200, refusals(999999, 9310))
    # DV-181: before the form is looked at.
    yield differs(step("a public one of another", 200, refusals(9310, 9310)), now(
        no_details=("422 page", forbidden), add_nothing=("422 page", forbidden),
        remove=("404 recipes.error.item_not_found", not_author)))
    # DV-180: as what is not there.
    yield differs(step("a private one of another", 200, refusals(9311, 9312)), now(
        **by_name(everything, (forbidden, gone))))
    yield differs(step("a draft of another", 200, refusals(9312, 9313)), now(
        **by_name(("details", "no details", "add nothing"), ("422 page", gone)), **by_name(("delete", "add"), (forbidden, gone)),
        **by_name(("quantity", "no quantity", "replace", "replace with nothing", "picker", "dialog", "choices"), (not_author, gone)),
        remove=("404 recipes.error.item_not_found", gone), **by_name(("page", "copy", "copied"), ("200 page", gone))))
    own_rows = lambda items, paths: lambda v: all_of((
        *(send(v, f"/recipes/9306/items/{i}{path}", form) for i in items for path, form in paths),
        *(v.ask(f"/recipes/9306/items/{i}/replace{more}", **htmx) for i in items for more in ("", "/results"))))
    row_forms = (("", one), ("", {}), ("/replace", {"choice": "ing:9202"}), ("/replace", {}))
    yield step("a row of another, in a recipe of one's own", 404, own_rows((9310, 9312, 999999), (*row_forms, ("/delete", {}))))
    yield step("a row of another recipe of one's own", 404, own_rows((9300,), row_forms))
    yield step("a row that is no number", 404, lambda v: all_of(not_found(send(v, f"/recipes/{at}", one)) for at in (
        "x", "x/items", "9306/items/x", "x/items/9307", "9306/items/x/delete", "9306/items/x/replace", "x/delete", "x/duplicate")))
    def without_theirs(body, language):
        """Go counts the meals with the recipes of others that were asked for, which stay (DV-183)."""
        catalog = json.loads((REPO / f"internal/i18n/locales/{language}/recipes.json").read_text(encoding="utf-8"))
        lost = " " + catalog["recipes.flash.bulk_removed"]["other"].replace("{{.Count}}", "2")
        if body.count(lost.encode()) != 1:
            fail(f"Go does not say {lost!r}")
        return body.replace(lost.encode(), b"")

    yield differs(step("a bulk deletion with those of others", 200, lambda v: all_of((
        *many(v, 9310, 9311, 9312), *many(v, 9310, made(v, "Con altre", (9201, 81, "g")).rsplit("/", 1)[1]),
        *(also(v, teo).ask(f"/recipes/{i}") for i in (9310, 9311, 9312))))), without_theirs)
    yield differs(step("an ingredient that is not there", 200, lambda v: all_of((
        (0, None, str(add(v, "/recipes/9300", **{**one, "ingredient_id": 999999})[0]).encode()), v.ask("/recipes/9300")))),
        lambda body, _: body.replace(b"500", b"422", 1) if b"] 500" in body else fail("Go does not fail on it"))

    for path in ("", "/bulk-delete", "/9300", "/9300/delete", "/9300/duplicate", "/9300/items", "/9306/items/9307",
                 "/9306/items/9307/delete", "/9306/items/9307/replace"):
        yield step(f"/recipes{path} without a token", 403, lambda v, p=path: v.ask("/recipes" + p, {"name": "x"}))

    # --- what only Go does. Last of the last language: from here on the data of the two apps are not the same.
    if lang != "en":
        return

    def through_another(v):
        """A row of a recipe, taken away through the address of another one (DV-182)."""
        status, _, body = send(v, "/recipes/9302/items/9307/delete", {})
        return 200, None, f"{status} {body.decode().strip()}; {len(rows(v, '/recipes/9306'))}".encode()

    yield differs(step("a row removed through another recipe", 200, through_another), lambda body, language: (
        b"404 " + message(language, "recipes.error.item_not_found") + b"; 2" if body == b"303 ; 1" else fail(f"Go says {body!r}")))

    def over(v, path):
        return send(v, path, {**good, "name": path, "servings": "1001"})[0], None, b""

    for name, path, status, want in (("a new one", "/recipes", 303, 422), ("the details", "/recipes/9306", 303, 422),
                                     ("a quick one", "/quick/recipe", 204, 200)):
        one = step(f"{name} with too many servings", want, lambda v, p=path: over(v, p))

        def check(go, _, one=one, status=status, want=want):
            if go[0] != status:
                fail(f"{one[0]}: Go answers {go[0]}, not {status}")
            return want, None, b""
        one[2].go_fix = check
        yield one

def coloured(go):
    """The dots of the goals have no colour in Go: its template refuses the name of the token (DV-201)."""
    text, none = go[2], b"background:var(ZgotmplZ)"
    if text.count(none) != 3 * text.count(b'id="profile-form"'):
        fail("Go does not lose the colours of three goals")
    for colour in (b"prot", b"carb", b"fat") * text.count(b'id="profile-form"'):
        text = text.replace(none, b"background:var(--ch-" + colour + b")", 1)
    return *go[:2], text


def profile_steps(login, today, lang):
    """The profile, the weigh-ins and the setup of an account. The two addresses for the owner under `/profile` are P13."""
    password = login[2]
    pia, leo, ivo = "scales@example.com", "other-scales@example.com", "no-scales@example.com"
    new = f"setup-{lang}@example.com"
    peso = "/profile/peso"

    def step(name, want, ask, email=pia, go_fix=lambda go, _: go, **differs):
        out = f"profile: {name}", want, lambda v: ask(enter(v, email, password))
        differs["go_fix"] = lambda go, language: go_fix(coloured(go), language)
        for what, how in differs.items():
            setattr(out[2], what, how)
        return out

    pages = lambda *paths: lambda v: all_of(v.ask(path) for path in paths)
    also = lambda v: beside(v, leo, password)

    # --- the profile.
    body = {"weight_kg": "80", "height_cm": "180", "birth_year": "1990", "sex": "M", "activity_level": "", "water_target_ml": ""}
    goals = {"target_kcal": "2000", "target_protein": "150", "target_carbs": "200", "target_fat": "60"}
    full = {**body, **goals, "activity_level": "light", "water_target_ml": "2500"}

    def saved(*forms):
        def ask(v):
            answers = []
            for form in forms:
                answers += [send(v, "/profile", form), v.ask("/profile"), v.ask("/profile")]  # the message once
            return all_of((*answers, answers[0]))
        return ask

    for name, email in {"who has nothing": ivo, "another": leo}.items():
        yield step(f"the page of {name}", 200, pages("/profile", "/profile/"), email)
    yield step("the page of the owner", 303, saved(full), login[1])
    yield step("saved", 303, saved(
        full, body, goals, {}, {**full, "sex": "F", "activity_level": "athlete"}, {**full, "water_target_ml": ""},
        {**full, "weight_kg": " 130 ", "height_cm": "1.7e2", "activity_level": "sedentary", "target_kcal": "0"},
        {**full, "weight_kg": "50", "activity_level": "moderate"}, {**full, "weight_kg": "85", "activity_level": "active"},
        {**full, "weight_kg": "20", "height_cm": "100", "birth_year": str(today.year - 5)},
        {**full, "weight_kg": "300", "height_cm": "250", "birth_year": "1900"},
        {**goals, "target_kcal": "", "target_protein": "400"}, {**goals, "target_kcal": "800", "target_protein": "0"}))
    wrong = [{field: value} for field, values in {
        "weight_kg": ("19,9", "301", "0", "-1", "x<b>\"", "NaN", "1,2,3"), "height_cm": ("99", "251", "inf"),
        "birth_year": ("1899", str(today.year - 4), "1990.5", "x"), "sex": ("X", "m"), "activity_level": ("none", "Light"),
        "target_kcal": ("-1", "x", "799", "Inf"), "target_protein": ("-1", "x", "501", "401"), "target_carbs": ("-1", "NaN"),
        "target_fat": ("-1", "x", "223"), "water_target_ml": ("249", "10001", "1.5")}.items() for value in values]
    wrong += [{"target_fat": "120"}, {"weight_kg": "x", "sex": "X"}, {"target_kcal": "", "target_protein": "401"}]
    yield step("refused, and nothing saved", 422, lambda v: all_of((
        send(v, "/profile", full), v.ask("/profile"), *(send(v, "/profile", {**full, **change}) for change in wrong[:-1]),
        v.ask("/profile"), send(v, "/profile", {**full, **wrong[-1]}))))
    theirs = {"id": "9401", "user_id": "9401", "email": leo}

    def of_another(path, form, *read):
        """A change that names another account: its pages before and after."""
        def ask(v):
            other = also(v)
            pages = lambda: [other.ask(page) for page in read]
            before, sent = pages(), send(v, path, {**form, **theirs})
            after = pages()
            if [page[0] for page in before] != [200] * len(read) or any(
                    differences(f"{path} of another", a, b, False) for a, b in zip(before, after)):
                fail(f"{path}: the data of another account changed")
            return all_of((*after, sent))
        return ask

    yield step("a change that names another account", 303, of_another("/profile", full, "/profile", peso))

    # What is saved is shown in full, with the comma of the language (DV-61).
    exact = {**full, "weight_kg": "72,25", "height_cm": "175.5", "target_kcal": "2000,5"}

    def in_full(go, language):
        text = go[2].decode()
        for name, old, value in (("weight_kg", "72.2", "72.25"), ("height_cm", "175.5", "175.5"), ("target_kcal", "2000.5", "2000.5")):
            was = f'name="{name}" inputmode="decimal" '
            at = re.findall(rf'{was}(?:placeholder="[^"]*" )?value="{re.escape(old)}"', text)
            if not at:
                fail(f"Go does not show {old} in {name}")
            shown = value.replace(".", ",") if language == "it" else value
            text = text.replace(f'value="{old}"', f'value="{shown}"')
        return *go[:2], text.encode()

    yield step("numbers with decimals", 303, saved(exact), go_fix=in_full)
    yield step("numbers with decimals in the setup", 200, pages(
        "/onboarding?restart=true", "/onboarding?restart=true&step=2"), go_fix=in_full)
    yield step("saved again", 303, saved(full))

    # --- the weigh-ins.
    for name, email in {"who has many": pia, "who has one": leo, "who has none": ivo}.items():
        yield step(f"the weigh-ins of {name}", 200, pages(peso, *(f"{peso}?giorni={n}" for n in (
            "30", "365", "90&giorni=30", "7", "x", "", "+30")), peso + "/"), email)

    day = lambda n: str(today - dt.timedelta(days=n))

    def logged(*forms):
        """Each one with the page after it, then those of today deleted."""
        def ask(v):
            answers = []
            for form in forms:
                answers += [send(v, peso, form), v.ask(peso), v.ask(peso + "?giorni=30")]
            for form in {form["measured_at"].strip(): 0 for form in forms}:
                gone = re.search(r'/profile/peso/(\d+)/delete', v.ask(peso)[2].decode())[1]
                answers += [send(v, f"{peso}/{gone}/delete", {}), v.ask(peso), v.ask(peso)]
            return all_of((*answers, answers[0]))
        return ask

    good = {"weight_kg": "80,5", "measured_at": day(0), "note": " Dopo <b>&\"' "}
    yield step("weigh-ins added and deleted", 303, logged(
        good, {**good, "weight_kg": "81", "note": ""}, {**good, "weight_kg": " 0.1 ", "note": "è" * 200},
        {**good, "weight_kg": "499.99"}, {**good, "measured_at": f" {day(1)} ", "weight_kg": "79.04"}))
    yield step("the first one", 303, logged(good), ivo)
    yield step("one of long ago", 303, lambda v: all_of((
        v.ask(peso), send(v, peso, {**good, "measured_at": "1900-01-01"}), v.ask(peso), v.ask(peso + "?giorni=365"),
        send(v, peso + "/" + re.search(r'/profile/peso/(\d+)/delete', v.ask(peso)[2].decode())[1] + "/delete", {}))), ivo)
    refused = [{"measured_at": value} for value in ("", "x<b>", "2026-02-30", "2026-1-5", "05/01/2026", day(0) + "T00:00:00Z")]
    refused += [{"weight_kg": value} for value in ("", "0", "-1", "500", "NaN", "inf", "x<b>", "1e400")]
    refused += [{"weight_kg": "7,x", "measured_at": "x"}, {"weight_kg": "", "measured_at": "", "note": ""}]
    yield step("weigh-ins refused", 422, lambda v: all_of((
        *(send(v, peso + "?giorni=30", {**good, **change}) for change in refused), v.ask(peso), send(v, peso, {}))))

    def as_typed(go, _):
        if go[2].count(b'value="7.x"') != 1:
            fail("Go does not show the dot")
        return *go[:2], go[2].replace(b'value="7.x"', b'value="7,x"')

    yield step("a weight refused is shown as typed", 422, lambda v: send(v, peso, {**good, "weight_kg": "7,x"}), go_fix=as_typed)
    yield step("a weigh-in that names another account", 303, of_another(peso, {**good, "log_id": "9500"}, peso, "/profile"))
    for which in ("9500", "999999", "0", "-1", "x", "99999999999999999999"):
        def gone(v, which=which):
            other = also(v)
            answer = not_found(send(v, f"{peso}/{which}/delete", {"user_id": "9401"}))
            page = other.ask(peso)
            if page[2].count(b"/profile/peso/9500/delete") != 1:
                fail("the weigh-in of another account is gone")
            return all_of((v.ask(peso), page, answer))
        yield step(f"the weigh-in {which} deleted", 404, gone)

    # --- the setup.
    setup = "/onboarding"
    steps = [f"{setup}?step={n}" for n in ("", "1", "2", "3", "4", "5", "0", "6", "-1", "x", "+3")]
    yield step("the setup of a new account", 200, pages(setup, *steps, setup + "/", f"{setup}?restart=true&step=3"), new)
    yield step("the setup, done", 303, pages(setup, setup + "?step=3", setup + "?restart=1"))
    yield step("the setup again", 200, pages(*(f"{setup}?restart=true&step={n}" for n in range(1, 6))))

    def go_on(*forms, then=()):
        def ask(v):
            answers = []
            for form in forms:
                answers.append(send(v, setup, form))
                answers.append(v.ask(answers[-1][1]))
            return all_of((*answers, *(v.ask(path) for path in then), answers[0]))
        return ask

    physical = {"step": "1", **{k: full[k] for k in ("weight_kg", "height_cm", "birth_year", "sex", "activity_level")}}
    yield step("the setup from the start to the end", 303, go_on(
        {"step": "0"}, {"step": "x"}, {}, {"step": "1"}, physical, {"step": "2"}, {"step": "2", **goals},
        {"step": "1", "weight_kg": "81", "sex": ""}, {"step": "2", "target_kcal": "500"}, physical,
        {"step": "3"}, {"step": "3", "template_name": "è" * 201}, {"step": "3", "template_name": " Mio <b>&\"' "},
        {"step": "4"}, {"step": "4", "template_id": "x"}, {"step": "4", "template_id": "999999"}, {"step": "5"},
        then=("/", setup, "/profile", f"{setup}?restart=true&step=4")), new)

    def template(v):
        """The one of the account fills the week, the first time."""
        own = re.search(r'<option value="(\d+)"[^>]*>Mio', v.ask(f"{setup}?restart=true&step=4")[2].decode())[1]
        return go_on(*({"step": "4", "template_id": own, "restart": "true"} for _ in range(2)), then=("/",))(v)

    yield step("the setup with a template", 303, template, new)
    yield step("the setup with a week that has meals", 303, go_on(
        *({"step": "4", "template_id": t, "restart": "true"} for t in ("9400", "9402")), {"step": "5", "restart": "true"}, then=("/",)))
    for name, form in {
        "the body": physical, "the goals": {"step": "2", **goals}, "a template": {"step": "3", "template_name": "Di chi?"},
        "the week": {"step": "4", "template_id": "9401"}, "the end": {"step": "5"}}.items():
        yield step(f"{name} of the setup, that names another account", 303, of_another(
            setup, form, "/profile", f"{setup}?restart=true&step=4", "/"))
    # Of who has no meals in the week: with those of another it would have some.
    yield step("the week after the template of another", 303, go_on(
        {"step": "4", "template_id": "9401", "restart": "true"}, then=("/",)), ivo)
    # No number to read: nothing is saved, and what the form leaves empty stays.
    unread = [{"weight_kg": "x"}, {"weight_kg": "0", "height_cm": "-1", "birth_year": "1990.5"}, {"height_cm": "NaN"},
              {"birth_year": "x"}]
    unread = [{"step": "1", **form} for form in unread]
    unread += [{"step": "2", **form} for form in ({"target_kcal": "x"}, {"target_kcal": "-1", "target_fat": "inf"})]
    yield step("a step of the setup with nothing to read", 303, lambda v: (
        send(v, "/profile", full), go_on(*unread, then=("/profile",))(v))[1])
    yield step("a step of the setup with one number", 303, lambda v: all_of((
        *(send(v, setup, form) for form in ({"step": "1", "height_cm": "170"}, {"step": "2", "target_fat": "50"})),
        v.ask("/profile"), send(v, "/profile", full))))

    # Without an activity level a day takes 1.2 times the metabolic rate (DV-56).
    def factor(go, language):
        rate = 10 * 80 + 6.25 * 180 - 5 * (today.year - 1990) + 5
        text = go[2].decode()
        for write in (lambda n: f'data-tdee="{n:.0f}"', lambda n: f"<b>{int(n + 0.5):,} kcal</b>".replace(",", "." if language == "it" else ",")):
            if text.count(write(rate * 1.4)) != 1:
                fail(f"Go does not say {write(rate * 1.4)}")
            text = text.replace(write(rate * 1.4), write(rate * 1.2))
        return *go[:2], text.encode()

    yield step("the goals without an activity level", 200, lambda v: (
        send(v, "/profile", full | {"activity_level": ""}), v.ask("/profile"), v.ask(f"{setup}?restart=true&step=2"))[-1], go_fix=factor)

    # --- what only Go takes. Last of the last language: from here on the data of the two apps are not the same.
    if lang != "en":
        return

    def shown(path, form, page, names):
        """Where the form goes, then what the fields of a page hold."""
        def ask(v):
            to = send(v, path, form)
            text = v.ask(page)[2].decode()
            values = [re.search(rf'name="{name}"[^>]* value="([^"]*)"', text)[1] for name in names]
            return *to[:2], ",".join(values).encode()
        return ask

    def instead(old, now):
        def fix(go, _):
            if go[2] != old.encode():
                fail(f"Go shows {go[2]!r}, not {old!r}")
            return *go[:2], now.encode()
        return fix

    names = ("weight_kg", "height_cm", "birth_year")
    yield step("a body that is wrong in the setup", 303, shown(
        setup, {"step": "1", "weight_kg": "500", "height_cm": "x", "birth_year": "90", "sex": "M"}, "/profile", names),
        go_fix=instead("500,,90", "80,180,1990"))  # DV-194
    names = ("target_kcal", "target_protein", "target_carbs", "target_fat")
    yield step("goals that are wrong in the setup", 303, shown(
        setup, {"step": "2", "target_kcal": "20001", "target_protein": "-1", "target_carbs": "5001", "target_fat": "x"}, "/profile", names),
        go_fix=instead("20001,,5001,", "2000,150,200,60"))  # DV-194, DV-195

    def refusal(key, **args):
        def fix(go, language):
            if go[0] != 303:
                fail(f"Go answers {go[0]}, not 303")
            said = message(language, key).decode()
            for name, value in args.items():
                said = said.replace("{{." + name + "}}", value)
            return 422, None, said.encode()
        return fix

    def said(path, form):
        def ask(v):
            status, _, page = send(v, path, form)
            return status, None, b"".join(re.findall(rb'role="alert"[^>]*>([^<]*)<', page)[:1])
        return ask

    for field, most in (("kcal", 20000), ("carbs", 5000), ("fat", 5000)):  # DV-195
        form = {**body, f"target_{field}": most}
        yield step(f"the most {field}", 303, shown("/profile", form, "/profile", [f"target_{field}"]))
        yield step(f"too much {field}", 422, said("/profile", {**body, f"target_{field}": most + 1}), go_fix=refusal(f"profile.error.target_{field}"))
    for name, change, key in (("of tomorrow", {"measured_at": day(-1)}, "date"), ("before 1900", {"measured_at": "1899-12-31"}, "date"),
                              ("with a long note", {"note": "è" * 201}, "note_too_long")):  # DV-196
        yield step(f"a weigh-in {name}", 422, said(peso, {**good, **change}), go_fix=refusal(f"weight.error.{key}", Max="200"))

    ends = step("a step in the address", 303, lambda v: v.ask(setup + "?step=5", {"csrf_token": v.token()}))
    ends[2].go_goes = ("/", setup + "?step=1")  # DV-197
    yield ends


def template_steps(login, lang):
    """The templates, what fills and empties a week, and the files that leave and come back."""
    password = login[2]
    mara, theo, ugo = "planner@example.com", "other-planner@example.com", "no-planner@example.com"
    free = itertools.count()

    def in_weeks(ask):
        """`ask` with the first Monday of six weeks that no other step uses."""
        on = dt.date(2003, 9, 1) + dt.timedelta(weeks=6 * next(free) + (520 if lang == "en" else 0))
        return lambda v: ask(v, on)

    def step(name, want, ask, email=mara, **differs):
        out = f"templates: {name}", want, lambda v: ask(enter(v, email, password))
        for what, how in differs.items():
            setattr(out[2], what, how)
        return out

    def then(v, *answers):
        """Each answer, with the page it goes to."""
        out = []
        for answer in answers:
            out += [answer] + ([v.ask(answer[1])] if answer[1] and answer[1].startswith("/") and "piano" not in answer[1] else [])
        return all_of((*out, answers[-1]))

    pages = lambda *paths: lambda v: all_of(v.ask(path) for path in paths)
    long, longer = "è" * 200, "è" * 201
    odd = " Mia <b>&\"' "

    # --- the pages.
    yield step("the list", 303, pages("/templates"))
    yield step("a new one", 200, pages("/templates/new", "/templates/new/"))
    yield step("the pages", 200, pages("/templates/9600", "/templates/9600/", "/templates/9602"))
    for bad in ("999999", "0", "-1", "x", "1.5", "99999999999999999999"):
        yield step(f"the template {bad}", 404, lambda v, bad=bad: not_found(v.ask(f"/templates/{bad}")))
        yield step(f"changes of the template {bad}", 404, lambda v, bad=bad: all_of(not_found(send(v, f"/templates/{bad}{path}", form)) for path, form in {
            "": {"name": "x"}, "/activate": {}, "/delete": {}, "/slots": {"day_of_week": "1", "slot_name": "x"}}.items()))

    def with_one(ask):
        """`ask` with the address of a new template, deleted at the end: the order of two made in one second is by chance."""
        def run(v):
            at = send(v, "/templates", {"name": "Prova"})[1]
            answer = ask(v, at)
            send(v, f"{at}/delete", {})
            return answer
        return run

    def slots(v, at):
        return re.findall(r'data-id="(\d+)"', v.ask(at)[2].decode())

    yield step("no name, and a long one", 422, lambda v: all_of(
        send(v, "/templates", form) for form in ({}, {"name": "  "}, {"name": longer}, {"name": f"<b>{longer}"})))
    for name in (odd, long):
        def made(v, name=name):
            answer = then(v, send(v, "/templates", {"name": name}))
            send(v, f"{answer[1]}/delete", {})
            return answer
        yield step("made", 303, made)

    def renamed(v, at):
        return then(v, *(send(v, at, form) for form in ({}, {"name": " "}, {"name": longer}, {"name": odd}, {"name": long})), v.ask(at))

    yield step("renamed", 200, with_one(renamed))

    def with_slots(v, at):
        add = lambda day, name: send(v, f"{at}/slots", {"day_of_week": day, "slot_name": name})
        wrong = [add(*form) for form in (("7", "x"), ("-2", "x"), ("", "x"), ("x", "x"), ("1.5", "x"), ("1", ""), ("1", "  "), ("2", longer), ("-1", ""))]
        right = [add(*form) for form in (("-1", "PRANZO"), ("-1", odd), (" 6 ", long), ("0", "Uno"), ("+0", "Due"))]
        return then(v, send(v, f"{at}/slots", {}), *wrong, *right)

    yield step("meals", 303, with_one(with_slots))

    def without_a_slot(v, at):
        for name in "ABC":
            send(v, f"{at}/slots", {"day_of_week": "-1", "slot_name": name})
        first, second, _ = slots(v, at)
        return then(v, *(send(v, f"{at}/slots/{slot}/delete", {}) for slot in (first, first, "999999")),
                    send(v, f"{at}/slots/{second}/delete", {}))

    yield step("meals taken away", 303, with_one(without_a_slot))
    yield step("a meal that is no number", 404, lambda v: not_found(send(v, "/templates/9600/slots/x/delete", {})))

    def ordered(v, at):
        for day, name in (("-1", "A"), ("-1", "B"), ("-1", "C"), ("3", "D")):
            send(v, f"{at}/slots", {"day_of_week": day, "slot_name": name})
        a, b, c, d = slots(v, at)
        ids = lambda *rows: {"ids": ",".join(rows)}
        order = lambda day, form, **headers: send(v, f"{at}/days/{day}/slots/reorder", form, **headers)
        refused = [order("-1", form) for form in ({}, ids(), ids(","), ids("x"), ids(a, b), ids(a, b, b), ids(a, b, c, d), ids(a, b, c, "9610"))]
        refused += [order(day, ids(a, b, c)) for day in ("7", "-2", "x", "3")]
        return all_of((*refused, order("-1", ids(c, a, b), **{"HX-Request": "true"}), v.ask(at), order("-1", ids(b, " " + c, a)),
                       order("3", ids(d)), v.ask(at)))

    yield step("meals in another order", 200, with_one(ordered))

    def activated(v, at):
        out = [send(v, f"{at}/activate", form) for form in ({}, *({"next": to} for to in ("//x.example", "https://x.example", "/\\x.example", "/\t/x.example")))]
        out += [v.ask(at), send(v, "/templates/9602/activate", {"next": at}), v.ask(at), send(v, "/templates/9600/activate", {"next": "/templates/new?a=b"})]
        return all_of((*out, v.ask("/templates/9600"), out[0]))

    yield step("one in use at a time", 303, with_one(activated))

    def deleted(v, at):
        send(v, f"{at}/slots", {"day_of_week": "-1", "slot_name": "A"})
        return all_of((send(v, f"{at}/delete", {}), v.ask("/templates/new"), not_found(v.ask(at)), not_found(send(v, f"{at}/delete", {}))))

    yield step("deleted", 404, with_one(deleted))

    # --- of another. Go says 403 (DV-205).
    week = "/?start=2003-06-02"
    theirs = {"id": "9601", "user_id": "9601", "email": theo, "template_id": "9601", "start": "2003-06-02"}

    def of_another(ask):
        """What of another account shows is the same before and after."""
        def run(v):
            other = beside(v, theo, password)
            shown = lambda: [other.ask(page) for page in ("/templates/9601", week)]
            before, answer, after = shown(), ask(v), shown()
            if [page[0] for page in before] != [200, 200] or any(
                    differences("a template of another", a, b, False) for a, b in zip(before, after)):
                fail("the data of another account changed")
            return answer
        return run

    def hidden(go, language):
        if go[0] != 403:
            fail(f"Go answers {go[0]}, not 403")
        return 404, None, b""

    yield step("the page of another", 404, lambda v: not_found(v.ask("/templates/9601")), go_fix=hidden)
    for path, form in {"": {"name": "Mio"}, "/activate": {"next": "/"}, "/delete": {}, "/slots": {"day_of_week": "0", "slot_name": "Mio"},
                       "/days/-1/slots/reorder": {"ids": "9611,9610"}}.items():
        yield step(f"{path or 'a name'} of another", 404, of_another(
            lambda v, path=path, form=form: not_found(send(v, f"/templates/9601{path}", {**theirs, **form}))), go_fix=hidden)
    for template in ("9600", "9601"):
        yield step(f"a meal of another, in {template}", 404, of_another(
            lambda v, template=template: not_found(send(v, f"/templates/{template}/slots/9610/delete", theirs))))

    # --- a week filled and emptied.
    def week_steps_of(path):
        return lambda v, form, headers=(), at="": send(v, f"/week/{path}{at}", form, **dict(headers))

    apply, copy, fill, reset = map(week_steps_of, ("apply-template", "copy-previous", "generate", "reset"))
    queued, htmx = {"X-Week-Queue": "1"}, {"HX-Request": "true"}

    def applied(v, on):
        form = {"start": str(on)}
        wrong = [apply(v, {**form, **more}) for more in ({}, *({"template_id": t} for t in ("x", "0", "-1", "", "999999", "9601")))]
        wrong += [apply(v, form, queued), apply(v, form, htmx)]
        by_query = apply(v, {"start": "x", "template_id": "9600"}, at=f"?start={on + dt.timedelta(days=10)}")
        return then(v, *wrong, apply(v, {**form, "template_id": "9600"}), apply(v, {**form, "template_id": "9600"}),
                    apply(v, {**form, "template_id": "9600"}, queued), by_query)

    yield step("a template for a week", 303, in_weeks(applied))
    yield step("a template without meals", 303, in_weeks(lambda v, on: then(
        v, *(apply(v, {"start": str(on), "template_id": "9602"}) for _ in range(2)))))
    yield step("a week with the template of another", 303, of_another(lambda v: then(v, apply(v, theirs))))

    def copied(v, on):
        on += dt.timedelta(weeks=2)
        this, after = {"start": str(on)}, {"start": str(on + dt.timedelta(days=9))}  # a Wednesday
        fill(v, this)
        return then(v, copy(v, this), copy(v, after), copy(v, after), copy(v, after, queued), copy(v, after, htmx),
                    copy(v, {"start": str(on + dt.timedelta(weeks=-1))}), copy(v, {"start": str(on + dt.timedelta(weeks=-1))}, queued))

    yield step("the week before", 422, in_weeks(copied))

    def filled(v, on):
        on = {"start": str(on)}
        return then(v, fill(v, on), fill(v, on), fill(v, on, queued), fill(v, on, htmx), v.ask(f"/?start={on['start']}&day={on['start']}"))

    yield step("a week from the plan", 200, in_weeks(filled))
    for name, email in {"a target": ugo, "a plan": theo}.items():
        yield step(f"a week without {name}", 422, in_weeks(lambda v, on: then(
            v, *(fill(v, {"start": str(on)}, headers) for headers in ({}, htmx, queued)))), email)

    def emptied(v, on):
        on = {"start": str(on)}
        fill(v, on)
        return then(v, reset(v, on), reset(v, on), reset(v, {}, at=f"?start={on['start']}"), reset(v, on, queued))

    yield step("a week emptied", 303, in_weeks(emptied))
    for name, ask in {"copied": copy, "filled": fill, "emptied": reset}.items():
        yield step(f"a week {name}, that names another account", 303, of_another(lambda v, ask=ask: then(v, ask(v, theirs))))

    # --- the files.
    def file(v, path):
        """A download byte for byte, with its name."""
        status, kind, body = v.ask(path)
        return status, f"{kind} {v.disposition}", json.dumps(body.decode()).replace("<", "\\u003c").encode()

    def upload(v, on, text, name="a.csv", field="csv_file"):
        text = text if isinstance(text, bytes) else text.encode()
        head = f'--x\r\nContent-Disposition: form-data; name="csrf_token"\r\n\r\n{v.token()}\r\n--x\r\n' \
               f'Content-Disposition: form-data; name="{field}"; filename="{name}"\r\nContent-Type: text/csv\r\n\r\n'
        return v.ask(f"/week/{on}/import", body=head.encode() + text + b"\r\n--x--\r\n", **{
            "Content-Type": "multipart/form-data; boundary=x"})

    def meal(v, on, name, *rows):
        """A meal of the Tuesday of a week, with foods; for who has no other there."""
        send(v, f"/meals?start={on}", {"day_of_week": "1", "name": name})
        page = v.ask(f"/?start={on}&day={on + dt.timedelta(days=1)}")[2].decode()
        new = max(map(int, re.findall(r'<article [^>]*data-id="(\d+)"', page)))
        for food, quantity, unit in rows:
            send(v, f"/meals/{new}/items?start={on}", {"kind": "ingredient", "ref_id": food, "quantity": quantity, "unit": unit})

    def exported(v, on):
        fill(v, {"start": str(on)})
        meal(v, on, 'Merenda, "x"', ("9603", "12,345", "ml"), ("9602", "2", "pz"))
        return all_of((file(v, f"/week/{on}/export"), file(v, f"/week/{on + dt.timedelta(days=3)}/export"), file(v, f"/week/{on}/export/"),
                       file(v, f"/week/{on + dt.timedelta(weeks=1)}/export")))

    yield step("a week as a file", 200, in_weeks(exported))
    yield step("the week of a day that is none", 400, lambda v: all_of(v.ask(f"/week/{day}/export") for day in ("x", "2026-02-30", "2026-2-3", "20260203")))

    def formulas(v, on):
        meal(v, on, "@SUM(1)", ("9601", "5", "g"))
        return file(v, f"/week/{on}/export")

    def as_text(go, _):  # DV-208
        old, new = b"Martedi,@SUM(1),ingrediente,=2+3,", b"Martedi,'@SUM(1),ingrediente,'=2+3,"
        if old not in go[2]:
            fail("Go does not write the formulas")
        return *go[:2], go[2].replace(old, new)

    yield step("names that are formulas", 200, in_weeks(formulas), go_fix=as_text)

    def came_back(v, on):
        """The file of a week, into the next one with the same meals."""
        for monday in (on, on + dt.timedelta(weeks=1)):
            for name in ("@SUM(1)", "Merenda", "'Nduja", "Pasta; =1", "Pasta;'=1"):
                meal(v, monday, name, *([("9601", "5", "g"), ("9602", "2", "pz"), ("9603", "1,5", "ml")] if monday == on else []))
        text = v.ask(f"/week/{on}/export")[2]
        to = on + dt.timedelta(weeks=1)
        return then(v, upload(v, to, text), v.ask(f"/?start={to}&day={to + dt.timedelta(days=1)}"))

    yield step("a file that comes back", 200, in_weeks(came_back))

    head = "giorno,pasto,tipo,nome,quantita,unita\n"

    def imported(v, on):
        apply(v, {"start": str(on), "template_id": "9600"})
        send(v, f"/reminders?start={on}", {"day_of_week": "0", "name": "Pillola", "start_time": "08:00"})
        row = lambda *cells: ",".join(cells) + "\n"
        rows = row("lunedi", "PRANZO", "ingrediente", "qzAVENA", '"12,5"', "g") + row(" SABATO ", " pranzo ", " ingrediente ", " Qzuovo ", " 2 ", "pz")
        texts = [
            head + rows, head + row("Lunedi", "Pranzo", "ingrediente", "Qzavena", "1", "g"),
            (head + rows).replace("\n", "\r\n"), head, "", "x", head + "\n\n" + row("Domenica", "Pranzo", "ingrediente", '"Qzlatte, ""intero"""', "3", "ml"),
            head + "".join(row("Lunedi", meal, kind, name, quantity, "g") for meal, kind, name, quantity in (
                ("Cena <b>", "ingrediente", "Qzavena", "5"), ("Cena <b>", "ingrediente", "Qzavena", "5"), ("Pillola", "ingrediente", "Qzavena", "5"),
                ("Pranzo", "ingrediente", "Niente <&>", "5"), ("Pranzo", "ingrediente", "Qzav", "5"), ("Pranzo", "ricetta", "Qz ricetta", "1"),
                ("Pranzo", "ingrediente", "", "5"), ("", "ingrediente", "Qzavena", "5"), ("Pranzo", "ingrediente", "Qzavena", "0"),
                ("Pranzo", "ingrediente", "Qzavena", "-1"), ("Pranzo", "ingrediente", "Qzavena", "NaN"), ("Pranzo", "ingrediente", "Qzavena", "x"))),
            head + row("Someday", "Pranzo", "ingrediente", "Qzavena", "5", "g"), "a,b\n1,2\n",
            head + row("Lunedi", "Pranzo", "ingrediente", "Qzuovo", "5", "kg"), head + row("Lunedi", "Pranzo", "ingrediente", "Qzavena", "5", "pz"),
            head + "a,b\n", head + 'a"b,c,d,e,f,g\n', head + '"a', (head + row("Lunedi", "Pranzo", "ingrediente", "Caffè", "5", "g")).encode("latin-1"),
        ]
        out = [upload(v, on, text) for text in texts]
        out += [upload(v, on + dt.timedelta(days=2), head + rows), upload(v, on + dt.timedelta(weeks=1), head + rows)]
        return all_of((then(v, *out), v.ask(f"/?start={on}"), out[-1]))

    yield step("files to import", 303, in_weeks(imported))
    yield step("no file to import", 303, in_weeks(lambda v, on: then(
        v, upload(v, on, "", ""), upload(v, on, head, field="other"))))
    yield step("an import for a day that is none", 400, lambda v: all_of(upload(v, day, head) for day in ("x", "2026-02-30")))
    yield step("an import that names another account", 303, of_another(lambda v: then(v, upload(
        v, "2003-06-02", head + "Lunedi,Pranzo di Theo,ingrediente,Qzavena,5,g\n"))))
    # Go says that the file is too large.
    yield step("an import that is no upload", 303, lambda v: then(v, send(v, "/week/2003-06-02/import", {"csv_file": head})),
               go_says=("week.flash.file_too_large", "week.flash.select_csv"))

    def mine(v):
        status, kind, body = file(v, "/settings/export")
        text, times = re.subn(r'(\\"exported_at\\":\\")\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ', r"\1now", body.decode())
        if times != 1:
            fail("no time in the data of the account")
        return status, kind, text.encode()

    def own_recipes(go, _):  # DV-209
        data, end = json.loads(go[2]), "]}\n"
        start = data.index('"recipes":[') + len('"recipes":[')
        recipes = json.loads(f"[{data[start:-len(end)]}]")
        if all(r["UserID"] == 9600 for r in recipes) or any(r["IsDraft"] for r in recipes):
            fail("Go gives the recipes of the user only, or a draft")
        [own] = [r for r in recipes if r["UserID"] == 9600]
        draft = {**own, "ID": 9601, "Name": "Qz bozza", "Servings": 1, "IsDraft": True}
        text = data[:start] + ",".join(json.dumps(r, separators=(",", ":")) for r in (draft, own)) + end
        return *go[:2], json.dumps(text).replace("<", "\\u003c").encode()

    yield step("the data of an account", 200, mine, go_fix=own_recipes)

    # --- one that made a week. Go answers 500 (DV-05).
    def in_use(go, language):
        if go[0] != 500:
            fail(f"Go answers {go[0]}, not 500")
        return 303, "/templates/9600", b""

    yield step("one that made a week is deleted", 303, lambda v: (lambda answer: (*answer[:2], b"") if answer[0] == 500 else answer)(
        send(v, "/templates/9600/delete", {})), go_fix=in_use)
    yield step("it stays", 200, lambda v: (v.ask("/tu"), v.ask("/templates/9600"))[-1])


def stats_steps(login, lang):
    """The statistics, the estimate taken as the goal, and the people of the household."""
    password = login[2]
    sara, luca = f"stats-{lang}@example.com", "free-stats@example.com"
    stats, people, accept = "/stats", "/settings/household", "/tdee/accept"

    def step(name, want, ask, email=sara, **differs):
        out = f"stats: {name}", want, lambda v: ask(enter(v, email, password))
        for what, how in differs.items():
            setattr(out[2], what, how)
        return out

    pages = lambda *paths: lambda v: all_of(v.ask(path) for path in paths)

    of_another = lambda email, read, ask: unchanged(email, password, read, ask)

    def estimate(v):
        return re.search(r'name="estimated_tdee" value="(\d+)"', v.ask(stats)[2].decode())[1]

    # --- the page.
    for name, email in {"twelve weeks": sara, "no subscription": luca, "an empty meal alone": "empty-meal@example.com",
                        "one week": "one-week@example.com", "nothing": "no-stats@example.com"}.items():
        yield step(f"the page with {name}", 200, pages(stats, stats + "/", stats + "?user_id=9702"), email)

    # --- the estimate.
    for value in ("", "x", "499", "499.9", "8001", "-2000", "NaN", "Inf", "1e400", "1,7e3"):
        yield step(f"the estimate {value!r}", 400, lambda v, value=value: all_of((
            v.ask(stats), send(v, accept, {"estimated_tdee": value}))))
    for headers in ({"Accept": "text/html"}, {"HX-Request": "true"}, {}):
        yield step(f"the estimate without a subscription, {headers}", 303 if "Accept" in headers else 403, lambda v, h=headers: send(
            v, accept, {"estimated_tdee": estimate(v)}, **h), luca)

    yield step("the goal without a subscription", 200, pages(stats, "/profile"), luca, go_fix=lambda go, _: coloured(go))

    def taken(v):
        answer = send(v, accept, {"estimated_tdee": estimate(v), "user_id": "9702", "id": "9702"})
        return all_of((v.ask(answer[1]), v.ask(stats), v.ask("/profile"), answer))

    yield step("the estimate taken", 303, of_another(luca, [stats, "/profile"], taken), go_fix=lambda go, _: coloured(go))

    # --- the people.
    for name, email in {"one person": sara, "nobody": luca, "no goal": "empty-meal@example.com"}.items():
        yield step(f"the household with {name}", 200, pages(people, people + "/", "/settings", "/tu"), email)

    def saved(path, *forms):
        """Each one with the page after it, twice: the message is there once."""
        def ask(v):
            answers = []
            for form in forms:
                answers += [send(v, path, form), v.ask(people), v.ask(people)]
            return all_of((*answers, answers[0]))
        return ask

    last = lambda v: re.findall(rf'action="{people}/(\d+)"', v.ask(people)[2].decode())[-1]
    good = {"name": "Luca", "target_kcal": "2200"}
    wrong = [{"name": name} for name in ("", "  ", "è" * 61)]
    wrong += [{"target_kcal": kcal} for kcal in ("", "499", "499.99", "6001", "0", "-2000", "x", "NaN", "Inf", "1e400", "1,2,3")]
    wrong = [{**good, **change} for change in wrong] + [{}]
    fine = [{"name": f" {'è' * 60} ", "target_kcal": "500"}, {"name": "<i>\"&'", "target_kcal": " 1850,0 "}, {"name": "Io", "target_kcal": "6e3"}]
    yield step("people refused", 303, saved(people, *wrong))
    yield step("a person changed", 303, lambda v: saved(f"{people}/{last(v)}", *fine, *wrong, good)(v))

    def in_full(go, _):  # DV-218
        if go[2].count(b'value="1850"') != 2:
            fail("Go does not round the goal of a person")
        return *go[:2], go[2].replace(b'value="1850"', b'value="1850.5"')

    yield step("a goal with decimals", 303, lambda v: saved(f"{people}/{last(v)}", {**good, "target_kcal": "1850,5"})(v), go_fix=in_full)
    yield step("a person changed again", 303, lambda v: saved(f"{people}/{last(v)}", good)(v))
    yield step("people added up to six, and one more", 303, saved(people, *fine, good, good, good))

    def removed(v):
        """What was changed for a person goes with them: the next one can get the same id."""
        who = last(v)
        monday = re.search(r'name="start" value="([\d-]+)"', v.ask("/")[2].decode())[1]
        past = f"/?start={dt.date.fromisoformat(monday) - dt.timedelta(weeks=1)}"
        show = lambda: [v.ask(people), v.ask(past), v.ask("/shopping-list" + past[1:].replace("start", "week"))]
        before = show()
        meal = re.search(r"/meals/(\d+)/people/", before[1][2].decode())[1]
        item = re.search(r"/meal-items/(\d+)/people", before[1][2].decode())[1]
        query = past[1:]
        before += [send(v, f"/meals/{meal}/people/{who}/skip{query}", {"skip": "1"}), v.ask(past),
                   send(v, f"/meals/{meal}/people/{who}/skip{query}", {"skip": "0"}),
                   send(v, f"/meal-items/{item}/people{query}", {f"q_{who}": "77"}), v.ask(past)]
        gone = send(v, f"{people}/{who}/delete", {})
        after = [*show(), not_found(send(v, f"{people}/{who}/delete", {}))]
        return all_of((*before, gone, *after, send(v, people, good), *show(), gone))

    yield step("a person removed, and another added", 303, removed)
    shopper = "shop@example.com"
    theirs = {"user_id": "9100", "id": "9100", "person_id": "9100"}
    yield step("a person that names another account", 303, lambda v: (
        send(v, f"{people}/{last(v)}/delete", {}), of_another(shopper, [people, "/"], saved(people, {**good, **theirs}))(v))[1])
    for who in ("9100", "999999", "0", "-1", "x", "99999999999999999999"):
        for act, form in (("", good), ("/delete", {})):
            yield step(f"the person {who}{act}, of another or of nobody", 404, of_another(
                shopper, [people, "/"], lambda v, path=f"{people}/{who}{act}", form=form: all_of((
                    v.ask(people), not_found(send(v, path, {**form, "user_id": "9100"}))))))
    for who in ("9100", "999999"):
        yield step(f"the person {who} with a wrong goal", 303, of_another(shopper, [people], saved(f"{people}/{who}", wrong[4])))
    yield step("a person that cannot be read", 400, lambda v: v.ask(
        people, body=b"name=Luca&target_kcal=%G1", **{"Content-Type": FORM, "X-CSRF-Token": v.token()}))

    # Last: from here on the goals of the two apps are not the same.
    def made_up(v):
        """Where it goes, whether the number became the goal, and the message."""
        sent = send(v, accept, {"estimated_tdee": "1234"})
        said = re.search(r'id="flash-msg"[^>]*>\s*<span>(.*?)</span>', v.ask(stats)[2].decode(), re.S)[1]
        goal = re.search(r'name="target_kcal"[^>]* value="([^"]*)"', v.ask("/profile")[2].decode())[1]
        return *sent[:2], f"{goal == '1234'} {html.unescape(said).strip()}".encode()

    def not_taken(go, language):  # DV-215
        say = lambda key: html.unescape(message(language, key).decode())
        if go[2].decode() != "True " + say("stats.flash.target_updated").replace("{{.Kcal}}", "1234"):
            fail(f"Go says {go[2]!r}")
        return *go[:2], ("False " + say("stats.tdee.changed")).encode()

    yield step("an estimate that is not that of the page", 303, made_up, go_fix=not_taken)


def signed_out_steps(login, broken):
    """(name, status, what a visitor asks last) for the forms. Each has a visitor of its own."""
    _, email, password = login
    good = {"email": email, "password": password}
    new = {"email": "new@example.com", "display_name": "New", "password": "a made-up password"}
    say = lambda path, form: lambda v: v.post(path, form)

    def many(path, form, before=None):
        def ask(v):
            for _ in range(5):
                v.post(path, before or form)
            return v.post(path, form)
        return ask

    def after(path, form, then):
        def ask(v):
            v.post(path, form)
            return then(v)
        return ask

    yield "wrong password", 401, say("/login", {"email": f" {email} ", "password": "wrong"})
    yield "unknown email", 401, say("/login", {"email": 'x"><b>&\'@example.com', "password": "x"})
    yield "empty sign-in", 401, say("/login", {})
    yield "broken hash", 500, say("/login", {"email": broken, "password": "x"})
    yield "too many sign-ins", 429, many("/login", good, {"email": "many@example.com", "password": "x"})
    yield "signed in", 303, say("/login", good)
    for path in ("/login", "/register"):
        yield f"{path} when signed in", 303, after("/login", good, lambda v, p=path: v.ask(p))
    yield "signed out", 303, after("/login", good, say("/logout", {}))
    yield "signed out twice", 303, say("/logout", {})
    for name, change in {
        "no email": {"email": " "}, "no name": {"display_name": " "}, "no password": {"password": ""},
        "bad email": {"email": "new"}, "long name": {"display_name": "<" * 65}, "short password": {"password": "1234567"},
        "long password": {"password": "è" * 37}, "taken email": {"email": email.upper()},
    }.items():
        yield name, 422, say("/register", {**new, **change})
    yield "too many registrations", 429, many("/register", {})
    yield "no token", 403, lambda v: v.ask("/login", good)
    yield "another origin", 403, lambda v: v.ask("/login", good, Origin="http://example.com")
    yield "language", 303, say("/language", {"lang": "en", "next": "/register"})
    yield "language, outside", 303, say("/language", {"lang": "it", "next": "//example.com"})
    yield "language, unknown", 400, say("/language", {"lang": "xx"})
    yield "home after the language", 200, after("/language", {"lang": "en"}, lambda v: v.ask("/"))


def plan_steps(login, lang):
    """The nutrition plan. Not here, as the ids of the two apps would part: what Go saves and the app in Rust refuses (names
    over 200 characters, quantities over 100000, more than the most of DV-223) and the product that Go keeps (DV-224)."""
    password = login[2]
    sara, luca, client, new = (f"{name}@example.com" for name in ("sara-plan", "luca-plan", "client", f"new-plan-{lang}"))
    page, at = "/piano-nutrizionale", "/nutrizionista"
    food = lambda variation, **more: {"variation_id": str(variation), "ingredient_id": "9800", "quantity": "50", "qty_unit": "g", **more}

    def step(name, want, ask, email=sara, **differs):
        out = f"plan: {name}", want, lambda v: ask(enter(v, email, password))
        for what, how in differs.items():
            setattr(out[2], what, how)
        return out

    def was(old, *new):
        """Go answers with the status `old`; what the app in Rust answers."""
        def check(go, _):
            if go[0] != old:
                fail(f"Go answers {go[0]}, not {old}: {go[2][:200]!r}")
            return new
        return check

    def then(v, *answers):
        """Each answer, with the page after it: `answers` is read one at a time."""
        out = []
        for path, form in answers:
            out += [send(v, at + path, form), v.ask(page)]
        return all_of((*out, out[-2]))

    pages = lambda *paths: lambda v: all_of(v.ask(path) for path in paths)
    missing = lambda v, *asked: all_of(not_found(send(v, at + path, form)) for path, form in asked)
    part = lambda v, path: v.ask(at + path, **{"HX-Request": "true"})

    # --- the page.
    for name, email in {"a plan": sara, "no template in use": "no-template@example.com", "a template without meals": "no-meals@example.com",
                        "no plan yet": new, "the plan of a coach": client, "a coach and no plan of theirs": "client-alone@example.com",
                        "an empty plan of a coach": "client-empty@example.com", "the coach": "plan-coach@example.com"}.items():
        yield step(f"the page with {name}", 200, pages(page, page + "/", page + "?tab=template&user_id=9801"), email)
    yield step("its old address", 302, pages(at, at + "/"))

    def misled(v):
        text = v.ask(page)[2].decode()
        return 200, None, f"{'assegnato dal' in text or 'assigned by' in text} {'Qp mela' in text}".encode()

    def followed(go, _):  # DV-221
        if go[2] != b"True True":
            fail(f"Go does not show the plan of somebody else than the coach: {go[2]!r}")
        return 200, None, b"False False"

    yield step("the plan of somebody else than the coach", 200, misled, "client-misled@example.com", go_fix=followed)

    # --- what can be added.
    yield step("adding a food", 200, lambda v: all_of(part(v, f"/variations/{id}/add-food") for id in (9800, 9801)))
    yield step("adding a food, a page", 303, pages(f"{at}/variations/9800/add-food", f"{at}/variations/9804/add-food"))
    for bad in ("999999", "0", "-1", "x", "1.5", "99999999999999999999", "9804", "9805"):
        yield step(f"adding a food to {bad}", 404, lambda v, bad=bad: not_found(part(v, f"/variations/{bad}/add-food")))
    for bad in ("9805", "9804"):
        yield step(f"the client adding a food to {bad}", 404, lambda v, bad=bad: not_found(part(v, f"/variations/{bad}/add-food")), client)
    for query in ("", "q=qp", "kind=ingredient&q=%20Qp+FARRO+", "kind=ingredient&q=qp&off=1", "kind=ingredient&q=zz%3Cb%3E%22", "q=8000000000019&off=1",
                  "q=8000000000019", "kind=recipe", "kind=recipe&q=QP", "kind=recipe&q=zz%3Cb%3E%22"):
        yield step(f"the picker, {query}", 200, pages(f"{at}/picker?variation_id=9800&{query}"))

    def over_the_picker(go, _):  # DV-227
        old, new = b'hx-target="#modal-host"', b'hx-target="#modal-host-2"'
        if go[2].count(old) != 1:
            fail("Go does not put the new ingredient in place of the picker")
        return *go[:2], go[2].replace(old, new)

    yield step("the picker, a barcode that is not there", 200, lambda v: v.ask(f"{at}/picker?variation_id=9800&q=1234567890128&off=1"),
               go_fix=over_the_picker)
    for query in ("", "variation_id=", "variation_id=0", "variation_id=-1", "variation_id=x", "variation_id=9800&kind=x", "variation_id=9800&kind=Recipe"):
        yield step(f"the picker, {query!r}", 400, pages(f"{at}/picker?{query}"))
    for id in (9804, 999999):
        text = message(lang, "plan.error.variation_invalid")
        yield step(f"the picker of {id}", 404, pages(f"{at}/picker?variation_id={id}"),  # DV-222
                   go_fix=was(200, 404, "text/plain; charset=utf-8", b"\n[404 text/plain; charset=utf-8] " + text + b"\n"))

    # --- what is of another, or of nobody.
    def foreign(v, meal, variation, item):
        return missing(v, ("/variations", {"meal_type_id": meal, "name": "x"}), ("/items", food(variation)), (f"/meal-types/{meal}/delete", {}),
                       (f"/variations/{variation}/delete", {}), (f"/variations/{variation}/rename", {"name": "x"}),
                       (f"/variations/{variation}/duplicate", {}), (f"/items/{item}/delete", {}))

    for who, email in {"Sara": sara, "one without a plan": new}.items():
        for ids in ((9803, 9804, 9808), (999999, 999999, 999999)):
            yield step(f"{who} changes {ids}", 404, unchanged(luca, password, [page], lambda v, ids=ids: foreign(v, *ids)), email)
    for bad in ("x", "1.5", "99999999999999999999"):
        yield step(f"changes of {bad}", 404, lambda v, bad=bad: missing(v, *((f"/{path}", {"name": "x"}) for path in (
            f"meal-types/{bad}/delete", f"variations/{bad}/delete", f"variations/{bad}/rename", f"variations/{bad}/duplicate", f"items/{bad}/delete"))))
    yield step("the client changes the plan of the coach", 404, unchanged(client, password, [page], lambda v: foreign(v, 9804, 9805, 9809)), client)
    for recipe in (9802, 9804, 999999, 0):
        yield step(f"the recipe {recipe}", 404, lambda v, recipe=recipe: all_of((not_found(send(
            v, f"{at}/items", food(9800, ingredient_id="", recipe_id=str(recipe)))), v.ask(page), not_found(send(v, f"{at}/items/999999/delete", {})))))

    # --- what is refused, with its message.
    yield step("no meal", 303, lambda v: then(v, *(("/variations", {"meal_type_id": id, "name": "x"}) for id in ("", "0", "-1", "x", "1.5"))))
    yield step("a meal without a name", 303, lambda v: then(v, ("/meal-types", {}), ("/meal-types", {"name": "  "})))
    yield step("a name too long", 303, lambda v: then(v, ("/variations/9800/rename", {"name": "è" * 201})))
    yield step("no variation", 303, lambda v: then(v, *(("/items", food(id)) for id in ("", "0", "-1", "x"))))
    yield step("a wrong quantity", 303, lambda v: then(v, *(("/items", food(9800, quantity=q)) for q in ("", "0", "-1", "x", "NaN", "Inf", "1e400", "1,5,5"))))
    yield step("no food", 303, lambda v: then(v, *(("/items", food(9800, ingredient_id=id, recipe_id=id)) for id in ("", "x"))))
    yield step("a product that is not there", 303, lambda v: then(v, *(
        ("/items", food(9800, ingredient_id="", barcode=code)) for code in ("1234567890128", "8000000000033", "x"))))
    for name, more in {"another unit": {"qty_unit": "kg"}, "no such ingredient": {"ingredient_id": "999999"}, "two foods": {"recipe_id": "9800"}}.items():
        yield step(f"a food with {name}", 303, lambda v, more=more: send(v, f"{at}/items", food(9800, **more)),  # DV-224
                   go_fix=was(500, 303, page, b""))

    # --- what changes.
    def key(v, meal):
        """What the button of a new variation of the meal says."""
        return html.unescape(re.search(rf'data-new-variation="([^"]*)" data-meal="{meal}"', v.ask(page)[2].decode())[1])

    found = lambda v, pattern: {int(id) for id in re.findall(pattern, v.ask(page)[2].decode())}
    last = lambda v: max(found(v, r'data-var="(\d+)"'))  # the variation made last
    items = lambda v: found(v, r"/nutrizionista/items/(\d+)/delete")

    def variations(v):
        out = [then(v, ("/variations", {"meal_type_id": key(v, "COLAZIONE"), "name": name})) for name in (' Una <b>"&\' ', "è" * 200, "")]
        id = last(v)
        out.append(then(v, (f"/variations/{id}/duplicate", {}), *((f"/variations/{id}/rename", {"name": name}) for name in ("Mia", " ", '<i>"&\''))))
        out.append(then(v, (f"/variations/{id}/duplicate", {}), *((f"/variations/{id + i}/delete", {}) for i in (2, 1, 0, -1, -2))))
        return all_of((*out, out[-1]))

    yield step("variations made, copied, renamed and deleted", 303, variations)

    def foods(v):
        before = items(v)
        out = [then(v, *(("/items", form) for form in (
            food(9800), food(9800, ingredient_id="", ref_id="9801", quantity=" 1,5 ", qty_unit="pz"), food(9800, ingredient_id="9802", qty_unit="", unit="ml"),
            food(9800, ingredient_id="", recipe_id="9800", qty_unit="", quantity="2"), food(9800, ingredient_id="", recipe_id="9801", quantity="0.25"),
            food(9800, ingredient_id="x", recipe_id="9801"), food(9800, ingredient_id="", barcode=" 8000000000019 "),
            food(9800, ingredient_id="9801", barcode="8000000000019"))))]
        new = sorted(items(v) - before)
        out.append(then(v, ("/variations/9800/duplicate", {}), *((f"/items/{id}/delete", {}) for id in new)))
        out.append(then(v, (f"/variations/{last(v)}/delete", {})))
        return all_of((*out, out[-1]))

    yield step("foods added and removed", 303, foods)

    def meal(v):
        out = [then(v, ("/meal-types", {"name": ' Nuovo <b>"&\' '}), ("/variations", {"meal_type_id": key(v, "Cena"), "name": "Sera"}))]
        out.append(then(v, (f"/meal-types/{key(v, 'Cena')}/delete", {})))
        return all_of((*out, out[-1]))

    yield step("a meal made and deleted", 303, meal)

    def switched(v):
        out = []
        for template in (9801, 9800):
            answer = send(v, f"/templates/{template}/activate", {})
            out += [answer, v.ask(answer[1])]
        return all_of((*out, out[-2]))

    yield step("another template in use", 303, switched)

    def first_time(v):
        """From nothing to a week: its meals are in the order of the template, also when the second was filled first."""
        out = [then(v, ("/variations", {"meal_type_id": key(v, meal), "name": meal})) for meal in ("Cena", "12")]
        last_one = last(v)
        out.append(then(v, ("/items", food(last_one)), ("/items", food(last_one - 1, ingredient_id="9801", quantity="3", qty_unit="pz"))))
        week = send(v, "/week/generate", {"start": "2003-06-02"})
        return all_of((*out, week, v.ask(week[1]), week))

    yield step("the first plan, and a week from it", 303, first_time, new)


def account_steps(lang, provider, today):
    """The same for the settings of the account. Each step makes an account of its own, in both apps:
    the passwords of one are limited, and some end it. Not here: a password over 72 bytes (DV-72), the
    tokens on a page with an error (DV-77), the tries of a second session (DV-81) and the most tokens (DV-82)."""
    page, password, new = "/settings/account", "a made-up password", "another made-up one"
    made = iter(range(1, 1000))

    def step(name, want, ask):
        account = {"email": f"{lang}{next(made)}@example.com", "display_name": 'è <b>"Lù"</b>', "password": password}

        def run(v):
            if v.post("/register", account)[:2] != (303, "/onboarding"):
                fail(f"{name}: no account")
            return ask(v, account)
        return name, want, run

    def change(v, current=password, first=new, second=new):
        return v.post("/settings/password", {"current_password": current, "new_password": first, "confirm_password": second})

    def sign_in(v, account, password):
        other = Visitor(v.base, v.ip, {"lang": lang})
        return other, other.post("/login", {**account, "password": password})

    def another_session(v, account):
        other, _ = sign_in(v, account, password)
        change(v)
        return other.ask(page)

    def after(first, then):
        def ask(v, account):
            first(v)
            return then(v, account)
        return ask

    def sixth(last):
        def ask(v, _):
            for i in range(5):
                change(v, "wrong") if i % 2 else change(v, password, "short")
            return last(v)
        return ask

    create = lambda v, name="Casa <i>&\"'", **headers: v.post("/settings/api-tokens", {"name": name}, **headers)
    end = lambda v, given=password: v.post("/settings/delete-account", {"password": given})

    def revoke(v, _):
        text = create(v)[2].decode()
        return v.post(re.search(r"/settings/api-tokens/\d+/revoke", text)[0], {})

    show = lambda v, _: v.ask(page)
    yield from second_steps(step, lambda v, account: sign_in(v, account, password), password)
    yield step("the account", 200, show)
    if provider:
        another = lambda v: Visitor(v.base, v.ip, {"lang": lang})
        yield from passkey_steps(step, another, password)
        yield from email_steps(step, another, password)
        yield from reset_steps(step, another, password)
        yield from sso_steps(step, another, password, provider)
        yield step("a token without the feature, page", 303, lambda v, _: create(v, Accept="text/html"))
        yield step("a token without the feature, program", 403, lambda v, _: create(v))
        return
    yield from settings_steps(step, password)
    yield from week_steps(step, today)
    for path in ("/email/start", "/email/confirm"):
        yield step(f"{path} without a mail server", 303, lambda v, _, p=path: v.post(SECURITY + p, {}))
    yield step("the code by email without a mail server", 303, lambda v, _: v.ask(SECURITY + "/email"))
    yield step("the account, slash", 200, lambda v, _: v.ask(page + "/"))
    yield step("the account, another message", 200, lambda v, _: v.ask(page + "?ok=x&ok=password"))
    yield step("the account after the sign-in", 200, lambda v, a: sign_in(v, a, password)[0].ask(page))
    yield step("the account of nobody", 303, after(lambda v: v.post("/logout", {}), show))
    yield step("wrong current password", 422, lambda v, _: change(v, "wrong", "short"))
    yield step("new password too short", 422, lambda v, _: change(v, password, "1234567", "x"))
    yield step("new password not repeated", 422, lambda v, _: change(v, password, new, new + "x"))
    yield step("new password too long and not repeated", 422, lambda v, _: change(v, password, "è" * 37, new))
    yield step("password changed", 303, lambda v, _: change(v))
    yield step("page after the change", 200, after(change, lambda v, _: v.ask(page + "?ok=password")))
    yield step("another session after the change", 303, another_session)
    yield step("the old password", 401, after(change, lambda v, a: sign_in(v, a, password)[1]))
    yield step("the new password", 303, after(change, lambda v, a: sign_in(v, a, new)[1]))
    yield step("too many passwords", 429, sixth(change))
    yield step("too many passwords, deletion", 429, sixth(end))
    yield step("deletion, wrong password", 422, lambda v, _: end(v, "wrong"))
    yield step("deletion", 303, lambda v, _: end(v))
    yield step("page after the deletion", 303, after(end, show))
    yield step("sign-in after the deletion", 401, after(end, lambda v, a: sign_in(v, a, password)[1]))
    yield step("new token", 200, lambda v, _: create(v))
    yield step("new token, 100 letters", 200, lambda v, _: create(v, "è" * 100))
    yield step("new token, 101 letters", 303, lambda v, _: create(v, "è" * 101))
    yield step("new token without a name", 303, lambda v, _: create(v, ""))
    yield step("page after two tokens", 200, after(create, after(lambda v: create(v, " "), show)))
    yield step("token revoked", 303, revoke)
    yield step("page after the revocation", 200, after(lambda v: revoke(v, None), show))
    for token in ("x", "9223372036854775808"):
        yield step(f"revoke {token}", 404, lambda v, _, t=token: v.post(f"/settings/api-tokens/{t}/revoke", {}))
    yield step("revoke none", 303, lambda v, _: v.post("/settings/api-tokens/999999/revoke", {}))


FORM = "application/x-www-form-urlencoded"


def settings_steps(step, password):
    """The You page, the index of Settings and the sections that are not of the account, the switches and the
    meal times. Not here: a session that ends while a request waits (DV-126), a list of meal times that cannot
    be read (DV-125), another address that is no section (DV-98)."""
    def unnamed(step):
        """A page where Go says that the time of a meal with a blank name is wrong: the app in Rust asks for
        the name (DV-127)."""
        step[2].go_says = ("meal_times.flash.invalid_time", "week.flash.meal_name_required")
        return step

    pages = ["/tu", "/settings", "/settings/aspetto", "/settings/orari", "/settings/elenchi", "/settings/app"]
    out = lambda v: v.post("/logout", {})

    def then(*first):
        """Does each of `first` with the browser, then answers as the last."""
        def ask(v, _):
            for one in first[:-1]:
                one(v)
            return first[-1](v)
        return ask

    get = lambda path: lambda v: v.ask(path)
    for path in pages:
        yield step(path, 200, then(get(path)))
        yield step(path + "/", 200, then(get(path + "/")))
        yield step(f"{path} of nobody", 303, then(out, get(path)))
    for theme in THEMES[1:]:
        yield step(f"appearance with {theme}", 200, then(lambda v, t=theme: v.cookies.update(t), get("/settings/aspetto")))
    for chosen in ("it", "en", ""):
        choose = lambda v, c=chosen: v.post("/language", {"lang": c, "next": "/settings/aspetto"})
        for path in ("/settings/aspetto", "/settings", "/tu"):
            yield step(f"{path} after the choice of {chosen!r}", 200, then(choose, get(path)))

    for path, name, page in (("/settings/keep-awake", "keep_awake", "/settings/aspetto"),
                             ("/settings/show-meal-times", "show_meal_times", "/settings/orari"),
                             ("/settings/recipe-photos", "show_recipe_photos", "/settings/elenchi"),
                             ("/settings/workouts-in-goal", "workouts_in_goal", "/settings/elenchi")):
        def send(*values, path=path, name=name, **headers):
            return lambda v: v.ask(path, [("csrf_token", v.token()), *((name, x) for x in values)], **headers)

        def raw(body, kind=FORM, to=path, header=True, name=name):
            """The token in a header, or in the form."""
            def ask(v):
                if header:
                    return v.ask(to, body=body.encode(), **{"Content-Type": kind, "X-CSRF-Token": v.token()})
                token = urllib.parse.urlencode({"csrf_token": v.token()})
                return v.ask(to, body=f"{token}&{body}".encode(), **{"Content-Type": kind})
            return ask

        for values in (("0", "1"), ("0",), ("1",), ("on",), ()):
            yield step(f"{path} {values}", 303, then(send(*values)))
            yield step(f"{path} {values}, page", 200, then(send(*values), get(page)))
        yield step(f"{path} on then off, page", 200, then(send("0", "1"), send("0"), get(page)))
        yield step(f"{path} off then on, page", 200, then(send("0"), send("1"), get(page)))
        yield step(f"{path} without a token", 403, then(lambda v, p=path, n=name: v.ask(p, {n: "1"})))
        yield step(f"{path} of nobody", 303, then(out, send("1")))
        on = f"{name}=1"
        for body in (f"{on}&x=%zz", f"{on}&a;b", f"{on}&x=%4"):
            yield step(f"{path} {body}, token in a header", 400, then(raw(body)))
            yield step(f"{path} {body}, token in the form", 303, then(raw(body, header=False)))
            yield step(f"{path} {body}, token in the form, page", 200, then(raw(body, header=False), get(page)))
        yield step(f"{path} with a query that cannot be read", 400, then(raw(on, to=path + "?x=%zz")))
        yield step(f"{path} with a type that is none", 400, then(raw(on, ";;")))
        yield step(f"{path} with another type", 303, then(raw(on, "application/json")))
        yield step(f"{path} with another type, page", 200, then(raw(on, "application/json"), get(page)))
        yield step(f"{path} with the token in a header", 303, then(raw(on)))
        yield step(f"{path} with the token in a header, page", 200, then(raw(on), get(page)))
        yield step(f"{path} only in the query", 303, then(raw("", to=f"{path}?{on}")))
        yield step(f"{path} only in the query, page", 200, then(raw("", to=f"{path}?{on}"), get(page)))
        if name == "keep_awake":
            for value, want in (("true", 204), ("false", 204), ("", 303)):
                yield step(f"{path} from htmx {value!r}", want, then(send("1", **{"HX-Request": value})))
                yield step(f"{path} from htmx {value!r}, page", 200,
                           then(send("1", **{"HX-Request": value}), get(page)))

    def save(name, start="12:30", end=""):
        return lambda v: v.post("/settings/meal-times", {"name": name, "start_time": start, "end_time": end})

    remove = lambda name: lambda v: v.post("/settings/meal-times/delete", {"name": name})
    orari = get("/settings/orari")
    some = (save(' Cena <b>"&\' ', " 20:00 ", " 21:00 "), save("Pranzo {name}"), save("è", "07:00"), save("È", "07:00"))
    yield step("a meal time", 303, then(save("Lunch")))
    yield step("meal times, page", 200, then(*some, orari))
    yield step("a meal time changed", 200, then(save("Lunch"), save("LUNCH", "13:00", "14:00"), orari))
    for refused in (("", "12:00", ""), (" ", "12:00", ""), ("x", "", ""), ("x", "8:00", ""), ("x", "24:00", ""),
                    ("x", "12:60", ""), ("x", "12:00", "12:00"), ("x", "12:00", "11:59"), ("x", "12:00", "x"),
                    ("x" * 201, "", ""), ("è" * 201, "12:00", "")):
        label = f"a meal time refused: {refused[0][:5]!r} {refused[1:]}"
        yield step(label, 303, then(save(*refused)))
        page = step(f"{label}, page", 200, then(*some, save(*refused), orari))
        yield page if refused[0].strip() else unnamed(page)
        yield step(f"{label}, page twice", 200, then(save(*refused), orari, orari))
    yield step("a meal time of 200 letters", 200, then(save("è" * 200), orari))
    for body in ("name=%zz&start_time=12:00", "name=x&start_time=12:00&end_time=%zz", "name=a;b&start_time=12:00"):
        def post(v, body=body):
            token = urllib.parse.urlencode({"csrf_token": v.token()})
            return v.ask("/settings/meal-times", body=f"{token}&{body}".encode(), **{"Content-Type": FORM})
        page = step(f"a meal time as {body}", 200, then(post, orari))
        yield unnamed(page) if body.startswith(("name=%zz", "name=a;b")) else page
    for name in ("Lunch", " lunch ", "Dinner", ""):
        yield step(f"a meal time deleted: {name!r}", 303, then(save("Lunch"), remove(name)))
        yield step(f"a meal time deleted: {name!r}, page", 200, then(save("Lunch"), remove(name), orari))
    for path in ("/settings/meal-times", "/settings/meal-times/delete"):
        yield step(f"{path} without a token", 403, then(lambda v, p=path: v.ask(p, {"name": "x"})))
        yield step(f"{path} of nobody", 303, then(out, lambda v, p=path: v.post(p, {"name": "x"})))


def week_steps(step, today):
    """The week of a new account: the empty page and the tour, the dialogs, and the meals and reminders added,
    moved in time, ordered and removed. Not here: a week of reminders only, which the app in Rust shows as
    one to fill (DV-130), a date without `start` in the request of a dialog (DV-129), and a session that ends
    while a request waits (DV-131)."""
    monday = today - dt.timedelta(days=today.weekday())
    day = monday + dt.timedelta(days=2)
    at = f"?start={monday}"
    page = f"/{at}&day={day}"
    htmx = {"HX-Request": "true"}
    queued = {**htmx, "X-Week-Queue": "1"}
    kinds = {"htmx": (htmx, 200), "a plain form": ({}, 303), "the queue": (queued, 204)}
    refused = {"htmx": (htmx, 204), "a plain form": ({}, 303), "the queue": (queued, 422)}
    get = lambda path, **headers: lambda v: v.ask(path, **headers)
    send = lambda path, form, **headers: lambda v: v.post(path, form, **headers)
    meal = lambda name="Lunch", start="12:30", on=2, **headers: send(
        f"/meals{at}", {"start": str(monday), "day_of_week": str(on), "name": name, "start_time": start}, **headers)
    reminder = lambda name="Pill", start="08:00", end="", note="a & <b>", on=2, **headers: send(
        f"/reminders{at}", {"day_of_week": str(on), "name": name, "note": note, "start_time": start, "end_time": end},
        **headers)

    def then(*first):
        """Does each of `first` with the browser, then answers as the last."""
        def ask(v, _):
            for one in first[:-1]:
                one(v)
            return first[-1](v)
        return ask

    def ids(v):
        return re.findall(r'<article [^>]*data-id="(\d+)"', v.ask(page)[2].decode())

    def with_ids(then_ask, *first):
        """`then_ask` gets the ids of the meals of the day, by time."""
        def ask(v, _):
            for one in first:
                one(v)
            return then_ask(v, ids(v))
        return ask

    def status_only(ask):
        """Go draws its page of the 404 in the layout; not built yet (DV-98)."""
        return lambda v, a: (ask(v, a)[0], None, b"")

    for path in ("/", page, f"/?start={monday + dt.timedelta(days=3)}", "/?start=nonsense&day=x",
                 f"/?start=%20{monday}%20&day={day}"):
        yield step(f"the empty week {path}", 200, then(get(path)))
    yield step("the tour dismissed", 204, then(send("/tour/dismiss", {})))
    yield step("after the tour", 200, then(send("/tour/dismiss", {}), get("/")))
    yield step("the tour again", 303, then(send("/tour/dismiss", {}), send("/tour/restart", {})))
    yield step("the tour again, page", 200, then(send("/tour/dismiss", {}), send("/tour/restart", {}), get("/")))

    for path, want in ((f"/days/{day}", 200), (f"/days/{monday - dt.timedelta(days=30)}", 200)):
        yield step(path, want, then(get(path, **htmx)))
        yield step(f"{path} of a plain visit", want, then(get(path)))
        yield step(f"{path} after a meal", want, then(meal(), reminder(), get(path, **htmx)))
    for path in ("/days/x", "/days/2026-02-30", "/days/2026-1-1"):
        yield step(path, 404, status_only(then(get(path))))

    for kind, (headers, want) in kinds.items():
        yield step(f"a meal from {kind}", want, then(meal(**headers)))
        yield step(f"a meal without a time from {kind}", want, then(meal(start="", **headers)))
        yield step(f"a reminder from {kind}", want, then(meal(), reminder(end="09:00", **headers)))
    yield step("meals, page", 200, then(
        meal('Cena <b>"&\' ', " 20:00 "), meal("è" * 200, "07:00"), reminder(), meal("Spuntino", ""), get(page)))
    yield step("meals, another day", 200, then(meal(on=0), meal(on=6), get(f"/{at}&day={monday}")))

    for label, form in {
        "no day": meal(on=""), "a day past the week": meal(on=7), "no name": meal(" "), "a long name": meal("x" * 201),
        "a wrong time": meal(start="25:00"), "a reminder without a day": reminder(on=-1),
        "a reminder without a name": reminder(" "), "a reminder with a long name": reminder("x" * 201),
        "a reminder without a time": reminder(start=""), "a reminder that ends before": reminder(end="07:00"),
        "a reminder with a long note": reminder(note="x" * 201),
    }.items():
        for kind, (headers, want) in refused.items():
            def ask(v, form=form, headers=headers):
                plain = v.post
                v.post = lambda path, fields, **more: plain(path, fields, **{**more, **headers})
                try:
                    return form(v)
                finally:
                    v.post = plain
            one = step(f"{label} from {kind}", want, then(ask))
            if kind != "the queue" and label not in ("no day", "a day past the week", "a reminder without a day"):
                one[2].go_goes = (f"/?start={monday}", page)  # DV-134
            yield one
            yield step(f"{label} from {kind}, page", 200, then(ask, get(page)))

    two = (meal("Breakfast", "08:00"), meal("Lunch", "12:30"))
    for kind, (headers, want) in kinds.items():
        move = lambda v, found, headers=headers: v.post(
            f"/meals/{found[0]}/time{at}", {"start_time": "21:00", "end_time": "22:00"}, **headers)
        remove = lambda v, found, headers=headers: v.post(f"/meals/{found[1]}/delete{at}", {}, **headers)
        order = lambda v, found, headers=headers: v.post(
            f"/meals/reorder{at}&day_of_week=2", {"ids": f" {found[1]}, {found[0]} "}, **headers)
        for label, change in (("a new time", move), ("a meal removed", remove), ("a new order", order)):
            yield step(f"{label} from {kind}", want, with_ids(change, *two))
    for label, change in {
        "a new time": lambda v, f: v.post(f"/meals/{f[0]}/time{at}", {"start_time": "21:00"}),
        "a meal removed": lambda v, f: v.post(f"/meals/{f[0]}/delete{at}", {}),
        "a new order": lambda v, f: v.post(f"/meals/reorder{at}&day_of_week=2", {"ids": f"{f[1]},{f[0]}"}),
    }.items():
        yield step(f"{label}, page", 200, with_ids(lambda v, f, c=change: c(v, f) and v.ask(page), *two))
    for kind, (headers, want) in refused.items():
        one = step(f"a wrong new time from {kind}", want, with_ids(
            lambda v, f, h=headers: v.post(f"/meals/{f[0]}/time{at}", {"start_time": "x"}, **h), *two))
        if kind != "the queue":
            one[2].go_goes = (f"/?start={monday}", page)  # DV-134
        yield one

    for path, want in (("/meals/999999/delete", 404), ("/meals/999999/time", 404)):
        form = {"start_time": "10:00"}
        yield step(path, want, then(send(path + at, form)))
    yield step("a wrong time of no meal", 303, then(send(f"/meals/999999/time{at}", {"start_time": "x"})))
    for path in ("/meals/x/delete", "/meals/9223372036854775808/time"):
        yield step(path, 404, status_only(then(send(path + at, {}))))

    def of_another(path, form):
        def ask(v, account):
            two[0](v)
            found = ids(v)[0]
            other = Visitor(v.base, v.ip, {"lang": v.cookies["lang"]})
            other.post("/register", {**account, "email": f"other-{account['email']}"})
            answer = other.post(path.format(found) + at, form)
            # What the owner sees afterwards shows that nothing changed.
            return (answer[0], None, answer[2] + v.ask(page)[2])
        return ask

    yield step("a meal of another, removed", 404, of_another("/meals/{}/delete", {}))
    yield step("a meal of another, moved", 404, of_another("/meals/{}/time", {"start_time": "10:00"}))
    for label, query, form, want in (
        ("no day", at, {"ids": "1"}, 400), ("a day past the week", f"{at}&day_of_week=7", {"ids": "1"}, 400),
        ("no ids", f"{at}&day_of_week=2", {}, 400), ("ids that are none", f"{at}&day_of_week=2", {"ids": "1,x"}, 400),
        ("an empty list", f"{at}&day_of_week=2", {"ids": " , "}, 400),
        ("another meal", f"{at}&day_of_week=2", {"ids": "999999"}, 409),
    ):
        yield step(f"an order with {label}", want, then(*two, send(f"/meals/reorder{query}", form)))

    for path in (f"/week/add?start={monday}&date={day}", f"/week/add?start={monday}&day=2",
                 f"/week/meal?day=6&start={monday}", f"/week/reminder?day=0&start={monday}"):
        yield step(path, 200, then(get(path, **htmx)))
        yield step(f"{path} of a plain visit", 303, then(get(path)))
        yield step(f"{path} of nobody", 303, then(send("/logout", {}), get(path, **htmx)))
    for path in (f"/week/add?start={monday}", f"/week/add?start={monday}&date=x&day=1",
                 f"/week/add?start={monday}&date={monday - dt.timedelta(days=1)}",
                 f"/week/meal?day=7&start={monday}", f"/week/reminder?start={monday}&date={day}"):
        yield step(path, 400, then(get(path, **htmx)))
    for path in ("/meals", "/meals/reorder", "/meals/1/delete", "/meals/1/time", "/reminders", "/tour/dismiss",
                 "/tour/restart"):
        yield step(f"{path} without a token", 403, then(lambda v, p=path: v.ask(p, {"name": "x"})))
        yield step(f"{path} of nobody", 303, then(send("/logout", {}), send(path, {})))


def household_steps(login, today):
    """The week of the account of the data set, with the people of its household, its cheats, its workouts
    and a template; then a week without food, to fill."""
    user_id, email, password = login
    monday = today - dt.timedelta(days=today.weekday())

    def step(name, want, ask):
        def run(v):
            if v.post("/login", {"email": email, "password": password})[0] != 303:
                fail(f"{name}: no sign-in")
            v.post("/language", {"lang": v.cookies["lang"], "next": "/"})
            v.ask("/")  # the message of the sign-in
            return ask(v)
        return name, want, run

    days = [monday - dt.timedelta(days=7) + dt.timedelta(days=i) for i in range(14)]
    for d in days:
        start = d - dt.timedelta(days=d.weekday())
        yield step(f"household {d}", 200, lambda v, d=d, s=start: v.ask(f"/?start={s}&day={d}"))
        yield step(f"household, card of {d}", 200, lambda v, d=d: v.ask(f"/days/{d}", **{"HX-Request": "true"}))
    for weeks in (1, 2, -20):
        start = monday + dt.timedelta(weeks=weeks)
        yield step(f"a week to fill, {weeks} from now", 200, lambda v, s=start: v.ask(f"/?start={s}"))
        yield step(f"a day to fill, {weeks} from now", 200, lambda v, s=start: v.ask(f"/days/{s}"))


def message(lang, key):
    """A text of the catalogs as it is written in a page."""
    for file in (REPO / "internal/i18n/locales" / lang).glob("*.json"):
        text = json.loads(file.read_text(encoding="utf-8")).get(key)
        if text:
            return text.replace("'", "&#39;").encode()
    fail(f"no text for {key}")


def second_steps(step, sign_in, password):
    """The second step of the sign-in and its settings. Not here: an account that is deleted or has another
    password meanwhile (DV-85), a secret that cannot be read (DV-86, DV-88), a first account still signed in
    (DV-87) and another session (DV-89, DV-90). The code by email is in `email_steps`."""
    page, second = "/settings/sicurezza", "/login/2fa"
    settings = lambda path, form={}: lambda v: v.post(SECURITY + path, form)
    right, wrong = {"password": password}, {"password": "wrong"}

    def on(then):
        """With the app turned on."""
        def ask(v, _):
            turn_on(v, password)
            return then(v)
        return ask

    def asked(then):
        """After the password: `then` gets another browser, a right code and a recovery code."""
        def ask(v, account):
            key, last, answer = turn_on(v, password)
            other, to = sign_in(v, account)
            if to[:2] != (303, second):
                fail(f"no second step: {to[:2]}")
            return then(other, next_code(key, last)[0], recovery_codes(answer)[0])
        return ask

    def give(v, code, method="totp"):
        return v.post(second, {"code": code, "method": method})

    def then(first, last):
        def ask(*args):
            first(*args)
            return last(*args)
        return ask

    def confirm(code, given):
        return lambda v, _: v.post(SECURITY + "/totp/confirm", {
            "code": code or app_code(scan(v), int(time.time()) // 30), "password": given})

    def replayed(v, account):
        key, last, _ = turn_on(v, password)
        return give(sign_in(v, account)[0], app_code(key, last))

    def five(v, *_):
        for _ in range(5):
            answer = give(v, "12345")
        return answer

    yield step("security, off", 200, lambda v, _: v.ask(page))
    yield step("security, slash", 200, lambda v, _: v.ask(page + "/"))
    yield step("security, on", 200, on(then(lambda v: v.ask(page), lambda v: v.ask(page))))
    yield step("the QR code", 200, lambda v, _: v.ask(SECURITY + "/totp"))
    yield step("the code of the app before the QR code", 303, lambda v, _: v.ask(SECURITY + "/totp/confirm"))
    yield step("the code of the app", 200, lambda v, _: scan(v) and v.ask(SECURITY + "/totp/confirm"))
    yield step("turned on", 200, lambda v, _: turn_on(v, password)[2])
    yield step("turned on, wrong code", 422, then(lambda v, _: scan(v), confirm("12345", password)))
    yield step("turned on, wrong password", 422, confirm("", "wrong"))
    for path in ("/totp", "/totp/confirm"):
        yield step(f"{path} when on", 303, on(lambda v, p=path: v.ask(SECURITY + p)))
    yield step("new codes when off", 303, lambda v, _: settings("/codes", right)(v))
    yield step("new codes", 200, on(settings("/codes", right)))
    for path in ("/codes", "/totp/disable"):
        refused = settings(path, wrong)
        yield step(f"{path}, wrong password", 303, on(refused))
        yield step(f"page after {path}, wrong password", 200, on(then(refused, lambda v: v.ask(page))))
    yield step("turned off", 303, on(settings("/totp/disable", right)))
    yield step("page after it was turned off", 200, on(then(settings("/totp/disable", right), lambda v: v.ask(page))))

    for path in (second, second + "?m=recovery", second + "?m=totp", second + "?m=x&m=recovery"):
        yield step(f"{path}, nothing asked", 303, lambda v, _, p=path: v.ask(p))
        yield step(path, 200, asked(lambda v, *_, p=path: v.ask(p)))
    yield step("a code, nothing asked", 303, lambda v, _: give(v, "12345"))
    yield step("wrong code", 401, asked(lambda v, *_: give(v, "12345")))
    yield step("wrong recovery code", 401, asked(lambda v, *_: give(v, 'x"><b>', "recovery")))
    yield step("no code", 401, asked(lambda v, *_: v.post(second, {})))
    yield step("right code", 303, asked(lambda v, code, _: give(v, f" {code[:3]} {code[3:]} ")))
    yield step("right code, page", 200, asked(then(lambda v, code, _: give(v, code), lambda v, *_: v.ask(page))))
    yield step("right code, twice", 303, asked(then(lambda v, code, _: give(v, code), lambda v, code, _: give(v, code))))
    yield step("the code that turned it on", 401, replayed)
    yield step("recovery code", 303, asked(lambda v, _, code: give(v, code.upper().replace("-", " "), "recovery")))
    yield step("recovery code, page", 200, asked(then(lambda v, _, code: give(v, code, "recovery"), lambda v, *_: v.ask(page))))
    yield step("recovery code as one of the app", 401, asked(lambda v, _, code: give(v, code)))
    yield step("fifth wrong code", 401, asked(five))
    yield step("locked", 429, asked(then(five, lambda v, code, _: give(v, code))))
    yield step("locked, recovery code", 429, asked(then(five, lambda v, _, code: give(v, code, "recovery"))))


def add_passkey(v, password, name="Casa <b>&\"'"):
    """Makes one: the key and the answer."""
    key = Key()
    status, _, options = v.json(SECURITY + "/passkeys/begin", {"name": name, "password": password})
    if status != 200:
        fail(f"no passkey begun: {status} {options}")
    return key, v.json(SECURITY + "/passkeys/finish", key.made(json.loads(options)))


def use_passkey(v, key):
    options = json.loads(v.json("/login/passkey/begin", {})[2])
    return v.json("/login/passkey/finish", key.signed(options))


def passkey_steps(step, another, password):
    """The passkeys. Not here: the clock of each ceremony (DV-93), the removal of one that is not there (DV-94),
    what only the library of Go accepts (DV-95), and the 404 page (DV-98)."""
    page, new = "/settings/sicurezza", SECURITY + "/passkeys/new"
    begin = lambda v, name="x", given=password: v.json(SECURITY + "/passkeys/begin", {"name": name, "password": given})

    def added(then):
        """With a passkey: `then` gets the browser of the account, another one and the key."""
        def ask(v, _):
            key, answer = add_passkey(v, password)
            if answer[0] != 200:
                fail(f"no passkey: {answer}")
            return then(v, another(v), key)
        return ask

    def used(change=lambda key: None, then=lambda other, answer: answer):
        """Signs in, then again after `change`."""
        def ask(v, other, key):
            use_passkey(other, key)
            change(key)
            other = another(v)
            return then(other, use_passkey(other, key))
        return added(ask)

    def twice(v, other, key):
        answer = key.signed(json.loads(other.json("/login/passkey/begin", {})[2]))
        other.json("/login/passkey/finish", answer)
        return other.json("/login/passkey/finish", answer)

    def spoiled(v, _):
        answer = Key().made(json.loads(begin(v)[2]))
        answer["response"]["attestationObject"] = "AAAA"
        return v.json(SECURITY + "/passkeys/finish", answer)

    def past_a_code(v, other, key):
        turn_on(v, password)
        use_passkey(other, key)
        return other.ask(page)

    def many(v, _):
        for _ in range(20):
            v.json("/login/passkey/begin", {})
        return v.json("/login/passkey/begin", {})

    def remove(v, given=password):
        path = re.search(SECURITY + r"/passkeys/\d+/delete", v.ask(page)[2].decode())[0]
        return v.post(path, {"password": given})

    yield step("new passkey, page", 200, lambda v, _: v.ask(new))
    yield step("new passkey, options", 200, lambda v, _: begin(v))
    yield step("second passkey, options", 200, added(lambda v, *_: begin(v)))
    for name in ("", " \t", "è" * 33):
        yield step(f"passkey named {name!r}", 422, lambda v, _, n=name: begin(v, n, "wrong"))
    yield step("new passkey, wrong password", 403, lambda v, _: begin(v, "è" * 32, "wrong"))
    for body in ("", "x", "[]", '{"name": 1}', json.dumps({"name": "x" * 70_000})):
        yield step(f"new passkey, {body[:12]!r}", 400, lambda v, _, b=body: v.json(SECURITY + "/passkeys/begin", b))
    yield step("new passkey", 200, lambda v, _: add_passkey(v, password)[1])
    yield step("new passkey, not begun", 401, lambda v, _: v.json(SECURITY + "/passkeys/finish", {}))
    yield step("new passkey, refused", 422, spoiled)
    yield step("page with a passkey", 200, added(lambda v, *_: v.ask(page)))
    yield step("page with a used passkey", 200, added(lambda v, other, key: use_passkey(other, key) and v.ask(page)))
    yield step("sign-in with a passkey, options", 200, lambda v, _: another(v).json("/login/passkey/begin", {}))
    yield step("sign-in with a passkey, not begun", 401, lambda v, _: another(v).json("/login/passkey/finish", {}))
    yield step("sign-in with a passkey", 200, added(lambda v, other, key: use_passkey(other, key)))
    yield step("sign-in with a passkey, page", 200, used(then=lambda other, _: other.ask(page)))
    yield step("sign-in with a passkey past the second step", 200, added(past_a_code))
    yield step("sign-in with a passkey, twice", 401, added(twice))
    yield step("sign-in with an old copy", 401, used(lambda key: setattr(key, "count", 0)))
    yield step("sign-in with another handle", 401, used(lambda key: setattr(key, "handle", b"x" * 32)))
    yield step("sign-in with another key", 401, used(lambda key: setattr(key, "private", Key().private)))
    yield step("sign-in with an unknown passkey", 401, used(lambda key: setattr(key, "id", b"x" * 32)))
    yield step("too many sign-ins with a passkey", 429, many)
    yield step("passkey removed", 303, added(lambda v, *_: remove(v)))
    yield step("passkey removed, page", 200, added(lambda v, *_: remove(v) and v.ask(page)))
    yield step("passkey removed, sign-in", 401, added(lambda v, other, key: remove(v) and use_passkey(other, key)))
    yield step("passkey kept, page", 200, added(lambda v, *_: remove(v, "wrong") and v.ask(page)))


def email_steps(step, another, password):
    """The code by email. Not here: a mail that fails (DV-110) and no mail server any more (DV-111)."""
    page, second = "/settings/sicurezza", "/login/2fa"
    start = lambda v: v.post(SECURITY + "/email/start", {})
    off = lambda v, given=password: v.post(SECURITY + "/email/disable", {"password": given})

    def confirm(v, account, code=None, given=password):
        return v.post(SECURITY + "/email/confirm", {"code": code or mailed_code(v, account["email"]), "password": given})

    def started(then):
        return lambda v, account: start(v) and then(v, account)

    def on(then):
        """With the code by email turned on; `then` gets the answer too."""
        def ask(v, account):
            start(v)
            answer = confirm(v, account)
            if answer[0] not in (200, 303):
                fail(f"the code by email is not on: {answer}")
            return then(v, account, answer)
        return ask

    def asked(then, want="?m=email", before=lambda v: None):
        """After the password: `then` gets another browser and the code that was mailed, if one was."""
        def ask(v, account, _):
            before(v)
            other = another(v)
            to = other.post("/login", account)
            if to[:2] != (303, second + want):
                fail(f"no second step: {to[:2]}")
            return then(other, mailed_code(v, account["email"], 2) if want else account)
        return on(ask)

    def give(v, code, method="email"):
        return v.post(second, {"code": code, "method": method})

    def with_app(then):
        return asked(then, "", lambda v: turn_on(v, password))

    again = lambda v: v.post(second + "/email", {})
    yield step("a code by email", 303, lambda v, _: start(v))
    yield step("a code by email, twice", 303, started(lambda v, _: start(v)))
    yield step("a code by email, page", 200, started(lambda v, _: v.ask(SECURITY + "/email")))
    yield step("a code by email, wrong", 422, started(lambda v, a: confirm(v, a, "12345")))
    yield step("a code by email, wrong password", 422, started(lambda v, a: confirm(v, a, given="wrong")))
    yield step("a code by email that nobody sent", 422, lambda v, a: confirm(v, a, "123456"))
    yield step("email on", 200, on(lambda v, a, answer: answer))
    yield step("email on, page", 200, on(lambda v, *_: v.ask(page)))
    yield step("email on, another code", 303, on(lambda v, *_: start(v)))
    yield step("email on after the app", 303, lambda v, a: turn_on(v, password) and start(v) and confirm(v, a))
    yield step("email on after the app, page", 200,
               lambda v, a: turn_on(v, password) and start(v) and confirm(v, a) and v.ask(page))
    yield step("email off", 303, on(lambda v, *_: off(v)))
    yield step("email off, page", 200, on(lambda v, *_: off(v) and v.ask(page)))
    yield step("email off, wrong password", 303, on(lambda v, *_: off(v, "wrong")))
    yield step("email off, wrong password, page", 200, on(lambda v, *_: off(v, "wrong") and v.ask(page)))
    for path in ("", "?m=email", "?m=totp", "?m=recovery", "?m=email&sent=1"):
        yield step(f"second step by email {path}", 200, asked(lambda v, _, p=path: v.ask(second + p)))
        yield step(f"second step by app or email {path}", 200, with_app(lambda v, _, p=path: v.ask(second + p)))
    yield step("another code, nothing asked", 303, lambda v, _: again(v))
    yield step("another code", 303, with_app(lambda v, _: again(v)))
    yield step("another code, the first", 303, with_app(
        lambda v, a: again(v) and give(v, mailed_code(v, a["email"], 2))))
    yield step("another code, too soon", 303, asked(lambda v, _: again(v)))
    yield step("another code, too soon, the first works", 303, asked(lambda v, code: again(v) and give(v, code)))
    yield step("wrong code by email", 401, asked(lambda v, _: give(v, "12345")))
    yield step("right code by email", 303, asked(lambda v, code: give(v, f" {code[:3]} {code[3:]} ")))
    yield step("right code by email, page", 200, asked(lambda v, code: give(v, code) and v.ask(page)))
    yield step("right code by email, unknown method", 303, asked(lambda v, code: give(v, code, "x")))
    yield step("right code by email, as a recovery code", 401, asked(lambda v, code: give(v, code, "recovery")))


def reset_steps(step, another, password):
    """A new password through a link by mail. The app in Rust answers to the link with another address, without
    it (DV-71): here that is followed. Not here: a mail server that does not work (DV-107, DV-108)."""
    new = "another made-up one"
    ask = lambda v, to: v.post("/forgot", {"email": to})

    def open_link(v, path):
        """The page, and the address of its form."""
        answer = v.ask(path)
        return (v.ask("/reset"), "/reset") if answer[:2] == (303, "/reset") else (answer, path)

    def linked(then):
        """With a link: `then` gets the browser of the account, another one, the link and the account."""
        def run(v, account):
            other = another(v)
            ask(other, account["email"])
            return then(v, other, mailed_link(v, account["email"]), account)
        return run

    def choose(v, link, password=new):
        page, to = open_link(v, link)
        return v.post(to, new_password(page[2], password))

    def used(then):
        def run(v, other, link, account):
            answer = choose(other, link)
            if answer[:2] != (303, "/login"):
                fail(f"no new password: {answer}")
            return then(v, other, link, account)
        return linked(run)

    def after_a_second_step(v, account):
        turn_on(v, password)
        return used(lambda v, other, link, a: other.post("/login", {**a, "password": new}))(v, account)

    def after_a_passkey(v, account):
        key, _ = add_passkey(v, password)
        return used(lambda v, other, *_: use_passkey(another(v), key))(v, account)

    def many(v, _):
        for _ in range(5):
            ask(v, "")
        return ask(v, "someone@example.com")

    yield step("a link when signed in, page", 303, lambda v, _: v.ask("/forgot"))
    yield step("a link when signed in", 303, lambda v, a: ask(v, a["email"]))
    yield step("a link when signed in, sent", 200, lambda v, _: v.ask("/forgot/sent"))
    yield step("a link that does not work, signed in", 410, lambda v, _: v.ask("/reset/x"))
    for given in ("", 'x"><b>', "a@b@c"):
        yield step(f"a link to {given!r}", 422, lambda v, _, g=given: ask(another(v), g))
    yield step("a link to nobody", 303, lambda v, _: ask(another(v), "nobody@example.com"))
    yield step("too many links", 429, many)
    yield step("a link", 303, lambda v, a: ask(another(v), f" {a['email'].upper()} "))
    yield step("a link, twice", 303, linked(lambda v, other, _, a: ask(other, a["email"])))
    yield step("a link, page", 200, linked(lambda v, other, link, _: open_link(other, link)[0]))
    yield step("a link, page when signed in", 200, linked(lambda v, other, link, _: open_link(v, link)[0]))
    for given in ("1234567", "è" * 37):
        yield step(f"a new password of {len(given)}", 422, linked(
            lambda v, other, link, _, g=given: choose(other, link, g)))
    yield step("a new password after a short one", 303, linked(
        lambda v, other, link, _: choose(other, link, "x") and choose(other, link)))
    yield step("a new password", 303, linked(lambda v, other, link, _: choose(other, link)))
    yield step("a new password when signed in", 303, linked(lambda v, other, link, _: choose(v, link)))
    yield step("a new password when signed in, then", 303, linked(
        lambda v, other, link, _: choose(v, link) and v.ask("/settings/account")))
    yield step("a new password, then", 200, used(lambda v, other, *_: other.ask("/login")))
    yield step("a new password, sign-in", 303, used(
        lambda v, other, _, a: other.post("/login", {**a, "password": new})))
    yield step("a new password, sign-in with the old one", 401, used(lambda v, other, _, a: other.post("/login", a)))
    yield step("a new password, another session", 303, used(lambda v, *_: v.ask("/settings/account")))
    yield step("a new password, the link again", 410, used(lambda v, other, link, _: other.ask(link)))
    yield step("a new password, the form again", 410, used(lambda v, other, link, _: other.post(link, {"password": new})))
    yield step("a new password for who has a second step", 303, after_a_second_step)
    yield step("a new password for who has a passkey", 401, after_a_passkey)


def with_provider(v, provider, person, bare=False):
    """To the provider, where `person` signs in, and back."""
    return v.ask(provider.approve(v.ask("/auth/oidc/start")[1], person, bare))


def sso_steps(step, another, password, provider):
    """The sign-in with a provider. Not here: the code left alone after the password (DV-117), another trip under
    an open form (DV-118) and what the provider can get wrong, which the tests of each app have."""
    link = "/auth/oidc/link"
    of = lambda a, **claims: {"sub": a["email"], "email": a["email"], "email_verified": True, "name": "A", **claims}

    def start(v, _):
        """Its address, without what is random."""
        status, to, body = another(v).ask("/auth/oidc/start")
        address, query = to.split("?")
        random = {"state", "nonce", "code_challenge"}
        query = sorted((k, k in random or v) for k, v in urllib.parse.parse_qsl(query))
        return status, f"{address} {query}", body

    def back(change):
        """The way back, spoiled."""
        def ask(v, account):
            v = another(v)
            return v.ask(change(provider.approve(v.ask("/auth/oidc/start")[1], of(account))))
        return ask

    def asked(then, bare=False):
        """Before the password of the account: `then` gets its browser and the one that waits."""
        def ask(v, account):
            other = another(v)
            to = with_provider(other, provider, of(account), bare)
            if to[:2] != (303, link):
                fail(f"no password asked for: {to[:2]}")
            return then(v, other, account)
        return ask

    def give(v, given=password):
        return v.post(link, new_password(v.ask(link)[2], given))

    def refused(answer):
        """Go forgets the email in the subtitle of these (DV-121)."""
        return *answer[:2], re.sub(rb'<p class="text-muted mt-1">.*?</p>', b"", answer[2])

    def linked(then):
        def ask(v, other, account):
            answer = give(other)
            if answer[:2] != (303, "/"):
                fail(f"not linked: {answer[:2]}")
            return then(v, other, account)
        return asked(ask)

    def another_identity(v, _, account):
        other = another(v)
        with_provider(other, provider, of(account, sub="another " + account["email"]))
        return refused(give(other))

    def many(v, other, _):
        for _ in range(5):
            give(other, "wrong")
        return refused(give(other))

    def second_step(then):
        """With the app turned on, after the password; `then` gets a right code too."""
        def ask(v, account):
            key, last, _ = turn_on(v, password)

            def go_on(v, other, account):
                to = give(other)
                if to[:2] != (303, "/login/2fa"):
                    fail(f"no second step: {to[:2]}")
                code = {"method": "totp", "code": next_code(key, last)[0]}
                return then(v, other, account, lambda: other.post("/login/2fa", code))
            return asked(go_on)(v, account)
        return ask

    page = "/settings/account"
    again = lambda v, _, account: with_provider(another(v), provider, of(account))
    yield step("to the provider", 303, start)
    yield step("to the provider when signed in", 303, lambda v, _: v.ask("/auth/oidc/start"))
    yield step("back without a trip", 401, lambda v, _: another(v).ask("/auth/oidc/callback?code=x&state=x"))
    yield step("back with another state", 401, back(lambda path: path + "x"))
    yield step("back without a code", 401, back(lambda path: path.replace("code=", "x=")))
    yield step("back with a wrong code", 401, back(lambda path: path.replace("code=", "code=x")))
    yield step("back with an error", 401, back(lambda path: path + "&error=access_denied"))
    for claims in ({"email_verified": False}, {"email_verified": None}, {"email": ""}):
        yield step(f"back with {claims}", 401, lambda v, a, c=claims: with_provider(another(v), provider, of(a, **c)))
    yield step("a link, nothing asked", 303, lambda v, _: another(v).ask(link))
    yield step("a link, nothing asked, form", 303, lambda v, _: another(v).post(link, {"password": password}))
    yield step("a link, page", 200, asked(lambda v, other, _: other.ask(link)))
    yield step("a link, page, email from userinfo", 200, asked(lambda v, other, _: other.ask(link), bare=True))
    yield step("a link, wrong password", 401, asked(lambda v, other, _: refused(give(other, "wrong"))))
    yield step("a link, too many passwords", 429, asked(many))
    yield step("a link", 303, asked(lambda v, other, _: give(other)))
    yield step("a link, then", 200, linked(lambda v, other, _: other.ask(page)))
    yield step("linked", 303, linked(again))
    yield step("linked, another email", 303, linked(
        lambda v, _, a: with_provider(another(v), provider, of(a, email="other@example.com"))))
    yield step("linked, past the second step", 303, linked(lambda v, _, a: turn_on(v, password) and again(v, _, a)))
    yield step("another identity of a linked account", 409, linked(another_identity))
    yield step("an identity with no account", 401,
               lambda v, a: with_provider(another(v), provider, of(a, sub="x", email="nobody@example.com")))
    yield step("a link and a second step", 303, second_step(lambda v, other, a, code: code()))
    yield step("a link and a second step, then", 200, second_step(lambda v, other, a, code: code() and other.ask(page)))
    yield step("a link and a second step, linked", 303, second_step(lambda v, other, a, code: code() and again(v, other, a)))


def new_account_steps(lang, provider):
    """Who has no account gets one. Not here: a name of more than 64 bytes (DV-70), an address that is none."""
    person = {"sub": f"new {lang}", "email": f"New-{lang}@example.com", "email_verified": True, "name": " <i>&\"' "}
    enter = lambda v, **claims: with_provider(v, provider, {**person, **claims})
    yield "a new account", 303, enter
    yield "a new account, again", 303, enter
    yield "a new account, page", 200, lambda v: enter(v) and v.ask("/settings/account")
    unnamed = {"sub": f"unnamed {lang}", "email": f"unnamed-{lang}@example.com", "name": "", "preferred_username": "nick"}
    yield "a new account, another name", 200, lambda v: enter(v, **unnamed) and v.ask("/settings/account")
    taken = lambda v: enter(v, sub=f"another {lang}")
    yield "a new account, its email again", 303, taken
    yield "a new account, its email again, page", 200, lambda v: taken(v) and v.ask("/auth/oidc/link")


def compare_server(today, work, args, phases):
    """The number of differences on the pages of the two apps as they are."""
    images = bool(args.go_image)
    source = work / "signed_out" / "nutreek.db"
    source.parent.mkdir()
    login, (second, broken, _) = generate(source, today, "--users", "2")
    db = sqlite3.connect(source)
    db.execute("UPDATE users SET password_hash = 'broken' WHERE email = ?", (broken,))
    db.executescript(VARIED)
    db.executescript(HOUSEHOLD.format(login[0]))
    db.executescript(TOKENS.format(login[0]))
    db.executescript(FOOD.format(login[0], second))
    db.executescript(WORKOUT.format(login[0], second))
    db.executescript(SHOPPING.format(login[0]))
    db.executescript(INGREDIENTS.format(login[0]))
    db.executescript(RECIPES.format(login[0]))
    db.executescript(PROFILE.format(login[0], today))
    db.executescript(TEMPLATES.format(login[0]))
    db.executescript(STATS.format(login[0], today))
    db.executescript(PLAN.format(login[0]))
    db.commit()
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.execute("PRAGMA journal_mode = DELETE")
    db.close()
    # The server refuses a file of Go that was not backed up and migrated; Go goes on with it.
    subprocess.run(["cargo", "run", "--quiet", "--locked", "-p", "nutreek-store", "--example", "roundtrip",
                    "--", "adopt", str(source)], cwd=REPO / "rust", check=True)
    # What a signed-in part asks, in each language; the others are told apart below.
    signed_in = {
        "signed-out": lambda lang: signed_out_steps(login, broken),
        "household": lambda lang: household_steps(login, today),
        "food": lambda lang: food_steps(login, today, lang),
        "workout": lambda lang: workout_steps(login, today, lang),
        "shopping": lambda lang: shopping_steps(login, lang),
        "ingredients": lambda lang: ingredient_steps(login, lang),
        "recipes": lambda lang: recipe_steps(login, lang),
        "profile": lambda lang: profile_steps(login, today, lang),
        "templates": lambda lang: template_steps(login, lang),
        "stats": lambda lang: stats_steps(login, lang),
        "plan": lambda lang: plan_steps(login, lang),
    }
    bad = count = 0
    for phase in phases:
        name, extras = SIGN_INS.get(phase, ("", {}))
        started, before = time.monotonic(), count
        servers = []
        sinks = [Sink(images) for _ in range(2)] if phase == "sign-ins" else [None, None]
        provider = Provider(images) if extras else None
        food_facts = OpenFoodFacts(images)
        ips = iter(range(1, 10_000))
        key = secrets.token_hex(32)

        def both(what, want, ask, cookies):
            nonlocal bad, count
            n = next(ips)
            a, b = (ask(Visitor(s.base, f"198.51.{n // 250}.{n % 250 + 1}", cookies)) for s in servers)
            what = f"{what}, {cookies}{name}"
            if hasattr(ask, "go_says"):  # an intended difference: Go's message must be there to be replaced
                old, new = (message(cookies["lang"], key) for key in ask.go_says)
                if old not in a[2]:
                    fail(f"{what}: Go does not say {old!r}")
                a = (*a[:2], a[2].replace(old, new))
            if hasattr(ask, "go_fix"):  # an intended difference, checked and replaced
                a = ask.go_fix(a, cookies["lang"])
            if hasattr(ask, "go_goes"):  # an intended difference: Go must go where it is replaced from
                old, new = ask.go_goes
                if a[1] != old:
                    fail(f"{what}: Go goes to {a[1]!r}, not {old!r}")
                a = (a[0], new, a[2])
            bad += differences(what, a, b, images)
            if a[0] != want:
                fail(f"{what}: Go answers {a[0]}, not {want}: nothing was compared")
            count += 1

        try:
            for app, sink in zip(("go", "rust"), sinks):
                data = work / f"{phase}-{app}"
                data.mkdir()
                shutil.copy(source, data / "nutreek.db")
                if images:  # the containers do not run as this user
                    data.chmod(0o777)
                    (data / "nutreek.db").chmod(0o666)
                target = getattr(args, f"{app}_image") or getattr(args, f"{app}_binary")
                servers.append(Server(app, target, images, data, {
                    "NUTREEK_ENV": "dev", "NUTREEK_SESSION_KEY": secrets.token_hex(32), "NUTREEK_SECRET_KEY": key,
                    "NUTREEK_OFF_SYNC_ENABLED": "false", "NUTREEK_RECONCILE_ENABLED": "false",
                    "NUTREEK_UPDATE_CHECK": "false", "NUTREEK_OWNER_EMAIL": "" if extras else login[1],
                    **({"NUTREEK_TRUSTED_PROXIES": "172.16.0.0/12,192.168.0.0/16"} if images else {}),
                    **({"NUTREEK_PREMIUM_ENABLED": "true"} if phase == "stats" else {}),
                    **food_facts.settings, **extras, **(provider.settings if provider else {})}, sink))
            if provider:  # before Go keeps what it says (DV-119)
                provider.down = True
                both("the provider is down", 401, lambda v: v.ask("/auth/oidc/start"), {"lang": "en"})
                provider.down = False
            if phase == "new-accounts":
                for lang in ("it", "en"):
                    for what, want, ask in new_account_steps(lang, provider):
                        both(what, want, ask, {"lang": lang})
            if phase in ("pages", "sign-ins"):
                pages = ["/", "/login", "/login/", "/register", "/register/"]
                pages += ["/forgot", "/forgot/", "/forgot/sent", "/reset/x"] if extras else []
                for path in pages:
                    want = 410 if path == "/reset/x" else 200
                    for lang in ("it", "en"):
                        for theme in THEMES:
                            both(f"GET {path}", want, lambda v: v.ask(path), {"lang": lang, **theme})
                    for wish in ("it-IT,it;q=0.9,en;q=0.5", "en-GB", "fr"):
                        both(f"GET {path} for {wish}", want, lambda v: v.ask(path, **{"Accept-Language": wish}), {})
            if phase in ("account", "sign-ins"):
                for lang in ("it", "en"):
                    for what, want, ask in account_steps(lang, provider, today):
                        both(what, want, ask, {"lang": lang})
            if phase == "sign-ins":
                bad += compare_mails(*sinks)
            if phase == "owner":
                mine = {"email": login[1], "password": login[2]}
                for theme in THEMES:
                    both("an account with tokens", 200,
                         lambda v: v.post("/login", mine) and v.ask("/settings/account"), theme)
                    for path in ("/tu", "/settings/aspetto"):  # of the owner, a coach
                        both(f"{path} of the owner", 200, lambda v: v.post("/login", mine) and v.ask(path), theme)
            if phase in signed_in:
                for lang in ("it", "en"):
                    for what, want, ask in signed_in[phase](lang):
                        both(what, want, ask, {"lang": lang})
        finally:
            for server in servers:
                server.stop()
            for helper in filter(None, [*sinks, provider, food_facts]):
                helper.close()
        if count == before:
            fail(f"{phase}: nothing was compared")
        print(f"{phase}: {count - before} answers compared in {time.monotonic() - started:.0f} s")
    print(f"the server: {count} answers compared, {bad} differences")
    return bad


def the_day():
    """Today for both apps. Containers and Linux processes run in UTC."""
    return dt.date.today() if os.name == "nt" else dt.datetime.now(dt.timezone.utc).date()


def generate(file, today, *options):
    """A synthetic database at `file`; returns (id, email, password) of its users."""
    users = file.with_suffix(".tsv")
    subprocess.run(["go", "run", "./perf/gen", "--seed", "1", "--profile", "small", *options,
                    "--now", str(today), "--out", str(file), "--secrets", str(users)],
                   cwd=REPO, check=True)
    db = sqlite3.connect(file)
    ids = dict(db.execute("SELECT email, id FROM users"))
    db.close()
    logins = [line.split("\t") for line in users.read_text().splitlines()]
    return [(ids[email], email, password) for email, password in logins]


def run(args, work):
    today = the_day()
    shards = [args.shard] if args.shard else list(SHARDS)
    phases = [phase for shard in shards for phase in SHARDS[shard]]
    bad = 0
    for name in (p for p in phases if p in DATASETS):
        file = work / f"{name}.db"
        users = generate(file, today, *DATASETS[name])
        if name == "varied":
            db = sqlite3.connect(file)
            db.executescript(VARIED)
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
            db.close()
        started = time.monotonic()
        bad += compare_dataset(name, file, users, today, work, args)
        print(f"{name}: {time.monotonic() - started:.0f} s")
    server = [p for p in phases if p not in DATASETS]
    if server:
        bad += compare_server(today, work, args, server)
    return bad, today == the_day()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--go-image")
    parser.add_argument("--rust-image")
    parser.add_argument("--shard", choices=SHARDS, help="compare this part only")
    parser.add_argument("--list-shards", action="store_true", help="print the names of the parts, as JSON")
    args = parser.parse_args()
    # A part in no shard would never run in CI.
    if sorted(p for phases in SHARDS.values() for p in phases) != sorted(PHASES):
        fail("the shards do not hold each part once")
    if args.list_shards:
        print(json.dumps(list(SHARDS)))
        return
    if bool(args.go_image) != bool(args.rust_image):
        parser.error("give both images or none")
    sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)  # CI dates each line as it comes
    field = '<input name="csrf_token"{}>'
    if Page(field.format(""), False).tokens == Page(field.format(' value="x"'), False).tokens:
        fail("a form without its CSRF token would pass")

    with tempfile.TemporaryDirectory(prefix="nutreek-compare-", ignore_cleanup_errors=True) as tmp:
        tmp = Path(tmp)
        if args.go_image:
            for image in (args.go_image, args.rust_image):
                size = subprocess.check_output(
                    ["docker", "image", "inspect", "-f", "{{.Size}}", image], text=True)
                print(f"{image}: {int(size) / 1e6:.1f} MB")
        else:
            args.go_binary = tmp / f"nutreek-go{EXE}"
            subprocess.run(["go", "build", "-o", str(args.go_binary), "./cmd/nutreek"], cwd=REPO, check=True)
            subprocess.run(["cargo", "build", "--release", "--locked"], cwd=REPO / "rust", check=True)
            target = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "rust/target"))
            args.rust_binary = target / f"release/nutreek{EXE}"
            print(f"binaries: Go {args.go_binary.stat().st_size / 1e6:.1f} MB,"
                  f" Rust {args.rust_binary.stat().st_size / 1e6:.1f} MB")
        for attempt in ("first", "second"):
            work = tmp / attempt
            work.mkdir()
            bad, same_day = run(args, work)
            if same_day:
                break
            print("midnight passed during the run: repeating it")
    if bad:
        fail(f"{bad} differences")
    print("compare: Go and Rust are the same")


if __name__ == "__main__":
    main()
