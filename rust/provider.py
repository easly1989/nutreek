"""A sign-in provider (OpenID Connect) for compare.py and roundtrip.py: the authorization code flow with PKCE,
with ID tokens in ES256. Only the standard library; everybody it is told of may sign in, so only for tests."""

import base64
import hashlib
import http.server
import json
import secrets
import socket
import threading
import time
import urllib.parse

from authenticator import Key, N, encode, times

CLIENT, SECRET = "nutreek", "made up & random: " + secrets.token_hex(16)


def jwt(key, claims):
    text = ".".join(encode(json.dumps(part).encode()) for part in ({"alg": "ES256", "kid": "k"}, claims))
    digest = int.from_bytes(hashlib.sha256(text.encode()).digest(), "big")
    nonce = 1 + secrets.randbelow(N - 1)
    r = times(nonce)[0] % N
    s = pow(nonce, -1, N) * (digest + r * key.private) % N
    return f"{text}.{encode(r.to_bytes(32, 'big') + s.to_bytes(32, 'big'))}"


def own_address():
    """Of this machine, which a container reaches too. Nothing is sent."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(("192.0.2.1", 9))
        return s.getsockname()[0]


class Provider:
    """`down` is a provider that does not answer well. The apps know it by one name, `issuer`: identities go by
    that, so it must be the same for an app in a container and one outside."""

    def __init__(self, images):
        self.down = False
        self.key, self.codes, self.people = Key(), {}, {}
        provider = self

        class Answer(http.server.BaseHTTPRequestHandler):
            timeout = 60

            def log_message(self, *_):
                pass

            def do_GET(self):
                self.reply(provider.get(self.path, self.headers))

            def do_POST(self):
                form = self.rfile.read(int(self.headers["Content-Length"])).decode()
                form = dict(urllib.parse.parse_qsl(form)) if self.path == "/token" else {}
                self.reply(provider.token(form, self.headers.get("Authorization")))

            def reply(self, answer):
                body = json.dumps(answer or {"error": "invalid_request"}).encode()
                self.send_response(200 if answer else 400)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        self.server = http.server.ThreadingHTTPServer(("0.0.0.0" if images else "127.0.0.1", 0), Answer)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.issuer = f"http://{own_address() if images else '127.0.0.1'}:{self.server.server_address[1]}"
        self.settings = {"NUTREEK_OIDC_ISSUER": self.issuer, "NUTREEK_OIDC_CLIENT_ID": CLIENT,
                         "NUTREEK_OIDC_CLIENT_SECRET": SECRET}

    def get(self, path, headers):
        if self.down:
            return None
        if path == "/.well-known/openid-configuration":
            at = {name: f"{self.issuer}/{path}" for name, path in {
                "authorization_endpoint": "authorize", "token_endpoint": "token", "jwks_uri": "jwks",
                "userinfo_endpoint": "userinfo"}.items()}
            return {"issuer": self.issuer, **at, "response_types_supported": ["code"],
                    "subject_types_supported": ["public"], "id_token_signing_alg_values_supported": ["ES256"]}
        if path == "/jwks":
            x, y = (encode(n.to_bytes(32, "big")) for n in times(self.key.private))
            return {"keys": [{"kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": "k", "x": x, "y": y}]}
        if path == "/userinfo":
            return self.people.get((headers.get("Authorization") or "").removeprefix("Bearer "))
        return None

    def approve(self, url, person, bare=False):
        """What a person who signs in here does: `url` is where the app sent the browser. Gives the path of the
        app that the browser is sent back to. With `bare` only userinfo has the claims."""
        address, query = url.split("?")
        asked = dict(urllib.parse.parse_qsl(query))
        if address != self.issuer + "/authorize" or asked["code_challenge_method"] != "S256":
            raise SystemExit(f"provider: not my address: {url}")
        code = secrets.token_urlsafe(16)
        self.codes[code] = asked, person, bare
        path = urllib.parse.urlsplit(asked["redirect_uri"]).path
        return f"{path}?{urllib.parse.urlencode({'code': code, 'state': asked['state']})}"

    def token(self, form, sent):
        """Each code works once, for the client and the browser that asked for it."""
        client = ":".join(map(urllib.parse.quote_plus, (CLIENT, SECRET)))
        if sent != "Basic " + base64.b64encode(client.encode()).decode() or form.get("code") not in self.codes:
            return None
        asked, person, bare = self.codes.pop(form["code"])
        proof = encode(hashlib.sha256(form["code_verifier"].encode()).digest())
        if proof != asked["code_challenge"] or form["redirect_uri"] != asked["redirect_uri"]:
            return None
        now, access = int(time.time()), secrets.token_urlsafe(16)
        self.people[access] = person
        claims = {"iss": self.issuer, "aud": CLIENT, "iat": now, "exp": now + 600, "nonce": asked["nonce"],
                  **({"sub": person["sub"]} if bare else person)}
        return {"access_token": access, "token_type": "Bearer", "id_token": jwt(self.key, claims)}

    def close(self):
        self.server.shutdown()
        self.server.server_close()
